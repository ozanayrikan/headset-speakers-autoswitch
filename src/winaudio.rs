//! Windows audio without any vendor software:
//!   - render endpoint list, default output (all roles or console + multimedia), left/right channel scalars (Core Audio COM)
//!   - Windows Sonic for Headphones on the headset endpoint (WinRT `SpatialAudioDeviceConfiguration`, no admin needed)
//! The default output is changed with the undocumented but long-stable `IPolicyConfig` interface that every
//! "switch audio device" tool uses (Windows 7 .. 11).
#![allow(non_snake_case)]
use crate::util::{Res, ResExt};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR, PWSTR};
use windows::Media::Audio::{SetDefaultSpatialAudioFormatStatus, SpatialAudioDeviceConfiguration, SpatialAudioFormatSubtype};
use windows::Media::Devices::{AudioDeviceRole, MediaDevice};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eCommunications, eConsole, eRender, ERole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE};
use windows::Win32::System::Com::StructuredStorage::PropVariantToBSTR;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ};

#[derive(Clone, Debug, serde::Serialize)]
pub struct Endpoint {
    pub id: String,
    /// "Speakers", "Headphones", monitor name ...
    pub name: String,
    /// interface name: "High Definition Audio Device", "SteelSeries Arctis Nova 5", "NVIDIA High Definition Audio" ...
    pub device: String,
    /// "Speakers (High Definition Audio Device)"
    pub label: String,
    pub default: bool,
    pub comm: bool,
}

const PK_ENDPOINT_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 2 };
const PK_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
const PK_INTERFACE_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc), pid: 6 };
const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[windows::core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn GetMixFormat(&self, id: PCWSTR, f: *mut *mut u8) -> HRESULT;
    fn GetDeviceFormat(&self, id: PCWSTR, def: i32, f: *mut *mut u8) -> HRESULT;
    fn ResetDeviceFormat(&self, id: PCWSTR) -> HRESULT;
    fn SetDeviceFormat(&self, id: PCWSTR, a: *mut u8, b: *mut u8) -> HRESULT;
    fn GetProcessingPeriod(&self, id: PCWSTR, def: i32, a: *mut i64, b: *mut i64) -> HRESULT;
    fn SetProcessingPeriod(&self, id: PCWSTR, a: *mut i64) -> HRESULT;
    fn GetShareMode(&self, id: PCWSTR, m: *mut u8) -> HRESULT;
    fn SetShareMode(&self, id: PCWSTR, m: *mut u8) -> HRESULT;
    fn GetPropertyValue(&self, id: PCWSTR, fx_store: i32, k: *const PROPERTYKEY, v: *mut u8) -> HRESULT;
    fn SetPropertyValue(&self, id: PCWSTR, fx_store: i32, k: *const PROPERTYKEY, v: *const u8) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
    fn SetEndpointVisibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
}

/// Every thread that uses these functions joins the multithreaded apartment once (repeat calls are harmless).
fn com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn enumerator() -> Res<IMMDeviceEnumerator> {
    com();
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).s() }
}

fn pwstr(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

fn id_of(d: &IMMDevice) -> String {
    unsafe { d.GetId().map(pwstr).unwrap_or_default() }
}

fn prop(d: &IMMDevice, k: &PROPERTYKEY) -> String {
    unsafe {
        let Ok(st) = d.OpenPropertyStore(STGM_READ) else { return String::new() };
        let Ok(v) = st.GetValue(k) else { return String::new() };
        PropVariantToBSTR(&v).map(|b| b.to_string()).unwrap_or_default()
    }
}

fn default_id(en: &IMMDeviceEnumerator, role: ERole) -> String {
    unsafe { en.GetDefaultAudioEndpoint(eRender, role).map(|d| id_of(&d)).unwrap_or_default() }
}

/// Active render endpoints.
pub fn endpoints() -> Res<Vec<Endpoint>> {
    let en = enumerator()?;
    let (def, comm) = (default_id(&en, eConsole), default_id(&en, eCommunications));
    let mut out = Vec::new();
    unsafe {
        let col = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).s()?;
        for i in 0..col.GetCount().s()? {
            let d = col.Item(i).s()?;
            let id = id_of(&d);
            out.push(Endpoint {
                name: prop(&d, &PK_ENDPOINT_NAME),
                device: prop(&d, &PK_INTERFACE_NAME),
                label: prop(&d, &PK_FRIENDLY_NAME),
                default: id == def,
                comm: id == comm,
                id,
            });
        }
    }
    Ok(out)
}

fn device(id: &str) -> Res<IMMDevice> {
    let en = enumerator()?;
    unsafe { en.GetDevice(&HSTRING::from(id)).map_err(|_| format!("device not found: {id}")) }
}

/// Default output for console + multimedia, and for communications too unless `main_only`.
pub fn set_default(id: &str, main_only: bool) -> Res<()> {
    device(id)?;
    let pc: IPolicyConfig = unsafe { CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL).s()? };
    let w = HSTRING::from(id);
    let roles = if main_only { 2 } else { 3 };
    for role in 0..roles {
        unsafe { pc.SetDefaultEndpoint(PCWSTR(w.as_ptr()), ERole(role)).ok().s()? };
    }
    Ok(())
}

fn volume(id: &str) -> Res<IAudioEndpointVolume> {
    let d = device(id)?;
    unsafe {
        let v: IAudioEndpointVolume = d.Activate(CLSCTX_ALL, None).s()?;
        if v.GetChannelCount().s()? != 2 {
            return Err("not a stereo endpoint".into());
        }
        Ok(v)
    }
}

/// Left/right channel scalars (0..1).
pub fn get_balance(id: &str) -> Res<(f32, f32)> {
    let v = volume(id)?;
    unsafe { Ok((v.GetChannelVolumeLevelScalar(0).s()?, v.GetChannelVolumeLevelScalar(1).s()?)) }
}
pub fn set_balance(id: &str, l: f32, r: f32) -> Res<()> {
    if !(0.0..=1.0).contains(&l) || !(0.0..=1.0).contains(&r) {
        return Err("scalar out of range (0..1)".into());
    }
    let v = volume(id)?;
    unsafe {
        v.SetChannelVolumeLevelScalar(0, l, std::ptr::null()).s()?;
        v.SetChannelVolumeLevelScalar(1, r, std::ptr::null()).s()?;
    }
    Ok(())
}

// ---- Windows Sonic on the headset endpoint ---------------------------------------------------------------
pub const SPATIAL_OFF: &str = "{00000000-0000-0000-0000-000000000000}";
const IFACE_RENDER: &str = "#{e6327cad-dcec-4949-ae8a-991e976a79d2}";

#[derive(Clone, Debug, serde::Serialize)]
pub struct Spatial {
    pub found: bool,
    pub id: String,
    pub name: String,
    #[serde(rename = "isDefault")]
    pub is_default: bool,
    pub supported: bool,
    pub format: String,
    pub sonic: bool,
}

/// The headset's physical render endpoint: active, interface "SteelSeries ..."/"Arctis ...".
pub fn headset_endpoint() -> Res<Option<Endpoint>> {
    Ok(endpoints()?.into_iter().find(|e| {
        let d = e.device.to_lowercase();
        d.contains("steelseries") || d.contains("arctis")
    }))
}

fn sonic_guid() -> Res<String> {
    Ok(SpatialAudioFormatSubtype::WindowsSonic().s()?.to_string())
}

/// Like the old spatial.ps1 "get". Note: an empty string as "off" is rejected (AccessDenied); the zero GUID works.
/// `id`: the endpoint chosen as the headset (autoswitch); None = the first SteelSeries endpoint.
fn spatial_target(id: Option<&str>) -> Res<Option<Endpoint>> {
    match id {
        Some(id) => Ok(endpoints()?.into_iter().find(|e| e.id == id)),
        None => headset_endpoint(),
    }
}

pub fn spatial_get(id: Option<&str>) -> Res<Spatial> {
    com();
    let Some(h) = spatial_target(id)? else {
        return Ok(Spatial { found: false, id: String::new(), name: String::new(), is_default: false, supported: false, format: String::new(), sonic: false });
    };
    let cfg = SpatialAudioDeviceConfiguration::GetForDeviceId(&HSTRING::from(format!("\\\\?\\SWD#MMDEVAPI#{}{IFACE_RENDER}", h.id))).s()?;
    let sonic = sonic_guid()?;
    let format = cfg.DefaultSpatialAudioFormat().map(|s| s.to_string()).unwrap_or_default();
    let def = MediaDevice::GetDefaultAudioRenderId(AudioDeviceRole::Default).map(|s| s.to_string()).unwrap_or_default();
    let guid = h.id.rsplit('.').next().unwrap_or("").to_string();
    Ok(Spatial {
        found: true,
        is_default: !guid.is_empty() && def.to_lowercase().contains(&guid.to_lowercase()),
        supported: cfg.IsSpatialAudioFormatSupported(&HSTRING::from(&sonic)).unwrap_or(false),
        sonic: format.eq_ignore_ascii_case(&sonic),
        format,
        id: guid,
        name: h.label,
    })
}

/// `fmt`: "sonic", "off"/"" or a format GUID.
pub fn spatial_set(id: Option<&str>, fmt: &str) -> Res<Spatial> {
    com();
    let h = spatial_target(id)?.ok_or("Windows Sonic: headset output not found")?;
    let cfg = SpatialAudioDeviceConfiguration::GetForDeviceId(&HSTRING::from(format!("\\\\?\\SWD#MMDEVAPI#{}{IFACE_RENDER}", h.id))).s()?;
    let target = match fmt {
        "sonic" => sonic_guid()?,
        "off" | "" => SPATIAL_OFF.to_string(),
        g => g.to_string(),
    };
    let r = cfg.SetDefaultSpatialAudioFormatAsync(&HSTRING::from(&target)).s()?.join().map_err(|e| format!("Windows Sonic: {e}"))?;
    let st = r.Status().s()?;
    if st != SetDefaultSpatialAudioFormatStatus::Succeeded {
        return Err(format!("Windows Sonic: SetDefaultSpatialAudioFormat: {}", st.0));
    }
    spatial_get(Some(&h.id))
}


// ---- the Headset Autoswitch 7.1 virtual device (VB-CABLE's playback endpoint) ---------------------------------------------
const PK_PHYSICAL_SPEAKERS: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 3 };
const PK_FULLRANGE_SPEAKERS: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 6 };
/// FL FR FC LFE BL BR SL SR.
pub const MASK_7_1: u32 = 0x63F;
pub const SURROUND_NAME: &str = "Headset Autoswitch 7.1";

/// Raw PROPVARIANT (16 bytes on x64 is not enough for the union; 24 bytes): vt + padding + value.
#[repr(C)]
struct RawVariant { vt: u16, r1: u16, r2: u16, r3: u16, val: u64, pad: u64 }

fn wfx_ext(ch: u16, rate: u32, bits: u16, valid: u16, float: bool, mask: u32) -> [u8; 40] {
    let block = ch * bits / 8;
    let mut b = [0u8; 40];
    let put16 = |b: &mut [u8; 40], o: usize, v: u16| b[o..o + 2].copy_from_slice(&v.to_le_bytes());
    let put32 = |b: &mut [u8; 40], o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
    put16(&mut b, 0, 0xFFFE);
    put16(&mut b, 2, ch);
    put32(&mut b, 4, rate);
    put32(&mut b, 8, rate * block as u32);
    put16(&mut b, 12, block);
    put16(&mut b, 14, bits);
    put16(&mut b, 16, 22);
    put16(&mut b, 18, valid);
    put32(&mut b, 20, mask);
    // KSDATAFORMAT_SUBTYPE_PCM {00000001-...} / IEEE_FLOAT {00000003-...}-0000-0010-8000-00aa00389b71
    let sub: u128 = if float { 0x00000003_0000_0010_8000_00aa00389b71 } else { 0x00000001_0000_0010_8000_00aa00389b71 };
    let g = GUID::from_u128(sub);
    b[24..28].copy_from_slice(&g.data1.to_le_bytes());
    b[28..30].copy_from_slice(&g.data2.to_le_bytes());
    b[30..32].copy_from_slice(&g.data3.to_le_bytes());
    b[32..40].copy_from_slice(&g.data4);
    b
}

/// Turns the virtual cable's playback endpoint into "Headset Autoswitch 7.1": 7.1 speaker setup, an 8-channel 48 kHz format and the name.
/// Uses the same interface as the Sound control panel, so no administrator rights are needed.
pub fn configure_surround(id: &str) -> Res<()> {
    device(id)?;
    let pc: IPolicyConfig = unsafe { CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL).s()? };
    let w = HSTRING::from(id);
    let mask = RawVariant { vt: 19 /* VT_UI4 */, r1: 0, r2: 0, r3: 0, val: MASK_7_1 as u64, pad: 0 };
    unsafe {
        pc.SetPropertyValue(PCWSTR(w.as_ptr()), 0, &PK_PHYSICAL_SPEAKERS, &mask as *const _ as *const u8).ok().s()?;
        let _ = pc.SetPropertyValue(PCWSTR(w.as_ptr()), 0, &PK_FULLRANGE_SPEAKERS, &mask as *const _ as *const u8);
    }
    // Device (endpoint) format: try what the driver accepts; the mix format is always 32-bit float.
    let mut mix = wfx_ext(8, 48000, 32, 32, true, MASK_7_1);
    let mut ok = false;
    for (bits, valid, float) in [(32, 32, true), (24, 24, false), (32, 24, false), (16, 16, false)] {
        let mut dev = wfx_ext(8, 48000, bits, valid, float, MASK_7_1);
        if unsafe { pc.SetDeviceFormat(PCWSTR(w.as_ptr()), dev.as_mut_ptr(), mix.as_mut_ptr()) }.is_ok() {
            ok = true;
            break;
        }
    }
    if !ok {
        return Err("Could not switch the virtual device to 7.1".into());
    }
    let name: Vec<u16> = SURROUND_NAME.encode_utf16().chain(std::iter::once(0)).collect();
    let v = RawVariant { vt: 31 /* VT_LPWSTR */, r1: 0, r2: 0, r3: 0, val: name.as_ptr() as u64, pad: 0 };
    unsafe { pc.SetPropertyValue(PCWSTR(w.as_ptr()), 0, &PK_ENDPOINT_NAME, &v as *const _ as *const u8).ok().s()? };
    rename_friendly(&pc, id)
}

/// The composed "Headset Autoswitch 7.1 (VB-Audio Virtual Cable)" name that apps and Windows lists show; the driver's own part in brackets
/// stays, so the device remains recognisable as VB-CABLE (a condition of VB-Audio's distribution terms).
fn rename_friendly(pc: &IPolicyConfig, id: &str) -> Res<()> {
    let w = HSTRING::from(id);
    let iface = prop(&device(id)?, &PK_INTERFACE_NAME);
    let full: Vec<u16> = format!("{SURROUND_NAME} ({})", if iface.is_empty() { "VB-Audio Virtual Cable" } else { &iface }).encode_utf16().chain(std::iter::once(0)).collect();
    let v = RawVariant { vt: 31, r1: 0, r2: 0, r3: 0, val: full.as_ptr() as u64, pad: 0 };
    unsafe { pc.SetPropertyValue(PCWSTR(w.as_ptr()), 0, &PK_FRIENDLY_NAME, &v as *const _ as *const u8).ok().s() }
}

/// Makes sure an already configured device also carries the composed name (older builds set only the short one).
pub fn ensure_surround_name(id: &str) -> Res<()> {
    let d = device(id)?;
    if prop(&d, &PK_FRIENDLY_NAME).starts_with(SURROUND_NAME) {
        return Ok(());
    }
    let pc: IPolicyConfig = unsafe { CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL).s()? };
    rename_friendly(&pc, id)
}

/// VB-CABLE endpoints Headset Autoswitch does not use: the 16-channel playback pin and the recording side ("CABLE Output").
/// Listed in every state, so hidden ones can be shown again.
pub fn cable_extras() -> Res<Vec<(String, bool)>> {
    use windows::Win32::Media::Audio::{eAll, eCapture, IMMEndpoint, DEVICE_STATEMASK_ALL};
    let en = enumerator()?;
    let mut out = Vec::new();
    unsafe {
        let col = en.EnumAudioEndpoints(eAll, windows::Win32::Media::Audio::DEVICE_STATE(DEVICE_STATEMASK_ALL)).s()?;
        for i in 0..col.GetCount().s()? {
            let d = col.Item(i).s()?;
            if !prop(&d, &PK_INTERFACE_NAME).to_lowercase().contains("vb-audio virtual cable") {
                continue;
            }
            let capture = windows_core::Interface::cast::<IMMEndpoint>(&d).ok().and_then(|e| e.GetDataFlow().ok()) == Some(eCapture);
            let name = prop(&d, &PK_ENDPOINT_NAME);
            if capture || name.contains("16") {
                let active = d.GetState().map(|s| s == DEVICE_STATE_ACTIVE).unwrap_or(false);
                out.push((id_of(&d), active));
            }
        }
    }
    Ok(out)
}

/// Hide (disable) or show an endpoint, like "Disable" / "Enable" in the Sound control panel.
pub fn set_visible(id: &str, visible: bool) -> Res<()> {
    let pc: IPolicyConfig = unsafe { CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL).s()? };
    let w = HSTRING::from(id);
    unsafe { pc.SetEndpointVisibility(PCWSTR(w.as_ptr()), visible as i32).ok().s() }
}

/// Writes the name into the Windows audio endpoint store, like renaming in the Sound control panel. Needs administrator rights;
/// run as `headset-autoswitch.exe --name-device` from the elevated setup step.
pub fn name_in_store(id: &str, name: &str) -> Res<()> {
    use windows::Win32::System::Com::STGM_READWRITE;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    let d = device(id)?;
    let w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let raw = RawVariant { vt: 31, r1: 0, r2: 0, r3: 0, val: w.as_ptr() as u64, pad: 0 };
    // The PROPVARIANT only borrows `w`: never dropped (that would free our buffer with CoTaskMemFree).
    let v = std::mem::ManuallyDrop::new(unsafe { std::mem::transmute::<RawVariant, PROPVARIANT>(raw) });
    unsafe {
        let st = d.OpenPropertyStore(STGM_READWRITE).map_err(|e| format!("open endpoint store: {e}"))?;
        st.SetValue(&PK_ENDPOINT_NAME, &*v).s()?;
        st.Commit().s()
    }
}
