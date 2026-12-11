//! Headset Autoswitch 7.1: a virtual 7.1 output device.
//! The device is VB-CABLE's playback endpoint (a Microsoft-signed virtual audio driver the user installs; its licence does not allow
//! bundling it into our installer), switched to 7.1 and renamed "Headset Autoswitch 7.1". Windows and games play into it; its loopback is
//! processed by dsp.rs (virtual speakers from measured HRTFs, room, EQ) and played on the real device: the headset or the speakers,
//! which autoswitch.rs keeps choosing as before. Windows' volume slider / mute act on Headset Autoswitch 7.1, so they are read and applied here.
//! Clock drift / sample-rate differences between the two devices are absorbed by a lightly varied resampling ratio.
//! If Headset Autoswitch stops, the default output is put back on the real device and the sink is unmuted.

use crate::dsp::{Mode, Processor};
use crate::util::{data_file, lk, log, read_json, write_json, Res, ResExt};
use crate::winaudio::Endpoint;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

#[derive(Clone, Default)]
struct Ctrl {
    sink: Option<String>,
    sink_label: String,
    target: Option<String>,
    target_label: String,
    target_kind: String,
    mode: Option<Mode>,
    running: bool,
    error: Option<String>,
    channels: usize,
    glitches: u64,
}
static CTRL: Mutex<Ctrl> = Mutex::new(Ctrl { sink: None, sink_label: String::new(), target: None, target_label: String::new(), target_kind: String::new(), mode: None, running: false, error: None, channels: 0, glitches: 0 });
/// Bumped whenever sink / target change, so the running pipeline restarts on the new devices.
static GEN: AtomicU64 = AtomicU64::new(0);
static STARTED: Mutex<bool> = Mutex::new(false);

fn file() -> std::path::PathBuf { data_file("vout.json") }
fn cfg() -> Value { read_json(&file()).unwrap_or(json!({})) }
pub fn enabled() -> bool { cfg()["enabled"] == true }
/// Headset Autoswitch 7.1 is on and its device exists: sound modes run in dsp.rs.
pub fn ready() -> bool { enabled() && lk(&CTRL).sink.is_some() }
fn chosen_sink() -> Option<String> { cfg()["sinkId"].as_str().filter(|s| !s.is_empty()).map(String::from) }

/// The virtual cable's endpoints (before or after we renamed the 8-channel one).
pub fn is_virtual(e: &Endpoint) -> bool {
    let s = format!("{} {}", e.device, e.name).to_lowercase();
    s.contains("vb-audio virtual cable") || e.name == crate::winaudio::SURROUND_NAME
}
/// The Headset Autoswitch 7.1 device: the chosen one, else the virtual cable's main playback endpoint ("CABLE Input", not "CABLE In 16ch").
pub fn pick_sink<'a>(eps: &'a [Endpoint], headset: Option<&str>, speakers: Option<&str>) -> Option<&'a Endpoint> {
    let free = |e: &&Endpoint| Some(e.id.as_str()) != headset && Some(e.id.as_str()) != speakers && is_virtual(e);
    if let Some(id) = chosen_sink() {
        if let Some(e) = eps.iter().filter(free).find(|e| e.id == id) {
            return Some(e);
        }
    }
    eps.iter().filter(free).find(|e| !e.name.contains("16")).or_else(|| eps.iter().filter(free).next())
}

pub const SOUND_MODES: [&str; 2] = ["normal", "cinema"];
/// normal = Headset Autoswitch 7.1 off (sound goes straight to the device); cinema = Headset Autoswitch 7.1 on, driven by standalone.rs.
pub fn sound_mode() -> String {
    match cfg()["soundMode"].as_str().filter(|m| SOUND_MODES.contains(m)) {
        Some(m) => m.to_string(),
        None if crate::standalone::is_on() => "cinema".into(), // cinema mode turned on before sound modes existed
        None => "normal".into(),
    }
}
pub fn set_sound_mode(m: &str) -> Res<()> {
    let mut v = cfg();
    v["soundMode"] = json!(m);
    write_json(&file(), &v)
}
fn effective_mode(c: &Ctrl) -> Mode {
    if sound_mode() == "cinema" { c.mode.clone().unwrap_or(Mode::Off) } else { Mode::Off }
}

/// Called by autoswitch on every poll while the virtual output is on.
pub fn set_devices(sink: Option<&Endpoint>, target: Option<&Endpoint>, target_kind: &str) {
    let mut c = lk(&CTRL);
    let (s, t) = (sink.map(|e| e.id.clone()), target.map(|e| e.id.clone()));
    if c.sink != s || c.target != t {
        c.sink = s;
        c.target = t;
        GEN.fetch_add(1, SeqCst);
    }
    c.sink_label = sink.map(|e| e.label.clone()).unwrap_or_default();
    c.target_label = target.map(|e| e.label.clone()).unwrap_or_default();
    c.target_kind = target_kind.to_string();
    if sink.is_none() {
        c.error = Some("The Headset Autoswitch 7.1 device is not installed".into());
    }
}

/// Processing chosen by the cinema mode (standalone.rs); `None` = plain pass-through.
pub fn set_mode(m: Option<Mode>) { lk(&CTRL).mode = m; }


pub fn view() -> Value {
    let c = lk(&CTRL);
    json!({
        "enabled": enabled(), "running": c.running, "sink": c.sink_label, "target": c.target_label, "targetKind": c.target_kind, "error": c.error,
        "processing": effective_mode(&c) != Mode::Off, "channels": c.channels, "glitches": c.glitches,
        "installed": c.sink.is_some(), "soundMode": sound_mode(),
    })
}

pub fn set_enabled(on: bool) -> Res<Value> {
    let mut v = cfg();
    v["enabled"] = json!(on);
    write_json(&file(), &v)?;
    if on {
        start();
    } else {
        GEN.fetch_add(1, SeqCst);
        tidy_cable(false);
    }
    Ok(view())
}

pub fn choose_sink(id: Option<&str>) -> Res<Value> {
    let mut v = cfg();
    v["sinkId"] = json!(id);
    write_json(&file(), &v)?;
    GEN.fetch_add(1, SeqCst);
    Ok(view())
}

/// Starts the manager thread once (at launch, and when the user turns the virtual output on).
pub fn start() {
    let mut s = lk(&STARTED);
    if *s {
        return;
    }
    *s = true;
    std::thread::spawn(|| {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        restore_after_crash();
        loop {
            let (sink, target) = { let c = lk(&CTRL); (c.sink.clone(), c.target.clone()) };
            match (enabled(), sink, target) {
                (true, Some(s), Some(t)) if s != t => {
                    let g = GEN.load(SeqCst);
                    let r = run(&s, &t, g);
                    let mut c = lk(&CTRL);
                    c.running = false;
                    if let Err(e) = r {
                        log(&format!("vout: {e}"));
                        c.error = Some(e);
                        drop(c);
                        std::thread::sleep(Duration::from_millis(1000));
                    }
                }
                _ => {
                    lk(&CTRL).running = false;
                    release_sink();
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        }
    });
}

/// Hide VB-CABLE's endpoints that Headset Autoswitch does not use (16ch playback, "CABLE Output" recording) while Headset Autoswitch 7.1 is on, and show
/// them again when it is turned off. Only endpoints hidden by Headset Autoswitch are shown again.
fn tidy_cable(hide: bool) {
    let mut v = cfg();
    let mut hidden: Vec<String> = v["hidden"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let Ok(extras) = crate::winaudio::cable_extras() else { return };
    let before = hidden.len();
    if hide {
        for (id, active) in extras.iter().filter(|(_, a)| *a) {
            if crate::winaudio::set_visible(id, false).is_ok() && !hidden.contains(id) {
                hidden.push(id.clone());
                log(&format!("vout: hid unused VB-CABLE endpoint {id} (active {active})"));
            }
        }
    } else {
        hidden.retain(|id| crate::winaudio::set_visible(id, true).is_err());
    }
    if hidden.len() != before || (!hide && before > 0) {
        v["hidden"] = json!(hidden);
        let _ = write_json(&file(), &v);
    }
}

// ---- sink mute bookkeeping -----------------------------------------------------------------------------------
fn ep_volume(id: &str) -> Res<IAudioEndpointVolume> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).s()?;
        en.GetDevice(&HSTRING::from(id)).map_err(|_| "Device not found".to_string())?.Activate(CLSCTX_ALL, None).s()
    }
}
/// Earlier versions held a monitor output muted as the sink; give it back.
fn release_sink() {
    let mut c = cfg();
    let Some(id) = c["held"]["id"].as_str().map(String::from) else { return };
    if let Ok(v) = ep_volume(&id) {
        let _ = unsafe { v.SetMute(c["held"]["mute"] == true, std::ptr::null()) };
    }
    c.as_object_mut().map(|m| m.remove("held"));
    let _ = write_json(&file(), &c);
}
fn restore_after_crash() {
    release_sink();
}
/// On quit: give the sink back and put Windows on the real device, so sound keeps working without Headset Autoswitch.
pub fn shutdown() {
    let target = lk(&CTRL).target.clone();
    GEN.fetch_add(1, SeqCst);
    release_sink();
    if enabled() {
        if let Some(t) = target {
            let _ = crate::winaudio::set_default(&t, true);
        }
    }
}

// ---- the pipeline -------------------------------------------------------------------------------------------
struct Fmt { ch: usize, rate: u32 }
unsafe fn float_fmt(f: *const WAVEFORMATEX) -> Res<Fmt> {
    unsafe {
        let (tag, bits, ch, rate) = ((*f).wFormatTag, (*f).wBitsPerSample, (*f).nChannels, (*f).nSamplesPerSec);
        // WAVE_FORMAT_IEEE_FLOAT or EXTENSIBLE (whose shared-mode mix format is float in practice) at 32 bits.
        if (tag == 3 || tag == 0xFFFE) && bits == 32 { Ok(Fmt { ch: ch as usize, rate }) } else { Err(format!("unsupported audio format (tag {tag}, {bits} bit)")) }
    }
}

fn device(id: &str) -> Res<IMMDevice> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).s()?;
        en.GetDevice(&HSTRING::from(id)).map_err(|_| "Device not found".to_string())
    }
}

fn run(sink: &str, target: &str, generation: u64) -> Res<()> {
    unsafe {
        let cap_c: IAudioClient = device(sink)?.Activate(CLSCTX_ALL, None).s()?;
        let cf = cap_c.GetMixFormat().s()?;
        let cfmt = float_fmt(cf)?;
        cap_c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 1_000_000, 0, cf, None).s()?;
        let cap: IAudioCaptureClient = cap_c.GetService().s()?;

        let ren_c: IAudioClient = device(target)?.Activate(CLSCTX_ALL, None).s()?;
        let rf = ren_c.GetMixFormat().s()?;
        let rfmt = float_fmt(rf)?;
        ren_c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 500_000, 0, rf, None).s()?; // 50 ms
        let ev = CreateEventW(None, false, false, None).s()?;
        ren_c.SetEventHandle(ev).s()?;
        let ren: IAudioRenderClient = ren_c.GetService().s()?;
        let size = ren_c.GetBufferSize().s()? as usize;

        // First use: make the cable "Headset Autoswitch 7.1" (7.1 setup, 8-channel format, name). Restart to pick up the new format.
        if cfmt.ch != 8 && cfg()["configured"] != sink {
            let mut v = cfg();
            v["configured"] = json!(sink);
            write_json(&file(), &v)?;
            match crate::winaudio::configure_surround(sink) {
                Ok(()) => { log("vout: virtual device set to 7.1"); return Ok(()); }
                Err(e) => log(&format!("vout: 7.1 setup: {e}")),
            }
        }
        let _ = crate::winaudio::ensure_surround_name(sink).map_err(|e| log(&format!("vout: name: {e}")));
        tidy_cable(true);
        let vol = ep_volume(sink)?;
        lk(&CTRL).channels = cfmt.ch;
        let mut proc = Processor::new(cfmt.ch, cfmt.rate as f64, Mode::Off);
        let mut q: VecDeque<(f32, f32)> = VecDeque::with_capacity(48000);
        let base = cfmt.rate as f64 / rfmt.rate as f64;
        // Two cushions: the output device keeps ~20 ms queued, and ~10 ms of processed audio waits here. The resampling ratio is
        // nudged gently by how full our queue is, which absorbs clock drift between the two devices without audible artefacts.
        let target_pad = ((rfmt.rate as f64 * 0.020) as usize).min(size / 2);
        let target_q = cfmt.rate as f64 * 0.010;
        let mut pos = 0f64; // fractional read position into q
        let mut last_ctl = Instant::now() - Duration::from_secs(1);
        let mut glitches = 0u64;
        let mut started = false;
        // Not primed: hold the output until both cushions are full, so the queue really has slack (also after any drop-out).
        let mut primed = false;
        let mut last_data = Instant::now() - Duration::from_secs(1);
        let zero = vec![0f32; cfmt.ch];

        cap_c.Start().s()?;
        ren_c.Start().s()?;
        {
            let mut c = lk(&CTRL);
            c.running = true;
            c.error = None;
        }
        log(&format!("vout: started {}ch {}Hz -> {}ch {}Hz", cfmt.ch, cfmt.rate, rfmt.ch, rfmt.rate));
        let res = (|| -> Res<()> {
            while GEN.load(SeqCst) == generation && enabled() {
                if WaitForSingleObject(ev, 200) != WAIT_OBJECT_0 {
                    // No render events: the target went away. Restart.
                    return Err("output device stopped".into());
                }
                // Controls every 100 ms: Windows volume / mute key on the sink, and the cinema processing.
                if last_ctl.elapsed() >= Duration::from_millis(100) {
                    last_ctl = Instant::now();
                    // Windows does not apply Headset Autoswitch 7.1's volume slider to what we capture, so it is applied here, the way Sonar
                    // does it (measured: linear, 38 % = x0.38 = -8.4 dB), and mute silences it.
                    let muted = vol.GetMute().s()?.as_bool();
                    let level = vol.GetMasterVolumeLevelScalar().s()?;
                    proc.set_volume(if muted { 0.0 } else { level });
                    let m = effective_mode(&lk(&CTRL));
                    if *proc.mode() != m {
                        proc.set_mode(m);
                    }
                    let mut c = lk(&CTRL);
                    c.glitches = glitches;
                }
                // Capture everything waiting and process it.
                loop {
                    let mut data = std::ptr::null_mut();
                    let (mut n, mut fl) = (0u32, 0u32);
                    if cap.GetBuffer(&mut data, &mut n, &mut fl, None, None).is_err() || n == 0 {
                        break;
                    }
                    let silent = fl & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0;
                    last_data = Instant::now();
                    let s = std::slice::from_raw_parts(data as *const f32, n as usize * cfmt.ch);
                    for i in 0..n as usize {
                        q.push_back(proc.frame(if silent { &zero } else { &s[i * cfmt.ch..(i + 1) * cfmt.ch] }));
                    }
                    cap.ReleaseBuffer(n).s()?;
                }
                // Keep the queue bounded (a stalled output, or the source running fast).
                if q.len() as f64 > target_q * 8.0 {
                    let drop = q.len() - target_q as usize;
                    q.drain(..drop);
                    pos = 0.0;
                }
                let padding = ren_c.GetCurrentPadding().s()? as usize;
                // The output ran dry while audio was flowing: an audible gap. (With nothing playing, Windows sends no loopback data at all.)
                if padding == 0 && started && last_data.elapsed() < Duration::from_millis(60) {
                    glitches += 1;
                    primed = false;
                }
                if !primed {
                    if (q.len() as f64) < target_q + target_pad as f64 * base {
                        continue;
                    }
                    primed = true;
                }
                let want = target_pad.saturating_sub(padding);
                let adj = (((q.len() as f64 - target_q) / target_q) * 0.001).clamp(-0.002, 0.002);
                let step = base * (1.0 + adj);
                // Frames we can produce without running past the queue (interpolation needs k + 1).
                let avail = if q.len() >= 2 { ((q.len() - 1) as f64 - pos) / step } else { 0.0 };
                let n = want.min(avail.max(0.0) as usize);
                if n == 0 {
                    continue;
                }
                started = true;
                let free = n;
                let p = ren.GetBuffer(free as u32).s()? as *mut f32;
                for i in 0..free {
                    let k = pos as usize;
                    let t = (pos - k as f64) as f32;
                    let (a, b) = (q[k], q[(k + 1).min(q.len() - 1)]);
                    let (l, r) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                    for c in 0..rfmt.ch {
                        *p.add(i * rfmt.ch + c) = match c { 0 => l, 1 => r, _ => 0.0 };
                    }
                    pos += step;
                }
                ren.ReleaseBuffer(free as u32, 0).s()?;
                let used = pos as usize;
                q.drain(..used.min(q.len()));
                pos -= used as f64;
            }
            Ok(())
        })();
        let _ = cap_c.Stop();
        let _ = ren_c.Stop();
        let _ = CloseHandle(ev);
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(id: &str, name: &str, device: &str) -> Endpoint {
        Endpoint { id: id.into(), name: name.into(), device: device.into(), label: format!("{name} ({device})"), default: false, comm: false }
    }

    #[test]
    fn sink_is_only_the_virtual_cable() {
        let h = ep("h", "Headphones", "Arctis Nova 5");
        let sp = ep("s", "Speakers", "High Definition Audio Device");
        let mon = ep("m", "Monitor", "NVIDIA High Definition Audio");
        assert!(pick_sink(&[h.clone(), sp.clone(), mon.clone()], Some("h"), Some("s")).is_none(), "never a monitor");
        let eps = vec![h.clone(), sp.clone(), mon, ep("c16", "CABLE In 16ch", "VB-Audio Virtual Cable"), ep("c", "CABLE Input", "VB-Audio Virtual Cable")];
        assert_eq!(pick_sink(&eps, Some("h"), Some("s")).unwrap().id, "c");
        let renamed = vec![h, sp, ep("c", crate::winaudio::SURROUND_NAME, "VB-Audio Virtual Cable")];
        assert_eq!(pick_sink(&renamed, Some("h"), Some("s")).unwrap().id, "c");
    }
}
