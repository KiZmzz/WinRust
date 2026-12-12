//! topbar: tray (split out of main.rs; shares its items through `super::*`).
use super::*;

/// First top-level window of the class that is not our own tray host (explorer's real taskbar).
pub(crate) unsafe fn find_other(class: &str) -> HWND {
    let (c, mut h) = (wide(class), null_mut());
    loop {
        h = FindWindowExW(null_mut(), h, c.as_ptr(), null());
        if h.is_null() || h != HOST.get() {
            return h;
        }
    }
}

/// Explorer's taskbars: the primary first (may be null), then one per other monitor. All of them: a second monitor's taskbar
/// left visible made every tick re-hide the others, which explorer then showed again (5 Hz flicker, #252).
pub(crate) unsafe fn tray() -> Vec<HWND> {
    let (c, mut h, mut v) = (wide("Shell_SecondaryTrayWnd"), null_mut(), vec![find_other("Shell_TrayWnd")]);
    loop {
        h = FindWindowExW(null_mut(), h, c.as_ptr(), null());
        if h.is_null() {
            return v;
        }
        if h != HOST.get() {
            v.push(h);
        }
    }
}

/// Tells every app to re-register its tray icon with whichever Shell_TrayWnd is found first.
pub(crate) unsafe fn announce() {
    PostMessageW(HWND_BROADCAST, RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), 0, 0);
}

pub(crate) fn hide_onedrive() -> bool {
    // topbar.cfg sits next to the exe (the launcher writes it); no file or no line = OneDrive hidden
    std::env::current_exe().ok().and_then(|e| std::fs::read_to_string(e.with_file_name("topbar.cfg")).ok()).is_none_or(|c| !c.contains("hide_onedrive=0"))
}

/// Explorer's volume, network and power icons ({7820AE73/74/75-23E3-4229-82C1-E41CB67D5B9C}): the bar draws those itself.
/// Its other icons (printer queue, Safely Remove Hardware, microphone in use) stay (#127).
fn own_icon(guid: &[u8; 16]) -> bool {
    matches!(guid[0], 0x73..=0x75) && guid[1..] == [0xAE, 0x20, 0x78, 0xE3, 0x23, 0x29, 0x42, 0x82, 0xC1, 0xE4, 0x1C, 0xB6, 0x7D, 0x5B, 0x9C]
}

static HIDDEN_ALERT: AtomicBool = AtomicBool::new(false);

thread_local! {
    static ICON_PULSE: RefCell<HashMap<(usize, u32), (u64, u32)>> = RefCell::new(HashMap::new());
    static TRAY_FLASH: RefCell<HashMap<String, u64>> = RefCell::new(HashMap::new()); // exe_lower -> last rapid flash tick
}

/// True when a hidden tray icon (inside the chevron flyout) recently flashed its icon (e.g. WeChat/QQ new message).
pub(crate) fn hidden_alert() -> bool {
    HIDDEN_ALERT.load(Relaxed)
}

pub(crate) fn clear_hidden_alert() {
    HIDDEN_ALERT.store(false, Relaxed);
}

/// True when a tray app matching `exe_lower` (e.g. "weixin.exe", "wechat.exe", "qq.exe") is actively flashing its tray icon.
pub(crate) unsafe fn tray_is_flashing_exe(exe_lower: &str) -> bool {
    if exe_lower.is_empty() {
        return false;
    }
    let now = now_ms();
    TRAY_FLASH.with_borrow(|m| m.get(exe_lower).is_some_and(|&t| now.saturating_sub(t) < 2200))
}

/// Clears tray flash status for an exe when its window gets focused.
pub(crate) fn clear_tray_flash_exe(exe_lower: &str) {
    if !exe_lower.is_empty() {
        TRAY_FLASH.with_borrow_mut(|m| {
            m.remove(exe_lower);
        });
    }
}

/// Extracts an unambiguous unread message count (1..=999) from a window title or tray tooltip
/// (e.g. "微信 (3)", "QQ(12)", "(5) Discord", "[2] Telegram", "3条新消息", "4 unread").
pub(crate) fn extract_unread_count(s: &str) -> Option<u32> {
    let bytes = s.as_bytes();
    // 1. Check parenthesized / bracketed numbers like (3), （3）, [5] (skipping 4-digit years like (2026))
    let chars: Vec<char> = s.chars().collect();
    for i in 0..chars.len() {
        let open = chars[i];
        let close = match open {
            '(' => ')',
            '（' => '）',
            '[' => ']',
            '【' => '】',
            _ => continue,
        };
        let mut j = i + 1;
        let mut num = 0u32;
        let mut digits = 0usize;
        while j < chars.len() && chars[j].is_ascii_digit() {
            num = num.saturating_mul(10).saturating_add(chars[j] as u32 - '0' as u32);
            digits += 1;
            j += 1;
        }
        if (1..=3).contains(&digits) && num > 0 {
            if j < chars.len() && chars[j] == '+' {
                j += 1;
            }
            if j < chars.len() && chars[j] == close {
                return Some(num);
            }
        }
    }
    // 2. Check "<N> 条新消息" / "<N>条未读" / "<N> unread" / "<N> new message"
    let low = s.to_lowercase();
    for kw in ["条新消息", "条未读", "条消息", " unread", " new message"] {
        if let Some(pos) = low.find(kw) {
            let prefix = low[..pos].trim_end();
            let digits: String = prefix.chars().rev().take_while(|c| c.is_ascii_digit()).collect();
            let digits: String = digits.chars().rev().collect();
            if let Ok(n) = digits.parse::<u32>() {
                if (1..=999).contains(&n) {
                    return Some(n);
                }
            }
        }
    }
    let _ = bytes;
    None
}

/// Unread count parsed from tray tooltips belonging to `exe_lower` (e.g. "qq.exe", "weixin.exe").
pub(crate) fn tray_unread_for_exe(exe_lower: &str) -> u32 {
    if exe_lower.is_empty() {
        return 0;
    }
    TAPPS.with_borrow(|t| {
        t.iter()
            .filter(|x| x.key.eq_ignore_ascii_case(exe_lower))
            .filter_map(|x| extract_unread_count(&x.tip))
            .max()
            .unwrap_or(0)
    })
}

fn read_u16_z(slice: &[u8]) -> String {
    let w: Vec<u16> = slice.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    String::from_utf16_lossy(&w)
}

/// WM_COPYDATA (dwData 1) from Shell_NotifyIcon: u32 magic, u32 NIM_*, then the platform-neutral NOTIFYICONDATA
/// (32-bit handles): hWnd@12 uID@16 uFlags@20 callback@24 hIcon@28 dwState@288 mask@292 info@296 version@808 infoTitle@812 guid@944.
pub(crate) unsafe fn tray_msg(d: &[u8]) {
    let u = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    let (op, flags, uid) = (u(4), u(20), u(16));
    let h = u(12) as i32 as isize as HWND;
    let guid: [u8; 16] = if flags & 0x20 != 0 { d[944..960].try_into().unwrap() } else { [0; 16] };
    let mut balloon: Option<(String, String)> = None;
    let mut modified_icon: Option<(usize, u32, String, bool)> = None;
    TAPPS.with_borrow_mut(|t| {
        let pos = t.iter().position(|x| x.hwnd == h && x.uid == uid && x.guid == guid);
        match (op, pos) {
            (2, Some(i)) => {
                DestroyIcon(t.remove(i).icon);
            }
            (4, Some(i)) => t[i].ver = u(808),
            (0 | 1, _) => {
                let i = match pos {
                    Some(i) => i,
                    None if op == 1 => return, // modify of an icon we never saw
                    None => {
                        let exe = exe_of(h);
                        let n = exe.rsplit('\\').next().unwrap_or("");
                        if (n == "explorer.exe" && own_icon(&guid)) || n == "topbar.exe" || (n == "onedrive.exe" && hide_onedrive()) {
                            return; // the system's own icons are drawn by the bar itself
                        }
                        t.push(TIcon { hwnd: h, uid, guid, icon: null_mut(), cb: 0, ver: 0, hidden: false, tip: String::new(), key: n.to_string() });
                        t.len() - 1
                    }
                };
                let x = &mut t[i];
                if flags & 1 != 0 {
                    x.cb = u(24);
                }
                if flags & 2 != 0 {
                    let raw_ic = u(28) as i32 as isize as HICON;
                    if raw_ic.is_null() {
                        // WeChat / QQ blink their tray icon by alternating NIF_ICON between real hIcon and NULL!
                        if !x.icon.is_null() {
                            DestroyIcon(x.icon);
                            x.icon = null_mut();
                        }
                    } else {
                        let ic = CopyIcon(raw_ic);
                        if !ic.is_null() {
                            if !x.icon.is_null() {
                                DestroyIcon(x.icon);
                            }
                            x.icon = ic;
                        }
                    }
                    if op == 1 && !x.hidden {
                        modified_icon = Some((h as usize, uid, x.key.to_lowercase(), raw_ic.is_null()));
                    }
                }
                if flags & 4 != 0 {
                    x.tip = read_u16_z(&d[32..288]);
                }
                if flags & 8 != 0 && u(292) & 1 != 0 {
                    x.hidden = u(288) & 1 != 0; // NIS_HIDDEN
                }
                // NIF_INFO (0x10): Win32 tray balloon notification (WeChat/QQ/system tools)
                if flags & 0x10 != 0 && d.len() >= 940 {
                    let info = read_u16_z(&d[296..808]);
                    let info = info.trim().to_string();
                    if !info.is_empty() {
                        let raw_title = read_u16_z(&d[812..940]);
                        let title = if !raw_title.trim().is_empty() {
                            raw_title.trim().to_string()
                        } else if !x.tip.trim().is_empty() {
                            x.tip.lines().next().unwrap_or(&x.key).trim().to_string()
                        } else {
                            x.key.trim_end_matches(".exe").to_string()
                        };
                        balloon = Some((title, info));
                    }
                }
            }
            _ => {}
        }
    });
    if let Some((title, info)) = balloon {
        if opt(Opt::NoToasts) == 0 {
            notif::push_local(title, info);
        }
    }
    // Detect rapid icon flashing (e.g. WeChat / QQ message alert) — both for taskbar button orange flash AND hidden-chevron alert
    if let Some((hw, uid, key_low, blank_frame)) = modified_icon {
        let now = now_ms();
        let flashed = ICON_PULSE.with_borrow_mut(|m| {
            let e = m.entry((hw, uid)).or_insert((now, 0));
            if now.saturating_sub(e.0) <= 2500 {
                e.1 = e.1.saturating_add(1);
            } else {
                e.1 = 1;
            }
            e.0 = now;
            blank_frame || e.1 >= 2
        });
        if flashed {
            if !key_low.is_empty() {
                TRAY_FLASH.with_borrow_mut(|m| {
                    m.insert(key_low.clone(), now);
                });
            }
            let on_bar = SHOWN.with_borrow(|s| s.as_ref().is_some_and(|v| v.iter().any(|k| k.eq_ignore_ascii_case(&key_low))));
            if !on_bar && IsWindowVisible(TRAYFLY.get()) == 0 {
                HIDDEN_ALERT.store(true, Relaxed);
            }
        }
    }
}

/// WM_COPYDATA (dwData 3) from Shell_NotifyIconGetRect: u32 magic, u32 op, size, pad, hWnd@16 uID@20 guid@24.
/// Op 1 wants the icon's left / top, op 2 its width / height, packed in one LRESULT.
fn icon_query(d: &[u8]) -> Option<(u32, isize, u32, [u8; 16])> {
    let u = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    (d.len() >= 40).then(|| (u(4), u(16) as i32 as isize, u(20), d[24..40].try_into().unwrap()))
}

/// Tauri's tray library drops a click when Windows cannot say where the icon is (#316). None = not one of ours.
// shortcut: answers with a spot at the pointer (the click being handled), not the drawn slot
unsafe fn icon_rect(d: &[u8]) -> Option<LRESULT> {
    let (op, h, uid, guid) = icon_query(d)?;
    let ours = TAPPS.with_borrow(|t| t.iter().any(|x| if guid != [0; 16] { x.guid == guid } else { x.hwnd as isize == h && x.uid == uid }));
    if !ours {
        return None;
    }
    let mut p: POINT = zeroed();
    GetCursorPos(&mut p);
    let s = sc(24);
    let (a, b) = if op == 1 { (p.x - s / 2, p.y - s / 2) } else { (s, s) };
    Some(((a as u32 & 0xffff) | (b as u32) << 16) as i32 as LRESULT)
}

/// What ITaskbarList asks of the task band, applied to `skip`: DeleteTab (HSHELL_WINDOWDESTROYED for a window that lives
/// on) takes the window's button away, AddTab (HSHELL_WINDOWCREATED) gives it back. Closed windows are forgotten.
/// true = the window's button comes or goes.
fn taskband(skip: &mut Vec<HWND>, code: WPARAM, w: HWND, alive: impl Fn(HWND) -> bool) -> bool {
    skip.retain(|&x| alive(x));
    let had = skip.contains(&w);
    match code {
        2 if !had && alive(w) => skip.push(w),
        1 if had => skip.retain(|&x| x != w),
        _ => return false,
    }
    true
}

pub(crate) unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg != 0 && msg == SH_MSG.get() {
        // ITaskbarList on the task band we named in TaskbandHWND. Tauri's skipTaskbar works this way, and Tauri sends it again
        // when the bar announces itself (TaskbarCreated), so a restarted bar learns it too.
        if SKIP.with_borrow_mut(|s| taskband(s, wp, lp as HWND, |x| IsWindow(x) != 0)) {
            let bar = BAR.load(Relaxed) as HWND;
            if !bar.is_null() && !WIN_DIRTY.replace(true) {
                SetTimer(bar, 8, 30, None);
            }
        }
        return 0;
    }
    if msg == WM_COPYDATA {
        let c = &*(lp as *const Cds);
        if c.dw == 1 && c.cb >= 964 {
            tray_msg(std::slice::from_raw_parts(c.p, c.cb as usize));
            let bar = BAR.load(Relaxed) as HWND;
            if !bar.is_null() {
                InvalidateRect(bar, null(), 0); // immediate repaint for WeChat/QQ tray icon flashes
            }
            let tf = TRAYFLY.get();
            if !tf.is_null() && IsWindowVisible(tf) != 0 {
                InvalidateRect(tf, null(), 0);
            }
            second::invalidate(); // the icons kept on the other monitors' bars
            return 1;
        }
        if c.dw == 3 && c.cb >= 40 {
            if let Some(r) = icon_rect(std::slice::from_raw_parts(c.p, c.cb as usize)) {
                return r;
            }
        }
        // SHAppBarMessage (our own bar's work-area reservation, ABM_SETSTATE...) also goes to "Shell_TrayWnd": hand it to explorer's
        // with a timeout: a hung explorer must not freeze the bar
        let mut r = 0usize;
        SendMessageTimeoutW(find_other("Shell_TrayWnd"), msg, wp, lp, SMTO_ABORTIFHUNG, 2000, &mut r);
        return r as LRESULT;
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

thread_local! {
    static LAST_CLICK: Cell<(usize, u32, u32)> = const { Cell::new((0, 0, 0)) }; // (icon window, icon id, tick) of the last left click
}

/// Posts the same messages explorer would for a click on the icon; the app shows its own window or menu.
pub(crate) unsafe fn tray_click(t: (HWND, u32, u32, u32), left: bool) {
    let (hwnd, uid, cb, ver) = t;
    if cb == 0 {
        return;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    AllowSetForegroundWindow(pid); // so the app can bring its popup menu to the front
    let mut pt: POINT = zeroed();
    GetCursorPos(&mut pt);
    let post = |ev: u32| {
        if ver >= 4 {
            PostMessageW(hwnd, cb, ((pt.x as u32 & 0xffff) | (pt.y as u32) << 16) as usize, (ev | (uid & 0xffff) << 16) as isize);
        } else {
            PostMessageW(hwnd, cb, uid as usize, ev as isize);
        }
    };
    // what Explorer sends: the raw button messages always, plus NIN_SELECT / WM_CONTEXTMENU for version 4. Many apps open
    // only on the button-up or the double click (Steam), so NIN_SELECT alone left them dead (#115).
    let now = windows_sys::Win32::System::SystemInformation::GetTickCount();
    let prev = if left { LAST_CLICK.replace((hwnd as usize, uid, now)) } else { (0, 0, 0) };
    let double = left && (prev.0, prev.1) == (hwnd as usize, uid) && now.wrapping_sub(prev.2) <= GetDoubleClickTime();
    if double {
        LAST_CLICK.set((0, 0, 0)); // a third click starts a new pair
    }
    match (left, ver >= 4) {
        (true, v4) => {
            [WM_LBUTTONDOWN, WM_LBUTTONUP].into_iter().for_each(post);
            if v4 { post(0x400); } // NIN_SELECT
            if double { post(WM_LBUTTONDBLCLK); }
        }
        (false, v4) => {
            [WM_RBUTTONDOWN, WM_RBUTTONUP].into_iter().for_each(post);
            if v4 { post(WM_CONTEXTMENU); }
        }
    }
}

/// Indices into TAPPS of the icons kept on the bar; the rest live in the chevron flyout.
pub(crate) fn bar_idx() -> Vec<usize> {
    let shown = SHOWN.with_borrow(|s| s.clone());
    TAPPS.with_borrow(|t| t.iter().enumerate().filter(|(_, x)| !x.hidden && shown.as_ref().is_some_and(|s| s.contains(&x.key))).map(|(i, _)| i).collect())
}
/// Bar slots of the tray: the chevron plus the icons kept on the bar.
pub(crate) fn tray_count() -> usize {
    bar_idx().len() + 1
}

/// Indices into TAPPS of the icons only the flyout shows (everything not kept on the bar).
pub(crate) fn over_idx() -> Vec<usize> {
    let bar = bar_idx();
    TAPPS.with_borrow(|t| (0..t.len()).filter(|i| !t[*i].hidden && !bar.contains(i)).collect())
}

pub(crate) fn toggle_shown(key: &str) {
    let mut cur = SHOWN.with_borrow(|s| s.clone()).unwrap_or_else(|| TAPPS.with_borrow(|t| bar_idx().into_iter().map(|i| t[i].key.clone()).collect()));
    match cur.iter().position(|k| k == key) {
        Some(p) => drop(cur.remove(p)),
        None => cur.push(key.to_string()),
    }
    let _ = std::fs::write(appdata_file("topbar-tray.txt"), cur.join("\n"));
    SHOWN.set(Some(cur));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_unread_counts_without_matching_years_or_versions() {
        assert_eq!(extract_unread_count("微信 (3)"), Some(3));
        assert_eq!(extract_unread_count("QQ(12)"), Some(12));
        assert_eq!(extract_unread_count("(5) Discord"), Some(5));
        assert_eq!(extract_unread_count("[99+] Telegram"), Some(99));
        assert_eq!(extract_unread_count("您有 4 条新消息"), Some(4));
        assert_eq!(extract_unread_count("7 unread"), Some(7));
        assert_eq!(extract_unread_count("Clash Verge 2.5.10"), None);
        assert_eq!(extract_unread_count("Copyright (2026)"), None);
    }

    #[test]
    fn reads_an_icon_rect_query() {
        // captured from Windows 11 26300
        let mut d = vec![0x23, 0x34, 0x75, 0x34, 2, 0, 0, 0, 0x20, 0, 0, 0, 0, 0, 0, 0, 0x10, 0x02, 0x36, 0, 7, 0, 0, 0];
        assert!(icon_query(&d).is_none());
        d.resize(40, 0);
        assert_eq!(icon_query(&d), Some((2, 0x360210, 7, [0; 16])));
    }

    #[test]
    fn delete_tab_hides_and_add_tab_brings_back() {
        let (a, b, gone) = (1 as HWND, 2 as HWND, 3 as HWND);
        let alive = |x: HWND| x != gone;
        let mut skip = vec![];
        assert!(taskband(&mut skip, 2, a, alive)); // DeleteTab
        assert!(!taskband(&mut skip, 2, a, alive)); // again (Tauri repeats it on TaskbarCreated): nothing new
        assert!(!taskband(&mut skip, 1, b, alive)); // AddTab of a window that kept its button
        assert!(!taskband(&mut skip, 2, gone, alive)); // a closed window
        assert!(!taskband(&mut skip, 4, a, alive)); // ActivateTab and the rest change nothing
        assert_eq!(skip, [a]);
        assert!(taskband(&mut skip, 1, a, alive)); // AddTab
        assert!(skip.is_empty());
        skip.push(gone);
        assert!(!taskband(&mut skip, 1, b, alive));
        assert!(skip.is_empty(), "closed windows are forgotten");
    }
}

// ---------- tray overflow flyout (the chevron): every icon, click / right click work as in the real tray ----------
