//! topbar: the output devices of the Quick panel's volume row (#458 follow-up: the row could only change the volume
//! and mute, not pick where the sound goes).
//!
//! Listing uses the documented MMDevice API. Switching the default endpoint has no documented API: it is the
//! `SetDefaultEndpoint` method of the undocumented `IPolicyConfig` interface (slot 13 of its vtable, after IUnknown
//! and eleven other methods), which every tool that switches audio devices uses.
use super::*;
use std::ffi::c_void;
use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::{DEVICE_STATE_ACTIVE, IMMDevice, IMMDeviceCollection, IMMDeviceEnumerator, MMDeviceEnumerator, eCommunications, eConsole, eMultimedia, eRender},
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ},
            Com::StructuredStorage::{PROPVARIANT, PropVariantClear},
            Variant::VT_LPWSTR,
        },
    },
    core::{GUID, HRESULT, IUnknown, Interface, PCWSTR},
};

/// PKEY_Device_FriendlyName, spelled out so the crate needs no extra feature for it.
const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };

/// One output endpoint: its id (what the switch takes) and the name Windows shows for it.
pub(crate) struct OutDev {
    pub id: String,
    pub name: String,
    pub current: bool,
}

fn enumerator() -> Option<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() }
}

fn take_pwstr(p: windows::core::PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
    s
}

fn device_name(dev: &IMMDevice) -> String {
    let Ok(store) = (unsafe { dev.OpenPropertyStore(STGM_READ) }) else { return String::new() };
    let mut v: PROPVARIANT = unsafe { store.GetValue(&FRIENDLY_NAME) }.unwrap_or_default();
    let name = unsafe {
        if v.Anonymous.Anonymous.vt == VT_LPWSTR { v.Anonymous.Anonymous.Anonymous.pwszVal.to_string().unwrap_or_default() } else { String::new() }
    };
    unsafe { let _ = PropVariantClear(&mut v); }
    name
}

/// Every active output endpoint, the default one first.
pub(crate) fn output_devices() -> Vec<OutDev> {
    let Some(en) = enumerator() else { return Vec::new() };
    let current = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole).ok().map(|d| take_pwstr(d.GetId().unwrap_or_default())) };
    let Ok(list): Result<IMMDeviceCollection, _> = (unsafe { en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }) else { return Vec::new() };
    let Ok(n) = (unsafe { list.GetCount() }) else { return Vec::new() };
    let mut v: Vec<OutDev> = (0..n)
        .filter_map(|i| unsafe { list.Item(i).ok() })
        .map(|d| {
            let id = take_pwstr(unsafe { d.GetId().unwrap_or_default() });
            let name = device_name(&d);
            let current = current.as_deref() == Some(id.as_str());
            let name = if name.is_empty() { id.clone() } else { name };
            OutDev { id, name, current }
        })
        .collect();
    v.sort_by_key(|d| !d.current);
    v
}

/// The vtable of the undocumented IPolicyConfig: IUnknown, then eleven methods, then SetDefaultEndpoint at slot 13.
#[repr(C)]
struct PolicyConfigVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_mix_format: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void) -> HRESULT,
    get_device_format: unsafe extern "system" fn(*mut c_void, PCWSTR, i32, *mut c_void) -> HRESULT,
    reset_device_format: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    set_device_format: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void, *mut c_void) -> HRESULT,
    get_processing_period: unsafe extern "system" fn(*mut c_void, PCWSTR, i32, *mut i64, *mut i64) -> HRESULT,
    set_processing_period: unsafe extern "system" fn(*mut c_void, PCWSTR, i64) -> HRESULT,
    get_share_mode: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void) -> HRESULT,
    set_share_mode: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void) -> HRESULT,
    get_property_value: unsafe extern "system" fn(*mut c_void, PCWSTR, *const c_void, *mut c_void) -> HRESULT,
    set_property_value: unsafe extern "system" fn(*mut c_void, PCWSTR, *const c_void, *mut c_void) -> HRESULT,
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> HRESULT,
    set_endpoint_visibility: unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> HRESULT,
}

const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

/// Makes `id` the default output endpoint for all three roles (console, multimedia, communications). False on failure.
pub(crate) fn set_output_device(id: &str) -> bool {
    let Ok(unk) = (unsafe { CoCreateInstance::<_, IUnknown>(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL) }) else { return false };
    let raw = unk.as_raw();
    let pc = unsafe {
        // the real IPolicyConfig, not the IUnknown we asked for
        let vt = *(raw as *const *const windows::core::IUnknown_Vtbl);
        let mut p: *mut c_void = null_mut();
        if ((*vt).QueryInterface)(raw, &IID_POLICY_CONFIG, &mut p).is_err() || p.is_null() {
            return false;
        }
        p
    };
    let w: Vec<u16> = id.encode_utf16().chain([0]).collect();
    let mut ok = true;
    unsafe {
        let vt = *(pc as *const *const PolicyConfigVtbl);
        for role in [eConsole.0, eMultimedia.0, eCommunications.0] {
            ok &= ((*vt).set_default_endpoint)(pc, PCWSTR(w.as_ptr()), role).is_ok();
        }
        // our reference from QueryInterface
        let ivt = *(pc as *const *const windows::core::IUnknown_Vtbl);
        ((*ivt).Release)(pc);
    }
    ok
}

/// Switches to `id` and makes the volume row read the new endpoint again.
pub(crate) unsafe fn choose_output_device(id: &str) -> bool {
    let ok = set_output_device(id);
    EP.set(None); // the endpoint we hold belongs to the old device
    read_volume();
    ok
}
