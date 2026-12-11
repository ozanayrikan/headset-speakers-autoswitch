//! Headset Autoswitch's own sound processing for the virtual output (vout.rs): no Sonar, no Equalizer APO, no driver.
//! Headphones: every input channel becomes a virtual speaker around the head, convolved with measured head-related impulse
//! responses (MIT KEMAR), plus a small room (feedback-delay reverb) for distance and immersion.
//! Speakers: room correction EQ, a dialogue lift on the centre / stereo mid and an optional wide room (immersion, distance).
//! Both: bass / voice EQ, the sink's volume, and a peak limiter so nothing clips.

#[derive(Clone, Copy, Debug)]
pub struct Biquad { b0: f32, b1: f32, b2: f32, a1: f32, a2: f32, z1: f32, z2: f32 }

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        let n = |x: f64| (x / a[0]) as f32;
        Biquad { b0: n(b[0]), b1: n(b[1]), b2: n(b[2]), a1: n(a[1]), a2: n(a[2]), z1: 0.0, z2: 0.0 }
    }
    /// RBJ cookbook filters. `kind`: "peak", "lowShelf", "highShelf", "highPass", "lowPass".
    pub fn design(kind: &str, rate: f64, freq: f64, gain_db: f64, q: f64) -> Self {
        let w = 2.0 * std::f64::consts::PI * freq.clamp(10.0, rate * 0.45) / rate;
        let (s, c) = (w.sin(), w.cos());
        let alpha = s / (2.0 * q.max(0.1));
        let a = 10f64.powf(gain_db / 40.0);
        match kind {
            "highPass" => Self::new([(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0], [1.0 + alpha, -2.0 * c, 1.0 - alpha]),
            "lowPass" => Self::new([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + alpha, -2.0 * c, 1.0 - alpha]),
            "lowShelf" | "highShelf" => {
                let sa = 2.0 * a.sqrt() * alpha;
                let sg = if kind == "lowShelf" { 1.0 } else { -1.0 };
                Self::new(
                    [a * ((a + 1.0) - sg * (a - 1.0) * c + sa), sg * 2.0 * a * ((a - 1.0) - sg * (a + 1.0) * c), a * ((a + 1.0) - sg * (a - 1.0) * c - sa)],
                    [(a + 1.0) + sg * (a - 1.0) * c + sa, -sg * 2.0 * ((a - 1.0) + sg * (a + 1.0) * c), (a + 1.0) + sg * (a - 1.0) * c - sa],
                )
            }
            _ => Self::new([1.0 + alpha * a, -2.0 * c, 1.0 - alpha * a], [1.0 + alpha / a, -2.0 * c, 1.0 - alpha / a]),
        }
    }
    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// A stereo EQ chain.
#[derive(Clone, Default)]
pub struct Eq { l: Vec<Biquad>, r: Vec<Biquad> }
impl Eq {
    pub fn new(rate: f64, bands: &[(&str, f64, f64, f64)]) -> Self {
        let v: Vec<Biquad> = bands.iter().filter(|b| b.0 == "highPass" || b.2.abs() > 0.01).map(|b| Biquad::design(b.0, rate, b.1, b.2, b.3)).collect();
        Eq { l: v.clone(), r: v }
    }
    /// Same filters with new settings; the filter memory is kept so there is no click.
    fn retune(&mut self, rate: f64, bands: &[(&str, f64, f64, f64)]) {
        let new = Eq::new(rate, bands);
        if new.l.len() != self.l.len() {
            *self = new;
            return;
        }
        for (old, n) in self.l.iter_mut().chain(self.r.iter_mut()).zip(new.l.iter().chain(new.r.iter())) {
            let (z1, z2) = (old.z1, old.z2);
            *old = *n;
            old.z1 = z1;
            old.z2 = z2;
        }
    }
    #[inline]
    fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (mut l, mut r) = (l, r);
        for f in &mut self.l { l = f.run(l); }
        for f in &mut self.r { r = f.run(r); }
        (l, r)
    }
}

struct Delay { buf: Vec<f32>, pos: usize }
impl Delay {
    fn new(n: usize) -> Self { Delay { buf: vec![0.0; n.max(1)], pos: 0 } }
    #[inline]
    fn tap(&self, d: usize) -> f32 { let n = self.buf.len(); self.buf[(self.pos + n - d.min(n - 1)) % n] }
    #[inline]
    fn push(&mut self, x: f32) { self.pos = (self.pos + 1) % self.buf.len(); self.buf[self.pos] = x; }
}

/// Measured head-related impulse responses (MIT KEMAR, Gardner & Martin 1994; diffuse-field equalised, 48 kHz):
/// 37 azimuths 0..180 degrees in 5 degree steps x [left ear, right ear] x 256 taps. Built by tools/hrir/build_hrir.py.
const HRIR_BIN: &[u8] = include_bytes!("../assets/hrir/kemar48.bin");
pub const HRIR_TAPS: usize = 256;

/// (left ear, right ear) responses for a source at `az` degrees (negative = left), resampled to `rate`, reversed for dot products.
fn hrir(az: f32, rate: f64) -> (Vec<f32>, Vec<f32>) {
    let idx = ((az.abs().min(180.0) / 5.0).round() as usize).min(36);
    let at = |ear: usize, i: usize| {
        let o = ((idx * 2 + ear) * HRIR_TAPS + i) * 4;
        f32::from_le_bytes([HRIR_BIN[o], HRIR_BIN[o + 1], HRIR_BIN[o + 2], HRIR_BIN[o + 3]])
    };
    // Other sample rates: linear interpolation of the response (fine for 44.1 / 96 kHz devices), gain kept.
    let k = 48000.0 / rate;
    let n = ((HRIR_TAPS as f64) / k).ceil() as usize;
    let ear = |e: usize| -> Vec<f32> {
        let mut v: Vec<f32> = (0..n).map(|j| {
            let t = j as f64 * k;
            let i = t as usize;
            if i + 1 >= HRIR_TAPS { return 0.0; }
            let f = (t - i as f64) as f32;
            (at(e, i) * (1.0 - f) + at(e, i + 1) * f) * k as f32
        }).collect();
        v.reverse();
        v
    };
    let (near_l, near_r) = (ear(0), ear(1)); // file: source on the right
    if az < 0.0 { (near_r, near_l) } else { (near_l, near_r) }
}

/// One input channel as a virtual speaker: its recent samples convolved with the two ear responses.
struct Virt { hl: Vec<f32>, hr: Vec<f32>, hist: Vec<f32>, pos: usize, lfe: bool, lp: [Biquad; 2] }
impl Virt {
    fn new(az: f32, rate: f64, lfe: bool) -> Self {
        let (hl, hr) = hrir(az, rate);
        let n = hl.len();
        // LFE: 120 Hz, 24 dB/octave, into both ears at -3 dB (as measured on Sonar).
        let lp = [Biquad::design("lowPass", rate, 120.0, 0.0, 0.707), Biquad::design("lowPass", rate, 120.0, 0.0, 0.707)];
        Virt { hl, hr, hist: vec![0.0; n * 2], pos: 0, lfe, lp }
    }
    #[inline]
    fn run(&mut self, x: f32) -> (f32, f32) {
        if self.lfe {
            let a = self.lp[0].run(x);
            let y = self.lp[1].run(a) * std::f32::consts::FRAC_1_SQRT_2;
            return (y, y);
        }
        let n = self.hl.len();
        // Every sample is written twice, so the last n samples are always one contiguous slice.
        self.hist[self.pos] = x;
        self.hist[self.pos + n] = x;
        self.pos = (self.pos + 1) % n;
        let w = &self.hist[self.pos..self.pos + n];
        let (mut l, mut r) = (0f32, 0f32);
        for i in 0..n {
            l += w[i] * self.hl[i];
            r += w[i] * self.hr[i];
        }
        (l, r)
    }
}

/// Azimuth in degrees (negative = left) of each channel in WAVEFORMATEXTENSIBLE order for the common layouts.
fn azimuths(ch: usize) -> Vec<f32> {
    match ch {
        1 => vec![0.0],
        2 => vec![-30.0, 30.0],
        4 => vec![-30.0, 30.0, -135.0, 135.0],
        6 => vec![-30.0, 30.0, 0.0, 0.0, -110.0, 110.0],                    // 5.1: FL FR C LFE (B/S)L (B/S)R
        8 => vec![-30.0, 30.0, 0.0, 0.0, -150.0, 150.0, -90.0, 90.0],        // 7.1: FL FR C LFE BL BR SL SR
        n => (0..n).map(|i| if i % 2 == 0 { -30.0 } else { 30.0 }).collect(),
    }
}

/// Small stereo room: 4-line feedback delay network with damping, fed after a pre-delay.
struct Room { lines: Vec<Delay>, len: Vec<usize>, damp: Vec<f32>, g: f32, d: f32, pre: Delay, pre_n: usize, gin: f32, ap: Vec<Delay>, ap_len: Vec<usize>, er: Delay, er2: Delay, er_l: Vec<(usize, f32)>, er_r: Vec<(usize, f32)> }
/// Early reflections: a dense set of taps from ~1 ms on, decaying, different for each ear. They fill the gap between the direct
/// sound and the reverb tail (measured on Sonar: the room starts right after the direct sound), which is what keeps it from
/// sounding like a tunnel.
fn early_taps(rate: f64, seed: u32) -> Vec<(usize, f32)> {
    let mut x = seed;
    let mut rnd = || { x = x.wrapping_mul(1664525).wrapping_add(1013904223); (x >> 8) as f32 / (1u32 << 24) as f32 };
    (0..18).map(|k| {
        let t = 0.8 + k as f32 * 0.8 + rnd() * 0.6; // ms: within ~15 ms, the rest is the late reverb's job
        let g = (-t / 6.0).exp() * if rnd() < 0.5 { -1.0 } else { 1.0 };
        ((t * rate as f32 / 1000.0) as usize, g * 1.05)
    }).collect()
}
/// Input diffusers (Schroeder all-pass, ~3-8 ms): smear each sound into a dense wash before it reaches the feedback lines, so the
/// room sounds like a room instead of a metallic tube of repeats.
const AP_MS: [f32; 4] = [3.0, 4.4, 6.3, 7.9];
const AP_G: f32 = 0.62;
fn diffusers(rate: f64) -> (Vec<Delay>, Vec<usize>) {
    let n: Vec<usize> = AP_MS.iter().map(|m| (m * rate as f32 / 1000.0) as usize).collect();
    (n.iter().map(|k| Delay::new(k + 1)).collect(), n)
}
impl Room {
    fn new(rate: f64, size: f32, rt60: f32, predelay_ms: f32) -> Self {
        let base = [1031.0, 1327.0, 1523.0, 1871.0];
        let len: Vec<usize> = base.iter().map(|b| (b * size * rate as f32 / 48000.0) as usize).collect();
        let avg = len.iter().sum::<usize>() as f32 / 4.0 / rate as f32;
        Room {
            lines: len.iter().map(|n| Delay::new(n + 1)).collect(), len,
            damp: vec![0.0; 4], g: 10f32.powf(-3.0 * avg / rt60.max(0.1)), d: 0.55,
            pre_n: (predelay_ms * rate as f32 / 1000.0) as usize, pre: Delay::new((0.1 * rate) as usize),
            gin: 1.0, ap: diffusers(rate).0, ap_len: diffusers(rate).1,
            er: Delay::new((0.05 * rate) as usize), er2: Delay::new((0.05 * rate) as usize), er_l: early_taps(rate, 11), er_r: early_taps(rate, 29),
        }
        .calibrated()
    }
    /// New decay / pre-delay without clearing the room (no gap in the reverb tail).
    fn retune(&mut self, rate: f64, rt60: f32, predelay_ms: f32) {
        let avg = self.len.iter().sum::<usize>() as f32 / 4.0 / rate as f32;
        self.g = 10f32.powf(-3.0 * avg / rt60.max(0.1));
        self.pre_n = ((predelay_ms * rate as f32 / 1000.0) as usize).min(self.pre.buf.len() - 1);
        let mut probe = Room { lines: vec![], len: vec![], damp: vec![], g: self.g, d: self.d, pre: Delay::new(1), pre_n: 0, gin: 1.0, ap: self.ap_len.iter().map(|k| Delay::new(k + 1)).collect(), ap_len: self.ap_len.clone(), er: Delay::new(self.er.buf.len()), er2: Delay::new(self.er.buf.len()), er_l: self.er_l.clone(), er_r: self.er_r.clone() };
        probe.len = self.len.clone();
        probe.lines = self.len.iter().map(|n| Delay::new(n + 1)).collect();
        probe.damp = vec![0.0; 4];
        probe.pre = Delay::new(self.pre.buf.len());
        probe.pre_n = self.pre_n;
        self.gin = probe.calibrated().gin;
    }
    /// Scale the input so broadband (noise) energy comes out at the level it went in, whatever the room size / decay.
    /// The result only depends on the room's shape, so it is measured once per shape: mode changes happen in the audio thread,
    /// and a second of test noise there would cost a glitch.
    fn calibrated(mut self) -> Self {
        type Key = (Vec<usize>, Vec<usize>, u32, u32, usize);
        static CACHE: std::sync::Mutex<Vec<(Key, f32)>> = std::sync::Mutex::new(Vec::new());
        let key: Key = (self.len.clone(), self.ap_len.clone(), self.g.to_bits(), self.d.to_bits(), self.pre_n);
        if let Some((_, g)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key) {
            self.gin = *g;
            return self;
        }
        self.gin = self.measure_gin();
        let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if c.len() > 32 { c.remove(0); }
        c.push((key, self.gin));
        self
    }
    fn measure_gin(&self) -> f32 {
        let mut probe = Room { lines: self.len.iter().map(|n| Delay::new(n + 1)).collect(), len: self.len.clone(), damp: vec![0.0; 4], g: self.g, d: self.d, pre: Delay::new(self.pre.buf.len()), pre_n: self.pre_n, gin: 1.0, ap: self.ap_len.iter().map(|k| Delay::new(k + 1)).collect(), ap_len: self.ap_len.clone(), er: Delay::new(self.er.buf.len()), er2: Delay::new(self.er.buf.len()), er_l: self.er_l.clone(), er_r: self.er_r.clone() };
        let (mut seed, mut ein, mut eout) = (12345u32, 0f64, 0f64);
        for i in 0..48000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let x = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
            let (_, _, l, r) = probe.run(x, 0.0, 0.0);
            if i > 24000 { ein += (x * x) as f64; eout += ((l * l + r * r) / 2.0) as f64; }
        }
        (ein / eout.max(1e-12)).sqrt() as f32
    }
    #[inline]
    /// `x`: mono feed for the late reverb; `xl` / `xr`: what each ear hears, for that ear's early reflections (so they keep the
    /// direction). Returns (early left, early right, late left, late right).
    fn run(&mut self, x: f32, xl: f32, xr: f32) -> (f32, f32, f32, f32) {
        self.er.push(xl);
        self.er2.push(xr);
        let (mut el, mut erv) = (0f32, 0f32);
        for &(d, g) in &self.er_l { el += self.er.tap(d) * g; }
        for &(d, g) in &self.er_r { erv += self.er2.tap(d) * g; }
        self.pre.push(x * self.gin);
        let mut inp = self.pre.tap(self.pre_n);
        for i in 0..self.ap.len() {
            let d = self.ap[i].tap(self.ap_len[i]);
            let v = inp + AP_G * d;
            self.ap[i].push(v);
            inp = d - AP_G * v;
        }
        let o = [self.lines[0].tap(self.len[0]), self.lines[1].tap(self.len[1]), self.lines[2].tap(self.len[2]), self.lines[3].tap(self.len[3])];
        // Householder mix keeps the energy and spreads every line into all the others.
        let s = (o[0] + o[1] + o[2] + o[3]) * 0.5;
        for i in 0..4 {
            let v = (o[i] - s) * self.g;
            self.damp[i] += (v - self.damp[i]) * (1.0 - self.d);
            self.lines[i].push(inp + self.damp[i]);
        }
        // Left and right are two orthogonal (Hadamard) mixes of the four lines, so the two ears get independent, equally loud
        // reverb: a wide room, as in Sonar (which convolves the room with separate left / right filters; measured IACC ~0.13).
        (el, erv, 0.7 * (o[0] - o[1] + o[2] - o[3]), 0.7 * (o[0] + o[1] - o[2] - o[3]))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    /// Pass-through (volume and limiter only).
    Off,
    /// Virtual speakers + room. `distance` / `immersion` 0..1 like Sonar's sliders; `bass_db` / `voice_db` EQ (0 = leave to the headset).
    Headphones { distance: f32, immersion: f32, bass_db: f32, voice_db: f32 },
    /// Room correction rows (type, Hz, dB, Q), a dialogue lift in dB (centre channel / stereo mid only), the right channel's offset,
    /// and a wide room on top of the real one: `immersion` 0..1 = how much of it, `distance` 0..1 = its share against the direct sound.
    Speakers { peq: Vec<(String, f64, f64, f64)>, voice_db: f32, right_db: f32, distance: f32, immersion: f32 },
}

/// Sonar's two sliders, as measured (GG's own config + sweeps through Sonar at two settings):
///  - Distance = gain of the virtual speakers, +12 dB (0 %, near) .. 0 dB (100 %, far). The early reflections belong to the speakers,
///    so they rise and fall with them, and the overall level really changes (Sonar: +7 dB from 80 % to 20 %).
///  - Immersion = level of the late reverb only, -12 dB (0 %, "Performance") .. 0 dB (100 %). Its decay (~0.3 s) does not change.
/// Returns (speaker gain, late reverb gain, decay seconds, pre-delay ms), at Sonar's levels.
fn room_mix(distance: f32, immersion: f32) -> (f32, f32, f32, f32) {
    let (d, im) = (distance.clamp(0.0, 1.0), immersion.clamp(0.0, 1.0));
    let speakers = 10f32.powf(((1.0 - d) * 12.0 - REF_SPEAKERS_DB) / 20.0);
    let late = LATE_LEVEL * 10f32.powf((-12.0 + 12.0 * im) / 20.0);
    (speakers, late, 0.33, 0.0)
}
/// Speakers: the real room is already there, so the added one is bigger and longer (a hall around the living room).
/// Immersion = how much room; Distance = the room against the direct sound, +12 dB from near to far. The overall level stays the
/// same (cinema mode on speakers must not sound quieter than off): the direct sound gives up what the room adds. Immersion 0 = no
/// room and the sound untouched, whatever the Distance. Returns (direct gain, room gain).
fn speaker_mix(distance: f32, immersion: f32) -> (f32, f32) {
    let (d, im) = (distance.clamp(0.0, 1.0), immersion.clamp(0.0, 1.0));
    let w = SPK_ROOM_LEVEL * im * 10f32.powf(12.0 * d / 20.0);
    let direct = 1.0 / (1.0 + w * w * SPK_ROOM_ENERGY).sqrt();
    (direct, w * direct)
}
/// Energy of the room's output (late + early reflections) against its input, for a correlated (centred) sound.
const SPK_ROOM_ENERGY: f32 = 1.0;
const SPK_ROOM_LEVEL: f32 = 0.35;
const SPK_ROOM_SIZE: f32 = 1.0;
const SPK_RT60: f32 = 0.8;
const SPK_PREDELAY_MS: f32 = 12.0;

/// The 128-tap KEMAR responses are short of deep bass; this shelf brings the low end in line with Sonar's measured response.
const LF_LIFT: f64 = 3.0;
/// Speaker gain offset (dB), measured against Sonar with both volumes at 100 %: Headset Autoswitch plays as loud as Sonar at every Distance.
const REF_SPEAKERS_DB: f32 = -2.1;
/// Early reflections and late reverb levels, matched to Sonar's measured room.
const EARLY_LEVEL: f32 = 0.15;
const LATE_LEVEL: f32 = 0.42;

/// Optional stereo -> 7.1 upmix (off: Sonar places stereo on its two front virtual speakers plus the room, and so does Headset Autoswitch).
/// Stereo -> 7.1 for the virtual speakers, so stereo films / games / music fill the room on stereo headphones too. Most apps play
/// stereo even into a 7.1 device (Windows leaves the other six channels silent), so the upmix also engages whenever the centre and
/// surround channels have been silent for a moment, and fades out as soon as real 7.1 content arrives.
/// Centre: part of what both sides share (dialogue). Sides / backs: each side's own signal, delayed and darkened, like the first
/// reflections of a room, so left stays left and the image is wrapped around the head instead of sitting between the ears.
struct Upmix { side_l: Delay, side_r: Delay, lp: [f32; 4], k: f32, d_side: usize, d_back: usize, act: f32, decay: f32, u: f32, pub enabled: bool }
impl Upmix {
    fn new(rate: f64) -> Self {
        Upmix {
            side_l: Delay::new((0.05 * rate) as usize), side_r: Delay::new((0.05 * rate) as usize), lp: [0.0; 4],
            k: 1.0 - (-2.0 * std::f32::consts::PI * 6000.0 / rate as f32).exp(),
            d_side: (0.008 * rate) as usize, d_back: (0.016 * rate) as usize,
            act: 0.0, decay: (-1.0 / (0.6 * rate)).exp() as f32, u: 0.0, enabled: false,
        }
    }
    /// Any input layout -> FL FR C LFE BL BR SL SR.
    #[inline]
    fn run(&mut self, x: &[f32]) -> [f32; 8] {
        let mut y = [0f32; 8];
        match x.len() {
            1 => { y[0] = x[0]; y[1] = x[0]; }
            2 => { y[0] = x[0]; y[1] = x[1]; }
            6 => { y[..4].copy_from_slice(&x[..4]); y[6] = x[4]; y[7] = x[5]; }
            n if n >= 8 => y.copy_from_slice(&x[..8]),
            _ => { y[0] = x[0]; y[1] = x[1.min(x.len() - 1)]; }
        }
        // Is there real multichannel content? (peak of centre + surrounds, held ~0.6 s)
        let e = y[2].abs().max(y[4].abs()).max(y[5].abs()).max(y[6].abs()).max(y[7].abs());
        self.act = if e > self.act { e } else { self.act * self.decay };
        let target = if self.act > 1e-4 || !self.enabled { 0.0 } else { 1.0 };
        self.u += (target - self.u) * 0.0005;
        let (l, r) = (y[0], y[1]);
        self.side_l.push(l);
        self.side_r.push(r);
        // Each surround is two smeared taps, not one clean echo (a single strong repeat reads as a tunnel).
        let (ds, db) = (self.d_side, self.d_back);
        let taps = [
            0.5 * (self.side_l.tap(ds) - self.side_l.tap(ds * 3 / 2)), 0.5 * (self.side_r.tap(ds) - self.side_r.tap(ds * 3 / 2)),
            0.5 * (self.side_l.tap(db) + self.side_l.tap(db * 4 / 3)), 0.5 * (self.side_r.tap(db) + self.side_r.tap(db * 4 / 3)),
        ];
        for i in 0..4 {
            self.lp[i] += (taps[i] - self.lp[i]) * self.k;
        }
        if self.u > 0.001 {
            let u = self.u;
            y[2] += u * 0.3 * (l + r);
            y[6] += u * 0.3 * self.lp[0];
            y[7] += u * 0.3 * self.lp[1];
            y[4] += u * 0.2 * self.lp[2];
            y[5] += u * 0.2 * self.lp[3];
        }
        y
    }
}

/// Room correction rows for the EQ (anything that is not a high-pass is a peaking filter).
fn speaker_rows(peq: &[(String, f64, f64, f64)]) -> Vec<(&str, f64, f64, f64)> {
    peq.iter().map(|(t, f, g, q)| (if t == "highPass" { "highPass" } else { "peak" }, *f, *g, *q)).collect()
}

/// Plain stereo from any layout (ITU-style fold-down): centre and surrounds at -3 dB into both sides, LFE left out, then scaled so a
/// full mix does not clip. Stereo passes unchanged.
#[inline]
fn downmix(x: &[f32]) -> (f32, f32) {
    const C: f32 = std::f32::consts::FRAC_1_SQRT_2;
    match x.len() {
        1 => (x[0], x[0]),
        2 => (x[0], x[1]),
        6 => ((x[0] + C * x[2] + C * x[4]) * 0.6, (x[1] + C * x[2] + C * x[5]) * 0.6),
        8 => ((x[0] + C * x[2] + C * x[4] + C * x[6]) * 0.5, (x[1] + C * x[2] + C * x[5] + C * x[7]) * 0.5),
        _ => (x[0], x[1]),
    }
}

#[allow(dead_code)]
pub struct Processor {
    pub channels: usize,
    rate: f64,
    mode: Mode,
    virt: Vec<Virt>,
    up: Upmix,
    /// Dialogue lift: centre-channel gain for 5.1 / 7.1, a speech-band lift of the shared (mid) part for stereo.
    dlg: f32,
    dlg_t: f32,
    mid_eq: Biquad,
    vgain: f32,
    /// Right channel gain on speakers (room balance), 1 = unchanged.
    right: f32,
    room: Option<Room>,
    wet: f32,
    direct: f32,
    wet_t: f32,
    direct_t: f32,
    eq: Eq,
    /// Speakers: the input in its own layout with the dialogue lift applied (reused, no allocation per frame).
    buf: Vec<f32>,
    gain: f32,
    target_gain: f32,
    env: f32,
    release: f32,
}

impl Processor {
    pub fn new(channels: usize, rate: f64, mode: Mode) -> Self {
        let mut p = Processor { channels, rate, mode: Mode::Off, virt: vec![], up: Upmix::new(rate), dlg: 1.0, dlg_t: 1.0, mid_eq: Biquad::design("peak", rate, 1800.0, 0.0, 0.8), vgain: 1.0, right: 1.0, room: None, wet: 0.0, direct: 1.0, wet_t: 0.0, direct_t: 1.0, eq: Eq::default(), buf: Vec::with_capacity(channels), gain: 1.0, target_gain: 1.0, env: 1.0, release: (-1.0 / (0.15 * rate)).exp() as f32 };
        p.set_mode(mode);
        p
    }

    pub fn mode(&self) -> &Mode { &self.mode }

    pub fn set_mode(&mut self, mode: Mode) {
        if mode == self.mode && !self.virt.is_empty() == matches!(mode, Mode::Headphones { .. }) {
            return;
        }
        // Headphones -> headphones with other values (cinema levels, sliders): keep the virtual speakers and the room running and
        // only move the targets, which are reached gradually, so the change is smooth instead of a restart.
        if let (Mode::Headphones { .. }, Mode::Headphones { distance, immersion, bass_db, voice_db }) = (&self.mode, &mode) {
            if !self.virt.is_empty() {
                let (direct, wet, rt60, pre) = room_mix(*distance, *immersion);
                if let Some(room) = &mut self.room { room.retune(self.rate, rt60, pre); }
                self.wet_t = wet;
                self.direct_t = direct;
                let rows = [("lowShelf", 90.0, LF_LIFT + *bass_db as f64, 0.7)];
                self.set_dialogue(2.0 * voice_db);
                self.eq.retune(self.rate, &rows);
                self.mode = mode;
                return;
            }
        }
        // Speakers -> speakers (levels, sliders): same, the room keeps ringing and only the targets move.
        if let (Mode::Speakers { .. }, Mode::Speakers { peq, voice_db, right_db, distance, immersion }) = (&self.mode, &mode) {
            if self.room.is_some() {
                self.right = 10f32.powf(right_db.min(0.0) / 20.0);
                self.eq.retune(self.rate, &speaker_rows(peq));
                self.set_dialogue(*voice_db);
                (self.direct_t, self.wet_t) = speaker_mix(*distance, *immersion);
                self.mode = mode;
                return;
            }
        }
        let rate = self.rate;
        self.virt.clear();
        self.right = 1.0;
        self.room = None;
        self.eq = Eq::default();
        match &mode {
            Mode::Off => {}
            Mode::Headphones { distance, immersion, bass_db, voice_db } => {
                // Always a 7.1 speaker layout: real 7.1 plays as is, anything else is upmixed into it (Upmix).
                for (i, az) in azimuths(8).into_iter().enumerate() {
                    let mut v = Virt::new(az, rate, i == 3);
                    if i == 4 || i == 5 {
                        // Back speakers sit further away in Sonar's layout (measured ~6 dB below the front / sides).
                        for x in v.hl.iter_mut().chain(v.hr.iter_mut()) { *x *= 0.5; }
                    }
                    self.virt.push(v);
                }
                // Each virtual speaker keeps its channel's loudness (the HRTFs are normalised to that); Sonar measures ~-1 dB.
                self.vgain = 1.0;
                let (direct, wet, rt60, pre) = room_mix(*distance, *immersion);
                self.room = Some(Room::new(rate, 0.3, rt60, pre));
                self.wet_t = wet;
                self.direct_t = direct;
                self.wet = self.wet_t;
                self.direct = self.direct_t;
                let rows = [("lowShelf", 90.0, LF_LIFT + *bass_db as f64, 0.7)];
                self.set_dialogue(2.0 * voice_db);
                self.eq = Eq::new(rate, &rows);
            }
            Mode::Speakers { peq, voice_db, right_db, distance, immersion } => {
                self.right = 10f32.powf(right_db.min(0.0) / 20.0);
                self.eq = Eq::new(rate, &speaker_rows(peq));
                self.set_dialogue(*voice_db);
                self.room = Some(Room::new(rate, SPK_ROOM_SIZE, SPK_RT60, SPK_PREDELAY_MS));
                (self.direct_t, self.wet_t) = speaker_mix(*distance, *immersion);
                (self.direct, self.wet) = (self.direct_t, self.wet_t);
            }
        }
        self.mode = mode;
    }

    /// Dialogue lift in dB: centre-channel gain for real 5.1 / 7.1, a speech-band peak on the stereo mid otherwise.
    fn set_dialogue(&mut self, db: f32) {
        self.dlg_t = 10f32.powf(db / 20.0);
        self.mid_eq = Biquad::design("peak", self.rate, 1800.0, db as f64, 0.8);
    }

    /// Lift only the dialogue in `y` (any layout with the centre at index 2): films put it on the centre channel; in stereo it is
    /// the part both sides share. Music and effects stay where they are. `multi`: real multichannel content is playing.
    #[inline]
    fn dialogue(&mut self, y: &mut [f32], multi: bool) {
        self.dlg += (self.dlg_t - self.dlg) * 0.0005;
        if multi && y.len() >= 6 {
            y[2] *= self.dlg;
        } else if y.len() >= 2 {
            let (m, sd) = ((y[0] + y[1]) * 0.5, (y[0] - y[1]) * 0.5);
            let m2 = self.mid_eq.run(m);
            y[0] = m2 + sd;
            y[1] = m2 - sd;
        }
    }

    /// Linear volume to apply (the sink's own volume slider, mute = 0); smoothed to avoid clicks.
    pub fn set_volume(&mut self, v: f32) { self.target_gain = v.clamp(0.0, 1.0); }

    /// One input frame (`channels` samples) -> one stereo frame.
    #[inline]
    pub fn frame(&mut self, x: &[f32]) -> (f32, f32) {
        let (mut l, mut r) = if matches!(self.mode, Mode::Speakers { .. }) {
            // Real multichannel content? (the upmixer only tracks it here; it adds nothing on speakers)
            self.up.run(x);
            let multi = self.up.act > 1e-4;
            let mut buf = std::mem::take(&mut self.buf);
            buf.clear();
            buf.extend_from_slice(x);
            self.dialogue(&mut buf, multi);
            let (mut l, mut r) = downmix(&buf);
            self.buf = buf;
            if let Some(room) = &mut self.room {
                self.wet += (self.wet_t - self.wet) * 0.0005;
                self.direct += (self.direct_t - self.direct) * 0.0005;
                // Always running, also at Immersion 0, so turning it up later never replays an old, frozen tail.
                // The room hears the sound before the dialogue lift, so dialogue also stays drier.
                let (dl, dr) = downmix(x);
                let (el, er, ll, lr) = room.run((dl + dr) * 0.5, dl, dr);
                l = self.direct * l + self.wet * (EARLY_LEVEL * el + ll);
                r = self.direct * r + self.wet * (EARLY_LEVEL * er + lr);
            }
            (l, r * self.right)
        } else if self.virt.is_empty() {
            let (l, r) = downmix(x);
            (l, r * self.right)
        } else {
            let mut y = self.up.run(x);
            // The room is fed before the dialogue lift, so dialogue also stays drier.
            let dry = y;
            let multi = self.up.act > 1e-4;
            self.dialogue(&mut y, multi);
            let (mut l, mut r) = (0f32, 0f32);
            // The LFE stays out of the early reflections (it is the same in both ears; per-ear reflections would tilt it).
            let mut lfe = 0f32;
            for (i, (v, s)) in self.virt.iter_mut().zip(y.iter()).enumerate() {
                let (a, b) = v.run(*s);
                if i == 3 { lfe = a; continue; }
                l += a;
                r += b;
            }
            l *= self.vgain;
            r *= self.vgain;
            lfe *= self.vgain;
            if let Some(room) = &mut self.room {
                // The room hears every speaker at the same level (fed before the speakers' own gains), so the back speakers,
                // which are quieter, sound further away and more reverberant, as they do in Sonar.
                let mono = (dry[0] + dry[1] + dry[2] + dry[4] + dry[5] + dry[6] + dry[7]) * 0.5;
                let (el, er, ll, lr) = room.run(mono, l, r);
                self.wet += (self.wet_t - self.wet) * 0.0005;
                self.direct += (self.direct_t - self.direct) * 0.0005;
                // speakers (direct + early reflections) at the Distance gain; the late reverb on top at the Immersion level
                l = self.direct * (l + lfe + EARLY_LEVEL * el + self.wet * ll);
                r = self.direct * (r + lfe + EARLY_LEVEL * er + self.wet * lr);
            } else {
                l += lfe;
                r += lfe;
            }
            (l, r)
        };
        (l, r) = self.eq.run(l, r);
        self.gain += (self.target_gain - self.gain) * 0.001;
        l *= self.gain;
        r *= self.gain;
        // Peak limiter at -1 dBFS: instant attack, ~150 ms release.
        let peak = l.abs().max(r.abs());
        let want = if peak > 0.891 { 0.891 / peak } else { 1.0 };
        self.env = if want < self.env { want } else { want + (self.env - want) * self.release };
        (l * self.env, r * self.env)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(v: &[f32]) -> f32 { (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt() }

    #[test]
    fn off_mode_is_transparent() {
        let mut p = Processor::new(2, 48000.0, Mode::Off);
        for i in 0..48000 {
            let s = (i as f32 * 0.01).sin() * 0.5;
            let (l, r) = p.frame(&[s, -s]);
            if i > 10000 { assert!((l - s).abs() < 1e-3 && (r + s).abs() < 1e-3); }
        }
    }

    #[test]
    fn limiter_never_clips() {
        let mut p = Processor::new(2, 48000.0, Mode::Headphones { distance: 1.0, immersion: 1.0, bass_db: 6.0, voice_db: 3.0 });
        for i in 0..96000 {
            let s = if (i / 50) % 2 == 0 { 1.0 } else { -1.0 };
            let (l, r) = p.frame(&[s, s]);
            assert!(l.abs() <= 0.9 && r.abs() <= 0.9, "{l} {r}");
        }
    }

    #[test]
    fn left_channel_stays_mostly_left_and_reaches_the_right_ear_later() {
        let mut p = Processor::new(2, 48000.0, Mode::Headphones { distance: 0.0, immersion: 0.0, bass_db: 0.0, voice_db: 0.0 });
        let (mut ls, mut rs) = (vec![], vec![]);
        let mut first_r = None;
        for i in 0..4800 {
            let s = if i == 100 { 1.0 } else { 0.0 };
            let (l, r) = p.frame(&[s, 0.0]);
            if i < 400 && first_r.is_none() && r.abs() > 1e-3 { first_r = Some(i); }
            ls.push(l);
            rs.push(r);
        }
        assert!(rms(&ls) > rms(&rs) * 1.5);
        assert!(first_r.unwrap() > 100, "far ear must be delayed");
    }

    #[test]
    fn seven_one_runs_well_faster_than_real_time() {
        let mut p = Processor::new(8, 48000.0, Mode::Headphones { distance: 0.8, immersion: 0.9, bass_db: 2.0, voice_db: 2.0 });
        let x = [0.1f32; 8];
        let t = std::time::Instant::now();
        let mut acc = 0f32;
        for _ in 0..48000 { acc += p.frame(&x).0; }
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        eprintln!("1 s of 7.1 audio processed in {ms:.1} ms ({acc})");
        if !cfg!(debug_assertions) { assert!(ms < 250.0, "{ms} ms"); }
    }

    #[test]
    fn directions_of_seven_one() {
        let names = ["FL", "FR", "C", "LFE", "BL", "BR", "SL", "SR"];
        for k in 0..8 {
            let mut p = Processor::new(8, 48000.0, Mode::Headphones { distance: 0.8, immersion: 0.9, bass_db: 0.0, voice_db: 0.0 });
            let (mut l, mut r) = (vec![], vec![]);
            let mut seed = 99u32;
            for i in 0..48000 {
                let mut x = [0f32; 8];
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                x[k] = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.1;
                let o = p.frame(&x);
                if i > 4800 { l.push(o.0); r.push(o.1); }
            }
            let db = 20.0 * (rms(&l) / rms(&r)).log10();
            eprintln!("{:>3}: L-R {:+.1} dB", names[k], db);
            let want = [1.0, -1.0, 0.0, 0.0, 1.0, -1.0, 1.0, -1.0][k];
            if want == 0.0 { assert!(db.abs() < 1.0, "{} {db}", names[k]); } else { assert!(db * want > 3.0, "{} {db}", names[k]); }
        }
    }

    #[test]
    fn slider_changes_are_smooth() {
        let mk = |d, i| Mode::Headphones { distance: d, immersion: i, bass_db: 1.0, voice_db: 1.0 };
        let mut p = Processor::new(2, 48000.0, mk(0.7, 0.8));
        let mut prev = 0f32;
        let mut worst = 0f32;
        for i in 0..96000 {
            if i == 48000 { p.set_mode(mk(0.9, 1.0)); }
            let s = (i as f32 * 2.0 * std::f32::consts::PI * 220.0 / 48000.0).sin() * 0.2;
            let (l, _) = p.frame(&[s, s]);
            if i > 4800 { worst = worst.max((l - prev).abs()); }
            prev = l;
        }
        // A 220 Hz sine at this level moves at most ~0.01 per sample; a restart / click would jump far more.
        assert!(worst < 0.05, "jump {worst}");
    }

    #[test]
    fn plain_mode_keeps_centre_and_surrounds() {
        let mut p = Processor::new(8, 48000.0, Mode::Off);
        let mut last = (0.0, 0.0);
        for _ in 0..48000 { last = p.frame(&[0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0]); } // dialogue on the centre channel only
        assert!(last.0 > 0.1 && (last.0 - last.1).abs() < 1e-4, "{last:?}");
        for _ in 0..48000 { last = p.frame(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5]); } // side right
        assert!(last.1 > 0.1 && last.0.abs() < 1e-4, "{last:?}");
    }

    #[test]
    fn stereo_is_spread_around_the_head() {
        // A stereo source: the upmix must put sound on the side / back virtual speakers too, and keep left on the left.
        let mk = || { let mut p = Processor::new(2, 48000.0, Mode::Headphones { distance: 0.8, immersion: 0.0, bass_db: 0.0, voice_db: 0.0 }); p.up.enabled = true; p };
        let mut p = mk();
        let mut seed = 7u32;
        let (mut l, mut r) = (vec![], vec![]);
        for i in 0..48000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.2;
            let o = p.frame(&[n, 0.0]);
            if i > 9600 { l.push(o.0); r.push(o.1); }
        }
        assert!(20.0 * (rms(&l) / rms(&r)).log10() > 3.0, "left stays left");
        assert!(p.up.u > 0.9, "stereo input engages the upmix");
        let mut q = mk();
        let (mut side, mut centre) = (0f32, 0f32);
        for i in 0..48000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.2;
            let y = q.up.run(&[n, n * 0.5]);
            if i > 24000 { side += y[6].abs(); centre += y[2].abs(); }
        }
        assert!(side > 1.0 && centre > 1.0, "sides and centre are filled: {side} {centre}");
    }

    /// Measurement helper, not a check: plays the same 20 Hz..20 kHz sweep on each 7.1 channel in turn (2 s + 1.2 s gap) through
    /// cinema mode and writes the stereo output (f32 LE) to $AUTOSWITCH_SWEEP_OUT, so it can be compared with a recording of Sonar.
    #[test]
    #[ignore]
    fn export_sweep_response() {
        let Ok(path) = std::env::var("AUTOSWITCH_SWEEP_OUT") else { return };
        let d: f32 = std::env::var("AUTOSWITCH_D").ok().and_then(|v| v.parse().ok()).unwrap_or(0.8);
        let i: f32 = std::env::var("AUTOSWITCH_I").ok().and_then(|v| v.parse().ok()).unwrap_or(0.9);
        let mut p = Processor::new(8, 48000.0, Mode::Headphones { distance: d, immersion: i, bass_db: 0.0, voice_db: 0.0 });
        p.up.enabled = std::env::var("AUTOSWITCH_UPMIX").is_ok(); // a single-channel test signal would otherwise count as stereo
        let (f1, f2, secs, rate) = (20.0f64, 20000.0f64, 2.0f64, 48000.0f64);
        let k = (f2 / f1).ln();
        let n = (rate * secs) as usize;
        let fade = 480;
        let sweep: Vec<f32> = (0..n).map(|i| {
            let t = i as f64 / rate;
            let g = if i < fade { i as f64 / fade as f64 } else if i > n - fade { (n - i) as f64 / fade as f64 } else { 1.0 };
            ((2.0 * std::f64::consts::PI * f1 * secs / k * ((t * k / secs).exp() - 1.0)).sin() * g * 0.12) as f32
        }).collect();
        let mut out: Vec<u8> = Vec::new();
        for _ in 0..(0.5 * rate) as usize { let o = p.frame(&[0.0; 8]); out.extend(o.0.to_le_bytes()); out.extend(o.1.to_le_bytes()); }
        for ch in 0..8 {
            for j in 0..n + (1.2 * rate) as usize {
                let mut x = [0f32; 8];
                if j < n { x[ch] = sweep[j]; }
                let o = p.frame(&x);
                out.extend(o.0.to_le_bytes());
                out.extend(o.1.to_le_bytes());
            }
        }
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn dialogue_is_lifted_but_music_is_not() {
        let mk = || Processor::new(8, 48000.0, Mode::Headphones { distance: 0.8, immersion: 0.0, bass_db: 0.0, voice_db: 2.0 });
        let flat = || Processor::new(8, 48000.0, Mode::Headphones { distance: 0.8, immersion: 0.0, bass_db: 0.0, voice_db: 0.0 });
        let level = |p: &mut Processor, ch: &[usize]| {
            let mut e = 0f64;
            let mut seed = 5u32;
            for i in 0..48000 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.1;
                let mut x = [0f32; 8];
                for &c in ch { x[c] = n; }
                x[7] += 1e-3; // a little surround content: this is 7.1
                let o = p.frame(&x);
                if i > 24000 { e += (o.0 * o.0 + o.1 * o.1) as f64; }
            }
            10.0 * e.log10()
        };
        let centre = level(&mut mk(), &[2]) - level(&mut flat(), &[2]);
        let front = level(&mut mk(), &[0]) - level(&mut flat(), &[0]);
        assert!(centre > 3.0 && front.abs() < 0.5, "centre +{centre:.1} dB, front {front:+.1} dB");
        // stereo: a centred voice gets the lift, a wide (side-only) sound does not
        let st = |voice: f32, wide: bool| {
            let mut p = Processor::new(2, 48000.0, Mode::Headphones { distance: 0.8, immersion: 0.0, bass_db: 0.0, voice_db: voice });
            let mut e = 0f64;
            for i in 0..48000 {
                let s = (i as f32 * 2.0 * std::f32::consts::PI * 1800.0 / 48000.0).sin() * 0.1;
                let o = p.frame(&if wide { [s, -s] } else { [s, s] });
                if i > 24000 { e += (o.0 * o.0 + o.1 * o.1) as f64; }
            }
            10.0 * e.log10()
        };
        assert!(st(2.0, false) - st(0.0, false) > 3.0, "centred voice lifted");
        assert!((st(2.0, true) - st(0.0, true)).abs() < 0.5, "wide sound untouched");
    }

    #[test]
    fn mute_fades_to_silence() {
        let mut p = Processor::new(2, 48000.0, Mode::Off);
        p.set_volume(0.0);
        let mut last = 1.0;
        for _ in 0..48000 { last = p.frame(&[0.5, 0.5]).0; }
        assert!(last.abs() < 1e-4);
    }

    #[test]
    fn seven_one_input_is_folded_to_stereo() {
        let mut p = Processor::new(8, 48000.0, Mode::Headphones { distance: 0.8, immersion: 0.9, bass_db: 0.0, voice_db: 0.0 });
        let (mut l, mut r) = (0f32, 0f32);
        let mut seed = 3u32;
        for _ in 0..9600 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.3;
            let o = p.frame(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, n]); // side right only
            l += o.0.abs();
            r += o.1.abs();
        }
        assert!(r > l * 1.5, "side right must stay on the right ({l} vs {r})");
    }

    fn spk(voice: f32, distance: f32, immersion: f32) -> Mode {
        Mode::Speakers { peq: vec![], voice_db: voice, right_db: 0.0, distance, immersion }
    }

    #[test]
    fn speaker_dialogue_lifts_only_the_centre_and_the_stereo_mid() {
        // 7.1 input: the centre gets the lift, a front channel does not.
        let seven = |voice: f32, ch: usize| {
            let mut p = Processor::new(8, 48000.0, spk(voice, 0.0, 0.0));
            let mut e = 0f64;
            for i in 0..48000 {
                let mut x = [0f32; 8];
                x[ch] = (i as f32 * 2.0 * std::f32::consts::PI * 440.0 / 48000.0).sin() * 0.1;
                x[7] += 1e-3;
                let o = p.frame(&x);
                if i > 24000 { e += (o.0 * o.0 + o.1 * o.1) as f64; }
            }
            10.0 * e.log10()
        };
        assert!(seven(4.0, 2) - seven(0.0, 2) > 3.0, "centre lifted");
        assert!((seven(4.0, 0) - seven(0.0, 0)).abs() < 0.3, "front untouched");
        // Stereo: a centred voice is lifted, a wide sound at the same frequency is not (before: the whole mix at 2.5 kHz).
        let st = |voice: f32, wide: bool| {
            let mut p = Processor::new(2, 48000.0, spk(voice, 0.0, 0.0));
            let mut e = 0f64;
            for i in 0..48000 {
                let s = (i as f32 * 2.0 * std::f32::consts::PI * 1800.0 / 48000.0).sin() * 0.1;
                let o = p.frame(&if wide { [s, -s] } else { [s, s] });
                if i > 24000 { e += (o.0 * o.0 + o.1 * o.1) as f64; }
            }
            10.0 * e.log10()
        };
        assert!(st(4.0, false) - st(0.0, false) > 3.0, "centred voice lifted");
        assert!((st(4.0, true) - st(0.0, true)).abs() < 0.3, "wide sound untouched");
    }

    #[test]
    fn speaker_room_follows_immersion_and_distance() {
        // Energy of the tail after a 50 ms burst stops, against the burst itself.
        let tail = |d: f32, im: f32| {
            let mut p = Processor::new(2, 48000.0, spk(0.0, d, im));
            let (mut on, mut off) = (0f64, 0f64);
            let mut seed = 7u32;
            for i in 0..48000 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = if i < 2400 { ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.2 } else { 0.0 };
                let o = p.frame(&[n, n]);
                let e = (o.0 * o.0 + o.1 * o.1) as f64;
                if i < 2400 { on += e } else if i > 2400 + 480 { off += e }
            }
            10.0 * (off / on).max(1e-20).log10()
        };
        assert!(tail(0.5, 0.0) < -80.0, "Immersion 0: no added room ({:.1} dB)", tail(0.5, 0.0));
        let (low, high) = (tail(0.5, 0.3), tail(0.5, 1.0));
        assert!(high > low + 6.0 && high > -30.0, "more Immersion, more room ({low:.1} -> {high:.1} dB)");
        let (near, far) = (tail(0.0, 0.6), tail(1.0, 0.6));
        assert!(far > near + 9.0, "Distance moves the balance to the room ({near:.1} -> {far:.1} dB)");
    }

    #[test]
    fn speaker_slider_changes_are_smooth() {
        // Largest sample-to-sample step in the second before and the second after a big jump of every setting: a click shows as a
        // step well above what the music itself does.
        for (a, b) in [(spk(2.0, 0.2, 0.2), spk(3.0, 0.9, 1.0)), (spk(3.0, 0.9, 1.0), spk(0.0, 0.0, 0.0)), (spk(0.0, 0.5, 0.0), spk(2.0, 0.5, 1.0))] {
            let mut p = Processor::new(2, 48000.0, a);
            let (mut prev, mut before, mut after) = (0f32, 0f32, 0f32);
            for i in 0..96000 {
                if i == 48000 { p.set_mode(b.clone()); }
                let s = (i as f32 * 2.0 * std::f32::consts::PI * 220.0 / 48000.0).sin() * 0.3;
                let (l, _) = p.frame(&[s, s]);
                let step = (l - prev).abs();
                if (24000..48000).contains(&i) { before = before.max(step) } else if i >= 48000 { after = after.max(step) }
                prev = l;
            }
            assert!(after < before * 1.5, "{after} after the change vs {before} before: a click");
        }
    }

    #[test]
    fn cinema_on_speakers_keeps_the_level() {
        // Centred noise (what most of a film is): every speaker level, and the slider ends, within 0.5 dB of cinema mode off.
        let level = |m: Mode| {
            let mut p = Processor::new(2, 48000.0, m);
            let (mut e, mut seed) = (0f64, 3u32);
            for i in 0..96000 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = ((seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.2;
                let o = p.frame(&[n, n]);
                if i > 48000 { e += (o.0 * o.0 + o.1 * o.1) as f64; }
            }
            10.0 * e.log10()
        };
        let off = level(Mode::Off);
        let lv = crate::config::Config::default().speaker_levels;
        for (d, im) in lv.iter().map(|l| (l[0] as f32, l[1] as f32)).chain([(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]) {
            let diff = level(spk(0.0, d, im)) - off;
            assert!(diff.abs() < 0.5, "distance {d}, immersion {im}: {diff:+.2} dB against off");
        }
        let (dry, _) = speaker_mix(1.0, 0.0);
        assert_eq!(dry, 1.0, "Immersion 0 leaves the sound untouched at any Distance");
    }
}
