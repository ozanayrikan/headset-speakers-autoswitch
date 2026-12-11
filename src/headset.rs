//! Headset settings straight over USB (HID), no SteelSeries software: Arctis Nova 5 / 5X (sidetone, mic volume, mute LED,
//! auto power-off, volume limiter, 10-band hardware EQ). Other models get on/off and battery only (hid.rs status).
use crate::hid::{self, Nova5};
use crate::util::{data_file, lk, read_json, write_json, Res};
use serde_json::{json, Value};
use std::sync::Mutex;

const TIMER_VALUES: [i64; 10] = [0, 1, 5, 10, 15, 30, 45, 60, 75, 90];
static QUEUE: Mutex<()> = Mutex::new(());

fn limits() -> Value {
    json!({ "sidetone": [0, hid::SIDETONE_MAX], "mic": [0, hid::MIC_MAX], "led": [0, hid::LED_MAX], "eqGain": [-hid::EQ_GAIN_MAX, hid::EQ_GAIN_MAX] })
}

/// The headset card: Nova 5 / 5X settings, otherwise why there are none.
pub fn get_headset() -> Res<Value> {
    if let Some(dev) = hid::nova5_open()? {
        return Ok(hid_view(&dev));
    }
    let st = hid::status();
    let reason = if st.present { "This headset model has no settings in Headset Autoswitch yet" } else { "No headset connected" };
    Ok(json!({ "available": false, "reason": reason, "name": st.model }))
}

pub fn validate(p: &Value) -> bool {
    let Some(m) = p.as_object() else { return false };
    let (side, mic, led, gmax) = (hid::SIDETONE_MAX as i64, hid::MIC_MAX as i64, hid::LED_MAX as i64, hid::EQ_GAIN_MAX);
    let int = |v: &Value, lo: i64, hi: i64| v.as_i64().map(|x| x >= lo && x <= hi).unwrap_or(false) && v.as_f64().map(|x| x.fract() == 0.0).unwrap_or(false);
    const KEYS: [&str; 7] = ["sidetone", "mic", "led", "timer", "limiter", "eqBand", "eqFlat"];
    if m.is_empty() || m.keys().any(|k| !KEYS.contains(&k.as_str())) {
        return false;
    }
    let target = |t: &Value| t == "dongle" || t == "bt";
    if m.get("sidetone").is_some_and(|v| !int(v, 0, side)) { return false; }
    if m.get("mic").is_some_and(|v| !int(v, 0, mic)) { return false; }
    if m.get("led").is_some_and(|v| !int(v, 0, led)) { return false; }
    if m.get("timer").is_some_and(|v| !v.as_i64().map(|t| TIMER_VALUES.contains(&t)).unwrap_or(false)) { return false; }
    if m.get("limiter").is_some_and(|v| !v.is_boolean()) { return false; }
    if m.get("eqFlat").is_some_and(|v| !v.is_object() || !target(&v["target"])) { return false; }
    if let Some(b) = m.get("eqBand") {
        let g = b["gain"].as_f64();
        if !b.is_object() || !target(&b["target"]) || !int(&b["band"], 1, 10) || g.map(|g| !(-gmax..=gmax).contains(&g) || (g * 2.0).fract() != 0.0).unwrap_or(true) {
            return false;
        }
    }
    true
}

pub fn set_headset(patch: &Value) -> Res<Value> {
    let _q = lk(&QUEUE);
    let dev = hid::nova5_open()?.ok_or("This headset model has no settings in Headset Autoswitch yet")?;
    hid_set(&dev, patch)
}

// ---- whole-EQ access for the cinema mode (headset EQ curve while Headset Autoswitch 7.1 is off) ---------------------------
/// The current hardware EQ, for a later restore.
pub fn get_raw_eq() -> Res<Value> {
    let dev = hid::nova5_open()?.ok_or("No headset connected")?;
    let st = dev.read_settings()?;
    let bands: Vec<Value> = st.eq.iter().map(|b| json!([b.freq, b.filter, b.gain, b.q])).collect();
    Ok(json!({ "hid": bands }))
}

/// Write 10 peaking bands ([Hz, dB, Q]) to the hardware EQ.
pub fn set_raw_eq_bands(bands: &[(f64, f64, f64)], _name: &str) -> Res<Value> {
    let dev = hid::nova5_open()?.ok_or("No headset connected")?;
    dev.set_eq(&hid_bands(bands)?)?;
    Ok(json!({}))
}

/// Put a saved EQ back (`restore` = a `get_raw_eq()` result).
pub fn restore_raw_eq(restore: &Value) -> Res<Value> {
    let saved = restore["hid"].as_array().ok_or("Could not read the headset EQ")?;
    let dev = hid::nova5_open()?.ok_or("No headset connected")?;
    let b: Vec<hid::EqBand> = saved.iter().map(|v| hid::EqBand {
        freq: v[0].as_u64().unwrap_or(0) as u16, filter: v[1].as_u64().unwrap_or(1) as u8, gain: v[2].as_f64().unwrap_or(0.0), q: v[3].as_u64().unwrap_or(1414) as u16,
    }).collect();
    let b: [hid::EqBand; 10] = b.try_into().map_err(|_| "Could not read the headset EQ".to_string())?;
    dev.set_eq(&b)?;
    Ok(json!({}))
}

/// [Hz, dB, Q] peaking bands -> device bands: gain rounded to the device's 0.5 dB steps and clamped to its range.
fn hid_bands(bands: &[(f64, f64, f64)]) -> Res<[hid::EqBand; 10]> {
    let v: Vec<hid::EqBand> = bands.iter().map(|(f, g, q)| hid::EqBand {
        freq: f.round().clamp(20.0, 20000.0) as u16, filter: 0x01,
        gain: ((g * 2.0).round() / 2.0).clamp(-hid::EQ_GAIN_MAX, hid::EQ_GAIN_MAX), q: (q * 1000.0).round().clamp(100.0, 20000.0) as u16,
    }).collect();
    v.try_into().map_err(|_| "The cinema EQ needs 10 bands".into())
}

/// The mute LED and auto power-off cannot be read back from the headset, so the last values set here are remembered.
fn hid_state_file() -> std::path::PathBuf {
    data_file("headset-hid.json")
}

fn hid_view(dev: &Nova5) -> Value {
    let st = dev.status();
    let mut o = json!({ "available": false, "name": dev.name, "wireless": true });
    let Some(st) = st.filter(|s| s.online == Some(true)) else {
        o["reason"] = json!("No headset connected");
        return o;
    };
    let Ok(s) = dev.read_settings() else {
        o["reason"] = json!("Could not read the settings");
        return o;
    };
    let bands: Vec<Value> = s.eq.iter().map(|b| json!({ "frequency": b.freq, "gain": b.gain, "q": b.q as f64 / 1000.0, "enabled": true })).collect();
    o = json!({
        "available": true, "name": dev.name, "wireless": true, "via": "hid",
        "sidetone": s.sidetone, "mic": s.mic, "limiter": s.limiter,
        "eq": { "name": hid::preset_name(&s.eq).unwrap_or("Custom"), "bands": bands },
        "timerValues": TIMER_VALUES, "limits": limits(),
        "battery": st.battery.map(|p| json!({ "percent": p, "charging": st.charging })), "link": "2.4 GHz",
    });
    let saved = read_json(&hid_state_file()).unwrap_or(json!({}));
    for k in ["led", "timer"] {
        if saved[k].is_u64() {
            o[k] = saved[k].clone();
        }
    }
    o
}

fn hid_set(dev: &Nova5, p: &Value) -> Res<Value> {
    if !validate(p) {
        return Err("invalid input".into());
    }
    let unsupported = |k: &str| format!("This headset does not support the '{k}' setting");
    for k in ["eqBand", "eqFlat"] {
        if p[k]["target"] == "bt" {
            return Err(unsupported("eqBt"));
        }
    }
    let u8_of = |k: &str| p[k].as_u64().map(|v| v as u8);
    // Check everything before the first write: an EQ band edit needs the current curve.
    let eq = if let Some(b) = p.get("eqBand") {
        let mut bands = dev.read_settings()?.eq;
        bands[b["band"].as_u64().unwrap_or(1) as usize - 1].gain = b["gain"].as_f64().unwrap_or(0.0);
        Some(bands)
    } else if p.get("eqFlat").is_some() {
        Some(hid::preset_bands(&hid::EQ_PRESETS[0].1))
    } else {
        None
    };
    if let Some(v) = u8_of("sidetone") { dev.set_sidetone(v)?; }
    if let Some(v) = u8_of("mic") { dev.set_mic(v)?; }
    if let Some(v) = p["limiter"].as_bool() { dev.set_limiter(v)?; }
    if let Some(bands) = &eq { dev.set_eq(bands)?; }
    let mut saved = read_json(&hid_state_file()).filter(|v| v.is_object()).unwrap_or(json!({}));
    for (k, set) in [("led", Nova5::set_led as fn(&Nova5, u8) -> Res<()>), ("timer", Nova5::set_timer)] {
        if let Some(v) = u8_of(k) {
            set(dev, v)?;
            saved[k] = json!(v);
            write_json(&hid_state_file(), &saved)?;
        }
    }
    Ok(hid_view(dev))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cinema_curve_fits_the_device() {
        let curve: Vec<(f64, f64, f64)> = vec![(45.0, 2.0, 0.9), (80.0, -1.5, 0.707), (250.0, 1.0, 0.8), (500.0, 0.0, 1.414), (1000.0, 0.0, 1.414),
            (2000.0, 2.3, 1.0), (4000.0, 0.0, 1.414), (8000.0, 0.0, 1.414), (12000.0, 0.0, 1.414), (16000.0, 14.0, 1.414)];
        let b = hid_bands(&curve).unwrap();
        assert_eq!((b[0].freq, b[0].gain, b[0].q, b[0].filter), (45, 2.0, 900, 0x01));
        assert_eq!(b[1].q, 707);
        assert_eq!(b[5].gain, 2.5); // rounded to 0.5 dB steps
        assert_eq!(b[9].gain, hid::EQ_GAIN_MAX); // clamped
        assert!(hid::pkt_eq(&b).is_ok());
        assert!(hid_bands(&curve[..9]).is_err());
    }

    #[test]
    fn validate_matches_device_ranges() {
        let ok = |v: Value| assert!(validate(&v), "{v}");
        let bad = |v: Value| assert!(!validate(&v), "{v}");
        ok(json!({ "sidetone": 0 }));
        ok(json!({ "sidetone": 10 }));
        bad(json!({ "sidetone": 11 }));
        bad(json!({ "sidetone": -1 }));
        bad(json!({ "sidetone": 2.5 }));
        ok(json!({ "mic": 15 }));
        bad(json!({ "mic": 16 }));
        ok(json!({ "led": 3 }));
        bad(json!({ "led": 4 }));
        ok(json!({ "timer": 30 }));
        bad(json!({ "timer": 7 }));
        ok(json!({ "limiter": true }));
        bad(json!({ "limiter": 1 }));
        ok(json!({ "eqBand": { "target": "dongle", "band": 1, "gain": -10 } }));
        ok(json!({ "eqBand": { "target": "dongle", "band": 10, "gain": 9.5 } }));
        bad(json!({ "eqBand": { "target": "dongle", "band": 10, "gain": 10.5 } }));
        bad(json!({ "eqBand": { "target": "dongle", "band": 10, "gain": 1.25 } }));
        bad(json!({ "eqBand": { "target": "dongle", "band": 11, "gain": 0 } }));
        bad(json!({ "eqBand": { "target": "x", "band": 1, "gain": 0 } }));
        ok(json!({ "eqFlat": { "target": "dongle" } }));
        bad(json!({ "eqFlat": {} }));
        bad(json!({ "rangeExtend": 0 }));
        bad(json!({}));
        bad(json!({ "volume": 1 }));
    }

    #[test]
    fn limits_match_validation() {
        let l = limits();
        assert_eq!(l["sidetone"], json!([0, 10]));
        assert_eq!(l["mic"], json!([0, 15]));
        assert_eq!(l["eqGain"], json!([-10.0, 10.0]));
    }
}
