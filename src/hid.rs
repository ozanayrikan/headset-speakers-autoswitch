//! SteelSeries wireless headset status (power, battery, charging) straight from the base station / dongle over HID.
//! The per-model requests and reply layouts are the ones the open-source HeadsetControl project uses (lib/devices/steelseries_*.hpp);
//! only the read-only battery/status request is sent. Models without an "offline" byte report `online: None` (unknown).
use hidapi::{HidApi, HidDevice};
use serde::Serialize;
use std::time::{Duration, Instant};

const VID: u16 = 0x1038;

#[derive(Clone, Copy)]
enum Parse {
    /// Nova family: offline when d[off_i] == off_v; battery d[bat_i] (`scale`: Some(max) = discrete 0..max); charging d[chg_i] == chg_v.
    Status { off: Option<(usize, u8)>, bat: usize, scale: Option<u8>, chg: Option<(usize, u8)> },
    /// Nova 7 family: d[3] == 0 offline, 1/2 charging; battery d[2] (discrete 0..4 on the listed PIDs, otherwise percent).
    Nova7 { discrete: &'static [u16] },
    /// Arctis 9: status d[4] (0xFF offline, 0x01 charging), battery d[3] mapped from 0x64..0x9A.
    Arctis9,
    /// GameBuds: d[3]/d[4] == 0x03 bud active, battery d[5]/d[6]; the lower active bud.
    Buds,
}

struct Model {
    name: &'static str,
    pids: &'static [u16],
    iface: i32,
    usage_page: Option<u16>,
    req: &'static [u8],
    pad: usize,
    /// Reply must start with these bytes to be ours (other reports may be in flight); empty = first report.
    echo: &'static [u8],
    parse: Parse,
}

const NOVA7_DISCRETE: [u16; 6] = [0x2202, 0x2206, 0x223a, 0x227a, 0x22a4, 0x220a];
const B0: &[u8] = &[0x00, 0xb0];

static MODELS: &[Model] = &[
    Model { name: "Arctis Nova 5", pids: &[0x2232, 0x2253], iface: 3, usage_page: Some(0xffc0), req: B0, pad: 0, echo: &[0xb0],
            parse: Parse::Status { off: Some((1, 0x02)), bat: 3, scale: None, chg: Some((4, 0x01)) } },
    Model { name: "Arctis Nova 3P/3X Wireless", pids: &[0x2269, 0x226d], iface: 3, usage_page: Some(0xffc0), req: B0, pad: 0, echo: &[0xb0],
            parse: Parse::Status { off: Some((1, 0x02)), bat: 3, scale: None, chg: Some((4, 0x01)) } },
    Model { name: "Arctis 7+", pids: &[0x220e, 0x2212, 0x2216, 0x2236], iface: 3, usage_page: Some(0xffc0), req: B0, pad: 0, echo: &[0xb0],
            parse: Parse::Status { off: Some((1, 0x01)), bat: 2, scale: Some(4), chg: Some((3, 0x01)) } },
    Model { name: "Arctis Nova 7", pids: &[0x2202, 0x22a1, 0x227e, 0x2206, 0x2258, 0x229e, 0x22ad, 0x223a, 0x22a9, 0x227a, 0x22a4, 0x22a5, 0x220a, 0x22a7, 0x2298],
            iface: 3, usage_page: Some(0xffc0), req: B0, pad: 0, echo: &[0xb0], parse: Parse::Nova7 { discrete: &NOVA7_DISCRETE } },
    Model { name: "Arctis GameBuds", pids: &[0x230a], iface: 3, usage_page: Some(0xffc0), req: B0, pad: 0, echo: &[0xb0], parse: Parse::Buds },
    Model { name: "Arctis Nova Pro (GameHub)", pids: &[0x2290], iface: 3, usage_page: Some(0xffc0), req: &[0x01, 0xb0], pad: 64, echo: &[0x01, 0xb0],
            parse: Parse::Status { off: Some((15, 0x01)), bat: 6, scale: None, chg: Some((15, 0x02)) } },
    Model { name: "Arctis Nova Pro Wireless", pids: &[0x12e0, 0x12e5], iface: 4, usage_page: None, req: &[0x06, 0xb0], pad: 31, echo: &[0x06, 0xb0],
            parse: Parse::Status { off: Some((15, 0x01)), bat: 6, scale: Some(8), chg: Some((15, 0x02)) } },
    Model { name: "Arctis 1/7X/7P Wireless", pids: &[0x12b3, 0x12b6, 0x12d7, 0x12d5], iface: 3, usage_page: Some(0xff43), req: &[0x06, 0x12], pad: 0, echo: &[],
            parse: Parse::Status { off: Some((2, 0x01)), bat: 3, scale: None, chg: None } },
    Model { name: "Arctis 7 / Pro", pids: &[0x1260, 0x12ad, 0x1252, 0x1280], iface: 5, usage_page: Some(0xff43), req: &[0x06, 0x18], pad: 0, echo: &[],
            parse: Parse::Status { off: None, bat: 2, scale: None, chg: None } },
    Model { name: "Arctis 9", pids: &[0x12c2, 0x12c4], iface: 0, usage_page: None, req: &[0x00, 0x20], pad: 0, echo: &[], parse: Parse::Arctis9 },
];

#[derive(Clone, Debug, Default, Serialize)]
pub struct HeadsetStatus {
    /// A known SteelSeries base station / dongle is plugged in.
    pub present: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// None = this model cannot tell whether the headset is on.
    pub online: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery: Option<u8>,
    pub charging: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn scale(raw: u8, max: Option<u8>) -> u8 {
    match max { Some(m) => ((raw.min(m) as u32 * 100) / m as u32) as u8, None => raw.min(100) }
}

fn decode(m: &Model, pid: u16, d: &[u8]) -> Option<HeadsetStatus> {
    let g = |i: usize| d.get(i).copied();
    let mut st = HeadsetStatus { present: true, model: Some(m.name.into()), ..Default::default() };
    match m.parse {
        Parse::Status { off, bat, scale: sc, chg } => {
            let online = match off { Some((i, v)) => Some(g(i)? != v), None => None };
            st.online = online;
            if online != Some(false) {
                st.battery = Some(scale(g(bat)?, sc));
                st.charging = chg.is_some_and(|(i, v)| g(i) == Some(v));
            }
        }
        Parse::Nova7 { discrete } => {
            let s = g(3)?;
            st.online = Some(s != 0);
            if s != 0 {
                st.battery = Some(scale(g(2)?, if discrete.contains(&pid) { Some(4) } else { None }));
                st.charging = s == 1 || s == 2;
            }
        }
        Parse::Arctis9 => {
            let s = g(4)?;
            st.online = Some(s != 0xff);
            if s != 0xff {
                let raw = g(3)?.clamp(0x64, 0x9a);
                st.battery = Some(((raw - 0x64) as u32 * 100 / (0x9a - 0x64)) as u8);
                st.charging = s == 0x01;
            }
        }
        Parse::Buds => {
            let (l, r) = (g(3)? == 0x03, g(4)? == 0x03);
            st.online = Some(l || r);
            let bats: Vec<u8> = [(l, g(5)?), (r, g(6)?)].into_iter().filter(|(a, _)| *a).map(|(_, b)| b.min(100)).collect();
            st.battery = bats.into_iter().min();
        }
    }
    Some(st)
}

fn query(dev: &HidDevice, m: &Model) -> Result<Vec<u8>, String> {
    let mut req = m.req.to_vec();
    if req.len() < m.pad {
        req.resize(m.pad, 0);
    }
    let mut buf = [0u8; 128];
    // Drop reports already queued (e.g. the Nova 5 sends an unrequested settings report after each save) so the
    // reply read below answers this request, not an older state.
    while dev.read_timeout(&mut buf, 0).is_ok_and(|n| n > 0) {}
    dev.write(&req).map_err(|e| format!("write: {e}"))?;
    let end = Instant::now() + Duration::from_millis(800);
    let mut first: Option<Vec<u8>> = None;
    while Instant::now() < end {
        let left = end.saturating_duration_since(Instant::now()).as_millis() as i32;
        let n = dev.read_timeout(&mut buf, left.max(1)).map_err(|e| format!("read: {e}"))?;
        if n == 0 {
            break;
        }
        let d = &buf[..n];
        if m.echo.is_empty() || d.starts_with(m.echo) {
            return Ok(d.to_vec());
        }
        first.get_or_insert_with(|| d.to_vec());
    }
    first.ok_or_else(|| "no reply".into())
}

/// Status of the first supported headset found (an online one wins over one that is off).
pub fn status() -> HeadsetStatus {
    let api = match HidApi::new() {
        Ok(a) => a,
        Err(e) => return HeadsetStatus { error: Some(e.to_string()), ..Default::default() },
    };
    let mut best: Option<HeadsetStatus> = None;
    for d in api.device_list() {
        if d.vendor_id() != VID {
            continue;
        }
        let Some(m) = MODELS.iter().find(|m| m.pids.contains(&d.product_id())) else { continue };
        if d.interface_number() != m.iface || m.usage_page.is_some_and(|u| d.usage_page() != u) {
            if best.is_none() {
                best = Some(HeadsetStatus { present: true, model: Some(m.name.into()), error: Some("interface not found".into()), ..Default::default() });
            }
            continue;
        }
        let st = match api.open_path(d.path()).map_err(|e| format!("open: {e}")).and_then(|dev| query(&dev, m)) {
            Ok(reply) => decode(m, d.product_id(), &reply)
                .unwrap_or(HeadsetStatus { present: true, model: Some(m.name.into()), error: Some("short reply".into()), ..Default::default() }),
            Err(e) => HeadsetStatus { present: true, model: Some(m.name.into()), error: Some(e), ..Default::default() },
        };
        if st.online == Some(true) {
            return st;
        }
        let better = match &best { None => true, Some(b) => b.error.is_some() && st.error.is_none() };
        if better {
            best = Some(st);
        }
    }
    best.unwrap_or_default()
}

// ---- Arctis Nova 5 / 5X settings over HID ----------------------------------------------------------------------
// Commands as in HeadsetControl (lib/devices/steelseries_arctis_nova_5.hpp). Every write is one 64-byte output report
// (byte 0 = report id 0). Verified on a Nova 5 (PID 0x2232): the `00 20` reply (report id stripped, 64 bytes) is
//   [0] 0x20 echo | [1..61] 10 EQ bands x 6 bytes (freq u16 LE, filter type, raw gain, Q*1000 u16 LE)
//   [61] mic volume 0..15 | [62] sidetone 0..10 | [63] volume limiter 0/1.
// The mute LED brightness and the auto power-off time are not reported back (neither here nor in `00 B0`).

pub const NOVA5_PIDS: [u16; 2] = [0x2232, 0x2253];
pub const SIDETONE_MAX: u8 = 10;
pub const MIC_MAX: u8 = 15;
pub const LED_MAX: u8 = 3;
pub const EQ_GAIN_MAX: f64 = 10.0;
pub const EQ_FREQS: [u16; 10] = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
const EQ_Q_DEFAULT: u16 = 1414;
const RAW_GAIN_ZERO: u8 = 20;
pub const EQ_PRESETS: [(&str, [f64; 10]); 4] = [
    ("Flat", [0.0; 10]),
    ("Bass", [3.5, 5.5, 4.0, 1.0, -1.5, -1.5, -1.0, -1.0, -1.0, -1.0]),
    ("Focus", [-5.0, -3.5, -1.0, -3.5, -2.5, 4.0, 6.0, -3.5, 0.0, 0.0]),
    ("Smiley", [3.0, 3.5, 1.5, -1.5, -4.0, -4.0, -2.5, 1.5, 3.0, 4.0]),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqBand {
    pub freq: u16,
    /// Filter type byte (0x01 peaking; the HeadsetControl presets use 0x04 / 0x05 on the outer bands).
    pub filter: u8,
    pub gain: f64,
    /// Q * 1000.
    pub q: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Nova5Settings {
    pub eq: [EqBand; 10],
    pub mic: u8,
    pub sidetone: u8,
    pub limiter: bool,
}

fn report(bytes: &[u8]) -> [u8; 64] {
    let mut r = [0u8; 64];
    r[1..1 + bytes.len()].copy_from_slice(bytes);
    r
}
fn in_range(v: u8, max: u8, what: &str) -> Result<u8, String> {
    if v <= max { Ok(v) } else { Err(format!("{what} out of range")) }
}

pub fn pkt_save() -> [[u8; 64]; 2] {
    [report(&[0x09]), report(&[0x35, 0x01])]
}
pub fn pkt_sidetone(v: u8) -> Result<[u8; 64], String> {
    Ok(report(&[0x39, in_range(v, SIDETONE_MAX, "sidetone")?]))
}
pub fn pkt_mic(v: u8) -> Result<[u8; 64], String> {
    Ok(report(&[0x37, in_range(v, MIC_MAX, "mic")?]))
}
/// UI level 0..3 -> device brightness byte.
pub fn led_raw(level: u8) -> Option<u8> {
    [0x00, 0x01, 0x04, 0x0a].get(level as usize).copied()
}
pub fn pkt_led(level: u8) -> Result<[u8; 64], String> {
    Ok(report(&[0xae, led_raw(level).ok_or("led out of range")?]))
}
pub fn pkt_limiter(on: bool) -> [u8; 64] {
    report(&[0x27, on as u8])
}
/// Auto power-off in minutes (0 = never). Not followed by a save.
pub fn pkt_timer(minutes: u8) -> [u8; 64] {
    report(&[0xa3, minutes])
}
/// -10..+10 dB in 0.5 dB steps -> 20 + gain * 2.
pub fn gain_raw(gain: f64) -> Option<u8> {
    if !(-EQ_GAIN_MAX..=EQ_GAIN_MAX).contains(&gain) || (gain * 2.0).fract() != 0.0 {
        return None;
    }
    Some((RAW_GAIN_ZERO as f64 + gain * 2.0) as u8)
}
pub fn pkt_eq(bands: &[EqBand; 10]) -> Result<[u8; 64], String> {
    let mut r = report(&[0x33]);
    for (i, b) in bands.iter().enumerate() {
        let o = 2 + i * 6;
        r[o..o + 2].copy_from_slice(&b.freq.to_le_bytes());
        r[o + 2] = b.filter;
        r[o + 3] = gain_raw(b.gain).ok_or("EQ gain out of range")?;
        r[o + 4..o + 6].copy_from_slice(&b.q.to_le_bytes());
    }
    Ok(r)
}
/// A preset / flat curve on the standard frequencies, with HeadsetControl's filter bytes.
pub fn preset_bands(gains: &[f64; 10]) -> [EqBand; 10] {
    std::array::from_fn(|i| {
        let boosted = gain_raw(gains[i]) != Some(RAW_GAIN_ZERO);
        let filter = match i { 0 if boosted => 0x04, 9 if boosted => 0x05, _ => 0x01 };
        EqBand { freq: EQ_FREQS[i], filter, gain: gains[i], q: EQ_Q_DEFAULT }
    })
}
pub fn preset_name(bands: &[EqBand; 10]) -> Option<&'static str> {
    EQ_PRESETS.iter().find(|(_, g)| preset_bands(g) == *bands).map(|(n, _)| *n)
}

/// Decodes the `00 20` reply (report id already stripped by hidapi).
pub fn parse_settings(d: &[u8]) -> Option<Nova5Settings> {
    if d.len() < 64 || d[0] != 0x20 || d[61] > MIC_MAX || d[62] > SIDETONE_MAX || d[63] > 1 {
        return None;
    }
    let eq = std::array::from_fn(|i| {
        let o = 1 + i * 6;
        EqBand {
            freq: u16::from_le_bytes([d[o], d[o + 1]]),
            filter: d[o + 2],
            gain: (d[o + 3] as f64 - RAW_GAIN_ZERO as f64) / 2.0,
            q: u16::from_le_bytes([d[o + 4], d[o + 5]]),
        }
    });
    Some(Nova5Settings { eq, mic: d[61], sidetone: d[62], limiter: d[63] == 1 })
}

pub struct Nova5 {
    dev: HidDevice,
    pub name: &'static str,
    pid: u16,
}

/// Serializes request/reply exchanges with the Nova 5 inside this process.
static NOVA5_IO: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The Nova 5 / 5X dongle's vendor interface, when plugged in. Errors are plain English for the UI.
pub fn nova5_open() -> Result<Option<Nova5>, String> {
    let api = HidApi::new().map_err(|_| "Could not talk to the headset".to_string())?;
    let m = &MODELS[0];
    let Some(d) = api.device_list().find(|d| {
        d.vendor_id() == VID && NOVA5_PIDS.contains(&d.product_id()) && d.interface_number() == m.iface && m.usage_page.is_none_or(|u| d.usage_page() == u)
    }) else {
        return Ok(None);
    };
    let dev = api.open_path(d.path()).map_err(|_| "Could not talk to the headset".to_string())?;
    let name = if d.product_id() == 0x2253 { "Arctis Nova 5X" } else { "Arctis Nova 5" };
    Ok(Some(Nova5 { dev, name, pid: d.product_id() }))
}

impl Nova5 {
    fn send(&self, pkt: &[u8; 64]) -> Result<(), String> {
        self.dev.write(pkt).map(|_| ()).map_err(|_| "Could not send the setting to the headset".to_string())
    }
    /// Battery / power, same request and decoding as `status()`.
    pub fn status(&self) -> Option<HeadsetStatus> {
        let m = &MODELS[0];
        let _io = crate::util::lk(&NOVA5_IO);
        query(&self.dev, m).ok().and_then(|d| decode(m, self.pid, &d))
    }
    pub fn read_settings(&self) -> Result<Nova5Settings, String> {
        let fail = || "Could not read the headset settings; write cancelled for safety".to_string();
        let _io = crate::util::lk(&NOVA5_IO);
        let m = Model { echo: &[0x20], req: &[0x00, 0x20], ..MODELS[0] };
        query(&self.dev, &m).ok().filter(|d| d.starts_with(&[0x20])).and_then(|d| parse_settings(&d)).ok_or_else(fail)
    }
    fn write_saved(&self, pkt: &[u8; 64]) -> Result<(), String> {
        let _io = crate::util::lk(&NOVA5_IO);
        self.send(pkt)?;
        pkt_save().iter().try_for_each(|p| self.send(p))
    }
    pub fn set_sidetone(&self, v: u8) -> Result<(), String> {
        self.write_saved(&pkt_sidetone(v)?)
    }
    pub fn set_mic(&self, v: u8) -> Result<(), String> {
        self.write_saved(&pkt_mic(v)?)
    }
    pub fn set_led(&self, level: u8) -> Result<(), String> {
        self.write_saved(&pkt_led(level)?)
    }
    pub fn set_limiter(&self, on: bool) -> Result<(), String> {
        self.write_saved(&pkt_limiter(on))
    }
    pub fn set_timer(&self, minutes: u8) -> Result<(), String> {
        let _io = crate::util::lk(&NOVA5_IO);
        self.send(&pkt_timer(minutes))
    }
    pub fn set_eq(&self, bands: &[EqBand; 10]) -> Result<(), String> {
        self.write_saved(&pkt_eq(bands)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|h| u8::from_str_radix(h, 16).unwrap()).collect()
    }
    fn padded(head: &[u8]) -> [u8; 64] {
        let mut r = [0u8; 64];
        r[..head.len()].copy_from_slice(head);
        r
    }
    /// A real `00 20` reply from a Nova 5 (custom 10-band curve, mic 15, sidetone 4, limiter off).
    const REPLY: &str = "20 2d 00 01 1a 84 03 50 00 01 11 c3 02 fa 00 01 16 20 03 f4 01 01 14 86 05 e8 03 01 14 86 05 d0 07 01 1a e8 03 \
        a0 0f 01 14 86 05 40 1f 01 14 86 05 e0 2e 01 14 86 05 80 3e 01 14 86 05 0f 04 00";

    #[test]
    fn simple_packets() {
        assert_eq!(pkt_sidetone(0).unwrap(), padded(&[0x00, 0x39, 0x00]));
        assert_eq!(pkt_sidetone(10).unwrap(), padded(&[0x00, 0x39, 0x0a]));
        assert_eq!(pkt_mic(15).unwrap(), padded(&[0x00, 0x37, 0x0f]));
        assert_eq!(pkt_mic(0).unwrap(), padded(&[0x00, 0x37, 0x00]));
        assert_eq!(pkt_limiter(true), padded(&[0x00, 0x27, 0x01]));
        assert_eq!(pkt_limiter(false), padded(&[0x00, 0x27, 0x00]));
        assert_eq!(pkt_timer(30), padded(&[0x00, 0xa3, 30]));
        assert_eq!(pkt_timer(0), padded(&[0x00, 0xa3, 0x00]));
        assert_eq!(pkt_save(), [padded(&[0x00, 0x09]), padded(&[0x00, 0x35, 0x01])]);
        assert_eq!(pkt_led(2).unwrap(), padded(&[0x00, 0xae, 0x04]));
    }

    #[test]
    fn out_of_range_packets_are_refused() {
        assert!(pkt_sidetone(11).is_err());
        assert!(pkt_mic(16).is_err());
        assert!(pkt_led(4).is_err());
        let mut b = preset_bands(&[0.0; 10]);
        b[3].gain = 10.5;
        assert!(pkt_eq(&b).is_err());
        b[3].gain = 1.25;
        assert!(pkt_eq(&b).is_err());
    }

    #[test]
    fn led_mapping() {
        assert_eq!((0..=4).map(led_raw).collect::<Vec<_>>(), vec![Some(0x00), Some(0x01), Some(0x04), Some(0x0a), None]);
    }

    #[test]
    fn gain_encoding() {
        assert_eq!(gain_raw(0.0), Some(0x14));
        assert_eq!(gain_raw(-10.0), Some(0));
        assert_eq!(gain_raw(10.0), Some(40));
        assert_eq!(gain_raw(3.5), Some(27));
        assert_eq!(gain_raw(-1.5), Some(17));
        assert_eq!(gain_raw(-10.5), None);
        assert_eq!(gain_raw(0.3), None);
    }

    #[test]
    fn flat_eq_frame() {
        let mut want = vec![0x00, 0x33];
        for f in EQ_FREQS {
            want.extend(f.to_le_bytes());
            want.extend([0x01, 0x14, 0x86, 0x05]);
        }
        want.extend([0, 0]);
        assert_eq!(pkt_eq(&preset_bands(&EQ_PRESETS[0].1)).unwrap().to_vec(), want);
    }

    #[test]
    fn preset_frames() {
        let bass = pkt_eq(&preset_bands(&EQ_PRESETS[1].1)).unwrap();
        assert_eq!(&bass[..8], &hex("00 33 20 00 04 1b 86 05")[..]); // 32 Hz, low shelf flag, +3.5 dB
        assert_eq!(&bass[8..14], &hex("40 00 01 1f 86 05")[..]); // 64 Hz +5.5
        assert_eq!(&bass[56..62], &hex("80 3e 05 12 86 05")[..]); // 16 kHz, high shelf flag, -1 dB
        assert_eq!(&bass[62..], &[0, 0]);
        let focus = pkt_eq(&preset_bands(&EQ_PRESETS[2].1)).unwrap();
        assert_eq!(&focus[2..8], &hex("20 00 04 0a 86 05")[..]); // -5 dB
        assert_eq!(&focus[50..56], &hex("40 1f 01 14 86 05")[..]); // 8 kHz 0 dB
        assert_eq!(&focus[56..62], &hex("80 3e 01 14 86 05")[..]); // 16 kHz 0 dB keeps flag 1
        let smiley = pkt_eq(&preset_bands(&EQ_PRESETS[3].1)).unwrap();
        assert_eq!(&smiley[32..38], &hex("e8 03 01 0c 86 05")[..]); // 1 kHz -4 dB
        assert_eq!(&smiley[56..62], &hex("80 3e 05 1c 86 05")[..]); // 16 kHz +4 dB
        for (n, g) in EQ_PRESETS {
            assert_eq!(preset_name(&preset_bands(&g)), Some(n));
        }
    }

    #[test]
    fn parses_settings_reply() {
        let s = parse_settings(&hex(REPLY)).unwrap();
        assert_eq!((s.mic, s.sidetone, s.limiter), (15, 4, false));
        assert_eq!(s.eq[0], EqBand { freq: 45, filter: 1, gain: 3.0, q: 900 });
        assert_eq!(s.eq[1], EqBand { freq: 80, filter: 1, gain: -1.5, q: 707 });
        assert_eq!(s.eq[9], EqBand { freq: 16000, filter: 1, gain: 0.0, q: 1414 });
        assert_eq!(preset_name(&s.eq), None);
        // the EQ bytes round-trip into a write frame unchanged
        assert_eq!(&pkt_eq(&s.eq).unwrap()[2..62], &hex(REPLY)[1..61]);
        let mut on = hex(REPLY);
        on[63] = 1;
        assert!(parse_settings(&on).unwrap().limiter);
    }

    #[test]
    fn rejects_bad_replies() {
        let r = hex(REPLY);
        assert!(parse_settings(&r[..63]).is_none());
        let mut b0 = r.clone();
        b0[0] = 0xb0;
        assert!(parse_settings(&b0).is_none());
        let mut st = r.clone();
        st[62] = 11;
        assert!(parse_settings(&st).is_none());
        let mut mic = r;
        mic[61] = 16;
        assert!(parse_settings(&mic).is_none());
    }

    /// Live round trip on a real, powered-on Nova 5 / 5X: `cargo test --release -- --ignored live_nova5 --nocapture`.
    /// Readable settings are changed, read back and restored; the mute LED and auto power-off (write-only) are set to
    /// another value and then to the restore values below.
    #[test]
    #[ignore]
    fn live_nova5_roundtrip() {
        const LED_RESTORE: u8 = 3;
        const TIMER_RESTORE: u8 = 30;
        let dev = nova5_open().unwrap().expect("no Nova 5 / 5X dongle");
        let st = dev.status().expect("no status reply");
        println!("{} battery {:?} online {:?}", dev.name, st.battery, st.online);
        assert_eq!(st.online, Some(true), "headset must be on");
        let pause = || std::thread::sleep(std::time::Duration::from_millis(150));
        let orig = dev.read_settings().unwrap();
        println!("before: sidetone {} mic {} limiter {} eq {:?}", orig.sidetone, orig.mic, orig.limiter, orig.eq.map(|b| (b.freq, b.gain)));

        // Checks run under catch_unwind so a failed assertion still restores every setting below.
        let checks = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let side = if orig.sidetone == 5 { 6 } else { 5 };
        dev.set_sidetone(side).unwrap();
        pause();
        let got = dev.read_settings().unwrap().sidetone;
        println!("sidetone: {} -> wrote {side} -> read {got}", orig.sidetone);
        assert_eq!(got, side);

        let mic = if orig.mic == 10 { 11 } else { 10 };
        dev.set_mic(mic).unwrap();
        pause();
        let got = dev.read_settings().unwrap().mic;
        println!("mic: {} -> wrote {mic} -> read {got}", orig.mic);
        assert_eq!(got, mic);

        dev.set_limiter(!orig.limiter).unwrap();
        pause();
        let got = dev.read_settings().unwrap().limiter;
        println!("limiter: {} -> wrote {} -> read {got}", orig.limiter, !orig.limiter);
        assert_eq!(got, !orig.limiter);

        let mut eq = orig.eq;
        eq[4].gain = if eq[4].gain == 2.5 { 3.0 } else { 2.5 };
        dev.set_eq(&eq).unwrap();
        pause();
        let got = dev.read_settings().unwrap().eq;
        println!("eq band 5: {} -> wrote {} -> read {}", orig.eq[4].gain, eq[4].gain, got[4].gain);
        assert_eq!(got, eq);
        let bass = preset_bands(&EQ_PRESETS[1].1);
        dev.set_eq(&bass).unwrap();
        pause();
        let got = dev.read_settings().unwrap().eq;
        println!("eq preset Bass -> read back {:?}", preset_name(&got));
        assert_eq!(got, bass);

        dev.set_led(1).unwrap();
        dev.set_timer(15).unwrap();
        println!("led: wrote 1, timer: wrote 15 (write-only, no read-back)");
        }));

        dev.set_sidetone(orig.sidetone).unwrap();
        dev.set_mic(orig.mic).unwrap();
        dev.set_limiter(orig.limiter).unwrap();
        dev.set_eq(&orig.eq).unwrap();
        dev.set_led(LED_RESTORE).unwrap();
        dev.set_timer(TIMER_RESTORE).unwrap();
        pause();
        let fin = dev.read_settings().unwrap();
        println!("restored: sidetone {} mic {} limiter {} eq {:?}; led {LED_RESTORE} timer {TIMER_RESTORE}", fin.sidetone, fin.mic, fin.limiter, fin.eq.map(|b| (b.freq, b.gain)));
        assert_eq!(fin, orig);
        if let Err(e) = checks {
            std::panic::resume_unwind(e);
        }
    }
}
