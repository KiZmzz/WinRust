//! topbar: run (split out of main.rs; shares its items through `super::*`).
use super::*;

static LAST_HK_VK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static WIN_DOWN: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0); // LWin 1, RWin 2, from every event the hook sees

/// The Win keys Windows still holds down although their release already went by.
fn stuck_win(seen: u8, system: u8) -> u8 {
    system & !seen
}

/// The Windows "Run" box. `rundll32 shell32.dll,#61` cannot do it: ordinal 61 is RunFileDlg(hwnd, icon, dir, title,
/// prompt, flags) and rundll32 passes other arguments. Its own thread: the box runs a modal loop until closed.
pub(crate) fn run_dialog() {
    std::thread::spawn(|| unsafe {
        let sh = LoadLibraryW(wide("shell32.dll").as_ptr());
        if let Some(f) = GetProcAddress(sh, 61 as *const u8) {
            type RunFileDlg = unsafe extern "system" fn(HWND, HICON, *const u16, *const u16, *const u16, u32);
            std::mem::transmute::<_, RunFileDlg>(f)(null_mut(), null_mut(), null(), null(), null(), 0);
        }
    });
}

/// Win+R and the Start menu's "Run": rs-launcher's own Run mode when it runs (history, folder completion, the WinRust
/// look), else the Windows box.
pub(crate) unsafe fn run_box() {
    let mut h: HWND = null_mut();
    EnumWindows(Some(find_launcher), &mut h as *mut _ as LPARAM);
    if h.is_null() {
        return run_dialog();
    }
    let mut pid = 0;
    GetWindowThreadProcessId(h, &mut pid);
    AllowSetForegroundWindow(pid); // the card must take the keyboard, or the typing goes to the window below
    PostMessageW(h, WM_HOTKEY, 2, 0); // id 2: Run mode (1 is its Alt+Space)
}

/// Win key on its own opens our Start. Runs on its own thread so a busy bar can never stall the system keyboard.
pub(crate) unsafe extern "system" fn kb_hook(n: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if n >= 0 {
        let k = &*(l as *const KBDLLHOOKSTRUCT);
        let down0 = w == WM_KEYDOWN as usize || w == WM_SYSKEYDOWN as usize;
        // without explorer nobody handles the volume keys, and Surface's power + volume-up arrives as an injected Win+PrtSc
        // (the injected events are skipped below, so these two are taken before that check)
        if !EXPLORER_UP.load(Relaxed) {
            let vol = [(VK_VOLUME_UP, 0), (VK_VOLUME_DOWN, 1), (VK_VOLUME_MUTE, 2)].into_iter().find(|&(vk, _)| k.vkCode == vk as u32);
            if let Some((_, v)) = vol {
                if down0 {
                    PostMessageW(BAR.load(Relaxed) as HWND, VOLKEY, v, 0);
                }
                return 1;
            }
            if k.vkCode == VK_SNAPSHOT as u32 && k.flags & LLKHF_INJECTED != 0 {
                if down0 {
                    PostMessageW(BAR.load(Relaxed) as HWND, SNIP, 1, 0);
                }
                return 1;
            }
        }
        let win_bit = match k.vkCode as u16 { VK_LWIN => 1, VK_RWIN => 2, _ => 0 };
        if win_bit != 0 {
            if down0 { WIN_DOWN.fetch_or(win_bit, Relaxed) } else { WIN_DOWN.fetch_and(!win_bit, Relaxed) };
        } else if down0 && k.flags & LLKHF_INJECTED == 0 {
            // a lost release leaves Win held: typing G then opened the Game Bar (#308)
            let sys = (GetAsyncKeyState(VK_LWIN as i32) < 0) as u8 | ((GetAsyncKeyState(VK_RWIN as i32) < 0) as u8) << 1;
            let stuck = stuck_win(WIN_DOWN.load(Relaxed), sys);
            for (bit, vk) in [(1, VK_LWIN), (2, VK_RWIN)] {
                if stuck & bit != 0 {
                    win_release(vk);
                }
            }
        }
        if k.flags & LLKHF_INJECTED == 0 {
            // While rust-settings is recording a new key combo, yield cleanly so its recorder hook gets the exact keys
            if HK_PAUSED.load(Relaxed) {
                return CallNextHookEx(null_mut(), n, w, l);
            }
            let held = |vk: u16| GetAsyncKeyState(vk as i32) < 0;
            let vk16 = k.vkCode as u16;
            let mods: u8 = (held(VK_CONTROL) as u8)
                | ((held(VK_MENU) as u8) << 1)
                | ((held(VK_SHIFT) as u8) << 2)
                | (((held(VK_LWIN) || held(VK_RWIN)) as u8) << 3);

            if !down0 && LAST_HK_VK.load(Relaxed) == k.vkCode {
                LAST_HK_VK.store(0, Relaxed);
                return 1;
            }

            // Configurable Windows & custom shortcuts (28 actions, including Shift+Alt+S quick screenshot!)
            if down0 {
                if let Some(act) = hotkeys::find_match(mods, vk16) {
                    use hotkeys::HkAction;
                    // For EmojiPanel (Win+.) when Explorer is running and it's bound to default Win+., let Windows show its native emoji picker
                    if act == HkAction::EmojiPanel && EXPLORER_UP.load(Relaxed) && mods == hotkeys::MOD_WIN && vk16 == 0xBE {
                        WIN_ALONE.store(false, Relaxed);
                        return CallNextHookEx(null_mut(), n, w, l);
                    }
                    // For PrintScreen when Explorer is running and bound to plain PrtSc, let PrtScRegion option decide
                    if act == HkAction::PrintScreen && EXPLORER_UP.load(Relaxed) && mods == 0 && vk16 == VK_SNAPSHOT && opt(Opt::PrtScRegion) == 0 {
                        return CallNextHookEx(null_mut(), n, w, l);
                    }
                    let launcher = if act == HkAction::Search {
                        let h = FindWindowW(wide("rs_launcher").as_ptr(), null());
                        (!h.is_null()).then_some(h)
                    } else {
                        None
                    };
                    let suppress_win = mods & hotkeys::MOD_WIN != 0;
                    if LAST_HK_VK.swap(k.vkCode, Relaxed) != k.vkCode {
                        if suppress_win {
                            WIN_ALONE.store(false, Relaxed);
                            keybd_event(0xE8, 0, 0, 0);
                            keybd_event(0xE8, 0, KEYEVENTF_KEYUP, 0);
                        }
                        let bar = BAR.load(Relaxed) as HWND;
                        match act {
                            HkAction::RunDialog => run_box(),
                            HkAction::Search => {
                                if let Some(h) = launcher {
                                    let mut pid = 0;
                                    GetWindowThreadProcessId(h, &mut pid);
                                    AllowSetForegroundWindow(pid);
                                    PostMessageW(h, WM_HOTKEY, 1, 0);
                                } else {
                                    PostMessageW(bar, HK_CMD, act as usize, 0);
                                }
                            }
                            HkAction::Snip | HkAction::SnipAlt => { PostMessageW(bar, SNIP, 0, 0); }
                            HkAction::PrintScreen => { PostMessageW(bar, SNIP, 1, 0); }
                            HkAction::Clipboard => { PostMessageW(bar, WIN_V, 0, 0); }
                            HkAction::PowerMenu => { PostMessageW(bar, WIN_X, 0, 0); }
                            HkAction::TileWindows => { PostMessageW(bar, TILE_WINDOWS, 0, 0); }
                            _ => { PostMessageW(bar, HK_CMD, act as usize, 0); }
                        }
                    }
                    return 1;
                }
            }

            // Win+1..9: the n-th app button of the bar (Windows 11 taskbar behaviour)
            if hotkeys::enabled(hotkeys::HkAction::TaskbarNums) && (0x31..=0x39).contains(&k.vkCode) && (held(VK_LWIN) || held(VK_RWIN)) && !held(VK_CONTROL) && !held(VK_MENU) && !held(VK_SHIFT) {
                if down0 {
                    WIN_ALONE.store(false, Relaxed);
                    keybd_event(0xE8, 0, 0, 0); // a key between Win down and up: no Start menu on release
                    keybd_event(0xE8, 0, KEYEVENTF_KEYUP, 0);
                    PostMessageW(BAR.load(Relaxed) as HWND, WIN_NUM, k.vkCode as usize - 0x31, 0);
                }
                return 1;
            }
            // Win+Space / Win+Shift+Space: without explorer nobody switches the keyboard layout (Alt+Shift still works, the
            // system handles that one itself). Our own Start in front: the system switcher's request never reaches the elevated
            // bar (UIPI drops it), so it is done here too (#105).
            if hotkeys::enabled(hotkeys::HkAction::InputLang) && (!EXPLORER_UP.load(Relaxed) || own_foreground()) && k.vkCode == VK_SPACE as u32 && (held(VK_LWIN) || held(VK_RWIN)) && !held(VK_CONTROL) && !held(VK_MENU) {
                if down0 {
                    WIN_ALONE.store(false, Relaxed);
                    keybd_event(0xE8, 0, 0, 0); // a key between Win down and up: no Start menu on release
                    keybd_event(0xE8, 0, KEYEVENTF_KEYUP, 0);
                    PostMessageW(BAR.load(Relaxed) as HWND, NEXT_LANG, held(VK_SHIFT) as usize, 0);
                }
                return 1;
            }
            let down = w == WM_KEYDOWN as usize || w == WM_SYSKEYDOWN as usize;
            let bar = BAR.load(Relaxed) as HWND;
            // Alt+Tab: our own switcher (can be switched off in Bar Settings -> Shortcuts).
            if hotkeys::enabled(hotkeys::HkAction::AltTab) && k.vkCode == VK_TAB as u32 && k.flags & LLKHF_ALTDOWN != 0 && GetAsyncKeyState(VK_CONTROL as i32) >= 0 {
                if down {
                    SWITCHING.store(true, Relaxed);
                    PostMessageW(bar, ALT_TAB, (GetAsyncKeyState(VK_SHIFT as i32) < 0) as usize, 0);
                }
                return 1;
            }
            if SWITCHING.load(Relaxed) {
                if k.vkCode == VK_ESCAPE as u32 && down {
                    SWITCHING.store(false, Relaxed);
                    PostMessageW(bar, ALT_UP, 1, 0);
                    return 1;
                }
                // the switcher owns these keys while open (they must not reach the app behind it, #92)
                if matches!(k.vkCode as u16, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_DELETE | VK_RETURN) {
                    if down {
                        match k.vkCode as u16 {
                            VK_LEFT | VK_UP => { PostMessageW(bar, ALT_TAB, 1, 0); }
                            VK_RIGHT | VK_DOWN => { PostMessageW(bar, ALT_TAB, 0, 0); }
                            VK_DELETE => { PostMessageW(bar, ALT_UP, 2, 0); }
                            _ => {
                                // Enter: switch now; the Alt release afterwards must not open the menu bar
                                SWITCHING.store(false, Relaxed);
                                PostMessageW(bar, ALT_UP, 0, 0);
                                keys(&[0xE8]);
                            }
                        }
                    }
                    return 1;
                }
                if matches!(k.vkCode as u16, VK_LMENU | VK_RMENU | VK_MENU) && !down {
                    SWITCHING.store(false, Relaxed);
                    keys(&[0xE8]); // the target app must not take the lone Alt release as "open the menu bar"
                    PostMessageW(bar, ALT_UP, 0, 0);
                }
            }
            if k.vkCode == VK_LWIN as u32 || k.vkCode == VK_RWIN as u32 {
                if down {
                    WIN_ALONE.store(true, Relaxed);
                } else if WIN_ALONE.swap(false, Relaxed) {
                    if hotkeys::enabled(hotkeys::HkAction::StartMenu) {
                        let sent = win_release(k.vkCode as u16);
                        PostMessageW(BAR.load(Relaxed) as HWND, WIN_START, 0, 0);
                        if sent {
                            return 1; // not sent (UIPI, secure desktop): the real release must get through
                        }
                    } else {
                        // StartMenu shortcut disabled (e.g. gaming mode): swallow lone Win so Windows Start doesn't interrupt either
                        let sent = win_release(k.vkCode as u16);
                        if sent {
                            return 1;
                        }
                    }
                }
            } else if down {
                WIN_ALONE.store(false, Relaxed); // Win+something else: a shortcut, not a Start press
            }
        }
    }
    CallNextHookEx(null_mut(), n, w, l)
}

#[cfg(test)]
mod tests {
    use super::stuck_win;

    #[test]
    fn only_a_released_win_key_is_stuck() {
        assert_eq!(stuck_win(0, 1), 1);
        assert_eq!(stuck_win(1, 1), 0); // really held
        assert_eq!(stuck_win(2, 3), 1);
        assert_eq!(stuck_win(1, 0), 0); // Windows cannot say (an elevated app in front)
    }
}

// ---------- drawing ----------
