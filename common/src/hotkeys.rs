//! Shared Windows & custom keyboard shortcut configuration between `rust-settings` (UI) and `topbar` (`kb_hook`).
//! Stored in `%ProgramData%\WinRust\hotkeys.txt` so elevated `topbar` and normal-rights `rust-settings` share one file.
//! Changes broadcast `changed_msg()` so `topbar` reloads lock-free immediately.
use crate::t;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, PostMessageW, RegisterWindowMessageW};

pub const MOD_CTRL: u8 = 1;
pub const MOD_ALT: u8 = 2;
pub const MOD_SHIFT: u8 = 4;
pub const MOD_WIN: u8 = 8;

/// Broadcast when shortcuts are modified or reset in `rust-settings`.
pub fn changed_msg() -> u32 {
    static M: AtomicU32 = AtomicU32::new(0);
    match M.load(Relaxed) {
        0 => {
            let n: Vec<u16> = "WinRustHotkeysChanged\0".encode_utf16().collect();
            let m = unsafe { RegisterWindowMessageW(n.as_ptr()) };
            M.store(m, Relaxed);
            m
        }
        m => m,
    }
}

/// Broadcast with `wParam = 1` while `rust-settings` is recording a new key combo, `0` when done.
pub fn record_msg() -> u32 {
    static M: AtomicU32 = AtomicU32::new(0);
    match M.load(Relaxed) {
        0 => {
            let n: Vec<u16> = "WinRustHotkeyRecord\0".encode_utf16().collect();
            let m = unsafe { RegisterWindowMessageW(n.as_ptr()) };
            M.store(m, Relaxed);
            m
        }
        m => m,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum HkAction {
    // 1. System & navigation
    StartMenu = 0,
    ShowDesktop = 1,
    FileExplorer = 2,
    Settings = 3,
    QuickPanel = 4,
    NotifCenter = 5,
    RunDialog = 6,
    Search = 7,
    Clipboard = 8,
    PowerMenu = 9,
    LockScreen = 10,
    TaskbarNums = 11,
    InputLang = 12,
    // 2. Screenshots
    Snip = 13,
    SnipAlt = 14, // Shift+Alt+S quick region screenshot
    PrintScreen = 15,
    // 3. Window management & multitasking
    AltTab = 16,
    TaskView = 17,
    SnapLeft = 18,
    SnapRight = 19,
    WinMaximize = 20,
    WinRestore = 21,
    MinimizeAll = 22,
    TileWindows = 23,
    // 4. Power-user tools
    TaskManager = 24,
    BarSettings = 25,
    ProjectDisplay = 26,
    EmojiPanel = 27,
}

pub const COUNT: usize = 28;

pub const ALL: [HkAction; COUNT] = [
    HkAction::StartMenu,
    HkAction::ShowDesktop,
    HkAction::FileExplorer,
    HkAction::Settings,
    HkAction::QuickPanel,
    HkAction::NotifCenter,
    HkAction::RunDialog,
    HkAction::Search,
    HkAction::Clipboard,
    HkAction::PowerMenu,
    HkAction::LockScreen,
    HkAction::TaskbarNums,
    HkAction::InputLang,
    HkAction::Snip,
    HkAction::SnipAlt,
    HkAction::PrintScreen,
    HkAction::AltTab,
    HkAction::TaskView,
    HkAction::SnapLeft,
    HkAction::SnapRight,
    HkAction::WinMaximize,
    HkAction::WinRestore,
    HkAction::MinimizeAll,
    HkAction::TileWindows,
    HkAction::TaskManager,
    HkAction::BarSettings,
    HkAction::ProjectDisplay,
    HkAction::EmojiPanel,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Binding {
    pub enabled: bool,
    pub mods: u8,
    pub vk: u16, // 0 = special built-in multi-key chord (toggle-only)
}

impl Binding {
    pub const fn new(enabled: bool, mods: u8, vk: u16) -> Self {
        Self { enabled, mods, vk }
    }
    fn pack(self) -> u32 {
        ((self.enabled as u32) << 31) | ((self.mods as u32 & 0xF) << 16) | (self.vk as u32)
    }
    fn unpack(v: u32) -> Self {
        Self {
            enabled: (v >> 31) != 0,
            mods: ((v >> 16) & 0xF) as u8,
            vk: (v & 0xFFFF) as u16,
        }
    }
    pub fn matches(self, mods: u8, vk: u16) -> bool {
        self.enabled && self.vk != 0 && self.mods == mods && self.vk == vk
    }
}

pub fn default_binding(a: HkAction) -> Binding {
    use HkAction::*;
    match a {
        StartMenu => Binding::new(true, 0, 0),
        ShowDesktop => Binding::new(true, MOD_WIN, b'D' as u16),
        FileExplorer => Binding::new(true, MOD_WIN, b'E' as u16),
        Settings => Binding::new(true, MOD_WIN, b'I' as u16),
        QuickPanel => Binding::new(true, MOD_WIN, b'A' as u16),
        NotifCenter => Binding::new(true, MOD_WIN, b'N' as u16),
        RunDialog => Binding::new(true, MOD_WIN, b'R' as u16),
        Search => Binding::new(true, MOD_WIN, b'S' as u16),
        Clipboard => Binding::new(true, MOD_WIN, b'V' as u16),
        PowerMenu => Binding::new(true, MOD_WIN, b'X' as u16),
        LockScreen => Binding::new(true, MOD_CTRL | MOD_ALT, b'L' as u16), // Win+L is kernel-reserved; Ctrl+Alt+L or custom works everywhere
        TaskbarNums => Binding::new(true, 0, 0),
        InputLang => Binding::new(true, 0, 0),
        Snip => Binding::new(true, MOD_WIN | MOD_SHIFT, b'S' as u16),
        SnipAlt => Binding::new(true, MOD_SHIFT | MOD_ALT, b'S' as u16), // Shift + Alt + S region screenshot
        PrintScreen => Binding::new(true, 0, 0x2C), // VK_SNAPSHOT (PrtSc)
        AltTab => Binding::new(true, 0, 0),
        TaskView => Binding::new(true, MOD_WIN, 0x09), // VK_TAB
        SnapLeft => Binding::new(true, MOD_WIN, 0x25), // VK_LEFT
        SnapRight => Binding::new(true, MOD_WIN, 0x27), // VK_RIGHT
        WinMaximize => Binding::new(true, MOD_WIN, 0x26), // VK_UP
        WinRestore => Binding::new(true, MOD_WIN, 0x28), // VK_DOWN
        MinimizeAll => Binding::new(true, MOD_WIN, b'M' as u16),
        TileWindows => Binding::new(true, MOD_CTRL | MOD_ALT, b'T' as u16),
        TaskManager => Binding::new(true, MOD_CTRL | MOD_SHIFT, 0x1B), // VK_ESCAPE
        BarSettings => Binding::new(true, MOD_CTRL | MOD_ALT, 0xBC), // ','
        ProjectDisplay => Binding::new(true, MOD_WIN, b'P' as u16),
        EmojiPanel => Binding::new(true, MOD_WIN, 0xBE), // '.'
    }
}

pub fn action_key(a: HkAction) -> &'static str {
    use HkAction::*;
    match a {
        StartMenu => "start",
        ShowDesktop => "desktop",
        FileExplorer => "explorer",
        Settings => "settings",
        QuickPanel => "quick",
        NotifCenter => "notif",
        RunDialog => "run",
        Search => "search",
        Clipboard => "clipboard",
        PowerMenu => "power_menu",
        LockScreen => "lock",
        TaskbarNums => "taskbar_nums",
        InputLang => "input_lang",
        Snip => "snip",
        SnipAlt => "snip_alt",
        PrintScreen => "prtsc",
        AltTab => "alt_tab",
        TaskView => "task_view",
        SnapLeft => "snap_left",
        SnapRight => "snap_right",
        WinMaximize => "win_max",
        WinRestore => "win_restore",
        MinimizeAll => "min_all",
        TileWindows => "tile",
        TaskManager => "taskmgr",
        BarSettings => "bar_settings",
        ProjectDisplay => "project",
        EmojiPanel => "emoji",
    }
}

pub fn customizable(a: HkAction) -> bool {
    default_binding(a).vk != 0
}

pub fn fixed_label(a: HkAction) -> &'static str {
    match a {
        HkAction::StartMenu => "Win",
        HkAction::TaskbarNums => "Win + 1..9",
        HkAction::InputLang => "Win + Space",
        HkAction::AltTab => "Alt + Tab",
        _ => "",
    }
}

pub fn vk_name(vk: u16) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x70..=0x7B => format!("F{}", vk - 0x6F),
        0x1B => "Esc".into(),
        0x20 => "Space".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x08 => "Backspace".into(),
        0x2D => "Ins".into(),
        0x2E => "Del".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PgUp".into(),
        0x22 => "PgDn".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x2C => "PrtSc".into(),
        0xBC => ",".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xBA => ";".into(),
        0xBB => "=".into(),
        0xBD => "-".into(),
        0xDB => "[".into(),
        0xDD => "]".into(),
        0xC0 => "`".into(),
        _ => format!("0x{vk:02X}"),
    }
}

pub fn format_binding(a: HkAction, b: Binding) -> String {
    let key = if b.vk == 0 {
        fixed_label(a).to_string()
    } else {
        let mut parts: Vec<String> = Vec::new();
        if b.mods & MOD_WIN != 0 {
            parts.push("Win".into());
        }
        if b.mods & MOD_CTRL != 0 {
            parts.push("Ctrl".into());
        }
        if b.mods & MOD_ALT != 0 {
            parts.push("Alt".into());
        }
        if b.mods & MOD_SHIFT != 0 {
            parts.push("Shift".into());
        }
        parts.push(vk_name(b.vk));
        parts.join(" + ")
    };
    if b.enabled {
        key
    } else {
        format!("{key} ({})", t!("выкл", "off", ja: "オフ", pt: "off", zh: "已禁用"))
    }
}

pub fn is_modifier_vk(vk: u16) -> bool {
    matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

static SLOTS: std::sync::OnceLock<[AtomicU32; COUNT]> = std::sync::OnceLock::new();

fn file_path() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("hotkeys.txt"))
}

fn parse_file(text: &str) -> [Binding; COUNT] {
    let mut arr = std::array::from_fn(|i| default_binding(ALL[i]));
    for line in text.lines() {
        let mut f = line.trim().split('\t');
        let Some(k) = f.next() else { continue };
        let Some(idx) = ALL.iter().position(|&a| action_key(a) == k) else { continue };
        let enabled = f.next().and_then(|s| s.parse::<u8>().ok()).map_or(true, |v| v != 0);
        let mods = f.next().and_then(|s| s.parse::<u8>().ok()).unwrap_or(arr[idx].mods);
        let vk = f.next().and_then(|s| s.parse::<u16>().ok()).unwrap_or(arr[idx].vk);
        arr[idx] = Binding {
            enabled,
            mods: if customizable(ALL[idx]) { mods & 0xF } else { 0 },
            vk: if customizable(ALL[idx]) && vk != 0 { vk } else { arr[idx].vk },
        };
    }
    arr
}

fn slots() -> &'static [AtomicU32; COUNT] {
    SLOTS.get_or_init(|| {
        let text = file_path().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        let arr = parse_file(&text);
        std::array::from_fn(|i| AtomicU32::new(arr[i].pack()))
    })
}

/// Re-reads `%ProgramData%\WinRust\hotkeys.txt` into the lock-free atomic table (called when `changed_msg()` arrives).
pub fn reload() {
    let text = file_path().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    let arr = parse_file(&text);
    let s = slots();
    for i in 0..COUNT {
        s[i].store(arr[i].pack(), Relaxed);
    }
}

pub fn get(a: HkAction) -> Binding {
    Binding::unpack(slots()[a as usize].load(Relaxed))
}

pub fn enabled(a: HkAction) -> bool {
    get(a).enabled
}

fn save_and_broadcast() {
    if let Some(f) = file_path() {
        let _ = f.parent().map(std::fs::create_dir_all);
        let mut out = String::new();
        for a in ALL {
            let b = get(a);
            out.push_str(&format!("{}\t{}\t{}\t{}\n", action_key(a), b.enabled as u8, b.mods, b.vk));
        }
        let _ = std::fs::write(f, out);
    }
    unsafe { PostMessageW(HWND_BROADCAST, changed_msg(), 0, 0) };
}

pub fn set_enabled(a: HkAction, on: bool) {
    let mut b = get(a);
    b.enabled = on;
    slots()[a as usize].store(b.pack(), Relaxed);
    save_and_broadcast();
}

pub fn set_combo(a: HkAction, mods: u8, vk: u16) {
    if !customizable(a) || vk == 0 {
        return;
    }
    let b = Binding { enabled: true, mods: mods & 0xF, vk };
    slots()[a as usize].store(b.pack(), Relaxed);
    save_and_broadcast();
}

pub fn reset_all() {
    let s = slots();
    for a in ALL {
        s[a as usize].store(default_binding(a).pack(), Relaxed);
    }
    if let Some(f) = file_path() {
        let _ = std::fs::remove_file(f);
    }
    unsafe { PostMessageW(HWND_BROADCAST, changed_msg(), 0, 0) };
}

/// Finds a customizable action matching `(mods, vk)`.
pub fn find_match(mods: u8, vk: u16) -> Option<HkAction> {
    ALL.into_iter().find(|&a| customizable(a) && get(a).matches(mods, vk))
}

/// Tells `topbar`'s global keyboard hook to pause (`true`) or resume (`false`) while `rust-settings` records a combo.
pub fn notify_recording(on: bool) {
    unsafe { PostMessageW(HWND_BROADCAST, record_msg(), on as usize, 0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_pack_and_parse_round_trip() {
        let b = Binding::new(true, MOD_SHIFT | MOD_ALT, b'S' as u16);
        assert_eq!(Binding::unpack(b.pack()), b);
        let parsed = parse_file("desktop\t0\t8\t68\nsnip_alt\t1\t6\t83\n");
        assert!(!parsed[HkAction::ShowDesktop as usize].enabled);
        assert_eq!(parsed[HkAction::SnipAlt as usize], Binding::new(true, MOD_SHIFT | MOD_ALT, b'S' as u16));
    }

    #[test]
    fn formats_shortcut_names() {
        assert_eq!(format_binding(HkAction::Snip, default_binding(HkAction::Snip)), "Win + Shift + S");
        assert_eq!(format_binding(HkAction::SnipAlt, default_binding(HkAction::SnipAlt)), "Alt + Shift + S");
        assert_eq!(format_binding(HkAction::TaskManager, default_binding(HkAction::TaskManager)), "Ctrl + Shift + Esc");
        assert_eq!(format_binding(HkAction::PrintScreen, default_binding(HkAction::PrintScreen)), "PrtSc");
        assert_eq!(format_binding(HkAction::StartMenu, default_binding(HkAction::StartMenu)), "Win");
    }
}
