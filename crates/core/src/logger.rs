//! Minimal append-only log, `peribatt.log` inside the app folder (truncated at 1 MB).

use std::io::Write;
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());
const MAX_BYTES: u64 = 1024 * 1024;

pub fn log(msg: &str) {
    let _guard = LOCK.lock();
    let line = format!(
        "{} {msg}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
    );
    if cfg!(debug_assertions) {
        eprint!("{line}");
    }
    let dir = crate::config::app_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("peribatt.log");
    let truncate = std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(!truncate)
        .write(true)
        .truncate(truncate)
        .open(&path);
    let result = file.and_then(|mut f| f.write_all(line.as_bytes()));
    if let Err(e) = result {
        // Last resort: leave a trace somewhere writable.
        let alt = std::env::temp_dir().join("peribatt_log_error.txt");
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(alt)
        {
            let _ = writeln!(f, "{} -> {e}: {}", path.display(), line.trim_end());
        }
    }
}
