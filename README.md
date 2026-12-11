<p align="center">
  <img src="docs/logo.svg" width="120" alt="Headset Autoswitch logo">
</p>

<h1 align="center">Headset Autoswitch</h1>

<p align="center"><strong>Automatically switch Windows audio between your headset and speakers.</strong></p>

<p align="center">
  Turn the headset on and sound moves to it; turn it off or unplug it and your speakers take over. No more clicking through<br>
  the sound settings. Works with any wired, USB or Bluetooth headset, and reads the power state of SteelSeries Arctis wireless<br>
  headsets directly. Extras: virtual 7.1 surround with HRTF spatial audio and a cinema mode. No SteelSeries GG / Sonar needed.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?style=flat-square" alt="Windows 10 | 11">
  <img src="https://img.shields.io/badge/Rust-2024-B7410E?style=flat-square&logo=rust&logoColor=white" alt="Rust 2024">
  <img src="https://img.shields.io/badge/UI-14%20languages-ff5a1f?style=flat-square" alt="14 UI languages">
  <img src="https://img.shields.io/badge/SteelSeries%20GG-not%20required-555?style=flat-square" alt="SteelSeries GG not required">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2ea44f?style=flat-square" alt="MIT license"></a>
</p>

<p align="center">
  <b>English</b> · <a href="README.tr.md">Türkçe</a>
</p>

<p align="center">
  <img src="docs/screenshot.png" width="460" alt="Headset Autoswitch window">
</p>

---

## Features

- **Automatic headset ↔ speakers switching.** Headset on: Windows plays on it. Headset off: your speakers take over, and back again.
  Any headset works: plugging in a wired or USB headset, or connecting a Bluetooth one, counts as on. SteelSeries Arctis wireless
  headsets are read straight from their receiver, so switching the headset itself on or off is enough. Pick which device is the
  headset and which the speakers in the app; monitor / HDMI outputs are never chosen. Works with cinema mode on or off.
- **Virtual 7.1 surround.** Headset Autoswitch adds a 7.1 sound device, *Headset Autoswitch 7.1*. Games and films play into it; every channel is placed
  around your head with measured HRTFs (MIT KEMAR), matched against Sonar's own measured response.
- **Cinema mode.** One switch. Light / Normal / Strong, plus **Distance** (near ↔ far) and **Immersion** (clear ↔ ambient). Dialogue is
  lifted on its own (the centre channel, or the centre of a stereo mix), so voices come forward without the music getting louder. Your
  tweaks are saved per level; the ↺ button puts a level back to its defaults. On speakers the same sliders add a wide room around your
  real one (Immersion = how much, Distance = how far back the speakers seem) and keep their own settings.
- **Stereo sounds like speakers in a room.** Stereo films, games and music play from two virtual front speakers in a small room, as in
  Sonar, instead of inside your head.
- **Headset settings without GG** (Arctis Nova 5 / 5X over USB): sidetone, mic volume, mute LED, auto power-off, volume limiter and the
  10-band hardware EQ. Other Arctis models show on/off and battery.
- **Light and quiet.** One small Rust executable with a tray icon, 14 languages, starts with Windows if you want. Volume keys and mute
  work as usual.

When cinema mode is off, sound goes straight to your device, untouched. Headset Autoswitch must stay running for cinema mode; if you quit it,
it asks first.

## Install

Windows 10 or 11 (64-bit). Pick one:

| Way | Command / link |
|---|---|
| **winget** | `winget install ozanayrikan.HeadsetAutoswitch` |
| **Scoop** | `scoop bucket add headset-autoswitch https://github.com/ozanayrikan/headset-speakers-autoswitch`<br>`scoop install headset-autoswitch` |
| **Installer** | `HeadsetAutoswitch-<version>-Setup.exe` from [Releases](https://github.com/ozanayrikan/headset-speakers-autoswitch/releases/latest): Start menu entry, optional start with Windows, no administrator prompt |
| **Portable** | `HeadsetAutoswitch-<version>-x64.zip` from [Releases](https://github.com/ozanayrikan/headset-speakers-autoswitch/releases/latest): unzip and run `headset-autoswitch.exe` |

Headset switching works right away. For virtual 7.1 / cinema mode, press **Set up VB-CABLE** in the app once (one administrator
prompt; see below). The exe is not code-signed yet, so Windows SmartScreen may warn on first start: *More info* → *Run anyway*.
WebView2 ships with Windows 11 and Microsoft Edge.

### Build from source

Needs [Rust](https://rustup.rs) and the MSVC build tools (Visual Studio Build Tools, "Desktop development with C++").

```powershell
git clone https://github.com/ozanayrikan/headset-speakers-autoswitch.git
cd headset-speakers-autoswitch
powershell -ExecutionPolicy Bypass -File install.ps1
```

`install.ps1` builds Headset Autoswitch, adds Desktop and Start menu shortcuts, starts it in the tray now and at every sign-in, and sets
up the Headset Autoswitch 7.1 device (one administrator prompt). Restart Windows if VB-CABLE was installed for the first time.

| Command | What it does |
|---|---|
| `install.ps1 -NoDevice` | Install without the Headset Autoswitch 7.1 device step |
| `uninstall.ps1` | Quit Headset Autoswitch and remove the shortcuts (settings and VB-CABLE stay) |
| `cargo build --release` | Build only: `target\x86_64-pc-windows-msvc\release\headset-autoswitch.exe` |
| `cargo install headset-autoswitch` | Build and install the exe from crates.io |

### Headset Autoswitch 7.1 and VB-CABLE

Windows only loads new sound devices from Microsoft-signed drivers, so Headset Autoswitch 7.1 runs on **VB-CABLE**, a free, Microsoft-signed
virtual audio driver by VB-Audio Software. When it is missing, the **Set up VB-CABLE** button in the app (or `install.ps1`) downloads the official package, checks its SHA-256 and
its VB-Audio signature, and installs it unchanged. It then names the device *Headset Autoswitch 7.1*. Headset Autoswitch itself switches the device to 7.1
and hides the VB-CABLE endpoints it does not use (they come back when you turn Headset Autoswitch 7.1 off).

> **VB-CABLE**: [www.vb-cable.com](https://www.vb-cable.com). VB-CABLE is a donationware, all participations are welcome.
> It is installed AS IS under VB-Audio's [terms for distribution with another product](https://vb-audio.com/Services/licensing.htm).
> Free for individuals; **companies and institutions** deploying it must buy VB-CABLE licences from VB-Audio.

## Supported headsets

| Model | On/off + battery | Headset settings | Tested |
|---|---|---|---|
| Arctis Nova 5 / 5X | ✓ | ✓ | Nova 5 on real hardware |
| Nova 3P / 3X Wireless, Arctis 7+, Nova 7 / 7X / 7P / Gen 2, GameBuds, Nova Pro (GameHub, Wireless), Arctis 1 / 7X / 7P Wireless, Arctis 9 | ✓ | not yet | not yet |
| Arctis 7 / Pro | battery only (they do not report "off") | not yet | not yet |
| Any other headset, wired or USB | plugging / unplugging its output counts as on / off | — | — |

Model definitions follow the HeadsetControl project. Reports from owners of the untested models are very welcome.

## Settings

Settings, backups and the log live in `%LOCALAPPDATA%\HeadsetAutoswitch\`. Tune the cinema and room values in
`%LOCALAPPDATA%\HeadsetAutoswitch\config.json` (see [`config.example.json`](config.example.json)):

| Key | Meaning | Default |
|---|---|---|
| `speakersName` / `headsetName` | Names shown in the UI (empty = the Windows device name / detected model) | empty |
| `roomRightDb` | Right speaker offset at the listening position (dB, ≤ 0) | 0 |
| `roomPeq` | Speaker room EQ rows `[Hz, dB, Q, type]` | none |
| `headphoneLevels` | Light / Normal / Strong: `[distance, immersion, sub dB, dialogue dB]` | `[0.8,0.45,1,1]`, `[0.25,0.85,2,2]`, `[0.1,1,4,3]` |
| `speakerLevels` | Light / Normal / Strong on speakers: `[distance, immersion, dialogue dB]` | `[0.3,0.2,1]`, `[0.4,0.4,1.5]`, `[0.55,0.65,2.5]` |

The defaults are neutral; measure your own room and speakers to fill them in.

## How it works

| Part | Where |
|---|---|
| Headset state and settings over USB | `src/hid.rs` (Arctis receivers, HID interface 3, usage page 0xFFC0), `src/headset.rs` |
| Output list, default output, balance, 7.1 setup, Windows Sonic | `src/winaudio.rs` (Core Audio, `IPolicyConfig`, WinRT) |
| Auto-switch | `src/autoswitch.rs` |
| Headset Autoswitch 7.1 pipeline (capture, resampling, drift control) | `src/vout.rs` |
| Virtual speakers (HRTF convolution), room, EQ, limiter | `src/dsp.rs`, HRTF data `assets/hrir/kemar48.bin` (built by `tools/hrir/build_hrir.py`) |
| Cinema mode (levels, follows the output device) | `src/standalone.rs` |
| Device setup (elevated) | `scripts/autoswitch-device.ps1`, run by `install.ps1` or from the app (`src/setup.rs`) |
| Installer, release builds, Scoop manifest | `installer/headset-autoswitch.iss`, `.github/workflows/`, `bucket/headset-autoswitch.json` |
| UI and local API | `assets/index.html`, `src/server.rs` (127.0.0.1 only; Host, Origin and `X-Autoswitch-UI` checks) |
| Languages | `src/i18n.rs`, `assets/i18n/<code>.json` |

`cargo test` covers the HID packets, the DSP (direction of every 7.1 channel, no clipping, real-time speed), validation and every
language file.

## Known limits

- Only the Arctis Nova 5 has been tested on real hardware.
- Wireless headsets of other brands whose USB receiver stays plugged in (Logitech, Razer, HyperX, ...) keep their Windows device when
  the headset is switched off, so turning them off is not detected yet. Unplugging the receiver works. Reports and USB captures welcome.
- Without Headset Autoswitch 7.1, cinema mode falls back to Windows Sonic: no Distance / Immersion and no speaker EQ.

## Translations

Languages other than English and Turkish were machine-assisted; fixes from native speakers are welcome. Edit or copy
`assets/i18n/en.json`, add new files to `LOCALES` in `src/i18n.rs`, and run `cargo test`.

## Credits

- [HeadsetControl](https://github.com/Sapd/HeadsetControl) for the Arctis USB command reference (re-implemented here, no code copied).
- Bill Gardner and Keith Martin, MIT Media Lab, for the KEMAR HRTF measurements (1994).
- [VB-CABLE](https://www.vb-cable.com) by VB-Audio Software. VB-CABLE is a donationware, all participations are welcome.

## License

[MIT](LICENSE). VB-CABLE is not part of this repository and keeps its own licence.

SteelSeries, Arctis, Sonar and GG are trademarks of SteelSeries ApS. Headset Autoswitch is an independent project and is not affiliated with,
endorsed or sponsored by SteelSeries.
