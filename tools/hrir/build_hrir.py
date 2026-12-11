"""Builds assets/hrir/kemar48.bin from the MIT KEMAR compact HRTF set (Gardner & Martin, MIT Media Lab, 1994;
"provided without any usage restrictions", authors cited). Usage: python build_hrir.py <path to extracted compact.zip>

Steps: read every compact HRIR (44.1 kHz, 128 taps), diffuse-field equalise over all positions (removes the ear-canal /
dummy-head colour), resample to 48 kHz, keep elevation 0 at 0..180 degrees in 5 degree steps, then equalise each direction so the
power sum of its two ears is flat (neutral-sounding virtual speakers; only the difference between the ears is kept).
Output: 37 azimuths x [left ear, right ear] x 256 taps, float32 little-endian. Azimuth positive = source to the right.
"""
import sys, os, glob, wave
import numpy as np

SRC = sys.argv[1]
OUT = os.path.join(os.path.dirname(__file__), "..", "..", "assets", "hrir", "kemar48.bin")
TAPS, NFFT = 256, 1024

def load(p):
    with wave.open(p) as w:
        assert w.getnchannels() == 2 and w.getsampwidth() == 2 and w.getframerate() == 44100
        d = np.frombuffer(w.readframes(w.getnframes()), dtype="<i2").astype(np.float64) / 32768.0
    return d[0::2], d[1::2]

def resample(x, fi=44100, fo=48000, half=24):
    n_out = int(np.ceil(len(x) * fo / fi)) + half
    t = np.arange(n_out) * fi / fo
    k = np.arange(len(x))
    d = t[:, None] - k[None, :]
    cutoff = min(1.0, fo / fi) * 0.95
    win = np.where(np.abs(d) <= half, np.kaiser(2 * half + 1, 8.0)[np.clip(np.round(d + half).astype(int), 0, 2 * half)], 0.0)
    return (cutoff * np.sinc(cutoff * d) * win) @ x

def min_phase(mag):
    """Minimum-phase impulse response with the given magnitude (rfft bins) via the real cepstrum."""
    n = (len(mag) - 1) * 2
    c = np.fft.irfft(np.log(np.maximum(mag, 1e-6)), n)
    w = np.zeros(n); w[0] = 1; w[1:n // 2] = 2; w[n // 2] = 1
    return np.fft.irfft(np.exp(np.fft.rfft(c * w)), n)

files = sorted(glob.glob(os.path.join(SRC, "elev*", "*.wav")))
assert files, "no compact .wav files found"
power = np.zeros(NFFT // 2 + 1)
for f in files:
    for ear in load(f):
        power += np.abs(np.fft.rfft(ear, NFFT)) ** 2
power /= 2 * len(files)
freqs = np.fft.rfftfreq(NFFT, 1 / 44100)
# 1/3-octave smoothing of the diffuse-field response, then invert it (limited to +-12 dB, flat below 150 Hz / above 16 kHz).
mag = np.sqrt(power)
sm = np.array([mag[(freqs >= f / 2 ** (1 / 6)) & (freqs <= f * 2 ** (1 / 6))].mean() if f > 0 else mag[0] for f in freqs])
ref = sm[(freqs > 200) & (freqs < 1000)].mean()
inv = np.clip(ref / sm, 10 ** (-12 / 20), 10 ** (12 / 20))
inv[freqs < 150] = inv[np.argmax(freqs >= 150)]
inv[freqs > 16000] = inv[np.argmax(freqs >= 16000)]
eq = min_phase(inv)[:256]

out = []
for az in range(0, 181, 5):
    l, r = load(os.path.join(SRC, "elev0", "H0e%03da.wav" % az))
    pair = []
    for ear in (l, r):
        y = resample(np.convolve(ear, eq)[:384])[:TAPS]
        fade = np.ones(TAPS); fade[-32:] = np.hanning(64)[32:]
        pair.append(y * fade)
    out.append(pair)
out = np.array(out)  # [37, 2, TAPS]
# Per-direction equalisation (what Sonar's virtual speakers measure like): make the power sum of both ears flat for every direction,
# so each virtual speaker sounds neutral and only the difference between the ears (direction) remains. 1/3-octave smoothed,
# limited to +-15 dB, minimum phase.
fq = np.fft.rfftfreq(NFFT, 1 / 48000)
def smooth(m):
    return np.array([m[(fq >= f / 2 ** (1 / 6)) & (fq <= f * 2 ** (1 / 6))].mean() if f > 0 else m[0] for f in fq])
for a in range(out.shape[0]):
    pw = (np.abs(np.fft.rfft(out[a, 0], NFFT)) ** 2 + np.abs(np.fft.rfft(out[a, 1], NFFT)) ** 2) / 2
    m = np.sqrt(smooth(pw))
    ref = m[(fq > 300) & (fq < 3000)].mean()
    g = np.clip(ref / np.maximum(m, 1e-9), 10 ** (-15 / 20), 10 ** (15 / 20))
    g[fq < 100] = g[np.argmax(fq >= 100)]
    g[fq > 18000] = g[np.argmax(fq >= 18000)]
    corr = min_phase(g)[:192]
    for e in (0, 1):
        y = np.convolve(out[a, e], corr)[:TAPS]
        fade = np.ones(TAPS); fade[-32:] = np.hanning(64)[32:]
        out[a, e] = y * fade
# Level: for a source at 30 degrees the power sum of both ears is unity (an unprocessed channel keeps its loudness).
P = (np.abs(np.fft.rfft(out[6, 0], NFFT)) ** 2 + np.abs(np.fft.rfft(out[6, 1], NFFT)) ** 2)
out /= np.sqrt(P[(fq > 200) & (fq < 4000)].mean())
os.makedirs(os.path.dirname(OUT), exist_ok=True)
out.astype("<f4").tofile(OUT)
print("wrote", os.path.abspath(OUT), out.shape, "peak", np.abs(out).max())
