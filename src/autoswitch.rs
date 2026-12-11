//! Windows output switching: headset on -> the headset, headset off -> the speakers.
//! Which endpoint is "the headset" and which is "the speakers" is detected automatically or chosen in the UI (autoswitch.json).
//! Headset power: from the SteelSeries base station over HID (hid.rs) when the model is known; otherwise (wired / USB headsets,
//! other brands) the headset endpoint appearing / disappearing in Windows counts as on / off.
//! Monitor / GPU outputs (NVIDIA, AMD, Intel display audio, HDMI, DisplayPort, digital outputs) are never chosen automatically;
//! if Windows itself lands on one of them it is moved back.
use crate::hid::{self, HeadsetStatus};
use crate::util::{data_file, lk, log, read_json, write_json, Res};
use crate::winaudio::{self, Endpoint};
use serde_json::{json, Value};
use std::sync::Mutex;

fn has(s: &str, words: &[&str]) -> bool {
    let s = s.to_lowercase();
    words.iter().any(|w| s.contains(w))
}
pub fn is_blocked(e: &Endpoint) -> bool {
    let s = format!("{} {}", e.device, e.name).to_lowercase();
    has(&s, &["nvidia", "amd", "ati ", "hdmi", "displayport", "digital output", "spdif", "s/pdif"]) || (s.contains("intel") && s.contains("display"))
}
/// Virtual sound devices (VB-CABLE, vendor mixers' virtual devices, ...) are never a headset or speakers.
fn is_virtual_device(e: &Endpoint) -> bool { has(&format!("{} {}", e.device, e.name), &["virtual"]) || crate::vout::is_virtual(e) }
fn auto_headset(e: &Endpoint) -> bool { has(&e.device, &["arctis", "steelseries"]) && !is_virtual_device(e) }
fn auto_speakers(e: &Endpoint) -> bool { has(&e.name, &["speaker", "hoparl"]) && !is_blocked(e) && !auto_headset(e) && !is_virtual_device(e) }
/// Endpoints that may be chosen as headset or speakers (never Headset Autoswitch 7.1 itself).
fn selectable(e: &Endpoint) -> bool { !is_blocked(e) && !is_virtual_device(e) }

fn cfg_file() -> std::path::PathBuf { data_file("autoswitch.json") }
fn cfg() -> Value { read_json(&cfg_file()).unwrap_or(json!({})) }
pub fn enabled() -> bool { cfg()["enabled"] != false }

#[derive(Clone)]
struct Snap {
    hid: HeadsetStatus,
    eps: Vec<Endpoint>,
    headset_id: Option<String>,
    speakers_id: Option<String>,
}
impl Snap {
    fn def(&self) -> Option<&Endpoint> { self.eps.iter().find(|e| e.default) }
    fn by(&self, id: &Option<String>, auto: fn(&Endpoint) -> bool) -> Option<&Endpoint> {
        match id {
            Some(id) => self.eps.iter().find(|e| &e.id == id),
            None => self.eps.iter().find(|e| auto(e)),
        }
    }
    fn headset_ep(&self) -> Option<&Endpoint> { self.by(&self.headset_id, auto_headset) }
    fn speakers_ep(&self) -> Option<&Endpoint> { self.by(&self.speakers_id, auto_speakers) }
    /// (known, online): HID when the base station can tell, otherwise whether the headset endpoint is plugged in.
    fn power(&self) -> (bool, bool) {
        let h = &self.hid;
        if h.present {
            return match (h.error.is_some(), h.online) {
                (false, Some(on)) => (true, on),
                _ => (false, false), // a failed query / a model without an offline byte says nothing
            };
        }
        if self.headset_id.is_some() || self.eps.iter().any(auto_headset) || cfg()["headsetSeen"] == true {
            return (true, self.headset_ep().is_some());
        }
        (false, false)
    }
    /// The spare output the virtual output plays from (vout.rs), while it is on.
    fn sink(&self) -> Option<&Endpoint> {
        if !crate::vout::enabled() {
            return None;
        }
        crate::vout::pick_sink(&self.eps, self.headset_ep().map(|e| e.id.as_str()), self.speakers_ep().map(|e| e.id.as_str()))
    }
    /// What Windows effectively plays on: with the virtual output, its target instead of the muted sink.
    fn effective(&self) -> Option<&Endpoint> {
        match (self.sink(), self.def()) {
            (Some(k), Some(d)) if k.id == d.id => self.vout_target(),
            (_, d) => d,
        }
    }
    fn vout_target(&self) -> Option<&Endpoint> {
        let (known, on) = self.power();
        // A device picked by hand stays until the headset is turned on / off again.
        if let Some((id, at)) = lk(&MANUAL).clone() {
            if at == (known && on) {
                if let Some(e) = self.eps.iter().find(|e| e.id == id) {
                    return Some(e);
                }
            }
        }
        if known && on { self.headset_ep() } else { self.speakers_ep().or(self.headset_ep()) }
    }
    fn kind(&self, e: Option<&Endpoint>) -> &'static str {
        match e {
            None => "none",
            Some(e) if self.headset_ep().is_some_and(|h| h.id == e.id) => "headphones",
            Some(e) if self.speakers_ep().is_some_and(|s| s.id == e.id) => "speakers",
            Some(e) if crate::vout::is_virtual(e) => "virtual",
            Some(e) if is_blocked(e) => "blocked",
            _ => "other",
        }
    }
}

struct St { last: Option<Snap>, last_online: Option<bool>, error: Option<String> }
/// Output picked by hand while Headset Autoswitch 7.1 plays: (endpoint id, headset power when it was picked).
static MANUAL: Mutex<Option<(String, bool)>> = Mutex::new(None);
static ST: Mutex<St> = Mutex::new(St { last: None, last_online: None, error: None });
static POLL: Mutex<()> = Mutex::new(());

fn snapshot() -> Res<Snap> {
    let c = cfg();
    let pick = |k: &str| c[k].as_str().filter(|s| !s.is_empty()).map(String::from);
    Ok(Snap { hid: hid::status(), eps: winaudio::endpoints()?, headset_id: pick("headsetId"), speakers_id: pick("speakersId") })
}

fn set_default(ep: &Endpoint, _s: &Snap) -> Res<()> {
    winaudio::set_default(&ep.id, false)
}

/// One poll; returns the current view. Called every 2 s by the watcher thread.
pub fn poll() -> Value {
    let Ok(_g) = POLL.try_lock() else { return view() };
    let res = (|| -> Res<()> {
        let mut s = snapshot()?;
        let (known, on) = s.power();
        let last_online = lk(&ST).last_online;
        let changed = known && Some(on) != last_online;
        let sink = s.sink().cloned();
        if crate::vout::enabled() && sink.is_none() {
            crate::vout::set_devices(None, None, "none"); // not installed: say so, and keep switching Windows as usual below
        }
        if sink.is_some() {
            // Headset Autoswitch 7.1: Windows stays on the virtual device; the headset / speakers rule picks where Headset Autoswitch plays it.
            let target = if enabled() { s.vout_target().cloned() } else { lk(&ST).last.as_ref().and_then(|l| l.vout_target().cloned()).or_else(|| s.vout_target().cloned()) };
            let tk = s.kind(target.as_ref());
            crate::vout::set_devices(sink.as_ref(), target.as_ref(), tk);
            if let Some(k) = &sink {
                let comm_ok = s.eps.iter().find(|e| e.comm).is_some_and(|e| e.id == k.id);
                if s.def().map(|d| d.id != k.id).unwrap_or(true) || !comm_ok {
                    winaudio::set_default(&k.id, false)?; // every role, so every app plays through Headset Autoswitch 7.1
                    log(&format!("vout: Windows output -> {}", k.label));
                    s = snapshot()?;
                }
            }
        } else if enabled() && known {
            let target = if on { s.headset_ep() } else { s.speakers_ep() }.cloned();
            let dk = s.kind(s.def());
            // Switch when the headset was turned on/off (and once at start), or when Windows sits on a monitor/GPU output or none.
            if let Some(t) = target {
                if s.def().map(|d| d.id != t.id).unwrap_or(true) && (changed || dk == "blocked" || dk == "none") {
                    set_default(&t, &s)?;
                    log(&format!("autoswitch: {} -> {}", if on { "headset on" } else { "headset off" }, t.label));
                    s = snapshot()?;
                }
            }
        }
        let mut st = lk(&ST);
        if known {
            st.last_online = Some(on);
        }
        st.last = Some(s);
        st.error = None;
        Ok(())
    })();
    if let Err(e) = res {
        lk(&ST).error = Some(e);
    }
    view()
}

pub fn view() -> Value {
    let st = lk(&ST);
    let Some(s) = &st.last else { return json!({ "available": true, "enabled": enabled(), "error": st.error }) };
    let nice = |e: &Endpoint| json!({ "id": e.id, "label": e.label, "name": e.name, "device": e.device, "kind": s.kind(Some(e)) });
    let k = s.kind(s.effective());
    let (known, on) = s.power();
    let devices: Vec<Value> = [s.headset_ep(), s.speakers_ep()].into_iter().flatten().map(nice).collect();
    let choices: Vec<Value> = s.eps.iter().filter(|e| selectable(e)).map(|e| json!({ "id": e.id, "label": e.label })).collect();
    json!({
        "available": true, "enabled": enabled(), "error": st.error,
        "headset": { "present": s.hid.present || s.headset_ep().is_some(), "online": known && on, "known": known, "model": s.hid.model,
                     "battery": s.hid.battery, "charging": s.hid.charging, "hid": s.hid.present },
        "output": s.effective().map(nice), "kind": k, "virtual": crate::vout::view(),
        "devices": devices, "choices": choices,
        "headsetId": s.headset_id, "speakersId": s.speakers_id,
    })
}

/// The endpoint currently treated as the headset (for Windows Sonic in cinema mode without Headset Autoswitch 7.1).
pub fn headset_endpoint_id() -> Option<String> {
    lk(&ST).last.as_ref().and_then(|s| s.headset_ep().map(|e| e.id.clone()))
}

fn save(patch: Value) -> Res<()> {
    let mut v = cfg();
    for (k, x) in patch.as_object().cloned().unwrap_or_default() {
        v[k] = x;
    }
    write_json(&cfg_file(), &v)
}

/// Turning cinema mode on: keep playing on the device Windows plays on now (e.g. speakers picked by hand while the headset is on),
/// instead of re-deciding by the headset's power. Kept until the headset is turned on / off again.
pub fn keep_current_output() {
    let Ok(s) = snapshot() else { return };
    let Some(d) = s.def() else { return };
    if [s.headset_ep(), s.speakers_ep()].into_iter().flatten().any(|e| e.id == d.id) {
        let (known, on) = s.power();
        *lk(&MANUAL) = Some((d.id.clone(), known && on));
    }
}

/// Turning the virtual output off: put Windows back on the real device right away.
pub fn vout_off() -> Res<Value> {
    let target = lk(&ST).last.as_ref().and_then(|s| s.vout_target().cloned());
    crate::vout::set_enabled(false)?;
    crate::vout::set_sound_mode("normal")?; // every sound mode runs on Headset Autoswitch 7.1
    if crate::standalone::is_on() {
        let _ = crate::standalone::off();
    }
    if let Some(t) = target {
        winaudio::set_default(&t.id, false)?;
    }
    lk(&ST).last_online = None;
    Ok(poll())
}

pub fn set_enabled(on: bool) -> Res<Value> {
    save(json!({ "enabled": on }))?;
    if on {
        lk(&ST).last_online = None; // re-apply the rule right away
    }
    Ok(poll())
}

/// Which endpoint is the headset / the speakers; `None` = automatic. Monitor / GPU outputs cannot be chosen.
pub fn choose(role: &str, id: Option<&str>) -> Res<Value> {
    let key = if role == "headset" { "headsetId" } else { "speakersId" };
    if let Some(id) = id {
        let eps = winaudio::endpoints()?;
        let e = eps.iter().find(|e| e.id == id).ok_or("Device not found")?;
        if !selectable(e) {
            return Err("Monitor / graphics card outputs cannot be selected".into());
        }
    }
    let mut patch = json!({ key: id });
    if role == "headset" && id.is_some() {
        patch["headsetSeen"] = json!(true); // a chosen wired headset that is unplugged later still counts as "off"
    }
    save(patch)?;
    lk(&ST).last_online = None;
    Ok(poll())
}

/// Manual choice from the UI: only the headset or the speakers, never a monitor output.
pub fn select(id: &str) -> Res<Value> {
    let s = snapshot()?;
    let ep = [s.headset_ep(), s.speakers_ep()].into_iter().flatten().find(|e| e.id == id).cloned().ok_or("This device cannot be selected")?;
    if s.sink().is_some() {
        // Headset Autoswitch 7.1 keeps Windows on the virtual device; only where Headset Autoswitch plays changes.
        let (known, on) = s.power();
        *lk(&MANUAL) = Some((ep.id.clone(), known && on));
    } else {
        set_default(&ep, &s)?;
    }
    Ok(poll())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(id: &str, name: &str, device: &str) -> Endpoint {
        Endpoint { id: id.into(), name: name.into(), device: device.into(), label: format!("{name} ({device})"), default: false, comm: false }
    }
    fn hid(present: bool, online: Option<bool>) -> HeadsetStatus {
        HeadsetStatus { present, model: present.then(|| "Arctis Nova 5".into()), online, battery: None, charging: false, error: None }
    }
    fn devices() -> Vec<Endpoint> {
        vec![
            ep("hs", "Headphones", "SteelSeries Arctis Nova 5"),
            ep("sp", "Speakers", "High Definition Audio Device"),
            ep("mon", "Odyssey", "NVIDIA High Definition Audio"),
            ep("vc", "Headset Autoswitch 7.1", "VB-Audio Virtual Cable"),
            ep("vx", "Chat", "SteelSeries Virtual Audio Device"),
        ]
    }
    fn snap(h: HeadsetStatus, eps: Vec<Endpoint>) -> Snap { Snap { hid: h, eps, headset_id: None, speakers_id: None } }

    #[test]
    fn finds_headset_and_speakers_but_never_a_monitor_or_the_virtual_device() {
        let s = snap(hid(true, Some(true)), devices());
        assert_eq!(s.headset_ep().unwrap().id, "hs");
        assert_eq!(s.speakers_ep().unwrap().id, "sp");
        assert!(!selectable(&s.eps[2]) && !selectable(&s.eps[3]) && !selectable(&s.eps[4]));
        let mut vendor_first = devices();
        vendor_first.rotate_right(1); // a vendor virtual device listed before the real headset
        assert_eq!(snap(hid(true, Some(true)), vendor_first).headset_ep().unwrap().id, "hs");
        assert_eq!(s.kind(Some(&s.eps[2])), "blocked");
        assert_eq!(s.kind(Some(&s.eps[3])), "virtual");
    }

    #[test]
    fn receiver_decides_on_and_off() {
        assert_eq!(snap(hid(true, Some(true)), devices()).power(), (true, true));
        assert_eq!(snap(hid(true, Some(false)), devices()).power(), (true, false));
        // a model that cannot report "off": no guessing, no switching
        assert_eq!(snap(hid(true, None), devices()).power(), (false, false));
    }

    #[test]
    fn without_a_known_receiver_the_headset_output_appearing_counts_as_on() {
        // wired / USB / Bluetooth headsets: Windows adds and removes their output
        assert_eq!(snap(hid(false, None), devices()).power(), (true, true));
        let without: Vec<Endpoint> = devices().into_iter().filter(|e| e.id != "hs").collect();
        let mut s = snap(hid(false, None), without);
        s.headset_id = Some("hs".into()); // chosen in the app, now unplugged
        assert_eq!(s.power(), (true, false));
    }

    #[test]
    fn with_cinema_mode_the_target_follows_the_headset() {
        *lk(&MANUAL) = None;
        assert_eq!(snap(hid(true, Some(true)), devices()).vout_target().unwrap().id, "hs");
        assert_eq!(snap(hid(true, Some(false)), devices()).vout_target().unwrap().id, "sp");
        // picked by hand while the headset is on: kept until the headset is turned off
        *lk(&MANUAL) = Some(("sp".into(), true));
        assert_eq!(snap(hid(true, Some(true)), devices()).vout_target().unwrap().id, "sp");
        assert_eq!(snap(hid(true, Some(false)), devices()).vout_target().unwrap().id, "sp");
        *lk(&MANUAL) = Some(("hs".into(), true));
        assert_eq!(snap(hid(true, Some(false)), devices()).vout_target().unwrap().id, "sp", "turning the headset off overrides a hand pick");
        *lk(&MANUAL) = None;
    }
}
