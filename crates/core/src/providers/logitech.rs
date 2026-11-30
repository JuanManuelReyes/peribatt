//! Logitech devices through the local G HUB websocket API (`ws://127.0.0.1:9010`).
//!
//! The API is undocumented: it is what G HUB's own UI uses. Requests are JSON
//! `{"msgId","verb","path"}`; answers carry the same `path`. Verified with the
//! PRO X Wireless headset (deviceModel `pro_71_gaming_wireless_headset`).
//! If G HUB is closed the provider reports an error and retries next interval.

use std::collections::{HashMap, HashSet};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::{Message, WebSocket};

use crate::model::{DeviceKind, Provider, Reading, Status};

pub struct Logitech {
    url: String,
    interval: Duration,
    ws: Option<WebSocket<TcpStream>>,
}

impl Logitech {
    pub fn new(url: String, interval: Duration) -> Self {
        Logitech {
            url,
            interval,
            ws: None,
        }
    }

    fn connect(&self) -> Result<WebSocket<TcpStream>, String> {
        let mut req = self
            .url
            .as_str()
            .into_client_request()
            .map_err(|e| format!("url: {e}"))?;
        let host = req.uri().host().unwrap_or("127.0.0.1").to_string();
        let port = req.uri().port_u16().unwrap_or(9010);
        req.headers_mut()
            .insert("Sec-WebSocket-Protocol", HeaderValue::from_static("json"));
        req.headers_mut()
            .insert("Origin", HeaderValue::from_static("file://"));
        let addr = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| format!("resolve: {e}"))?
            .next()
            .ok_or("resolve: no address")?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
            .map_err(|e| format!("G HUB is not answering at {addr} ({e}); is it running?"))?;
        stream.set_read_timeout(Some(Duration::from_secs(3))).ok();
        stream.set_write_timeout(Some(Duration::from_secs(3))).ok();
        let (ws, _) = tungstenite::client(req, stream).map_err(|e| format!("handshake: {e}"))?;
        ws.get_ref()
            .set_read_timeout(Some(Duration::from_millis(300)))
            .ok();
        Ok(ws)
    }

    fn query(&mut self) -> Result<Vec<Reading>, String> {
        if self.ws.is_none() {
            self.ws = Some(self.connect()?);
        }
        let Some(ws) = self.ws.as_mut() else {
            return Err("not connected".into());
        };

        send_get(ws, DEVICES_PATH)?;
        let list = wait_for(ws, &[DEVICES_PATH.to_string()].into(), ANSWER_TIMEOUT)?;
        let Some(list) = list.get(DEVICES_PATH) else {
            return Err("G HUB did not answer the device list in time".into());
        };
        let devices = list["payload"]["deviceInfos"]
            .as_array()
            .cloned()
            .unwrap_or_default();

        let mut pending: Vec<(String, Reading)> = Vec::new();
        let mut readings: Vec<Reading> = Vec::new();
        let mut seen_keys: HashSet<String> = HashSet::new();
        for d in devices
            .iter()
            .filter(|d| d["capabilities"]["hasBatteryStatus"].as_bool() == Some(true))
        {
            let id = d["id"].as_str().unwrap_or_default().to_string();
            let model = d["deviceModel"].as_str().unwrap_or(&id).to_string();
            let mut key = format!("logitech:{model}");
            let mut n = 2;
            while !seen_keys.insert(key.clone()) {
                key = format!("logitech:{model}#{n}");
                n += 1;
            }
            let name = d["extendedDisplayName"]
                .as_str()
                .or(d["displayName"].as_str())
                .unwrap_or("Logitech")
                .to_string();
            let mut reading = Reading {
                key,
                name,
                kind: kind_of(d),
                status: Status::NoResponse,
            };
            if d["state"].as_str() == Some("NOT_CONNECTED") {
                reading.status = Status::Disconnected;
                readings.push(reading);
            } else {
                let path = format!("/battery/{id}/state");
                send_get(ws, &path)?;
                pending.push((path, reading));
            }
        }

        let wanted: HashSet<String> = pending.iter().map(|(p, _)| p.clone()).collect();
        // Devices that do not answer in time keep `NoResponse`; the others still get their
        // reading.
        let answers = if wanted.is_empty() {
            HashMap::new()
        } else {
            wait_for(ws, &wanted, ANSWER_TIMEOUT)?
        };
        for (path, mut reading) in pending {
            if let Some(status) = answers.get(&path).and_then(battery_status) {
                reading.status = status;
            }
            readings.push(reading);
        }
        Ok(readings)
    }
}

const DEVICES_PATH: &str = "/devices/list";
const ANSWER_TIMEOUT: Duration = Duration::from_secs(3);

/// The battery state in an answer to `GET /battery/{id}/state`, if it has one.
fn battery_status(msg: &Value) -> Option<Status> {
    if msg["result"]["code"].as_str() != Some("SUCCESS") {
        return None;
    }
    let percent = msg["payload"]["percentage"].as_u64()?;
    Some(Status::Battery {
        percent: u8::try_from(percent.min(100)).unwrap_or(100),
        charging: msg["payload"]["charging"].as_bool().unwrap_or(false),
    })
}

fn kind_of(d: &Value) -> DeviceKind {
    let t = format!(
        "{} {}",
        d["deviceType"].as_str().unwrap_or(""),
        d["deviceModel"].as_str().unwrap_or("")
    )
    .to_lowercase();
    if t.contains("headset") {
        DeviceKind::Headset
    } else if t.contains("mouse") {
        DeviceKind::Mouse
    } else if t.contains("keyboard") {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Other
    }
}

fn send_get(ws: &mut WebSocket<TcpStream>, path: &str) -> Result<(), String> {
    let msg = json!({ "msgId": "", "verb": "GET", "path": path }).to_string();
    ws.send(Message::Text(msg.into()))
        .map_err(|e| format!("send: {e}"))
}

/// Reads messages until every wanted path has answered or the timeout expires, and returns
/// the answers that arrived (possibly not all of them). Connection errors are `Err`.
fn wait_for(
    ws: &mut WebSocket<TcpStream>,
    wanted: &HashSet<String>,
    timeout: Duration,
) -> Result<HashMap<String, Value>, String> {
    let deadline = Instant::now() + timeout;
    let mut got: HashMap<String, Value> = HashMap::new();
    while got.len() < wanted.len() {
        if Instant::now() > deadline {
            break;
        }
        match ws.read() {
            Ok(Message::Text(t)) => {
                if let Ok(v) = serde_json::from_str::<Value>(t.as_str())
                    && let Some(path) = v["path"].as_str()
                    && wanted.contains(path)
                {
                    got.insert(path.to_string(), v);
                }
            }
            Ok(Message::Close(_)) => return Err("G HUB closed the connection".into()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(format!("read: {e}")),
        }
    }
    Ok(got)
}

impl Provider for Logitech {
    fn name(&self) -> &'static str {
        "logitech"
    }

    fn interval(&self) -> Duration {
        self.interval
    }

    fn poll(&mut self) -> Result<Vec<Reading>, String> {
        let result = self.query();
        if result.is_err() {
            self.ws = None; // reconnect next time
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_answer_is_parsed() {
        // Shape of a real answer from G HUB (PRO X Wireless, 2026-11-28).
        let ok = json!({
            "path": "/battery/dev00000000/state",
            "result": { "code": "SUCCESS" },
            "payload": { "percentage": 57, "charging": true }
        });
        assert_eq!(
            battery_status(&ok),
            Some(Status::Battery {
                percent: 57,
                charging: true
            })
        );
    }

    #[test]
    fn failed_or_incomplete_answers_have_no_battery() {
        let off = json!({
            "result": { "code": "NO_SUCH_PATH", "what": "Battery data not available" }
        });
        assert_eq!(battery_status(&off), None);
        let no_percent = json!({ "result": { "code": "SUCCESS" }, "payload": {} });
        assert_eq!(battery_status(&no_percent), None);
        let too_big = json!({ "result": { "code": "SUCCESS" }, "payload": { "percentage": 250 } });
        assert_eq!(
            battery_status(&too_big),
            Some(Status::Battery {
                percent: 100,
                charging: false
            })
        );
    }
}
