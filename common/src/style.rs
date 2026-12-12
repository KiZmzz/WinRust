//! The UI style shared by the WinRust programs: %ProgramData%\WinRust\style.txt holds its name (the topbar settings window writes it).
//! Programs re-read it at most once a second and repaint at once on the broadcast `set_style` sends (`msg()`).
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, PostMessageW, RegisterWindowMessageW};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    Normal,
    Terminal, // monospace, green on black, square corners
    Dock,     // the bar is a floating pill in the middle
    Tiling,   // a thin status strip at the top, windows side by side
    Road,     // "White road": light ivory, faint triangles in the background
    Ruby,     // deep ruby, a smooth glossy gradient
    Win98,    // BETA: classic grey, navy accent, square corners, Tahoma
    Win7,     // BETA: Aero-like glass blue
}

pub const ALL: [Style; 8] = [Style::Normal, Style::Terminal, Style::Dock, Style::Tiling, Style::Road, Style::Ruby, Style::Win98, Style::Win7];

impl Style {
    pub fn name(self) -> &'static str {
        match self {
            Style::Normal => "normal",
            Style::Terminal => "terminal",
            Style::Dock => "dock",
            Style::Tiling => "tiling",
            Style::Road => "road",
            Style::Ruby => "ruby",
            Style::Win98 => "win98",
            Style::Win7 => "win7",
        }
    }
    /// Unknown or empty text (no file yet, a hand edit) is the normal style.
    pub fn parse(s: &str) -> Style {
        ALL.into_iter().find(|v| v.name().eq_ignore_ascii_case(s.trim())).unwrap_or(Style::Normal)
    }
    /// Square corners everywhere.
    // only the terminal keeps the monospace, square look; tiling uses the same sans and rounded shapes as the rest
    pub fn square(self) -> bool {
        matches!(self, Style::Terminal | Style::Win98)
    }
    /// Still unfinished: the menu marks it with a red BETA.
    pub fn beta(self) -> bool {
        matches!(self, Style::Win98 | Style::Win7)
    }
    pub fn mono(self) -> bool {
        self == Style::Terminal
    }
    /// Dark text on a light background.
    pub fn light(self) -> bool {
        matches!(self, Style::Road | Style::Win98)
    }
}

static CUR: AtomicU8 = AtomicU8::new(u8::MAX); // index into ALL; MAX = not read yet
static READ_AT: AtomicU64 = AtomicU64::new(0); // when the file was last read, ms since the epoch

fn file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("style.txt"))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn store(s: Style) {
    CUR.store(ALL.iter().position(|&v| v == s).unwrap_or(0) as u8, Relaxed);
    READ_AT.store(now_ms(), Relaxed);
}

/// Reads the file again now (on the "style changed" broadcast).
pub fn reload() {
    crate::reload_lang(); // the same broadcast also announces a language switch
    // WINRUST_STYLE overrides the file for this process only (to look at a style without switching every window)
    let name = std::env::var("WINRUST_STYLE").ok().or_else(|| file().and_then(|f| std::fs::read_to_string(f).ok()));
    store(Style::parse(&name.unwrap_or_default()));
}

/// The current style. The file is read again at most once a second, so a program that missed the broadcast still follows.
pub fn style() -> Style {
    if CUR.load(Relaxed) == u8::MAX || now_ms().saturating_sub(READ_AT.load(Relaxed)) > 1000 {
        reload();
    }
    ALL[CUR.load(Relaxed) as usize % ALL.len()]
}

/// Switches this process, writes the choice and tells the other WinRust windows to repaint in it.
pub fn set_style(s: Style) {
    store(s);
    if let Some(f) = file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, s.name());
    }
    unsafe { PostMessageW(HWND_BROADCAST, msg(), 0, 0) };
}

/// When the bar gets out of the way (#458: it used to be one on/off switch).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hide {
    /// Always on screen, even under a fullscreen app.
    Never,
    /// Only under a fullscreen app (game, F11 video, presentation) — the default.
    Fullscreen,
    /// When the pointer leaves it; it comes back at the screen edge.
    Away,
    /// Both of the above.
    Both,
}

impl Hide {
    pub fn name(self) -> &'static str {
        match self {
            Hide::Never => "never",
            Hide::Fullscreen => "fullscreen",
            Hide::Away => "away",
            Hide::Both => "both",
        }
    }
    /// Unknown or empty text is the default: hide under a fullscreen app only.
    pub fn parse(s: &str) -> Hide {
        match s.trim().to_ascii_lowercase().as_str() {
            "never" => Hide::Never,
            "away" => Hide::Away,
            "both" => Hide::Both,
            _ => Hide::Fullscreen,
        }
    }
    /// Hides when the pointer is away from the bar.
    pub fn away(self) -> bool {
        matches!(self, Hide::Away | Hide::Both)
    }
    /// Hides under a fullscreen app.
    pub fn fullscreen(self) -> bool {
        matches!(self, Hide::Fullscreen | Hide::Both)
    }
}

fn hide_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("hide.txt"))
}

fn autohide_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("autohide.txt"))
}

/// When the bar hides (%ProgramData%\WinRust\hide.txt). An install that still has only the old autohide.txt keeps its
/// setting: "1" there meant "away" as well as fullscreen. Re-read once a second.
pub fn hide() -> Hide {
    if now_ms().saturating_sub(HIDE_AT.load(Relaxed)) > 1000 {
        let read = hide_file().and_then(|f| std::fs::read_to_string(f).ok()).map(|s| Hide::parse(&s));
        let old = autohide_file().and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|s| s.trim() == "1");
        HIDE.store((read.unwrap_or(if old { Hide::Both } else { Hide::Fullscreen }) as u8) + 1, Relaxed);
        HIDE_AT.store(now_ms(), Relaxed);
    }
    match HIDE.load(Relaxed) {
        1 => Hide::Never,
        3 => Hide::Away,
        4 => Hide::Both,
        _ => Hide::Fullscreen,
    }
}

static HIDE: AtomicU8 = AtomicU8::new(0); // 0 = not read yet, else Hide + 1
static HIDE_AT: AtomicU64 = AtomicU64::new(0);

pub fn set_hide(h: Hide) {
    HIDE.store(h as u8 + 1, Relaxed);
    HIDE_AT.store(now_ms(), Relaxed);
    if let Some(f) = hide_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, h.name());
    }
    // the old switch is no longer read once hide.txt exists: drop it so it cannot come back on a downgrade
    if let Some(f) = autohide_file() {
        let _ = std::fs::remove_file(f);
    }
}

/// The bar hides when the pointer is away and comes back at the screen edge. Kept for the callers that only need that half.
pub fn autohide() -> bool {
    hide().away()
}

/// The bar hides under a fullscreen app.
pub fn hides_fullscreen() -> bool {
    hide().fullscreen()
}

pub fn set_autohide(on: bool) {
    set_hide(if on { Hide::Both } else { Hide::Fullscreen });
}

fn left_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("align-left.txt"))
}

static LEFT: AtomicU8 = AtomicU8::new(0);
static LEFT_AT: AtomicU64 = AtomicU64::new(0);

/// Start and the pinned apps sit at the bar's left end, like Windows 10 (off unless the file says 1). Re-read once a second.
pub fn align_left() -> bool {
    if now_ms().saturating_sub(LEFT_AT.load(Relaxed)) > 1000 {
        LEFT.store(left_file().and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|s| s.trim() == "1") as u8, Relaxed);
        LEFT_AT.store(now_ms(), Relaxed);
    }
    LEFT.load(Relaxed) == 1
}

pub fn set_align_left(on: bool) {
    LEFT.store(on as u8, Relaxed);
    LEFT_AT.store(now_ms(), Relaxed);
    if let Some(f) = left_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, if on { "1" } else { "0" });
    }
}

fn start_left_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("start-left.txt"))
}

static START_LEFT: AtomicU8 = AtomicU8::new(0);
static START_LEFT_AT: AtomicU64 = AtomicU64::new(0);

/// Start (Windows) button sits at the bar's far left end next to the gear, even when app buttons stay centered. Re-read once a second.
pub fn start_left() -> bool {
    if now_ms().saturating_sub(START_LEFT_AT.load(Relaxed)) > 1000 {
        START_LEFT.store(start_left_file().and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|s| s.trim() == "1") as u8, Relaxed);
        START_LEFT_AT.store(now_ms(), Relaxed);
    }
    START_LEFT.load(Relaxed) == 1
}

pub fn set_start_left(on: bool) {
    START_LEFT.store(on as u8, Relaxed);
    START_LEFT_AT.store(now_ms(), Relaxed);
    if let Some(f) = start_left_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, if on { "1" } else { "0" });
    }
}

/// Which screen edge the topbar sits on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Bottom,
    Top,
    Left,
    Right,
}

impl Side {
    pub fn parse(s: &str) -> Side {
        match s.trim().to_ascii_lowercase().as_str() {
            "top" => Side::Top,
            "left" => Side::Left,
            "right" => Side::Right,
            _ => Side::Bottom,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Side::Bottom => "bottom",
            Side::Top => "top",
            Side::Left => "left",
            Side::Right => "right",
        }
    }
}

fn side_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("side.txt"))
}

static SIDE: AtomicU8 = AtomicU8::new(0);
static SIDE_AT: AtomicU64 = AtomicU64::new(0);

fn side_code(s: Side) -> u8 {
    match s {
        Side::Bottom => 0,
        Side::Left => 1,
        Side::Right => 2,
        Side::Top => 3,
    }
}

/// The bar's edge (bottom unless %ProgramData%\WinRust\side.txt names another edge). Re-read once a second.
pub fn side() -> Side {
    if now_ms().saturating_sub(SIDE_AT.load(Relaxed)) > 1000 {
        let s = side_file().and_then(|f| std::fs::read_to_string(f).ok()).map_or(Side::Bottom, |s| Side::parse(&s));
        SIDE.store(side_code(s), Relaxed);
        SIDE_AT.store(now_ms(), Relaxed);
    }
    match SIDE.load(Relaxed) {
        1 => Side::Left,
        2 => Side::Right,
        3 => Side::Top,
        _ => Side::Bottom,
    }
}

pub fn set_side(s: Side) {
    SIDE.store(side_code(s), Relaxed);
    SIDE_AT.store(now_ms(), Relaxed);
    if let Some(f) = side_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, s.name());
    }
}

/// The broadcast message a window gets when the style changed: call `reload()` and repaint.
pub fn msg() -> u32 {
    static M: AtomicU32 = AtomicU32::new(0);
    match M.load(Relaxed) {
        0 => {
            let n: Vec<u16> = "WinRustStyleChanged\0".encode_utf16().collect();
            let m = unsafe { RegisterWindowMessageW(n.as_ptr()) };
            M.store(m, Relaxed);
            m
        }
        m => m,
    }
}

/// Colours of one style, as COLORREF (0x00BBGGRR) like GDI wants them.
#[derive(Clone, Copy)]
pub struct Pal {
    pub bg: u32,
    pub line: u32,
    pub hover: u32,
    pub active: u32,
    pub accent: u32,
    pub text: u32,
    pub dim: u32,
}

pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

/// Format a COLORREF (0x00BBGGRR) as `#RRGGBB`.
pub fn hex(c: u32) -> String {
    format!("#{:02X}{:02X}{:02X}", c & 255, (c >> 8) & 255, (c >> 16) & 255)
}

/// In the order of `ALL`. Soft minimalist, low-saturation surfaces and restrained accents.
pub const PALS: [Pal; 8] = [
    // normal: soft warm slate with muted mist-blue accent
    Pal { bg: rgb(25, 27, 31), line: rgb(50, 54, 62), hover: rgb(36, 39, 45), active: rgb(45, 49, 57), accent: rgb(110, 162, 224), text: rgb(238, 240, 244), dim: rgb(146, 152, 164) },
    // terminal: green on black
    Pal { bg: rgb(8, 11, 9), line: rgb(30, 48, 35), hover: rgb(16, 28, 20), active: rgb(22, 38, 27), accent: rgb(74, 222, 128), text: rgb(204, 232, 212), dim: rgb(98, 132, 108) },
    // dock: soft midnight ink with muted periwinkle
    Pal { bg: rgb(21, 23, 30), line: rgb(44, 48, 62), hover: rgb(32, 35, 46), active: rgb(41, 44, 58), accent: rgb(138, 148, 234), text: rgb(238, 240, 246), dim: rgb(142, 147, 166) },
    // tiling: soft charcoal with warm honey amber
    Pal { bg: rgb(22, 23, 27), line: rgb(44, 47, 54), hover: rgb(32, 34, 40), active: rgb(41, 44, 51), accent: rgb(232, 178, 92), text: rgb(230, 232, 237), dim: rgb(134, 139, 152) },
    // white road: warm ivory with muted gold
    Pal { bg: rgb(247, 245, 240), line: rgb(226, 220, 209), hover: rgb(239, 235, 226), active: rgb(232, 226, 214), accent: rgb(176, 138, 66), text: rgb(36, 34, 30), dim: rgb(126, 120, 108) },
    // ruby: soft deep garnet surfaces, muted rose-ruby accent, warm ivory-rose text
    Pal { bg: rgb(29, 13, 19), line: rgb(72, 32, 46), hover: rgb(48, 20, 31), active: rgb(61, 26, 40), accent: rgb(222, 92, 116), text: rgb(248, 238, 241), dim: rgb(178, 136, 148) },
    // win98: button-face grey, navy title colour
    Pal { bg: rgb(192, 192, 192), line: rgb(128, 128, 128), hover: rgb(212, 208, 200), active: rgb(160, 160, 160), accent: rgb(0, 0, 128), text: rgb(0, 0, 0), dim: rgb(64, 64, 64) },
    // win7: Aero glass blue
    Pal { bg: rgb(31, 58, 96), line: rgb(72, 108, 154), hover: rgb(58, 92, 138), active: rgb(74, 112, 160), accent: rgb(120, 190, 255), text: rgb(255, 255, 255), dim: rgb(176, 198, 226) },
];

/// Which lightness the UI uses, whatever the style's own palette is (#458: there was no way to get a light look
/// without switching to a whole other style).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// The style's own palette (the default, as before).
    Theme,
    /// Always light surfaces.
    Light,
    /// Always dark surfaces.
    Dark,
    /// Follows the Windows setting (AppsUseLightTheme).
    System,
    /// Light between sunrise and sunset, dark at night (06:30–18:30 local time).
    Sun,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Theme => "theme",
            Mode::Light => "light",
            Mode::Dark => "dark",
            Mode::System => "system",
            Mode::Sun => "sun",
        }
    }
    /// Unknown or empty text is `Theme`: the style decides, as before.
    pub fn parse(s: &str) -> Mode {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => Mode::Light,
            "dark" => Mode::Dark,
            "system" => Mode::System,
            "sun" => Mode::Sun,
            _ => Mode::Theme,
        }
    }
}

fn mode_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("mode.txt"))
}

static MODE: AtomicU8 = AtomicU8::new(u8::MAX); // MAX = not read yet
static MODE_AT: AtomicU64 = AtomicU64::new(0);

/// The chosen mode (%ProgramData%\WinRust\mode.txt). Re-read once a second.
pub fn mode() -> Mode {
    if now_ms().saturating_sub(MODE_AT.load(Relaxed)) > 1000 {
        let m = mode_file().and_then(|f| std::fs::read_to_string(f).ok()).map_or(Mode::Theme, |s| Mode::parse(&s));
        MODE.store(m as u8, Relaxed);
        MODE_AT.store(now_ms(), Relaxed);
    }
    match MODE.load(Relaxed) {
        1 => Mode::Light,
        2 => Mode::Dark,
        3 => Mode::System,
        4 => Mode::Sun,
        _ => Mode::Theme,
    }
}

pub fn set_mode(m: Mode) {
    MODE.store(m as u8, Relaxed);
    MODE_AT.store(now_ms(), Relaxed);
    if let Some(f) = mode_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, m.name());
    }
    unsafe { PostMessageW(HWND_BROADCAST, msg(), 0, 0) };
}

/// Windows' own light/dark choice: HKCU\...\Themes\Personalize\AppsUseLightTheme (1 = light). False when it cannot be read.
fn system_light() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, RRF_RT_REG_DWORD, RegCloseKey, RegGetValueW, RegOpenKeyExW};
    let subkey: Vec<u16> = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\0".encode_utf16().collect();
    let name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    unsafe {
        let mut h = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_QUERY_VALUE, &mut h) != 0 {
            return false;
        }
        let (mut v, mut len) = (0u32, 4u32);
        let ok = RegGetValueW(HKEY_CURRENT_USER, subkey.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&mut v as *mut u32).cast(), &mut len) == 0;
        RegCloseKey(h);
        ok && v != 0
    }
}

/// Does the app use light surfaces right now? `Theme` keeps the style's own look, `System` follows Windows, `Sun` the clock.
pub fn light() -> bool {
    match mode() {
        Mode::Light => true,
        Mode::Dark => false,
        Mode::System => system_light(),
        Mode::Sun => {
            use windows_sys::Win32::System::SystemInformation::GetLocalTime;
            let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
            unsafe { GetLocalTime(&mut t) };
            (6 * 60 + 30..18 * 60 + 30).contains(&(t.wHour as i32 * 60 + t.wMinute as i32))
        }
        Mode::Theme => style().light(),
    }
}

/// The style's palette turned into a light or a dark one, keeping its accent. Leaked once per (style, lightness).
fn converted(base: &'static Pal, to_light: bool) -> &'static Pal {
    static CACHE: std::sync::Mutex<Vec<(usize, bool, &'static Pal)>> = std::sync::Mutex::new(Vec::new());
    let key = base as *const Pal as usize;
    let mut v = CACHE.lock().unwrap();
    if let Some(e) = v.iter().find(|e| e.0 == key && e.1 == to_light) {
        return e.2;
    }
    let (bg, text) = if to_light { (rgb(246, 245, 241), rgb(36, 38, 43)) } else { (rgb(25, 27, 31), rgb(238, 240, 244)) };
    // an accent tuned for dark surfaces is too pale on a light one (and the other way round): pull it toward the text
    // colour until it reads on the new background
    let lum = |c: u32| ((c & 255) as f32 * 0.299 + ((c >> 8) & 255) as f32 * 0.587 + ((c >> 16) & 255) as f32 * 0.114) / 255.0;
    let accent = if (lum(base.accent) > 0.58) == to_light { mix(base.accent, text, 0.30) } else { base.accent };
    let p: &'static Pal = Box::leak(Box::new(Pal { bg, line: mix(bg, text, if to_light { 0.10 } else { 0.11 }), hover: mix(bg, text, if to_light { 0.045 } else { 0.055 }), active: mix(bg, text, if to_light { 0.09 } else { 0.10 }), accent, text, dim: mix(bg, text, 0.52) }));
    v.push((key, to_light, p));
    p
}

/// Status colours shared by every style (soft, low-glare sage green, honey amber, coral rose).
pub const GOOD: u32 = rgb(72, 188, 126);
pub const WARN: u32 = rgb(232, 178, 72);
pub const BAD: u32 = rgb(228, 96, 94);

pub fn pal() -> &'static Pal {
    let own = &PALS[ALL.iter().position(|&s| s == style()).unwrap_or(0)];
    // a mode that contradicts the style's own lightness gets the style's accent on light / dark surfaces instead
    let base = if light() == style().light() { own } else { converted(own, light()) };
    let Some(o) = custom_colors() else { return base };
    // one leaked copy per (base palette, overrides): a handful at most, and pal() has to hand out a reference
    static CACHE: std::sync::Mutex<Vec<(usize, [u32; 7], &'static Pal)>> = std::sync::Mutex::new(Vec::new());
    let key = base as *const Pal as usize;
    let mut v = CACHE.lock().unwrap();
    if let Some(e) = v.iter().find(|e| e.0 == key && e.1 == o) {
        return e.2;
    }
    let p: &'static Pal = Box::leak(Box::new(custom_pal(base, o)));
    v.push((key, o, p));
    p
}

/// The style's palette with the user's colours on top. Lines, hover and pressed colours that were not set follow the
/// background and text colours, so changing just the background still gives a consistent bar.
fn custom_pal(base: &Pal, o: [u32; 7]) -> Pal {
    let get = |i: usize, d: u32| if o[i] == u32::MAX { d } else { o[i] };
    let bg = get(0, base.bg);
    let text = get(5, base.text);
    let derive = o[0] != u32::MAX || o[5] != u32::MAX;
    Pal {
        bg,
        line: get(1, if derive { mix(bg, text, 0.12) } else { base.line }),
        hover: get(2, if derive { mix(bg, text, 0.07) } else { base.hover }),
        active: get(3, if derive { mix(bg, text, 0.12) } else { base.active }),
        accent: get(4, base.accent),
        text,
        dim: get(6, if derive { mix(bg, text, 0.55) } else { base.dim }),
    }
}

/// Names of the colours the user can set, in the order of `Pal`'s fields (bg, line, hover, active, accent, text, dim).
pub const COLOR_NAMES: [&str; 7] = ["bg", "line", "hover", "active", "accent", "text", "dim"];

fn colors_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("colors.txt"))
}

static COLORS: std::sync::Mutex<[u32; 7]> = std::sync::Mutex::new([u32::MAX; 7]); // COLORREF, u32::MAX = the style's own
static COLORS_AT: AtomicU64 = AtomicU64::new(0);

fn read_colors() -> [u32; 7] {
    parse_colors(&colors_file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default())
}

/// `bg=RRGGBB` pairs, one per line or separated by `;` (colors.txt and the templates); unknown names and junk are skipped.
fn parse_colors(text: &str) -> [u32; 7] {
    let mut o = [u32::MAX; 7];
    for l in text.split(['\n', ';']) {
        if let Some((k, v)) = l.split_once('=') {
            if let (Some(i), Ok(v)) = (COLOR_NAMES.iter().position(|n| *n == k.trim()), u32::from_str_radix(v.trim(), 16)) {
                if v <= 0xFFFFFF { o[i] = rgb((v >> 16) as u8, (v >> 8) as u8, v as u8); }
            }
        }
    }
    o
}

fn colors_text(c: &[u32; 7], sep: &str) -> String {
    c.iter().enumerate().filter(|(_, v)| **v != u32::MAX).map(|(i, v)| format!("{}={:02X}{:02X}{:02X}{sep}", COLOR_NAMES[i], v & 255, (v >> 8) & 255, (v >> 16) & 255)).collect()
}

/// The user's colours (one per `COLOR_NAMES`, u32::MAX = not set), None when none is set. Re-read once a second.
pub fn custom_colors() -> Option<[u32; 7]> {
    let mut c = COLORS.lock().unwrap();
    if now_ms().saturating_sub(COLORS_AT.load(Relaxed)) > 1000 {
        *c = read_colors();
        COLORS_AT.store(now_ms(), Relaxed);
    }
    c.iter().any(|v| *v != u32::MAX).then_some(*c)
}

/// Sets colour `i` (COLORREF; None = back to the style's own) and tells the other WinRust windows to repaint.
pub fn set_custom_color(i: usize, c: Option<u32>) {
    let mut cur = read_colors();
    cur[i] = c.unwrap_or(u32::MAX);
    save_colors(cur);
}

/// Back to the style's own colours and opacity.
pub fn reset_custom() {
    save_colors([u32::MAX; 7]);
    set_bar_opacity(100);
}

fn save_colors(c: [u32; 7]) {
    let text = colors_text(&c, "\n");
    if let Some(f) = colors_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = if text.is_empty() { std::fs::remove_file(f) } else { std::fs::write(f, text) };
    }
    *COLORS.lock().unwrap() = c;
    COLORS_AT.store(now_ms(), Relaxed);
    unsafe { PostMessageW(HWND_BROADCAST, msg(), 0, 0) };
}

fn opacity_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("bar-opacity.txt"))
}

static OPACITY: AtomicU8 = AtomicU8::new(100);
static OPACITY_AT: AtomicU64 = AtomicU64::new(0);

/// How opaque the topbar is, percent (0..=100). Re-read once a second.
pub fn bar_opacity() -> u8 {
    if now_ms().saturating_sub(OPACITY_AT.load(Relaxed)) > 1000 {
        let v = opacity_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| s.trim().parse::<u8>().ok()).map_or(100, |v| v.clamp(0, 100));
        OPACITY.store(v, Relaxed);
        OPACITY_AT.store(now_ms(), Relaxed);
    }
    OPACITY.load(Relaxed)
}

pub fn set_bar_opacity(v: u8) {
    let v = v.clamp(0, 100);
    OPACITY.store(v, Relaxed);
    OPACITY_AT.store(now_ms(), Relaxed);
    if let Some(f) = opacity_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, v.to_string());
    }
}

fn glass_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("bar-glass.txt"))
}

static GLASS: AtomicU8 = AtomicU8::new(1); // 1 = Liquid Glass frosted blur on when opacity < 100
static GLASS_AT: AtomicU64 = AtomicU64::new(0);

/// macOS-style Liquid Glass frosted blur behind the translucent taskbar (on by default when opacity < 100).
pub fn bar_glass() -> bool {
    if now_ms().saturating_sub(GLASS_AT.load(Relaxed)) > 1000 {
        let on = glass_file().and_then(|f| std::fs::read_to_string(f).ok()).map_or(true, |s| s.trim() != "0");
        GLASS.store(on as u8, Relaxed);
        GLASS_AT.store(now_ms(), Relaxed);
    }
    GLASS.load(Relaxed) != 0
}

pub fn set_bar_glass(on: bool) {
    GLASS.store(on as u8, Relaxed);
    GLASS_AT.store(now_ms(), Relaxed);
    if let Some(f) = glass_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, if on { "1" } else { "0" });
    }
}

/// A saved look (a "template"): the style, the user's colours and the bar's opacity. One per line of
/// %ProgramData%\WinRust\themes.txt: `name<TAB>style<TAB>opacity<TAB>bg=RRGGBB;text=RRGGBB;`.
#[derive(Clone, PartialEq, Debug)]
pub struct Theme {
    pub name: String,
    pub style: Style,
    pub colors: [u32; 7],
    pub opacity: u8,
}

impl Theme {
    pub fn line(&self) -> String {
        format!("{}\t{}\t{}\t{}", self.name.replace(['\t', '\r', '\n'], " "), self.style.name(), self.opacity, colors_text(&self.colors, ";"))
    }
    pub fn parse(l: &str) -> Option<Theme> {
        let mut f = l.trim_end_matches('\r').splitn(4, '\t');
        let name = f.next().filter(|n| !n.trim().is_empty())?.to_string();
        let style = Style::parse(f.next()?);
        let opacity = f.next()?.trim().parse::<u8>().ok()?.clamp(0, 100);
        Some(Theme { name, style, colors: parse_colors(f.next().unwrap_or("")), opacity })
    }
    /// What is on screen now.
    pub fn current(name: &str) -> Theme {
        Theme { name: name.into(), style: style(), colors: read_colors(), opacity: bar_opacity() }
    }
    /// Switches every WinRust window to this look.
    pub fn apply(&self) {
        set_bar_opacity(self.opacity);
        save_colors(self.colors);
        set_style(self.style);
    }
}

fn themes_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("themes.txt"))
}

/// The saved templates, oldest first.
pub fn themes() -> Vec<Theme> {
    themes_file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default().lines().filter_map(Theme::parse).collect()
}

pub fn save_themes(t: &[Theme]) {
    if let Some(f) = themes_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, t.iter().map(|t| t.line() + "\n").collect::<String>());
    }
}

/// Everything the bar settings window sets, back to how a fresh install looks (the saved templates stay).
pub fn reset_all() {
    set_side(Side::Bottom);
    set_bar_size(1);
    set_icon_size(60);
    set_autohide(false);
    set_align_left(false);
    set_start_left(false);
    set_alttab_per_monitor(false);
    set_mode(Mode::Theme);
    set_bar_glass(true);
    Theme { name: String::new(), style: Style::Normal, colors: [u32::MAX; 7], opacity: 100 }.apply();
}

/// A raised surface (a card, a tile): warm soft white on the light look, a gentle step up from the background on dark ones.
pub fn card() -> u32 {
    if light() { rgb(255, 255, 254) } else { mix(pal().bg, pal().text, 0.055) }
}

/// A whisper-soft hairline border around raised cards.
pub fn card_border() -> u32 {
    if light() { mix(pal().bg, pal().text, 0.09) } else { mix(pal().bg, pal().text, 0.10) }
}

/// Text and glyphs drawn on an accent fill (auto-picks high contrast ink from luminance).
pub fn on_accent() -> u32 {
    let a = pal().accent;
    let lum = ((a & 255) as f32 * 0.299 + ((a >> 8) & 255) as f32 * 0.587 + ((a >> 16) & 255) as f32 * 0.114) / 255.0;
    if lum > 0.62 { rgb(24, 26, 30) } else { rgb(255, 255, 255) }
}

/// `a` moved toward `b` by `t` (0..1), per channel.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = (((a >> s) & 255) as f32, ((b >> s) & 255) as f32);
        (x + (y - x) * t.clamp(0.0, 1.0)).round() as u32
    };
    ch(0) | ch(8) << 8 | ch(16) << 16
}

/// The White road background over `r`: faceted ivory triangles, a few of them traced in gold.
/// Does nothing in the other styles. Needs GDI+ started (GdiplusStartup) by the program.
pub unsafe fn backdrop(dc: windows_sys::Win32::Graphics::Gdi::HDC, r: windows_sys::Win32::Foundation::RECT, scale: f32) {
    use windows_sys::Win32::Graphics::GdiPlus::*;
    let ruby = style() == Style::Ruby;
    // the ivory facets only fit a light surface: a dark mode over White road leaves the plain converted background
    if (!style().light() || !light()) && !ruby {
        return;
    }
    let mut g: *mut GpGraphics = std::ptr::null_mut();
    if unsafe { GdipCreateFromHDC(dc, &mut g) } != 0 || g.is_null() {
        return;
    }
    let argb = |c: u32, a: f32| ((a.clamp(0.0, 1.0) * 255.0) as u32) << 24 | (c & 255) << 16 | (c & 0xFF00) | (c >> 16 & 255);
    if ruby {
        // smooth: a vertical ruby gradient (lighter on top, near-black garnet below) and a soft gloss over the upper third
        let (x, y, w, h) = (r.left, r.top, (r.right - r.left).max(1), (r.bottom - r.top).max(1));
        unsafe {
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            let mut br: *mut GpLineGradient = std::ptr::null_mut();
            GdipCreateLineBrushI(&Point { X: x, Y: y }, &Point { X: x, Y: y + h }, argb(mix(pal().bg, rgb(150, 18, 42), 0.62), 1.0), argb(mix(pal().bg, rgb(0, 0, 0), 0.25), 1.0), WrapModeTileFlipXY, &mut br);
            GdipFillRectangleI(g, br as *mut GpBrush, x, y, w, h);
            GdipDeleteBrush(br as *mut GpBrush);
            let gh = (h / 3).max(1);
            GdipCreateLineBrushI(&Point { X: x, Y: y }, &Point { X: x, Y: y + gh }, argb(rgb(255, 255, 255), 0.09), argb(rgb(255, 255, 255), 0.0), WrapModeTileFlipXY, &mut br);
            GdipFillRectangleI(g, br as *mut GpBrush, x, y, w, gh);
            GdipDeleteBrush(br as *mut GpBrush);
            GdipDeleteGraphics(g);
        }
        return;
    }
    let (x0, y0, w, h) = (r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
    let s = 58.0 * scale.max(0.5);
    let (cols, rows) = ((w / s) as i32 + 2, (h / (s * 0.866)) as i32 + 2);
    // a lattice of equilateral-ish triangles; each vertex nudged by a hash so the facets look cut by hand
    let pt = |i: i32, j: i32| {
        let (hx, hy) = (hash(i, j, 1) - 0.5, hash(i, j, 2) - 0.5);
        let off = if j & 1 == 1 { s * 0.5 } else { 0.0 };
        PointF { X: x0 + i as f32 * s - off + hx * s * 0.34, Y: y0 + j as f32 * s * 0.866 + hy * s * 0.3 - s * 0.4 }
    };
    let gold = pal().accent;
    unsafe {
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        let mut br: *mut GpSolidFill = std::ptr::null_mut();
        GdipCreateSolidFill(0, &mut br);
        let mut pen: *mut GpPen = std::ptr::null_mut();
        GdipCreatePen1(0, 1.0, UnitPixel, &mut pen);
        for j in 0..rows {
            for i in 0..cols {
                let (a, b, c, d) = if j & 1 == 0 { (pt(i, j), pt(i + 1, j), pt(i, j + 1), pt(i + 1, j + 1)) } else { (pt(i, j), pt(i + 1, j), pt(i + 1, j + 1), pt(i + 2, j + 1)) };
                for (k, tri) in [[a, b, c], [b, d, c]].iter().enumerate() {
                    let v = hash(i, j, 3 + k as u32);
                    // light from the top left: most facets near white, some a touch warmer or greyer
                    let shade = if v < 0.5 { mix(pal().bg, rgb(255, 255, 255), 0.25 + v) } else { mix(pal().bg, rgb(226, 214, 190), (v - 0.5) * 0.45) };
                    GdipSetSolidFillColor(br, argb(shade, 1.0));
                    GdipFillPolygon(g, br as *mut GpBrush, tri.as_ptr(), 3, FillModeAlternate);
                    // facet edges: a hairline of white; one triangle in nine traced in gold
                    let (edge, wd) = if hash(i, j, 7 + k as u32) > 0.84 { (argb(gold, 0.6), 1.0 * scale) } else { (argb(rgb(255, 255, 255), 0.7), 0.6) };
                    GdipSetPenColor(pen, edge);
                    GdipSetPenWidth(pen, wd);
                    GdipDrawPolygon(g, pen, tri.as_ptr(), 3);
                }
            }
        }
        GdipDeletePen(pen);
        GdipDeleteBrush(br as *mut GpBrush);
        GdipDeleteGraphics(g);
    }
}

/// 0..1 from a lattice point (stable between paints).
fn hash(i: i32, j: i32, salt: u32) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9E37_79B1) ^ (j as u32).wrapping_mul(0x85EB_CA77) ^ salt.wrapping_mul(0xC2B2_AE3D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

fn font_file(name: &str) -> bool {
    std::env::var_os("WINDIR").is_some_and(|w| PathBuf::from(w).join("Fonts").join(name).is_file())
}

/// Enables Per-Monitor DPI Awareness V2 so windows stay razor-sharp across multi-monitor DPI setups (falls back to System DPI Aware).
pub fn enable_per_monitor_dpi() {
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut std::ffi::c_void;
        fn GetProcAddress(h: *mut std::ffi::c_void, name: *const u8) -> *const std::ffi::c_void;
    }
    unsafe {
        let u32_name: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        let m = GetModuleHandleW(u32_name.as_ptr());
        if !m.is_null() {
            let p = GetProcAddress(m, b"SetProcessDpiAwarenessContext\0".as_ptr());
            if !p.is_null() {
                let f: unsafe extern "system" fn(isize) -> i32 = std::mem::transmute(p);
                // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = -4
                if f(-4) != 0 {
                    return;
                }
            }
        }
        windows_sys::Win32::UI::WindowsAndMessaging::SetProcessDPIAware();
    }
}

/// The proportional UI font: uses native crisp CJK UI font ("Microsoft YaHei UI" / "Yu Gothic UI") on Zh/Ja locales,
/// else Windows 11's Segoe UI Variable Text or Segoe UI.
pub fn sans_face() -> &'static str {
    static HAS_YAHEI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static HAS_YUGOTH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static HAS_SEGUI_VAR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    match crate::lang() {
        crate::Lang::Zh if *HAS_YAHEI.get_or_init(|| font_file("msyh.ttc")) => "Microsoft YaHei UI",
        crate::Lang::Ja if *HAS_YUGOTH.get_or_init(|| font_file("YuGothR.ttc")) => "Yu Gothic UI",
        _ if *HAS_SEGUI_VAR.get_or_init(|| font_file("SegUIVar.ttf")) => "Segoe UI Variable Text",
        _ => "Segoe UI",
    }
}

fn font_name_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("font.txt"))
}

static FONT_NAME: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static FONT_NAME_AT: AtomicU64 = AtomicU64::new(0);

/// The font family the user picked (%ProgramData%\WinRust\font.txt), None for the style's own. Re-read once a second.
pub fn custom_font() -> Option<String> {
    let mut c = FONT_NAME.lock().unwrap();
    if now_ms().saturating_sub(FONT_NAME_AT.load(Relaxed)) > 1000 {
        *c = font_name_file().and_then(|f| std::fs::read_to_string(f).ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        FONT_NAME_AT.store(now_ms(), Relaxed);
    }
    c.clone()
}

/// Picks the UI font family (None = back to the style's own) and tells every WinRust window to repaint.
pub fn set_custom_font(name: Option<&str>) {
    let name = name.map(str::trim).filter(|s| !s.is_empty());
    if let Some(f) = font_name_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = match name {
            Some(n) => std::fs::write(f, n),
            None => std::fs::remove_file(f),
        };
    }
    *FONT_NAME.lock().unwrap() = name.map(str::to_string);
    FONT_NAME_AT.store(now_ms(), Relaxed);
    unsafe { PostMessageW(HWND_BROADCAST, msg(), 0, 0) };
}

/// The UI font of the current style, or the one the user picked.
pub fn ui_face() -> &'static str {
    if let Some(n) = custom_font() {
        // leaked once per name: ui_face() hands out a &'static str to every caller
        static CACHE: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
        let mut v = CACHE.lock().unwrap();
        if let Some(&s) = v.iter().find(|&&s| s == n.as_str()) {
            return s;
        }
        let s: &'static str = Box::leak(n.into_boxed_str());
        v.push(s);
        return s;
    }
    match style() {
        s if s.mono() => "Consolas",
        Style::Win98 => "Tahoma",
        _ => sans_face(),
    }
}

fn font_pct_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("font-size.txt"))
}

static FONT_PCT: AtomicU8 = AtomicU8::new(100);
static FONT_PCT_AT: AtomicU64 = AtomicU64::new(0);

/// The UI font size in percent of the usual one (70..=150, 100 by default). Re-read once a second.
pub fn font_pct() -> u8 {
    if now_ms().saturating_sub(FONT_PCT_AT.load(Relaxed)) > 1000 {
        let v = font_pct_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| s.trim().parse::<u8>().ok()).map_or(100, |v| v.clamp(70, 150));
        FONT_PCT.store(v, Relaxed);
        FONT_PCT_AT.store(now_ms(), Relaxed);
    }
    FONT_PCT.load(Relaxed)
}

pub fn set_font_pct(v: u8) {
    let v = v.clamp(70, 150);
    FONT_PCT.store(v, Relaxed);
    FONT_PCT_AT.store(now_ms(), Relaxed);
    if let Some(f) = font_pct_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, v.to_string());
    }
    unsafe { PostMessageW(HWND_BROADCAST, msg(), 0, 0) };
}

/// Every installed font family, sorted, without duplicates (the UI font picker). Read once: the list cannot change
/// while the programs run, and the settings window asks for it on every paint.
pub fn installed_fonts() -> &'static [String] {
    static F: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    F.get_or_init(|| {
        use windows_sys::Win32::Graphics::Gdi::{DEFAULT_CHARSET, EnumFontFamiliesExW, GetDC, LOGFONTW, ReleaseDC};
        unsafe extern "system" fn cb(lf: *const LOGFONTW, _: *const windows_sys::Win32::Graphics::Gdi::TEXTMETRICW, _: u32, lp: windows_sys::Win32::Foundation::LPARAM) -> i32 {
            let v = unsafe { &mut *(lp as *mut Vec<String>) };
            let face = unsafe { &(*lf).lfFaceName };
            let n = face.iter().position(|&c| c == 0).unwrap_or(face.len());
            // a font that starts with @ is the vertical variant of another one
            if n > 0 && face[0] != b'@' as u16 {
                let s = String::from_utf16_lossy(&face[..n]);
                if !v.contains(&s) {
                    v.push(s);
                }
            }
            1
        }
        let mut v: Vec<String> = Vec::new();
        unsafe {
            let dc = GetDC(std::ptr::null_mut());
            if !dc.is_null() {
                let lf = LOGFONTW { lfCharSet: DEFAULT_CHARSET, ..std::mem::zeroed() };
                EnumFontFamiliesExW(dc, &lf, Some(cb), &mut v as *mut Vec<String> as isize, 0);
                ReleaseDC(std::ptr::null_mut(), dc);
            }
        }
        v.sort_by_key(|s| s.to_lowercase());
        v
    })
}

/// The icon font: Segoe Fluent Icons (Windows 11, same code points) or Segoe MDL2 Assets.
pub fn icon_face() -> &'static str {
    static F: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
    F.get_or_init(|| if font_file("SegoeIcons.ttf") { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_junk_is_normal() {
        for s in ALL {
            assert_eq!(Style::parse(s.name()), s);
        }
        assert_eq!(Style::parse(" Tiling\r\n"), Style::Tiling);
        assert_eq!(Style::parse(""), Style::Normal);
        assert_eq!(Style::parse("neon"), Style::Normal);
        assert_eq!(PALS.len(), ALL.len());
    }

    #[test]
    fn hash_is_stable_and_in_range() {
        assert_eq!(hash(3, 4, 1), hash(3, 4, 1));
        assert!((0..50).all(|i| (0.0..=1.0).contains(&hash(i, -i, 2))));
        assert_eq!(mix(rgb(0, 0, 0), rgb(200, 100, 50), 0.5), rgb(100, 50, 25));
    }

    #[test]
    fn theme_line_round_trips() {
        let mut c = [u32::MAX; 7];
        c[0] = rgb(1, 2, 3);
        c[4] = rgb(250, 128, 0);
        let t = Theme { name: "Ночь\tтест".into(), style: Style::Ruby, colors: c, opacity: 70 };
        let back = Theme::parse(&t.line()).unwrap();
        assert_eq!(back.name, "Ночь тест");
        assert_eq!((back.style, back.colors, back.opacity), (Style::Ruby, c, 70));
        assert_eq!(Theme::parse("a\tnormal\t5\t").unwrap().opacity, 5);
        assert_eq!(Theme::parse("a\tnormal\t150\t").unwrap().opacity, 100);
        assert!(Theme::parse("").is_none() && Theme::parse("x\tnormal").is_none());
        let mut one = [u32::MAX; 7];
        one[0] = rgb(1, 2, 3);
        assert_eq!(parse_colors("bg=010203\nzz=1;text=GG"), one);
    }

    #[test]
    fn side_parses_and_defaults_to_bottom() {
        assert_eq!(Side::parse(" Left
"), Side::Left);
        assert_eq!(Side::parse("right"), Side::Right);
        assert_eq!(Side::parse("TOP"), Side::Top);
        assert_eq!(Side::Top.name(), "top");
        assert_eq!(Side::parse(""), Side::Bottom);
        assert_eq!(Side::parse("unknown"), Side::Bottom);
    }

    #[test]
    fn icon_size_accepts_menu_choices_only() {
        assert_eq!(valid_icon_size(50), Some(50));
        assert_eq!(valid_icon_size(60), Some(60));
        assert_eq!(valid_icon_size(100), Some(100));
        assert_eq!(valid_icon_size(55), None);
        assert_eq!(valid_icon_size(0), None);
    }
}

fn size_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("bar-size.txt"))
}

static SIZE: AtomicU8 = AtomicU8::new(1);
static SIZE_AT: AtomicU64 = AtomicU64::new(0);

/// Height class of the topbar: 0 small, 1 normal (default), 2 large. Re-read once a second.
pub fn bar_size() -> u8 {
    if now_ms().saturating_sub(SIZE_AT.load(Relaxed)) > 1000 {
        let v = size_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| s.trim().parse::<u8>().ok()).filter(|v| *v <= 2).unwrap_or(1);
        SIZE.store(v, Relaxed);
        SIZE_AT.store(now_ms(), Relaxed);
    }
    SIZE.load(Relaxed)
}

pub fn set_bar_size(v: u8) {
    SIZE.store(v.min(2), Relaxed);
    SIZE_AT.store(now_ms(), Relaxed);
    if let Some(f) = size_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, v.min(2).to_string());
    }
}

fn icon_size_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("icon-size.txt"))
}

static ICON_SIZE: AtomicU8 = AtomicU8::new(60);
static ICON_SIZE_AT: AtomicU64 = AtomicU64::new(0);

fn valid_icon_size(v: u8) -> Option<u8> {
    (50..=100).contains(&v).then_some(v).filter(|v| v % 10 == 0)
}

/// Icon size as a percentage of the original, 60 by default. Re-read once a second.
pub fn icon_size() -> u8 {
    if now_ms().saturating_sub(ICON_SIZE_AT.load(Relaxed)) > 1000 {
        let v = icon_size_file().and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|s| s.trim().parse::<u8>().ok()).and_then(valid_icon_size).unwrap_or(60);
        ICON_SIZE.store(v, Relaxed);
        ICON_SIZE_AT.store(now_ms(), Relaxed);
    }
    ICON_SIZE.load(Relaxed)
}

pub fn set_icon_size(v: u8) {
    let v = valid_icon_size(v).unwrap_or(60);
    ICON_SIZE.store(v, Relaxed);
    ICON_SIZE_AT.store(now_ms(), Relaxed);
    if let Some(f) = icon_size_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, v.to_string());
    }
}

fn mon_file() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("WinRust").join("alttab-monitor.txt"))
}

static MON: AtomicU8 = AtomicU8::new(0);
static MON_AT: AtomicU64 = AtomicU64::new(0);

/// Alt+Tab lists only the windows of the monitor the active window is on (off unless the file says 1). Re-read once a second.
pub fn alttab_per_monitor() -> bool {
    if now_ms().saturating_sub(MON_AT.load(Relaxed)) > 1000 {
        MON.store(mon_file().and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|s| s.trim() == "1") as u8, Relaxed);
        MON_AT.store(now_ms(), Relaxed);
    }
    MON.load(Relaxed) == 1
}

pub fn set_alttab_per_monitor(on: bool) {
    MON.store(on as u8, Relaxed);
    MON_AT.store(now_ms(), Relaxed);
    if let Some(f) = mon_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, if on { "1" } else { "0" });
    }
}
