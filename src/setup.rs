//! One-click setup of the Headset Autoswitch 7.1 device from the app, for installs that never ran install.ps1 (the installer,
//! winget, Scoop, the zip). It runs the same elevated script as install.ps1 (scripts/autoswitch-device.ps1): installs VB-CABLE when
//! it is missing (official package, SHA-256 and signature checked) and names the device. The script is embedded in the exe and
//! handed to PowerShell inline (-EncodedCommand), so no script file sits in a user-writable folder between the UAC prompt and the run.
use crate::util::{lk, log, Res};
use serde_json::{json, Value};
use std::sync::Mutex;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

const SCRIPT: &str = include_str!("../scripts/autoswitch-device.ps1");
/// The script's exit code when VB-CABLE was installed just now and Windows needs a restart.
const RESTART: u32 = 3010;

/// "idle" | "running" | "done" | "restart" | "cancelled" | "failed"
static STATE: Mutex<&'static str> = Mutex::new("idle");

pub fn view() -> Value { json!(*lk(&STATE)) }

/// Starts the setup in the background (Windows shows its administrator prompt); the UI follows `view()`.
pub fn start() -> Res<Value> {
    {
        let mut s = lk(&STATE);
        if *s == "running" {
            return Ok(json!({}));
        }
        *s = "running";
    }
    std::thread::spawn(|| {
        let r = run();
        let next = match r {
            Ok(0) => "done",
            Ok(RESTART) => "restart",
            Ok(code) => { log(&format!("setup: script exit code {code}")); "failed" }
            Err(e) if e == "cancelled" => "cancelled",
            Err(e) => { log(&format!("setup: {e}")); "failed" }
        };
        *lk(&STATE) = next;
        crate::autoswitch::poll();
    });
    Ok(json!({}))
}

/// `& { <script> } -Exe '<this exe>'`, UTF-16LE, base64: what `powershell -EncodedCommand` takes.
fn command_line() -> Res<String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy().replace('\'', "''");
    let cmd = format!("& {{\n{}\n}} -Exe '{exe}'", SCRIPT.trim_start_matches('\u{feff}'));
    let bytes: Vec<u8> = cmd.encode_utf16().flat_map(u16::to_le_bytes).collect();
    Ok(format!("-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -EncodedCommand {}", base64(&bytes)))
}

/// Runs the script elevated and waits for it; the process exit code.
fn run() -> Res<u32> {
    let params = HSTRING::from(command_line()?);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: w!("powershell.exe"),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        return Err(if e.code() == ERROR_CANCELLED.to_hresult() { "cancelled".into() } else { e.message() });
    }
    let mut code = 0u32;
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        let ok = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        ok.map_err(|e| e.message())?;
    }
    Ok(code)
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn command_fits_a_windows_command_line() {
        let c = command_line().unwrap();
        assert!(c.len() < 32_000, "{} chars", c.len());
        assert!(SCRIPT.contains("param([string]$Exe") && SCRIPT.contains("exit 3010"));
    }

    #[test]
    fn embedded_script_parses() {
        let c = command_line().unwrap();
        let b64 = c.rsplit(' ').next().unwrap();
        // Ask PowerShell to decode it and only parse the result (nothing runs).
        let check = format!(
            "$t=[Text.Encoding]::Unicode.GetString([Convert]::FromBase64String('{b64}'));$e=$null;[void][Management.Automation.Language.Parser]::ParseInput($t,[ref]$null,[ref]$e);if($e){{$e;exit 1}}"
        );
        let o = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &check]).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
    }

    #[test]
    #[ignore = "runs the script on this PC, not elevated: only meaningful where VB-CABLE is already set up (then it changes nothing)"]
    fn encoded_command_runs_on_a_set_up_pc() {
        let c = command_line().unwrap();
        let o = std::process::Command::new("powershell").raw_arg(&c).output().unwrap();
        let log = std::fs::read_to_string(std::env::temp_dir().join("headset-autoswitch-device.log")).unwrap_or_default();
        assert_eq!(o.status.code(), Some(0), "{log}");
        assert!(log.contains("already named"), "{log}");
    }
}
