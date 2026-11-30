//! "Start with Windows" through a per-user Task Scheduler logon task.
//!
//! A scheduled task is used instead of the classic Run key: it can wait a few seconds
//! after logon (so the taskbar exists for the widget), it does not need admin rights
//! for the current user, and it can be started on demand to test it (`schtasks /Run`).
//! A Run entry left by older versions is removed when the task is enabled.

use std::os::windows::process::CommandExt;
use std::process::Command;

use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
};

const TASK: &str = "peribatt";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn schtasks(args: &[&str]) -> bool {
    Command::new("schtasks.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn task_xml(user: &str, exe: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>peribatt: battery of wireless peripherals in the taskbar</Description></RegistrationInfo>
  <Triggers>
    <LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId><Delay>PT10S</Delay></LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command></Exec></Actions>
</Task>
"#,
        user = xml_escape(user),
        exe = xml_escape(exe)
    )
}

fn current_user() -> String {
    let domain = std::env::var("USERDOMAIN").unwrap_or_default();
    let name = std::env::var("USERNAME").unwrap_or_default();
    if domain.is_empty() {
        name
    } else {
        format!("{domain}\\{name}")
    }
}

/// Removes the HKCU Run value written by older versions.
fn remove_legacy_run_value() {
    let w = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let (path, value) = (
        w(r"Software\Microsoft\Windows\CurrentVersion\Run"),
        w("peribatt"),
    );
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: the strings are NUL-terminated and outlive the calls; `key` is only used and
    // closed when RegOpenKeyExW succeeded.
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            KEY_SET_VALUE,
            &raw mut key,
        ) == 0
        {
            RegDeleteValueW(key, value.as_ptr());
            RegCloseKey(key);
        }
    }
}

pub fn is_enabled() -> bool {
    schtasks(&["/Query", "/TN", TASK])
}

pub fn set_enabled(enable: bool) -> bool {
    if !enable {
        remove_legacy_run_value();
        return schtasks(&["/Delete", "/TN", TASK, "/F"]);
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let xml = task_xml(&current_user(), &exe.display().to_string());
    let path = std::env::temp_dir().join("peribatt_task.xml");
    // schtasks expects the XML file in UTF-16 with a BOM.
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    if std::fs::write(&path, bytes).is_err() {
        return false;
    }
    let ok = schtasks(&[
        "/Create",
        "/TN",
        TASK,
        "/XML",
        &path.display().to_string(),
        "/F",
    ]);
    let _ = std::fs::remove_file(&path);
    if ok {
        remove_legacy_run_value();
    }
    ok
}

#[cfg(test)]
mod tests {
    #[test]
    fn task_xml_escapes_paths_and_users() {
        let xml = super::task_xml(r"PC\R&D", r"C:\A<B>\peribatt.exe");
        assert!(xml.contains(r"<UserId>PC\R&amp;D</UserId>"));
        assert!(xml.contains(r"<Command>C:\A&lt;B&gt;\peribatt.exe</Command>"));
    }
}
