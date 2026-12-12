//! topbar: input languages & IMEs (TSF + legacy keyboard layouts).
//! Uses Windows Text Services Framework (ITfInputProcessorProfileMgr) so real keyboard IMEs
//! (微软拼音, 搜狗输入法, 豆包输入法, 微信输入法, 小狼毫, etc.) show their own icon and clean icon badge on the bar.
use super::*;
use windows::Win32::UI::{
    Input::Ime::ImmGetDefaultIMEWnd,
    TextServices::{
        CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr, ITfInputProcessorProfiles,
        TF_INPUTPROCESSORPROFILE, TF_IPP_FLAG_ACTIVE, TF_IPP_FLAG_ENABLED, TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE,
        TF_IPPMF_ENABLEPROFILE, TF_IPPMF_FORSESSION, TF_PROFILETYPE_INPUTPROCESSOR, TF_PROFILETYPE_KEYBOARDLAYOUT,
    },
};

#[derive(Clone)]
struct InputProfile {
    profile_type: u32,
    langid: u16,
    clsid: windows::core::GUID,
    guid_profile: windows::core::GUID,
    hkl: isize,
    name: String,
    short: String,
    active: bool,
}

/// The installed legacy keyboard layouts and the one the app in front uses.
pub(crate) unsafe fn layouts() -> (Vec<HKL>, HKL) {
    let mut l: [HKL; 32] = [null_mut(); 32];
    let n = GetKeyboardLayoutList(32, l.as_mut_ptr()).clamp(0, 32) as usize;
    (l[..n].to_vec(), GetKeyboardLayout(GetWindowThreadProcessId(app_window(), null_mut())))
}

/// A layout's language as Windows names it in the user's language, and its short code ("ENG", "RUS", "中"...).
pub(crate) unsafe fn layout_names(k: HKL) -> (String, String) {
    layout_names_id((k as usize & 0xffff) as u16)
}

unsafe fn layout_names_id(langid: u16) -> (String, String) {
    let get = |what: u32| {
        let mut b = [0u16; 96];
        let n = GetLocaleInfoW(langid as u32, what, b.as_mut_ptr(), 96).max(1) as usize - 1;
        String::from_utf16_lossy(&b[..n])
    };
    let short = get(3).to_uppercase(); // LOCALE_SABBREVLANGNAME
    let short = match short.as_str() {
        "ENU" => "EN".into(),
        "CHS" | "ZHS" => "中".into(),
        "CHT" | "ZHT" => "繁".into(),
        "JPN" => "あ".into(),
        "KOR" => "한".into(),
        _ => short.chars().take(2).collect(),
    };
    (get(2), short) // LOCALE_SLOCALIZEDDISPLAYNAME
}

fn fmt_guid(g: &windows::core::GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2], g.data4[3], g.data4[4], g.data4[5], g.data4[6], g.data4[7]
    )
}

thread_local! {
    static IME_ICONS: RefCell<HashMap<String, HICON>> = RefCell::new(HashMap::new());
}

/// Loads the real HICON registered by a TSF IME from HKLM\SOFTWARE\Microsoft\CTF\TIP\{clsid}\LanguageProfile\0x{lang:08X}\{guid}.
unsafe fn load_ime_icon(p: &InputProfile) -> HICON {
    if p.profile_type != TF_PROFILETYPE_INPUTPROCESSOR {
        return null_mut();
    }
    let key_id = format!("{}:{:04X}:{}", fmt_guid(&p.clsid), p.langid, fmt_guid(&p.guid_profile));
    if let Some(cached) = IME_ICONS.with_borrow(|m| m.get(&key_id).copied()) {
        return cached;
    }
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_DWORD, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegCloseKey, RegGetValueW, RegOpenKeyExW};
    let sub = wide(&format!(
        r"SOFTWARE\Microsoft\CTF\TIP\{}\LanguageProfile\0x{:08X}\{}",
        fmt_guid(&p.clsid),
        p.langid,
        fmt_guid(&p.guid_profile)
    ));
    let mut hk = null_mut();
    let mut icon: HICON = null_mut();
    if RegOpenKeyExW(HKEY_LOCAL_MACHINE, sub.as_ptr(), 0, KEY_READ, &mut hk) == 0 {
        let mut buf = [0u16; 512];
        let mut len = (buf.len() * 2) as u32;
        let ok = RegGetValueW(hk, null(), wide("IconFile").as_ptr(), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, null_mut(), buf.as_mut_ptr() as *mut _, &mut len) == 0;
        let mut idx = 0i32;
        let mut ilen = 4u32;
        let _ = RegGetValueW(hk, null(), wide("IconIndex").as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut idx as *mut i32 as *mut _, &mut ilen);
        RegCloseKey(hk);
        if ok && len >= 2 {
            let n = (len as usize / 2).saturating_sub(1);
            let path = String::from_utf16_lossy(&buf[..n]).trim().to_string();
            if !path.is_empty() {
                let mut small: HICON = null_mut();
                let mut large: HICON = null_mut();
                let wpath = wide(&path);
                let got = ExtractIconExW(wpath.as_ptr(), idx, &mut large, &mut small, 1);
                if got > 0 {
                    if !small.is_null() {
                        icon = small;
                        if !large.is_null() {
                            DestroyIcon(large);
                        }
                    } else if !large.is_null() {
                        icon = large;
                    }
                }
            }
        }
    }
    IME_ICONS.with_borrow_mut(|m| {
        m.insert(key_id, icon);
    });
    icon
}

/// Filter out non-keyboard / internal Windows correction TIPs (e.g. "触控输入更正", Touch / Handwriting / Speech).
fn is_hidden_system_tip(name: &str) -> bool {
    let low = name.to_lowercase();
    name.contains("触控")
        || name.contains("手写")
        || name.contains("更正")
        || name.contains("语音")
        || low.contains("touch")
        || low.contains("handwriting")
        || low.contains("correction")
        || low.contains("speech")
        || low.contains("dictation")
}

/// Reads the keyboard layout's own name (e.g. "美式键盘" / "US") from the registry if available.
unsafe fn klid_text(hkl: isize) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegGetValueW, RegOpenKeyExW};
    let dev = ((hkl as usize) >> 16) & 0xffff;
    if dev == 0 || (dev & 0xf000) == 0xe000 {
        return None;
    }
    let sub = wide(&format!(r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts\{:08X}", dev));
    let mut hk = null_mut();
    if RegOpenKeyExW(HKEY_LOCAL_MACHINE, sub.as_ptr(), 0, KEY_READ, &mut hk) != 0 {
        return None;
    }
    let mut buf = [0u16; 128];
    let mut len = (buf.len() * 2) as u32;
    let ok = RegGetValueW(hk, null(), wide("Layout Text").as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr() as *mut _, &mut len) == 0;
    RegCloseKey(hk);
    if !ok || len < 2 {
        return None;
    }
    let n = (len as usize / 2).saturating_sub(1);
    let s = String::from_utf16_lossy(&buf[..n]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Queries the foreground window's IME native/alphanumeric state: Some(true) = native (中/日/韩), Some(false) = English, None = unknown/no IME.
/// Cached briefly (300 ms per foreground window) so 60 fps bar animations never spam cross-process IPC.
unsafe fn fg_ime_native() -> Option<bool> {
    const WM_IME_CONTROL: u32 = 0x0283;
    const IMC_GETCONVERSIONMODE: usize = 0x0001;
    const IMC_GETOPENSTATUS: usize = 0x0005;
    let w = app_window();
    if w.is_null() {
        return None;
    }
    thread_local! {
        static IME_CACHE: Cell<(usize, u64, i8)> = const { Cell::new((0, 0, -2)) };
    }
    let now = now_ms();
    let (cw, ct, cv) = IME_CACHE.get();
    if cw == w as usize && cv != -2 && now.saturating_sub(ct) < 300 {
        return match cv {
            1 => Some(true),
            0 => Some(false),
            _ => None,
        };
    }
    let tid = GetWindowThreadProcessId(w, null_mut());
    let mut gi: GUITHREADINFO = zeroed();
    gi.cbSize = size_of::<GUITHREADINFO>() as u32;
    let target = if GetGUIThreadInfo(tid, &mut gi) != 0 && !gi.hwndFocus.is_null() { gi.hwndFocus } else { w };
    let ime = ImmGetDefaultIMEWnd(windows::Win32::Foundation::HWND(target));
    let res = if ime.0.is_null() {
        None
    } else {
        let mut open: usize = 0;
        if SendMessageTimeoutW(ime.0, WM_IME_CONTROL, IMC_GETOPENSTATUS, 0, SMTO_ABORTIFHUNG, 35, &mut open) == 0 {
            None
        } else if open == 0 {
            Some(false)
        } else {
            let mut conv: usize = 0;
            if SendMessageTimeoutW(ime.0, WM_IME_CONTROL, IMC_GETCONVERSIONMODE, 0, SMTO_ABORTIFHUNG, 35, &mut conv) == 0 {
                Some(true)
            } else {
                Some((conv & 0x0001) != 0) // IME_CMODE_NATIVE
            }
        }
    };
    IME_CACHE.set((w as usize, now, match res { Some(true) => 1, Some(false) => 0, None => -1 }));
    res
}

thread_local! {
    static PROF_CACHE: RefCell<(u64, isize, Vec<InputProfile>)> = const { RefCell::new((0, 0, Vec::new())) };
}

fn invalidate_cache() {
    PROF_CACHE.with_borrow_mut(|c| c.0 = 0);
}

unsafe fn tsf_profiles_cached() -> Vec<InputProfile> {
    let fg_hkl = GetKeyboardLayout(GetWindowThreadProcessId(app_window(), null_mut())) as isize;
    let now = now_ms();
    let hit = PROF_CACHE.with_borrow(|c| (c.0 != 0 && c.1 == fg_hkl && now.saturating_sub(c.0) < 400).then(|| c.2.clone()));
    if let Some(v) = hit {
        return v;
    }
    let fresh = tsf_profiles();
    PROF_CACHE.with_borrow_mut(|c| *c = (now, fg_hkl, fresh.clone()));
    fresh
}

/// Enumerates all enabled TSF keyboard input profiles (IMEs + keyboard layouts) with their real display names.
unsafe fn tsf_profiles() -> Vec<InputProfile> {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let Ok(mgr) = CoCreateInstance::<_, ITfInputProcessorProfileMgr>(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER) else {
        return fallback_profiles();
    };
    let desc_api = mgr.cast::<ITfInputProcessorProfiles>().ok();
    let mut active_raw = TF_INPUTPROCESSORPROFILE::default();
    let active_prof = mgr.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut active_raw).is_ok().then_some(active_raw);
    let fg_hkl = GetKeyboardLayout(GetWindowThreadProcessId(app_window(), null_mut())) as isize;
    let Ok(en) = mgr.EnumProfiles(0) else {
        return fallback_profiles();
    };
    let mut out = Vec::new();
    let mut buf = [TF_INPUTPROCESSORPROFILE::default(); 8];
    loop {
        let mut fetched = 0u32;
        if en.Next(&mut buf, &mut fetched).is_err() || fetched == 0 {
            break;
        }
        for p in &buf[..fetched as usize] {
            if (p.dwFlags & TF_IPP_FLAG_ENABLED) == 0 {
                continue;
            }
            if p.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR && p.catid != GUID_TFCAT_TIP_KEYBOARD {
                continue; // skip non-keyboard TIPs (touch correction, handwriting, speech, etc.)
            }
            if p.dwProfileType != TF_PROFILETYPE_INPUTPROCESSOR && p.dwProfileType != TF_PROFILETYPE_KEYBOARDLAYOUT {
                continue;
            }
            let hkl = p.hkl.0 as isize;
            let (lang_disp, lang_short) = layout_names_id(p.langid);
            let (name, short) = if p.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR {
                let d = desc_api
                    .as_ref()
                    .and_then(|d| d.GetLanguageProfileDescription(&p.clsid, p.langid, &p.guidProfile).ok())
                    .map(|b| b.to_string())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| lang_disp.clone());
                if is_hidden_system_tip(&d) {
                    continue;
                }
                (d, lang_short)
            } else {
                let full = match klid_text(hkl) {
                    Some(kname) if !lang_disp.is_empty() && !lang_disp.contains(&kname) => format!("{lang_disp} · {kname}"),
                    _ => lang_disp.clone(),
                };
                (full, lang_short)
            };
            let is_active = if let Some(ap) = &active_prof {
                ap.dwProfileType == p.dwProfileType
                    && ap.langid == p.langid
                    && if p.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR {
                        ap.clsid == p.clsid && ap.guidProfile == p.guidProfile
                    } else {
                        ap.hkl == p.hkl
                    }
            } else {
                (p.dwFlags & TF_IPP_FLAG_ACTIVE) != 0 || (hkl != 0 && hkl == fg_hkl)
            };
            let dup = out.iter().any(|x: &InputProfile| {
                x.profile_type == p.dwProfileType && x.langid == p.langid && x.clsid == p.clsid && x.guid_profile == p.guidProfile && x.hkl == hkl
            });
            if !dup {
                out.push(InputProfile {
                    profile_type: p.dwProfileType,
                    langid: p.langid,
                    clsid: p.clsid,
                    guid_profile: p.guidProfile,
                    hkl,
                    name,
                    short,
                    active: is_active,
                });
            }
        }
    }
    if out.is_empty() {
        return fallback_profiles();
    }
    if fg_hkl != 0 {
        let fg_lang = (fg_hkl as usize & 0xffff) as u16;
        let active_matches_fg = out.iter().any(|p| p.active && p.langid == fg_lang);
        if !active_matches_fg {
            if let Some(idx) = out.iter().position(|p| p.hkl == fg_hkl).or_else(|| out.iter().position(|p| p.langid == fg_lang)) {
                for (i, p) in out.iter_mut().enumerate() {
                    p.active = i == idx;
                }
            }
        }
    }
    out
}

unsafe fn fallback_profiles() -> Vec<InputProfile> {
    let (list, cur) = layouts();
    list.into_iter()
        .map(|k| {
            let (name, short) = layout_names(k);
            InputProfile {
                profile_type: TF_PROFILETYPE_KEYBOARDLAYOUT,
                langid: (k as usize & 0xffff) as u16,
                clsid: windows::core::GUID::zeroed(),
                guid_profile: windows::core::GUID::zeroed(),
                hkl: k as isize,
                name,
                short,
                active: k == cur,
            }
        })
        .collect()
}

/// Activates a TSF input profile (IME or keyboard layout) across the session and notifies the foreground window.
unsafe fn activate_profile(bar: HWND, p: &InputProfile) {
    invalidate_cache();
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    if let Ok(mgr) = CoCreateInstance::<_, ITfInputProcessorProfileMgr>(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER) {
        let hkl = windows::Win32::UI::Input::KeyboardAndMouse::HKL(p.hkl as *mut _);
        let flags = TF_IPPMF_FORSESSION | TF_IPPMF_ENABLEPROFILE | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE;
        let _ = mgr.ActivateProfile(p.profile_type, p.langid, &p.clsid, &p.guid_profile, hkl, flags);
    }
    if p.profile_type == TF_PROFILETYPE_KEYBOARDLAYOUT && p.hkl != 0 {
        set_lang(bar, p.hkl as HKL);
    } else {
        let w = app_window();
        if !w.is_null() {
            let tid = GetWindowThreadProcessId(w, null_mut());
            let mut gi: GUITHREADINFO = zeroed();
            gi.cbSize = size_of::<GUITHREADINFO>() as u32;
            let target = if GetGUIThreadInfo(tid, &mut gi) != 0 && !gi.hwndFocus.is_null() { gi.hwndFocus } else { w };
            let target_hkl = if p.hkl != 0 { p.hkl } else { p.langid as isize };
            PostMessageW(target, WM_INPUTLANGCHANGEREQUEST, 0, target_hkl);
        }
        InvalidateRect(bar, null(), 0);
    }
}

/// The input language & IME picker above the language button — displays each IME's own icon cleanly.
pub(crate) unsafe fn lang_menu(bar: HWND) {
    let list = tsf_profiles();
    let native = fg_ime_native();
    let mut items: Vec<fly::MItem> = list
        .iter()
        .map(|p| {
            let mut item = fly::MItem::new(p.name.clone()).on(p.active);
            item.icon = load_ime_icon(p);
            if p.active && p.profile_type == TF_PROFILETYPE_INPUTPROCESSOR && (p.langid & 0x3ff) == 0x04 {
                if let Some(nat) = native {
                    item = item.hint(if nat { "中" } else { "英" });
                }
            }
            item
        })
        .collect();
    items.push(fly::MItem::new(t!("Языковые параметры", "Language settings", ja: "言語設定", pt: "Configurações de idioma", zh: "语言与输入法设置")).sep());
    let head = (
        null_mut(),
        "\u{E775}",
        t!("Язык и метод ввода", "Input language & IME", ja: "入力言語・IME", pt: "Idioma e IME", zh: "输入法与语言").to_string(),
        t!("Win+Пробел — следующий", "Win+Space — next one", ja: "Win+Space — 次へ", pt: "Win+Espaço — próximo", zh: "Win+Space 切换下一个").to_string(),
    );
    fly::menu(tip_cx(&bar_layout(bar), LANG), Some(head), items, move |i| match list.get(i) {
        Some(p) => activate_profile(bar, p),
        None if winrust_common::settings::explorer_shell() => open(&wide("ms-settings:regionlanguage")),
        None => {
            let _ = Command::new("rundll32.exe").args(["shell32.dll,Control_RunDLL", "input.dll,,{C07337D3-DB2C-4D0B-9A93-B722A6C106E2}"]).spawn();
        }
    });
}

/// The window in front is one of the bar's own (Start, a flyout).
pub(crate) unsafe fn own_foreground() -> bool {
    let mut pid = 0u32;
    GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
    pid == std::process::id()
}

/// The next input method / layout (or the previous one with `back`, Win+Shift+Space).
pub(crate) unsafe fn next_lang(bar: HWND, back: bool) {
    let list = tsf_profiles();
    if list.len() >= 2 {
        let cur = list.iter().position(|p| p.active);
        let n = list.len();
        let next = match (cur, back) {
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
            (None, _) => 0,
        };
        activate_profile(bar, &list[next]);
        return;
    }
    let own = own_foreground();
    let (l, cur) = if own { (layouts().0, GetKeyboardLayout(0)) } else { layouts() };
    if l.len() < 2 {
        return;
    }
    let i = l.iter().position(|&k| k == cur);
    let n = l.len();
    let next = l[match (i, back) { (Some(i), false) => (i + 1) % n, (Some(i), true) => (i + n - 1) % n, (None, _) => 0 }];
    if own {
        ActivateKeyboardLayout(next, 0);
        InvalidateRect(bar, null(), 0);
    } else {
        set_lang(bar, next);
    }
}

/// Asks the app in front to switch to layout `next` (the bar's own thread cannot change another app's language).
pub(crate) unsafe fn set_lang(bar: HWND, next: HKL) {
    let w = app_window();
    let tid = GetWindowThreadProcessId(w, null_mut());
    let cur = GetKeyboardLayout(tid);
    let mut gi: GUITHREADINFO = zeroed();
    gi.cbSize = size_of::<GUITHREADINFO>() as u32;
    let target = if GetGUIThreadInfo(tid, &mut gi) != 0 && !gi.hwndFocus.is_null() { gi.hwndFocus } else { w };
    PostMessageW(target, WM_INPUTLANGCHANGEREQUEST, 0, next as isize);
    LANG_TRY.set((tid, cur as usize, next as usize));
    SetTimer(bar, 7, 250, None);
}

/// Signature string for paint_sig() change detection.
pub(crate) unsafe fn lang_name() -> String {
    let list = tsf_profiles_cached();
    if let Some(p) = list.iter().find(|p| p.active) {
        let nat = if p.profile_type == TF_PROFILETYPE_INPUTPROCESSOR && (p.langid & 0x3ff) == 0x04 {
            match fg_ime_native() {
                Some(true) => "1",
                Some(false) => "0",
                None => "-",
            }
        } else {
            "-"
        };
        return format!("{}:{nat}", p.name);
    }
    let tid = GetWindowThreadProcessId(app_window(), null_mut());
    layout_names(GetKeyboardLayout(tid)).1
}

/// Draws a sleek icon-based IME / input-language badge on the taskbar (real IME icon + subtle mode indicator, or a crisp macOS-style rounded keycap badge).
pub(crate) unsafe fn paint_lang(dc: HDC, rc: RECT, f_small: HFONT, f_glyph: HFONT, bg_base: u32) {
    let list = tsf_profiles_cached();
    let active = list.iter().find(|p| p.active);
    let (cx, cy) = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);

    if let Some(p) = active {
        let icon = load_ime_icon(p);
        let is_zh = (p.langid & 0x3ff) == 0x04;
        let native = if p.profile_type == TF_PROFILETYPE_INPUTPROCESSOR && is_zh { fg_ime_native() } else { None };
        if !icon.is_null() {
            // Draw the real IME icon crisply, plus a tiny clean status dot in the bottom-right corner
            let isz = icon_sc(18);
            DrawIconEx(dc, cx - isz / 2, cy - isz / 2, icon, isz, isz, 0, null_mut(), DI_NORMAL);
            if let Some(nat) = native {
                let d = sc(6);
                let bx = cx + isz / 2 - d / 2 + sc(1);
                let by = cy + isz / 2 - d / 2 + sc(1);
                let dot_c = if nat { pal().accent } else { mix(pal().dim, pal().text, 0.3) };
                fill(dc, RECT { left: bx - d / 2 - 1, top: by - d / 2 - 1, right: bx + d / 2 + 1, bottom: by + d / 2 + 1 }, bg_base, d + 2);
                fill(dc, RECT { left: bx - d / 2, top: by - d / 2, right: bx + d / 2, bottom: by + d / 2 }, dot_c, d);
            }
            return;
        }
        // Fallback: crisp macOS-style rounded keycap badge with 1-2 char glyph (e.g. "中", "英", "EN")
        let sym = if is_zh {
            match native {
                Some(false) => "英",
                _ => "中",
            }
        } else if !p.short.is_empty() {
            p.short.as_str()
        } else {
            ""
        };
        if !sym.is_empty() {
            let (bw, bh) = (sc(24), sc(20));
            let kr = RECT { left: cx - bw / 2, top: cy - bh / 2, right: cx + bw / 2, bottom: cy + bh / 2 };
            let border = mix(bg_base, pal().text, 0.35);
            let inner = mix(bg_base, pal().text, if i18n::style::light() { 0.06 } else { 0.10 });
            fill(dc, kr, border, rr(6));
            fill(dc, RECT { left: kr.left + 1, top: kr.top + 1, right: kr.right - 1, bottom: kr.bottom - 1 }, inner, rr(5));
            SelectObject(dc, f_small);
            text(dc, sym, kr, pal().text, DT_CENTER);
            return;
        }
    }
    // Ultimate fallback: clean globe/keyboard icon
    SelectObject(dc, f_glyph);
    text(dc, "\u{E775}", rc, pal().text, DT_CENTER);
}

/// Full active input method description for the hover tooltip.
pub(crate) unsafe fn lang_tooltip() -> String {
    let list = tsf_profiles_cached();
    if let Some(p) = list.iter().find(|p| p.active) {
        if p.profile_type == TF_PROFILETYPE_INPUTPROCESSOR && (p.langid & 0x3ff) == 0x04 {
            return match fg_ime_native() {
                Some(true) => format!("{}（中文）", p.name),
                Some(false) => format!("{}（英文）", p.name),
                None => p.name.clone(),
            };
        }
        return p.name.clone();
    }
    layout_names(layouts().1).0
}

thread_local! {
    pub(crate) static SIG: Cell<(u64, u32)> = const { Cell::new((0, 0)) }; // (hash of the last painted state, ticks since the last repaint)
}
