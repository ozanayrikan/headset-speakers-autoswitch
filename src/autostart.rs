//! "Start with Windows": the per-user Run key (HKCU, no administrator rights), starting Headset Autoswitch in the tray.
use crate::util::Res;
use std::os::windows::process::CommandExt;
use std::process::Command;

const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Headset Autoswitch";
const NO_WINDOW: u32 = 0x0800_0000;

fn reg(args: &[&str]) -> Res<String> {
    let o = Command::new("reg").args(args).creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).into_owned()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

/// The UI asks every second; `reg` is a process start, so the answer is kept for a while.
static CACHE: std::sync::Mutex<Option<(std::time::Instant, bool)>> = std::sync::Mutex::new(None);

pub fn enabled() -> bool {
    if let Some((t, v)) = *crate::util::lk(&CACHE) {
        if t.elapsed() < std::time::Duration::from_secs(30) {
            return v;
        }
    }
    let v = reg(&["query", KEY, "/v", NAME]).is_ok();
    *crate::util::lk(&CACHE) = Some((std::time::Instant::now(), v));
    v
}

pub fn set(on: bool) -> Res<()> {
    *crate::util::lk(&CACHE) = None;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        reg(&["add", KEY, "/v", NAME, "/t", "REG_SZ", "/d", &format!("\"{}\" --background", exe.display()), "/f"])?;
    } else if reg(&["query", KEY, "/v", NAME]).is_ok() {
        reg(&["delete", KEY, "/v", NAME, "/f"])?;
    }
    Ok(())
}
