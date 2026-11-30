//! peribatt-cli: prints one battery reading per device, as text or JSON.
//!
//! Runs wherever peribatt-core does (Windows, Linux, macOS). The JSON output is meant for
//! status bars and scripts (waybar / polybar custom modules on Linux, for example). It is
//! data, so it is never translated; the text output follows the configured language.

use peribatt_core::{config, providers};
use peribatt_i18n::{Lang, Msg, Text};
use serde_json::json;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cfg = config::load();
    let text = Text::new(Lang::from_setting(&cfg.general.language));
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{}", text.get(Msg::CliUsage));
        return;
    }
    let results = providers::poll_all(&cfg);

    if args.iter().any(|a| a == "--json") {
        let out: Vec<_> = results
            .iter()
            .map(|(provider, result)| match result {
                Ok(devices) => json!({ "provider": provider, "devices": devices, "error": null }),
                Err(e) => json!({ "provider": provider, "devices": [], "error": e }),
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
        return;
    }

    for (provider, result) in &results {
        match result {
            Ok(list) if list.is_empty() => println!("[{provider}] {}", text.get(Msg::NoDevices)),
            Ok(list) => {
                for r in list {
                    println!(
                        "[{provider}] {:<12} {:<40} {}",
                        text.kind(r.kind),
                        r.name,
                        text.status(r.status)
                    );
                }
            }
            Err(e) => println!("[{provider}] error: {e}"),
        }
    }
}
