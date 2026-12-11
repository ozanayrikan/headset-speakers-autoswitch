//! Cinema mode. It follows the Windows output (autoswitch), so turning the headset on/off swaps the profile.
//! With Headset Autoswitch 7.1 (the normal case) everything happens in dsp.rs: virtual 7.1 speakers + room on the headset, room EQ and
//! dialogue lift on the speakers, plus the speakers' channel balance on their Windows endpoint.
//! Without the Headset Autoswitch 7.1 device it falls back to Windows Sonic for Headphones plus a cinema curve in the Arctis Nova 5's EQ.
//! Turning it on stores what it changes in cinema-standalone.json; turning it off puts it back.
use crate::config;
use crate::headset;
use crate::util::{data_file, lk, read_json, remove, write_json, Res};
use crate::winaudio::{self, Spatial};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const LEVEL_KEYS: [&str; 3] = ["hafif", "normal", "guclu"];
/// Bass / dialogue strengths per level for the headset EQ curve: a low-bass peak at half the sub level; voice ~2 kHz.
fn level(l: &str) -> (f64, f64) {
    match l { "hafif" => (1.0, 1.0), "guclu" => (3.0, 3.0), _ => (2.0, 2.0) }
}
/// [Hz, dB, Q], all peaking. Includes a small Nova 5 correction: 80 Hz -1.5, 250 Hz +1.
fn curve(sub: f64, voice: f64) -> Vec<(f64, f64, f64)> {
    vec![(45.0, sub, 0.9), (80.0, -1.5, 0.707), (250.0, 1.0, 0.8), (500.0, 0.0, 1.414), (1000.0, 0.0, 1.414),
         (2000.0, voice, 1.0), (4000.0, 0.0, 1.414), (8000.0, 0.0, 1.414), (12000.0, 0.0, 1.414), (16000.0, 0.0, 1.414)]
}

fn file() -> std::path::PathBuf { data_file("cinema-standalone.json") }
fn read() -> Option<Value> { read_json(&file()) }
fn write(st: &Value) -> Res<()> { write_json(&file(), st) }
pub fn is_on() -> bool { read().is_some() }
/// Cinema preferences that outlive on / off and restarts: the chosen level and, per output kind and level, the Distance / Immersion
/// the user dragged to (headphones under the level's name, speakers under "speakers:<level>").
fn prefs_file() -> std::path::PathBuf { data_file("cinema-prefs.json") }
fn prefs() -> Value { read_json(&prefs_file()).filter(|v| v.is_object()).unwrap_or(json!({})) }
fn save_prefs(p: &Value) -> Res<()> { write_json(&prefs_file(), p) }
pub fn current_level() -> Option<String> {
    prefs()["level"].as_str().filter(|l| LEVEL_KEYS.contains(l)).map(String::from).or_else(|| read().and_then(|s| s["level"].as_str().map(String::from)))
}

static CHAIN: Mutex<()> = Mutex::new(());
static OUT: Mutex<(String, Option<String>)> = Mutex::new((String::new(), None)); // latest Windows output kind + id
static EP_CACHE: Mutex<Option<(Instant, Option<Spatial>)>> = Mutex::new(None);

/// The headset endpoint barely changes; cache it so the 1 s UI poll does not query WinRT every time.
pub fn endpoint(force: bool) -> Option<Spatial> {
    if !force {
        if let Some((t, v)) = lk(&EP_CACHE).clone() {
            if t.elapsed() < Duration::from_secs(15) {
                return v;
            }
        }
    }
    let v = winaudio::spatial_get(crate::autoswitch::headset_endpoint_id().as_deref()).ok();
    *lk(&EP_CACHE) = Some((Instant::now(), v.clone()));
    v
}
fn out_kind() -> String { lk(&OUT).0.clone() }

fn headset_on(st: &mut Value, lvl: &str) -> Res<()> {
    if crate::vout::ready() {
        // Headset Autoswitch 7.1 does the surround, bass and dialogue itself (dsp.rs), so the headset's Windows Sonic setting and hardware EQ
        // stay untouched: changing either makes Windows / the headset drop the audio for a moment.
        st["sonic"] = json!(true);
        st["eq"] = json!(false);
        return Ok(());
    }
    if let Some(ep) = endpoint(true).filter(|e| e.found) {
        if st.get("prevFormat").is_none() {
            st["prevFormat"] = json!(ep.format);
            write(st)?;
        }
        if !ep.sonic {
            winaudio::spatial_set(crate::autoswitch::headset_endpoint_id().as_deref(), "sonic")?;
        }
        st["sonic"] = json!(true);
    }
    // Hardware EQ: straight to the headset over USB (Arctis Nova 5 / 5X).
    let r = (|| -> Res<()> {
        if st["prevEq"].is_null() {
            st["prevEq"] = headset::get_raw_eq()?;
            write(st)?;
        }
        let (s, v) = level(lvl);
        headset::set_raw_eq_bands(&curve(s, v), "Cinema")?;
        Ok(())
    })();
    st["eq"] = json!(r.is_ok() || (!st["prevEq"].is_null() && st["eq"] == true));
    *lk(&EP_CACHE) = None;
    Ok(())
}

fn balance_on(st: &mut Value, id: &str) -> Res<()> {
    if st["balance"]["id"] == id {
        return Ok(());
    }
    balance_off(st)?;
    let (l, r) = winaudio::get_balance(id)?;
    let k = 10f64.powf(config::get().room_right_db / 20.0);
    let ratio = if l > 0.0 { (r / l) as f64 } else { 1.0 };
    // Already our offset (left over from a crash): treat the original as balanced.
    let orig = if (ratio - k).abs() < 0.01 { 1.0 } else { ratio };
    st["balance"] = json!({ "id": id, "ratio": orig });
    write(st)?;
    winaudio::set_balance(id, l, (l as f64 * k).min(1.0) as f32)
}

/// Restore the original ratio against the current left level, so volume changes made meanwhile are kept.
fn balance_off(st: &mut Value) -> Res<()> {
    let Some(id) = st["balance"]["id"].as_str().map(String::from) else { return Ok(()) };
    let ratio = st["balance"]["ratio"].as_f64().unwrap_or(1.0);
    match winaudio::get_balance(&id) {
        Ok((l, _)) => winaudio::set_balance(&id, l, (l as f64 * ratio).min(1.0) as f32)?,
        Err(e) if e.contains("not found") => {} // the device is gone: nothing to restore
        Err(e) => return Err(e),
    }
    st.as_object_mut().map(|m| m.remove("balance"));
    write(st)
}

fn apply(st: &mut Value) -> Res<()> {
    let (kind, id) = lk(&OUT).clone();
    let lvl = st["level"].as_str().unwrap_or("normal").to_string();
    match kind.as_str() {
        "headphones" => {
            balance_off(st)?;
            // eq != true: the EQ could not be written earlier (headset off), so try again.
            if st["sonic"] != true || st["eq"] != true || st["appliedLevel"] != lvl.as_str() {
                headset_on(st, &lvl)?;
                st["appliedLevel"] = json!(lvl);
            }
        }
        "speakers" => balance_on(st, id.as_deref().unwrap_or(""))?,
        _ => balance_off(st)?,
    }
    crate::vout::set_mode(dsp_mode(&kind, &lvl, st["eq"] == true));
    write(st)
}

/// Where the sliders of `kind` ("speakers" or anything else = headphones) at `lvl` are kept in the preferences.
fn custom_key(kind: &str, lvl: &str) -> String { if kind == "speakers" { format!("speakers:{lvl}") } else { lvl.to_string() } }
/// Distance / immersion of the cinema mode on `kind`: the level's values, or what the user dragged the sliders to.
fn spatial_of(kind: &str, lvl: &str) -> (f64, f64) {
    let i = LEVEL_KEYS.iter().position(|k| *k == lvl).unwrap_or(1);
    let c = config::get();
    let (d, im) = if kind == "speakers" { (c.speaker_levels[i][0], c.speaker_levels[i][1]) } else { (c.headphone_levels[i][0], c.headphone_levels[i][1]) };
    let p = &prefs()["custom"][custom_key(kind, lvl)];
    (p["distance"].as_f64().unwrap_or(d), p["immersion"].as_f64().unwrap_or(im))
}
fn is_custom(kind: &str, lvl: &str) -> bool { prefs()["custom"][custom_key(kind, lvl)].is_object() }
/// What the virtual output adds while cinema mode is on (it only plays when the user turned the virtual output on):
/// headphones -> virtual speakers + room at the level's strengths, with bass / voice too unless the headset's own EQ already has them;
/// speakers -> the room correction EQ, the dialogue lift and the added room.
fn dsp_mode(kind: &str, lvl: &str, headset_eq: bool) -> Option<crate::dsp::Mode> {
    let c = config::get();
    let i = LEVEL_KEYS.iter().position(|k| *k == lvl).unwrap_or(1);
    let (distance, immersion) = spatial_of(kind, lvl);
    match kind {
        "headphones" => {
            let [_, _, sub, voice] = c.headphone_levels[i];
            let (b, v) = if headset_eq { (0.0, 0.0) } else { (sub / 2.0, voice) };
            Some(crate::dsp::Mode::Headphones { distance: distance as f32, immersion: immersion as f32, bass_db: b as f32, voice_db: v as f32 })
        }
        "speakers" => Some(crate::dsp::Mode::Speakers {
            peq: config::peq_rows(&c.room_peq).into_iter().map(|(f, g, q, t)| (t, f, g, q)).collect(),
            voice_db: (2.0 * c.speaker_levels[i][2]) as f32,
            right_db: 0.0, // the cinema mode sets the speakers' balance on the Windows endpoint itself
            distance: distance as f32,
            immersion: immersion as f32,
        }),
        _ => None,
    }
}

pub fn on(lvl: &str) -> Res<Value> {
    // Already on, only the level changes: the sound processing follows at once, the headset's EQ is written in the background
    // (a USB write plus save takes a moment and made the level buttons feel stuck).
    if let Some(mut st) = read() {
        if st["level"] != lvl {
            st["level"] = json!(lvl);
            write(&st)?;
            let mut p = prefs();
            p["level"] = json!(lvl);
            save_prefs(&p)?;
            crate::vout::set_mode(dsp_mode(&out_kind(), lvl, st["eq"] == true));
            std::thread::spawn(|| {
                let _g = lk(&CHAIN);
                if let Some(mut st) = read() {
                    if let Err(e) = apply(&mut st) { crate::util::log(&format!("cinema level: {e}")); }
                }
            });
            return Ok(json!({}));
        }
    }
    let _g = lk(&CHAIN);
    let k = out_kind();
    if k != "headphones" && k != "speakers" && !endpoint(true).is_some_and(|e| e.found) {
        return Err("Cinema mode needs the output to be a headset or speakers".into());
    }
    let mut st = read().unwrap_or(json!({}));
    st["level"] = json!(lvl);
    write(&st)?;
    // Windows Sonic lives on the headset endpoint: set it up even while the speakers play, so it is ready when the headset comes on.
    if k != "headphones" && st["sonic"] != true {
        headset_on(&mut st, lvl)?;
        st["appliedLevel"] = json!(lvl);
    }
    apply(&mut st)?;
    Ok(json!({}))
}

/// Cinema mode's Distance / Immersion sliders (0..1): only the sound processing changes, instantly.
/// Saved per level right away, so they survive switching levels, cinema off / on and restarts. `reset` = the level's defaults.
pub fn tune(p: &Value) -> Res<Value> {
    let _g = lk(&CHAIN);
    let st = read().ok_or("Cinema mode is off")?;
    let lvl = st["level"].as_str().unwrap_or("normal").to_string();
    let kind = out_kind();
    let key = custom_key(&kind, &lvl);
    let mut pr = prefs();
    if p["reset"] == true {
        if let Some(c) = pr["custom"].as_object_mut() { c.remove(&key); }
    } else {
        for k in ["distance", "immersion"] {
            if let Some(v) = p[k].as_f64() { pr["custom"][&key][k] = json!(v.clamp(0.0, 1.0)); }
        }
    }
    save_prefs(&pr)?;
    crate::vout::set_mode(dsp_mode(&kind, &lvl, st["eq"] == true));
    Ok(json!({}))
}

pub fn off() -> Res<Value> {
    let _g = lk(&CHAIN);
    let Some(mut st) = read() else { return Ok(json!({})) };
    let mut errs = Vec::new();
    if !st["prevEq"].is_null() {
        match headset::restore_raw_eq(&st["prevEq"]) {
            Ok(_) => { st.as_object_mut().map(|m| m.remove("prevEq")); }
            Err(e) => errs.push(format!("headset EQ: {e}")),
        }
    }
    if let Some(f) = st.get("prevFormat").cloned() {
        match winaudio::spatial_set(crate::autoswitch::headset_endpoint_id().as_deref(), f.as_str().unwrap_or("off")) {
            Ok(_) => { st.as_object_mut().map(|m| m.remove("prevFormat")); }
            Err(e) => errs.push(e),
        }
    }
    if let Err(e) = balance_off(&mut st) {
        errs.push(format!("balance: {e}"));
    }
    *lk(&EP_CACHE) = None;
    crate::vout::set_mode(None);
    if !errs.is_empty() {
        write(&st)?;
        return Err(format!("Restore incomplete: {}", errs.join("; ")));
    }
    remove(&file());
    Ok(json!({}))
}

/// Called with the current Windows output after every autoswitch poll; only acts when the output kind or device changed.
pub fn follow(v: &Value) {
    let next = (v["kind"].as_str().unwrap_or("none").to_string(), v["output"]["id"].as_str().map(String::from));
    let changed = {
        let mut o = lk(&OUT);
        let c = *o != next;
        *o = next;
        c
    };
    if !changed || !is_on() {
        return;
    }
    let _g = lk(&CHAIN);
    if let Some(mut st) = read() {
        if let Err(e) = apply(&mut st) {
            crate::util::log(&format!("standalone follow: {e}"));
        }
    }
}

pub fn view(ep: Option<&Spatial>) -> Value {
    let st = read();
    let saved = current_level();
    let lvl = saved.as_deref().filter(|l| LEVEL_KEYS.contains(l)).unwrap_or("normal");
    let ok = out_kind();
    let kind = if ok == "speakers" { "speakers" } else { "headphones" };
    let c = config::get();
    let (sub, voice) = level(lvl);
    let (distance, immersion) = spatial_of(kind, lvl);
    json!({
        "distance": distance, "immersion": immersion, "custom": is_custom(kind, lvl),
        "standalone": true, "on": st.is_some(), "level": lvl, "kind": kind, "outKind": ok,
        "device": if kind == "speakers" { c.speakers_name.clone() } else { crate::config::headset_name() },
        "spatial": kind == "headphones", "spatialName": "Windows Sonic", "eq": st.as_ref().is_some_and(|s| s["eq"] == true),
        "rightDb": c.room_right_db, "sub": sub, "voice": voice,
        "available": ep.is_some_and(|e| e.found) || ok == "speakers" || ok == "headphones",
    })
}
