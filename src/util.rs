//! Small shared helpers: error type, data directory, JSON state files, log, locks, URL encoding.
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// Errors are plain messages: they end up in the UI toast as they are (like the Node version's `e.message`).
pub type Res<T> = Result<T, String>;

pub trait ResExt<T> {
    fn s(self) -> Res<T>;
}
impl<T, E: std::fmt::Display> ResExt<T> for Result<T, E> {
    fn s(self) -> Res<T> {
        self.map_err(|e| e.to_string())
    }
}

/// A poisoned lock only means another request thread panicked; the guarded data is still usable.
pub fn lk<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `%LOCALAPPDATA%\HeadsetAutoswitch` (state files, log, WebView profile, optional config.json). `HEADSET_AUTOSWITCH_DATA` overrides it.
pub fn data_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let base = match std::env::var_os("HEADSET_AUTOSWITCH_DATA") {
            Some(p) => PathBuf::from(p),
            None => PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into())).join("HeadsetAutoswitch"),
        };
        let _ = fs::create_dir_all(&base);
        base
    })
}

pub fn data_file(name: &str) -> PathBuf {
    data_dir().join(name)
}

pub fn read_json(p: &Path) -> Option<Value> {
    fs::read_to_string(p).ok().and_then(|s| serde_json::from_str(&s).ok())
}
pub fn write_json(p: &Path, v: &Value) -> Res<()> {
    fs::write(p, serde_json::to_string(v).s()?).map_err(|e| format!("{}: {e}", p.display()))
}
pub fn remove(p: &Path) {
    let _ = fs::remove_file(p);
}

pub fn log(msg: &str) {
    let p = data_file("server.log");
    let line = format!("{} {msg}\n", now_iso());
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = f.write_all(line.as_bytes());
    }
    if fs::metadata(&p).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = fs::rename(&p, p.with_extension("log.old"));
    }
}

/// UTC timestamp, ISO 8601 (no chrono dependency).
pub fn now_iso() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let (ms, s) = ((secs % 1000) as u32, (secs / 1000) as i64);
    let (days, rem) = (s.div_euclid(86400), s.rem_euclid(86400));
    // civil-from-days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z", rem / 3600, rem / 60 % 60, rem % 60)
}


pub fn sleep_ms(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}
