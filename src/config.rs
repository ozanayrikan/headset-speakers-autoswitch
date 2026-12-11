//! Per-setup values (speaker name, room EQ, channel offset, headphone correction). The defaults are neutral (no room EQ, no
//! channel offset, the Windows device name); put your own measurements in `%LOCALAPPDATA%\HeadsetAutoswitch\config.json`
//! (see config.example.json).
use crate::util::data_file;
use serde::Deserialize;
use std::sync::OnceLock;

/// [Hz, dB, Q, type]: type "peakingEQ" or "highPass".
pub type Peq = (f64, f64, f64, String);

#[derive(Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub headset_name: String,
    pub speakers_name: String,
    /// Right-channel offset of the speakers at the listening spot (dB, <= 0).
    pub room_right_db: f64,
    /// Room-mode cuts for the speakers (unused bands stay flat).
    pub room_peq: Vec<Peq>,
    /// Cinema levels on headphones: [distance 0..1, immersion 0..1, sub dB, voice dB] for hafif / normal / guclu.
    pub headphone_levels: [[f64; 4]; 3],
    /// Cinema on speakers: [distance 0..1, immersion 0..1, dialogue dB] for hafif / normal / guclu.
    pub speaker_levels: [[f64; 3]; 3],
}

impl Default for Config {
    fn default() -> Self {
        Config {
            headset_name: String::new(),
            speakers_name: String::new(),
            room_right_db: 0.0,
            room_peq: Vec::new(),
            // [distance, immersion, sub dB (half of it becomes a bass lift), dialogue (x2 dB on the centre / stereo mid)]. Light: speakers far, a little room. Normal: near, reverb at -1.8 dB.
            // Strong: nearest, full reverb. Distance also sets the level, as in Sonar (nearer = louder).
            headphone_levels: [[0.8, 0.45, 1.0, 1.0], [0.25, 0.85, 2.0, 2.0], [0.1, 1.0, 4.0, 3.0]],
            // [distance, immersion, dialogue (x2 dB on the centre / stereo mid)]. The real room is already there, so the added hall
            // stays light: a touch on Light, clearly there on Strong.
            speaker_levels: [[0.3, 0.2, 1.0], [0.4, 0.4, 1.5], [0.55, 0.65, 2.5]],
        }
    }
}

pub fn get() -> &'static Config {
    static C: OnceLock<Config> = OnceLock::new();
    C.get_or_init(|| {
        let p = data_file("config.json");
        match std::fs::read_to_string(&p) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
                crate::util::log(&format!("config.json: {e} (using defaults)"));
                Config::default()
            }),
            Err(_) => Config::default(),
        }
    })
}

/// Headset name for the UI: config value, else the detected SteelSeries model, else "Headset".
pub fn headset_name() -> String {
    let c = get();
    if !c.headset_name.is_empty() {
        return c.headset_name.clone();
    }
    crate::autoswitch::view()["headset"]["model"].as_str().map(String::from).unwrap_or_else(|| "Headset".into())
}

/// Rows padded to 10 bands with flat filters, so nothing of a preset's own EQ leaks in.
pub fn peq_rows(rows: &[Peq]) -> Vec<Peq> {
    const FLAT_HZ: [f64; 8] = [500.0, 1000.0, 2000.0, 4000.0, 6000.0, 8000.0, 12000.0, 16000.0];
    let mut v = rows.to_vec();
    for f in FLAT_HZ.iter().take(10usize.saturating_sub(rows.len())) {
        v.push((*f, 0.0, 0.707, "peakingEQ".into()));
    }
    v
}

