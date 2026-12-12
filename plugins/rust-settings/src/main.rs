#![windows_subsystem = "windows"]
// rust-settings [page]   A small Settings window that does not need Explorer or the Store Settings app.
// Pages: Display (resolution, refresh rate, scale, orientation, HDR, night light, arrangement of several displays by dragging), Sound (output/input
// device, volume, mute, volume per app), Power & storage (battery, power plan, drives, disk cleanup), Network (adapters, Wi-Fi on every adapter:
// radio, connect with a password or 802.1X user name/password, hidden networks, disconnect/forget on right click; mobile hotspot; VPN; proxy), Bluetooth (radio,
// airplane mode, paired and nearby devices), Apps (installed programs, uninstall), Windows Update (check, install), Personalization, Right-click menu, About.
// `page` is a name or an ms-settings: address; anything unknown opens the first page. Esc closes, Up/Down change the page.
// A new resolution or refresh rate is temporary until confirmed: Enter keeps it, Esc or 15 s without a key goes back.
// Safety: only documented Win32/WinRT calls (the one undocumented piece is the default-device switch of the sound panel, see audio.rs);
// written are the HKCU values in `pages()`, the proxy values, the display mode and layout, the audio volume/mute/default device,
// Wi-Fi profiles through the WLAN API (a password typed here goes only into the profile Windows stores), the night-light setting;
// started: a program's own uninstaller after a second click, and this exe again for the night-light filter. No shell, no strings run as commands.
// Display: resolution, refresh rate, scale (undocumented DisplayConfig type -4, the one Windows' Settings uses), orientation, HDR.
// Several displays: pick the display the rows act on, extend/duplicate/one screen only (confirmed like a resolution), make main.
// shortcut: night light is a colour filter of our own (a gamma ramp kept by a helper process), not Windows' schedule-driven one (an undocumented per-build blob).
#[macro_use]
extern crate winrust_common;
mod audio;
mod bt;
mod display;
mod ext;
mod hotspot;
mod menu;
mod net;
mod power;
mod sys;
mod wifi;
mod wu;
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
};
use sys::wide;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    NetworkManagement::WiFi::wlan_notification_acm_connection_complete,
    System::{
        LibraryLoader::GetModuleHandleW,
        Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
        SystemInformation::*,
    },
    UI::{HiDpi::GetDpiForSystem, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const STORAGE_SENSE: &str = r"Software\Microsoft\Windows\CurrentVersion\StorageSense\Parameters\StoragePolicy";
const NT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

enum Row {
    /// On when the DWORD equals `on_when`; a missing value counts as `default`.
    Toggle { label: String, key: &'static str, name: &'static str, on_when: u32, default: u32 },
    Info(String, String),
    /// A click does `Op`; the value shown is read live.
    Cycle(String, fn() -> String, Op),
    /// The volume of the speakers, the microphone or one app.
    Slider(String, audio::Src),
    /// A row that does `Cmd` on a click; the value is shown dim on the right.
    Item(String, String, Cmd),
    /// One of the four slots of the display-arrangement picture; every slot draws its own quarter of it.
    Arrange(u8),
    /// A network adapter; a click shows or hides its details (the Info rows after it) when `bool` is set.
    Adapter(net::Adapter, bool),
    /// A section title above a group of rows (not clickable).
    Header(String),
    /// A switch whose state is read live (None: no such device, drawn disabled); a click does `Op`.
    Switch(String, fn() -> Option<bool>, Op),
    /// A visible Wi-Fi network and its status text: a click connects (asking for a password when it has no profile),
    /// a right click disconnects or forgets a saved one.
    Wifi(wifi::Net, String),
    /// A right-click menu extension: its switch blocks or unblocks the CLSID.
    Menu(menu::Entry),
    /// A drive with a visual storage capacity bar: (letter, free_bytes, total_bytes).
    Drive(char, u64, u64),
    /// A configurable Windows / custom keyboard shortcut: keycap pill (click to rebind) + on/off switch.
    Hotkey(winrust_common::hotkeys::HkAction),
}

#[derive(Clone, Copy)]
enum Op {
    Res,
    Hz,
    Mute,
    MicMute,
    Orient,
    Scale,
    Hdr,
    Monitor,  // which display the rows below act on
    Topology, // extend / duplicate / one screen only
    Primary,  // make the selected display the main one
    Screen,
    Sleep,
    Plan,
    Radio,  // Wi-Fi on/off
    Hidden, // asks for the name of a hidden network
    Nop, // a live value that does nothing when clicked
    OutDev, // playback device
    InDev,  // recording device
    Night,  // night-light strength
    Proxy,  // asks for the proxy address
    Pac,    // asks for the proxy script address
    Bt,     // Bluetooth radio
    Air,    // airplane mode
    Hot,    // mobile hotspot on/off
    HotName, // asks for the hotspot's network name
    HotPass, // asks for the hotspot's password
    UiLang, // the language of every WinRust program
    WinRustMode, // light/dark mode for all WinRust apps
    WinRustStyle, // WinRust UI style
    WinRustFontPct, // WinRust UI font scale
}

/// The languages the drop-down offers, in the order it shows them.
const LANGS: [winrust_common::Lang; 6] = [winrust_common::Lang::En, winrust_common::Lang::Ru, winrust_common::Lang::Ja, winrust_common::Lang::Pt, winrust_common::Lang::Zh, winrust_common::Lang::Cs];

fn lang_text() -> String {
    lang!().name().to_string()
}

#[derive(Clone)]
enum Cmd {
    Vpn(ext::Vpn),
    CleanTemp,
    EmptyBin,
    Uninstall(String),
    BtPair(String),
    BtUnpair(String),
    BtScan,
    AppsSort,
    BtFiles(&'static str), // fsquirt.exe -send / -receive
    Check,
    Install,
    Wallpaper,
    CopySpecs,
    ResetHotkeys,
    Jump(usize),
}

const CONFIRM_SECS: u32 = 15;
const WM_MOUSELEAVE: u32 = 0x02A3; // not in windows-sys' enabled modules

struct Page {
    title: String,
    rows: Vec<Row>,
}

#[derive(Default)]
struct App {
    pages: Vec<Page>,
    page: usize,
    dpi: i32,
    fonts: [isize; 6], // see refresh_fonts
    mono: bool,        // the fonts are the monospace ones of the terminal/tiling styles
    pending: u32,      // seconds left to confirm a display change; 0 = nothing to confirm
    drag: Option<audio::Src>, // a volume slider is being dragged
    scroll: i32,       // how far the rows are scrolled up, logical px
    hover: Option<usize>, // the clickable row under the pointer
    prompt: Option<Prompt>, // the bottom bar asks for a Wi-Fi password or a hidden network's name
    edit: isize,            // its text field (HWND), 0 when no prompt
    brush: isize,           // the field's background brush
    msg: Option<String>,    // a Wi-Fi status shown in the bottom bar
    connecting: Option<(String, String, bool)>, // (SSID, profile, profile made just now): waiting for the result
    ticks: u32,             // network refreshes since start: every 8th also scans
    pick: Option<Pick>,     // an open drop-down list of values
    arr: Option<ArrDrag>,   // a display of the arrangement picture is being dragged
    layout: Vec<display::Mon>, // the displays as the picture shows them
    armed: Option<String>,  // the row (by label) whose destructive action waits for a second click
    apps: Option<Vec<ext::App>>, // the installed programs, read when the page opens
    side_hover: Option<usize>, // hovered sidebar page item
    query: String,          // sidebar search / filter text
    search_focus: bool,     // keyboard focus is in sidebar search pill
    caret_on: bool,         // blinking text caret visibility
    search_hover: bool,     // pointer is inside sidebar search box (show I-beam)
    recording_hk: Option<winrust_common::hotkeys::HkAction>, // shortcut currently waiting for a new key combo
}

/// A display being dragged in the arrangement picture (desktop pixels).
struct ArrDrag {
    idx: usize,
    grab: (i32, i32), // pointer minus the display's corner
    cur: (i32, i32),  // where the corner is now
    moved: bool,
}

/// A drop-down list under a row: the values to choose from, the current one, and its animation.
struct Pick {
    op: Op,
    row: usize,
    items: Vec<String>,
    cur: Option<usize>,
    hover: Option<usize>,
    top: usize, // first visible item when the list is longer than PICK_MAX
    t0: std::time::Instant,
}

const PICK_ROW: i32 = 36;
const PICK_MAX: usize = 8;

enum Prompt {
    Ssid,
    /// The proxy address (false) or the proxy script address (true).
    Proxy(bool),
    /// An 802.1X network: first the user name, then the password.
    EapUser(wifi::Net),
    EapPass(wifi::Net, String),
    /// The network and whether it is a hidden one (then an empty password means an open network).
    Key(wifi::Net, bool),
    /// The mobile hotspot's network name / password.
    HotName,
    HotPass,
}
thread_local! { static APP: RefCell<App> = RefCell::new(App::default()) }

fn is_on(val: Option<u32>, on_when: u32, default: u32) -> bool {
    val.unwrap_or(default) == on_when
}

fn row_at(y: i32, top: i32, h: i32, n: usize) -> Option<usize> {
    if y < top {
        return None;
    }
    let i = ((y - top) / h) as usize;
    (i < n).then_some(i)
}

fn os_name(product: &str, build: u32) -> String {
    // the registry still says "Windows 10" on Windows 11
    if build >= 22000 { product.replace("Windows 10", "Windows 11") } else { product.to_string() }
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
}

/// Words that select each page, in the order of `pages()`.
const PAGE_KEYS: [&[&str]; 11] = [&["display"], &["sound"], &["power", "battery", "storage"], &["network", "wifi", "ethernet"], &["bluetooth", "airplane"], &["apps"], &["update"], &["personal", "color", "theme"], &["contextmenu", "rightclick"], &["shortcut", "hotkey", "keyboard"], &["about"]];

/// The page a name or an ms-settings: address points at; the first page when nothing matches.
fn page_for(arg: &str) -> usize {
    let a = arg.to_ascii_lowercase();
    PAGE_KEYS.iter().position(|ks| ks.iter().any(|k| a.contains(k))).unwrap_or(0)
}

fn res_text() -> String {
    display::current().map_or("?".into(), |m| format!("{} x {}", m.w, m.h))
}

fn hz_text() -> String {
    display::current().map_or("?".into(), |m| format!("{} Hz", m.hz))
}

fn monitor_text() -> String {
    match display::monitor_info() {
        Some((n, total, name, _)) if total > 1 => format!("{n}/{total} · {name}"),
        Some((_, _, name, _)) => name,
        None => "?".into(),
    }
}

fn topo_text() -> String {
    if display::connected() < 2 {
        return t!("Один экран", "Single display", ja: "単一ディスプレイ", pt: "Tela única", zh: "单显示器").into();
    }
    display::topology().map_or("?".into(), |t| topo_name(t).into())
}

fn topo_name(t: display::Topo) -> &'static str {
    use display::Topo::*;
    match t {
        Extend => t!("Расширить", "Extend", ja: "拡張", pt: "Estender", zh: "扩展"),
        Duplicate => t!("Повторять", "Duplicate", ja: "複製", pt: "Duplicar", zh: "复制"),
        PcOnly => t!("Только этот ПК", "PC screen only", ja: "PC 画面のみ", pt: "Somente a tela do PC", zh: "仅电脑屏幕"),
        SecondOnly => t!("Только второй экран", "Second screen only", ja: "2 番目の画面のみ", pt: "Somente a segunda tela", zh: "仅第二屏幕"),
    }
}

fn primary_text() -> String {
    match display::monitor_info() {
        Some((_, _, _, true)) => t!("Этот дисплей основной", "This is the main display", ja: "これがメイン ディスプレイです", pt: "Esta é a tela principal", zh: "这是主显示器").into(),
        Some(_) => t!("Сделать основным", "Make main", ja: "メインにする", pt: "Tornar principal", zh: "设为主显示器").into(),
        None => "?".into(),
    }
}

fn scale_text() -> String {
    display::scale().map_or("?".into(), |p| format!("{p}%"))
}

/// The HDR switch: None (drawn disabled) when the display cannot do HDR.
fn hdr_on() -> Option<bool> {
    display::hdr()
}

fn orient_text() -> String {
    display::orientation().and_then(|o| orient_names().get(o as usize).copied()).unwrap_or("?").into()
}

fn orient_names() -> [&'static str; 4] {
    [t!("Альбомная", "Landscape", ja: "横", pt: "Paisagem", zh: "横向"), t!("Книжная", "Portrait", ja: "縦", pt: "Retrato", zh: "纵向"), t!("Альбомная (перевёрнутая)", "Landscape (flipped)", ja: "横 (反転)", pt: "Paisagem (invertida)", zh: "横向（翻转）"), t!("Книжная (перевёрнутая)", "Portrait (flipped)", ja: "縦 (反転)", pt: "Retrato (invertido)", zh: "纵向（翻转）")]
}

/// Rows whose value is picked from a list (the others act on a click). Screen modes need a second screen.
fn listed(op: Op) -> bool {
    matches!(op, Op::Res | Op::Hz | Op::Orient | Op::Scale | Op::Monitor | Op::Plan | Op::Screen | Op::Sleep | Op::OutDev | Op::InDev | Op::Night | Op::UiLang | Op::WinRustMode | Op::WinRustStyle | Op::WinRustFontPct)
        || (matches!(op, Op::Topology) && display::connected() > 1)
}

fn wr_mode_name(m: winrust_common::style::Mode) -> &'static str {
    use winrust_common::style::Mode::*;
    match m {
        Theme => t!("Как в теме", "Follow theme", ja: "テーマのまま", pt: "Seguir tema", zh: "跟随主题"),
        Light => t!("Светлая", "Light", ja: "ライト", pt: "Clara", zh: "柔和浅色"),
        Dark => t!("Тёмная", "Dark", ja: "ダーク", pt: "Escura", zh: "柔和深色"),
        System => t!("Как в системе", "Follow Windows", ja: "Windows に合わせる", pt: "Seguir o Windows", zh: "跟随系统"),
        Sun => t!("По солнцу", "Sunrise to sunset", ja: "日の出〜日没", pt: "Nascer ao pôr do sol", zh: "日出日落"),
    }
}

fn wr_style_name(s: winrust_common::style::Style) -> &'static str {
    use winrust_common::style::Style::*;
    match s {
        Normal => t!("Обычный", "Normal", ja: "通常", pt: "Normal", zh: "柔和默认"),
        Terminal => t!("Терминал", "Terminal", ja: "ターミナル", pt: "Terminal", zh: "终端"),
        Dock => t!("Плавающий док", "Floating dock", ja: "フローティング ドック", pt: "Dock flutuante", zh: "悬浮停靠"),
        Tiling => t!("Тайлинг", "Tiling", ja: "タイル表示", pt: "Lado a lado", zh: "平铺"),
        Road => t!("Белая дорога", "White road", ja: "白い道", pt: "Estrada branca", zh: "白色道路"),
        Ruby => t!("Рубин", "Ruby", ja: "ルビー", pt: "Rubi", zh: "红宝石"),
        Win98 => "Windows 98",
        Win7 => "Windows 7",
    }
}

fn wr_mode_text() -> String {
    wr_mode_name(winrust_common::style::mode()).to_string()
}

fn wr_style_text() -> String {
    wr_style_name(winrust_common::style::style()).to_string()
}

fn wr_font_pct_text() -> String {
    format!("{}%", winrust_common::style::font_pct())
}

const FONT_PCTS: [u8; 5] = [85, 100, 110, 125, 140];
const WR_MODES: [winrust_common::style::Mode; 5] = [
    winrust_common::style::Mode::Theme,
    winrust_common::style::Mode::Light,
    winrust_common::style::Mode::Dark,
    winrust_common::style::Mode::System,
    winrust_common::style::Mode::Sun,
];

/// The values a list offers and the index of the current one. None when there is nothing to choose.
fn choices(op: Op) -> Option<(Vec<String>, Option<usize>)> {
    let list = match op {
        Op::UiLang => (LANGS.iter().map(|l| l.name().to_string()).collect(), LANGS.iter().position(|l| *l == lang!())),
        Op::WinRustMode => (WR_MODES.iter().map(|&m| wr_mode_name(m).to_string()).collect(), WR_MODES.iter().position(|&m| m == winrust_common::style::mode())),
        Op::WinRustStyle => (winrust_common::style::ALL.iter().map(|&s| wr_style_name(s).to_string()).collect(), winrust_common::style::ALL.iter().position(|&s| s == winrust_common::style::style())),
        Op::WinRustFontPct => (FONT_PCTS.iter().map(|v| format!("{v}%")).collect(), FONT_PCTS.iter().position(|&v| v == winrust_common::style::font_pct())),
        Op::Res => {
            let (modes, c) = (display::modes(), display::current()?);
            let r = display::resolutions(&modes);
            (r.iter().map(|(w, h)| format!("{w} x {h}")).collect(), r.iter().position(|&x| x == (c.w, c.h)))
        }
        Op::Hz => {
            let (modes, c) = (display::modes(), display::current()?);
            let r = display::rates_at(&modes, c);
            (r.iter().map(|h| format!("{h} Hz")).collect(), r.iter().position(|&h| h == c.hz))
        }
        Op::Orient => (orient_names().iter().map(|s| s.to_string()).collect(), display::orientation().map(|o| o as usize)),
        Op::Scale => {
            let (v, i) = display::scales()?;
            (v.iter().map(|p| format!("{p}%")).collect(), Some(i))
        }
        Op::Monitor => (display::monitor_names(), Some(display::selected_index())),
        Op::Topology if display::connected() > 1 => {
            let cur = display::topology();
            (display::Topo::ALL.iter().map(|&t| topo_name(t).to_string()).collect(), display::Topo::ALL.iter().position(|&t| Some(t) == cur))
        }
        Op::OutDev | Op::InDev => {
            let d = audio::devices(matches!(op, Op::InDev));
            (d.iter().map(|d| d.name.clone()).collect(), d.iter().position(|d| d.default))
        }
        Op::Night => (night_labels(), ext::NIGHT_STEPS.iter().position(|&k| k == ext::night_kelvin())),
        Op::Plan => power::plans(),
        Op::Screen => power::timeouts(power::Timeout::Screen),
        Op::Sleep => power::timeouts(power::Timeout::Sleep),
        _ => return None,
    };
    (!list.0.is_empty()).then_some(list)
}

/// Applies entry `i` of `choices(op)`. Display modes are temporary until confirmed (the 15 s countdown in the bottom bar).
unsafe fn choose(hwnd: HWND, op: Op, i: usize) {
    let confirm = || unsafe {
        APP.with_borrow_mut(|a| a.pending = CONFIRM_SECS);
        SetTimer(hwnd, 1, 1000, None);
    };
    let (modes, cur) = (display::modes(), display::current());
    match (op, cur) {
        (Op::Res, Some(c)) => {
            if let Some(&(w, h)) = display::resolutions(&modes).get(i) {
                let m = display::with_res(&modes, c, w, h);
                if m != c && display::apply(m, false) {
                    confirm();
                }
            }
        }
        (Op::Hz, Some(c)) => {
            if let Some(&hz) = display::rates_at(&modes, c).get(i) {
                if hz != c.hz && display::apply(display::Mode { hz, ..c }, false) {
                    confirm();
                }
            }
        }
        (Op::Orient, _) if display::orientation() != Some(i as u32) && display::set_orientation(i as u32, false) => confirm(),
        (Op::Scale, _) => drop(display::set_scale_index(i)),
        (Op::Monitor, _) => display::select_monitor(i),
        (Op::UiLang, _) => {
            if let Some(&l) = LANGS.get(i) {
                if l != lang!() {
                    let written = winrust_common::set_lang(l);
                    // the titles and rows of this window are read again right away; the other programs follow the broadcast
                    APP.with_borrow_mut(|a| a.pages = pages());
                    unsafe { refresh_page(hwnd) };
                    note(if written {
                        t!(
                            "Язык изменён во всех программах WinRust.",
                            "Language changed in every WinRust program.",
                            ja: "すべての WinRust プログラムの言語を変更しました。",
                            pt: "Idioma alterado em todos os programas da WinRust.",
                            zh: "所有 WinRust 程序的语言都已切换。"
                        )
                    } else {
                        t!(
                            "Язык переключён только в этом окне: %ProgramData%\\WinRust\\lang.txt защищён от записи. Запустите установщик от имени администратора, чтобы он применился везде.",
                            "Only this window switched: %ProgramData%\\WinRust\\lang.txt could not be written. Run the installer as administrator to apply the language everywhere.",
                            ja: "このウィンドウだけが切り替わりました: %ProgramData%\\WinRust\\lang.txt に書き込めません。すべてに反映するにはインストーラーを管理者として実行してください。",
                            pt: "Somente esta janela mudou: não foi possível gravar %ProgramData%\\WinRust\\lang.txt. Execute o instalador como administrador para aplicar o idioma em todos.",
                            zh: "只有这个窗口切换了：无法写入 %ProgramData%\\WinRust\\lang.txt。请以管理员身份运行安装程序，才能让所有程序都生效。"
                        )
                    }.to_string());
                }
            }
        }
        (Op::WinRustMode, _) => {
            if let Some(&m) = WR_MODES.get(i) {
                winrust_common::style::set_mode(m);
                unsafe { frame(hwnd) };
            }
        }
        (Op::WinRustStyle, _) => {
            if let Some(&s) = winrust_common::style::ALL.get(i) {
                winrust_common::style::set_style(s);
                unsafe { frame(hwnd) };
            }
        }
        (Op::WinRustFontPct, _) => {
            if let Some(&pct) = FONT_PCTS.get(i) {
                winrust_common::style::set_font_pct(pct);
            }
        }
        (Op::Topology, _) => {
            if display::Topo::ALL.get(i).is_some_and(|&t| display::set_topology_to(t)) {
                confirm();
            }
        }
        (Op::OutDev | Op::InDev, _) => {
            if let Some(d) = audio::devices(matches!(op, Op::InDev)).get(i) {
                audio::set_default(&d.id);
            }
        }
        (Op::Night, _) => ext::set_night(ext::NIGHT_STEPS.get(i).copied().unwrap_or(0)),
        (Op::Plan, _) => power::set_plan(i),
        (Op::Screen, _) => power::set_timeout(power::Timeout::Screen, i),
        (Op::Sleep, _) => power::set_timeout(power::Timeout::Sleep, i),
        _ => {}
    }
}

unsafe fn open_pick(hwnd: HWND, op: Op, row: usize) {
    let Some((items, cur)) = choices(op) else { return };
    let top = cur.unwrap_or(0).saturating_sub(PICK_MAX / 2).min(items.len().saturating_sub(PICK_MAX));
    APP.with_borrow_mut(|a| a.pick = Some(Pick { op, row, items, cur, hover: cur, top, t0: std::time::Instant::now() }));
    unsafe { SetTimer(hwnd, 4, 15, None) }; // animation frames
}

/// Where the open list sits (device px), how many items show, and whether it opens downward from its row.
fn pick_geom(a: &App, cw: i32, ch: i32) -> Option<(RECT, usize, bool)> {
    let pk = a.pick.as_ref()?;
    let p = |v: i32| (v as f64 * (a.dpi as f64 / 96.0)) as i32;
    let (cl, cr) = col(cw, a.dpi);
    let scroll = a.scroll.min(max_scroll(a.pages.get(a.page).map_or(0, |pg| pg.rows.len()), ch * 96 / a.dpi.max(1)));
    let row_top = p(ROWS_TOP + ROW_H * pk.row as i32 - scroll);
    let n = pk.items.len().min(PICK_MAX);
    let (w, h) = (p(280).min(cr - cl), p(12 + PICK_ROW * n as i32));
    let left = cr - w - p(6);
    let down = row_top + p(ROW_H) + h + p(12) <= ch || row_top - h < p(12);
    let top = if down { row_top + p(ROW_H) - p(2) } else { row_top - h + p(2) };
    Some((RECT { left, top, right: left + w, bottom: top + h }, n, down))
}

/// The list item under (x, y), as an index into its items.
fn pick_item(a: &App, cw: i32, ch: i32, x: i32, y: i32) -> Option<usize> {
    let (r, n, _) = pick_geom(a, cw, ch)?;
    let row = a.dpi * PICK_ROW / 96;
    let pad = a.dpi * 6 / 96;
    (x >= r.left && x < r.right && y >= r.top + pad && y < r.top + pad + row * n as i32).then(|| a.pick.as_ref().unwrap().top + ((y - r.top - pad) / row) as usize)
}

fn night_labels() -> Vec<String> {
    ext::NIGHT_STEPS
        .iter()
        .map(|&k| match k {
            0 => t!("Выкл.", "Off", ja: "オフ", pt: "Desligado", zh: "关").to_string(),
            5500 => tf!("Слабый · {} K", "Low · {} K", ja: "弱 · {} K", pt: "Fraco · {} K", zh: "弱 · {} K", k),
            4800 => tf!("Средний · {} K", "Medium · {} K", ja: "中 · {} K", pt: "Médio · {} K", zh: "中 · {} K", k),
            4200 => tf!("Сильный · {} K", "Strong · {} K", ja: "強 · {} K", pt: "Forte · {} K", zh: "强 · {} K", k),
            _ => tf!("Максимальный · {} K", "Maximum · {} K", ja: "最大 · {} K", pt: "Máximo · {} K", zh: "最高 · {} K", k),
        })
        .collect()
}

fn out_dev_text() -> String {
    audio::default_name(false)
}

fn in_dev_text() -> String {
    audio::default_name(true)
}

fn bt_on() -> Option<bool> {
    bt::state().bt
}

fn air_on() -> Option<bool> {
    bt::state().air
}

fn hot_on() -> Option<bool> {
    hotspot::state().on
}

fn hot_name() -> String {
    hotspot::state().ssid
}

fn hot_pass() -> String {
    hotspot::state().pass
}

fn screen_text() -> String {
    power::timeout_text(power::Timeout::Screen)
}

fn sleep_text() -> String {
    power::timeout_text(power::Timeout::Sleep)
}

const NET_PAGE: usize = 3;
const BT_PAGE: usize = 4;
const APPS_PAGE: usize = 5;
const WU_PAGE: usize = 6;
const MENU_PAGE: usize = 8;
const HOTKEYS_PAGE: usize = 9;

fn hk_label(a: winrust_common::hotkeys::HkAction) -> &'static str {
    use winrust_common::hotkeys::HkAction::*;
    match a {
        StartMenu => t!("Меню «Пуск» (клавиша Win)", "Start menu (Win key)", ja: "スタート メニュー (Win キー)", pt: "Menu Iniciar (tecla Win)", zh: "开始菜单（单独 Win 键）"),
        ShowDesktop => t!("Показать рабочий стол", "Show / restore desktop", ja: "デスクトップを表示", pt: "Mostrar área de trabalho", zh: "显示 / 恢复桌面"),
        FileExplorer => t!("Проводник / файлы", "File Explorer", ja: "エクスプローラー", pt: "Explorador de Arquivos", zh: "文件资源管理器"),
        Settings => t!("Параметры Windows", "Windows Settings", ja: "Windows の設定", pt: "Configurações do Windows", zh: "系统设置"),
        QuickPanel => t!("Быстрые настройки (Центр управления)", "Quick settings (Control Center)", ja: "クイック設定", pt: "Configurações rápidas", zh: "快捷控制中心"),
        NotifCenter => t!("Календарь и уведомления", "Calendar & notifications", ja: "カレンダーと通知", pt: "Calendário e notificações", zh: "日历与通知中心"),
        RunDialog => t!("Окно «Выполнить»", "Run dialog", ja: "ファイル名を指定して実行", pt: "Executar", zh: "运行对话框"),
        Search => t!("Глобальный поиск", "Global search", ja: "グローバル検索", pt: "Pesquisa global", zh: "全局搜索"),
        Clipboard => t!("Журнал буфера обмена", "Clipboard history", ja: "クリップボード履歴", pt: "Histórico da área de transferência", zh: "剪贴板历史"),
        PowerMenu => t!("Меню опытного пользователя", "Power-user menu", ja: "クイック リンク メニュー", pt: "Menu avançado", zh: "高级用户菜单"),
        LockScreen => t!("Блокировка экрана", "Lock screen", ja: "画面をロック", pt: "Bloquear tela", zh: "锁定屏幕"),
        TaskbarNums => t!("Переключение приложений панели", "Switch taskbar apps (1–9)", ja: "タスクバーのアプリ切替 (1–9)", pt: "Alternar apps da barra (1–9)", zh: "切换任务栏应用 (1–9)"),
        InputLang => t!("Переключение языка ввода", "Switch input language", ja: "入力言語の切替", pt: "Alternar idioma", zh: "切换输入法"),
        Snip => t!("Снимок области экрана", "Region screenshot", ja: "範囲スクリーンショット", pt: "Captura de região", zh: "区域截图"),
        SnipAlt => t!("Быстрый снимок области экрана", "Quick region screenshot", ja: "クイック範囲スクリーンショット", pt: "Captura rápida de região", zh: "快捷区域截图"),
        PrintScreen => t!("Снимок экрана (PrtSc)", "Screenshot (PrtSc)", ja: "スクリーンショット (PrtSc)", pt: "Captura de tela (PrtSc)", zh: "全屏 / 区域截图"),
        AltTab => t!("Переключатель окон WinRust", "WinRust window switcher", ja: "WinRust ウィンドウ切替", pt: "Alternador de janelas WinRust", zh: "WinRust 窗口切换器"),
        TaskView => t!("Представление задач", "Task View", ja: "タスク ビュー", pt: "Visão de Tarefas", zh: "任务视图 / 窗口总览"),
        SnapLeft => t!("Закрепить окно слева", "Snap window left", ja: "ウィンドウを左にスナップ", pt: "Ajustar janela à esquerda", zh: "窗口贴靠左半屏"),
        SnapRight => t!("Закрепить окно справа", "Snap window right", ja: "ウィンドウを右にスナップ", pt: "Ajustar janela à direita", zh: "窗口贴靠右半屏"),
        WinMaximize => t!("Развернуть окно", "Maximize window", ja: "ウィンドウを最大化", pt: "Maximizar janela", zh: "窗口最大化"),
        WinRestore => t!("Восстановить / свернуть окно", "Restore / minimize window", ja: "ウィンドウを復元 / 最小化", pt: "Restaurar / minimizar janela", zh: "窗口还原 / 最小化"),
        MinimizeAll => t!("Свернуть все окна", "Minimize all windows", ja: "すべてのウィンドウを最小化", pt: "Minimizar todas as janelas", zh: "最小化全部窗口"),
        TileWindows => t!("Разложить окна плиткой", "Tile open windows", ja: "ウィンドウを並べて表示", pt: "Organizar janelas lado a lado", zh: "平铺打开的窗口"),
        TaskManager => t!("Диспетчер задач", "Task Manager", ja: "タスク マネージャー", pt: "Gerenciador de Tarefas", zh: "任务管理器"),
        BarSettings => t!("Настройки панели WinRust", "WinRust bar settings", ja: "WinRust バー設定", pt: "Configurações da barra", zh: "任务栏设置"),
        ProjectDisplay => t!("Проецирование / режимы экранов", "Project / display modes", ja: "表示 / マルチモニター切替", pt: "Projetar / modos de tela", zh: "投影 / 多显示器模式"),
        EmojiPanel => t!("Панель эмодзи", "Emoji panel", ja: "絵文字パネル", pt: "Painel de emojis", zh: "表情符号面板"),
    }
}

fn hotkeys_rows() -> Vec<Row> {
    use winrust_common::hotkeys::HkAction::*;
    let head = |s: &str| Row::Header(s.into());
    let mut v = vec![head(t!("Система и навигация", "System & navigation", ja: "システムとナビゲーション", pt: "Sistema e navegação", zh: "系统与导航（Windows 核心快捷键）"))];
    for a in [StartMenu, ShowDesktop, FileExplorer, Settings, QuickPanel, NotifCenter, RunDialog, Search, Clipboard, PowerMenu, LockScreen, TaskbarNums, InputLang] {
        v.push(Row::Hotkey(a));
    }
    v.push(head(t!("Снимки экрана", "Screenshots", ja: "スクリーンショット", pt: "Capturas de tela", zh: "截图与录屏")));
    for a in [Snip, SnipAlt, PrintScreen] {
        v.push(Row::Hotkey(a));
    }
    v.push(head(t!("Окна и многозадачность", "Windows & multitasking", ja: "ウィンドウとマルチタスク", pt: "Janelas e multitarefa", zh: "窗口管理与多任务")));
    for a in [AltTab, TaskView, SnapLeft, SnapRight, WinMaximize, WinRestore, MinimizeAll, TileWindows] {
        v.push(Row::Hotkey(a));
    }
    v.push(head(t!("Инструменты и панели", "Tools & panels", ja: "ツールとパネル", pt: "Ferramentas e painéis", zh: "效率工具与面板")));
    for a in [TaskManager, BarSettings, ProjectDisplay, EmojiPanel] {
        v.push(Row::Hotkey(a));
    }
    v.push(head(t!("Сброс", "Reset", ja: "リセット", pt: "Restaurar", zh: "重置")));
    v.push(Row::Item(t!("Сбросить все горячие клавиши", "Reset all shortcuts to defaults", ja: "すべてのショートカットを初期化", pt: "Restaurar atalhos padrão", zh: "恢复全部默认快捷键").into(), String::new(), Cmd::ResetHotkeys));
    v
}

thread_local! { static EXPANDED: RefCell<Option<String>> = const { RefCell::new(None) } } // the adapter whose details show
thread_local! { static RADIO: std::cell::Cell<Option<(bool, bool)>> = const { std::cell::Cell::new(None) } }

/// The Wi-Fi switch: None (drawn disabled) without an adapter or with the hardware switch off.
fn radio_on() -> Option<bool> {
    RADIO.get().filter(|r| r.1).map(|r| r.0)
}

fn sound_muted() -> Option<bool> {
    audio::muted(false)
}

fn mic_muted() -> Option<bool> {
    audio::muted(true)
}

/// Lit bars (1..=4) for a WLAN signal quality (0..=100).
fn bars(q: u32) -> u32 {
    match q {
        0..=19 => 1,
        20..=44 => 2,
        45..=69 => 3,
        _ => 4,
    }
}

fn wifi_note(n: &wifi::Net) -> String {
    use wifi::Sec::*;
    match (n.connected, &n.profile, n.sec) {
        (true, ..) => t!("Подключено  ·  правый клик: отключить, забыть", "Connected  ·  right click: disconnect, forget", ja: "接続済み  ·  右クリック: 切断、削除", pt: "Conectado  ·  botão direito: desconectar, esquecer", zh: "已连接  ·  右键：断开、忘记").into(),
        (_, Some(_), _) => t!("Сохранена", "Saved", ja: "保存済み", pt: "Salva", zh: "已保存").into(),
        (_, _, None) if n.eap.is_some() => t!("Корпоративная (802.1X)  ·  имя и пароль", "Enterprise (802.1X)  ·  user name and password", ja: "エンタープライズ (802.1X)  ·  ユーザー名とパスワード", pt: "Empresarial (802.1X)  ·  nome de usuário e senha", zh: "企业级 (802.1X)  ·  用户名和密码").into(),
        (_, _, None) => t!("Корпоративная, сертификатом: не поддерживается", "Enterprise with certificates: not supported", ja: "証明書を使うエンタープライズ: 非対応", pt: "Empresarial com certificados: sem suporte", zh: "证书认证的企业级网络：不支持").into(),
        (_, _, Some(Open | Owe)) => t!("Открытая сеть", "Open network", ja: "オープン ネットワーク", pt: "Rede aberta", zh: "开放网络").into(),
        (_, _, Some(s)) => {
            let kind = match s {
                Wep { .. } => "WEP",
                Wpa { .. } => "WPA",
                Wpa3 => "WPA3",
                _ => "WPA2",
            };
            tf!("Защищена  ·  {}", "Secured  ·  {}", ja: "セキュリティ保護あり  ·  {}", pt: "Protegida  ·  {}", zh: "已加密  ·  {}", kind)
        }
    }
}

/// Adapters with their addresses, Wi-Fi on/off, the visible networks, then the system pages for VPN and proxy.
fn network_rows() -> Vec<Row> {
    let mut rows = vec![];
    let adapters = net::adapters();
    if !adapters.is_empty() {
        rows.push(Row::Header(t!("Подключения", "Connections", ja: "接続", pt: "Conexões", zh: "连接").into()));
    }
    for a in adapters {
        let open = EXPANDED.with_borrow(|e| e.as_deref() == Some(a.name.as_str()));
        let details = if open { a.details() } else { vec![] };
        rows.push(Row::Adapter(a, open));
        rows.extend(details.into_iter().map(|(l, v)| Row::Info(l, v)));
    }
    let radio = wifi::radio();
    RADIO.set(radio);
    if let Some((_, hw)) = radio {
        rows.push(Row::Header("Wi-Fi".into()));
        let label = if hw { "Wi-Fi".into() } else { t!("Wi-Fi выключен кнопкой на устройстве", "Wi-Fi is off by the hardware switch", ja: "Wi-Fi がハードウェア スイッチでオフになっています", pt: "O Wi-Fi está desligado pela chave de hardware", zh: "Wi-Fi 已被硬件开关关闭").into() };
        rows.push(Row::Switch(label, radio_on, Op::Radio));
        for n in wifi::list().into_iter().take(12) {
            let note = wifi_note(&n);
            rows.push(Row::Wifi(n, note));
        }
        if wifi::DENIED.load(std::sync::atomic::Ordering::Relaxed) {
            rows.push(Row::Info(t!("Список сетей скрыт Windows", "Windows hides the networks", ja: "Windows がネットワークを非表示にしています", pt: "O Windows oculta as redes", zh: "Windows 隐藏了网络列表").into(), t!("включите геолокацию для приложений", "turn on location for desktop apps", ja: "アプリの位置情報を有効にしてください", pt: "ative a localização para aplicativos", zh: "请为桌面应用开启定位").into()));
        }
        if radio.is_some_and(|r| r.0 && r.1) {
            rows.push(Row::Cycle(t!("Другая сеть…", "Other network…", ja: "その他のネットワーク…", pt: "Outra rede…", zh: "其他网络…").into(), String::new, Op::Hidden));
        }
    }
    rows.push(Row::Header(t!("Мобильная точка доступа", "Mobile hotspot", ja: "モバイル ホットスポット", pt: "Hotspot móvel", zh: "移动热点").into()));
    let hs = hotspot::state();
    let label = if hs.on.is_some() { t!("Раздавать интернет по Wi-Fi", "Share the internet over Wi-Fi", ja: "Wi-Fi でインターネットを共有", pt: "Compartilhar a internet por Wi-Fi", zh: "通过 Wi-Fi 共享网络") } else { t!("Точка доступа: нет подключения к интернету для раздачи", "Hotspot: no internet connection to share", ja: "ホットスポット: 共有できるインターネット接続がありません", pt: "Hotspot: sem conexão com a internet para compartilhar", zh: "移动热点：没有可共享的互联网连接") };
    rows.push(Row::Switch(label.into(), hot_on, Op::Hot));
    if hs.on.is_some() {
        rows.push(Row::Cycle(t!("Имя сети", "Network name", ja: "ネットワーク名", pt: "Nome da rede", zh: "网络名称").into(), hot_name, Op::HotName));
        rows.push(Row::Cycle(t!("Пароль сети", "Network password", ja: "ネットワーク パスワード", pt: "Senha da rede", zh: "网络密码").into(), hot_pass, Op::HotPass));
    }
    if !hs.note.is_empty() {
        rows.push(Row::Info(t!("Последняя ошибка", "Last error", ja: "最後のエラー", pt: "Último erro", zh: "上次错误").into(), hs.note));
    }
    rows.push(Row::Header("VPN".into()));
    let vpns = ext::vpns();
    if vpns.is_empty() {
        rows.push(Row::Info(t!("VPN-подключения", "VPN connections", ja: "VPN 接続", pt: "Conexões VPN", zh: "VPN 连接").into(), t!("не настроены", "none set up", ja: "未設定", pt: "nenhuma configurada", zh: "尚未设置").into()));
    }
    for v in vpns {
        let state = if v.on { t!("Подключено", "Connected", ja: "接続済み", pt: "Conectado", zh: "已连接") } else { t!("Отключено", "Disconnected", ja: "切断", pt: "Desconectado", zh: "已断开") };
        rows.push(Row::Item(v.name.clone(), state.into(), Cmd::Vpn(v)));
    }
    rows.push(Row::Header(t!("Прокси-сервер", "Proxy", ja: "プロキシ", pt: "Proxy", zh: "代理").into()));
    rows.push(toggle_row(t!("Использовать прокси-сервер", "Use a proxy server", ja: "プロキシ サーバーを使う", pt: "Usar um servidor proxy", zh: "使用代理服务器"), ext::INET, "ProxyEnable", 1, 0));
    rows.push(Row::Cycle(t!("Адрес прокси-сервера", "Proxy address", ja: "プロキシ アドレス", pt: "Endereço do proxy", zh: "代理地址").into(), ext::proxy_text, Op::Proxy));
    rows.push(Row::Cycle(t!("Скрипт настройки (PAC)", "Setup script (PAC)", ja: "セットアップ スクリプト (PAC)", pt: "Script de configuração (PAC)", zh: "设置脚本 (PAC)").into(), ext::pac_text, Op::Pac));
    rows
}

fn toggle_row(label: &str, key: &'static str, name: &'static str, on_when: u32, default: u32) -> Row {
    Row::Toggle { label: label.into(), key, name, on_when, default }
}

fn display_rows() -> Vec<Row> {
    let head = |s: &str| Row::Header(s.into());
    let mut rows = vec![head(t!("Дисплеи", "Displays", ja: "ディスプレイ", pt: "Telas", zh: "显示器"))];
    if display::layout().len() > 1 {
        rows.extend((0..4).map(Row::Arrange));
    }
    rows.extend([
        Row::Cycle(t!("Дисплей", "Display", ja: "ディスプレイ", pt: "Tela", zh: "显示器").into(), monitor_text, Op::Monitor),
        Row::Cycle(t!("Несколько экранов", "Multiple displays", ja: "複数のディスプレイ", pt: "Várias telas", zh: "多显示器").into(), topo_text, Op::Topology),
        Row::Cycle(t!("Основной дисплей", "Main display", ja: "メイン ディスプレイ", pt: "Tela principal", zh: "主显示器").into(), primary_text, Op::Primary),
        head(t!("Выбранный дисплей", "Selected display", ja: "選択したディスプレイ", pt: "Tela selecionada", zh: "所选显示器")),
        Row::Cycle(t!("Разрешение", "Resolution", ja: "解像度", pt: "Resolução", zh: "分辨率").into(), res_text, Op::Res),
        Row::Cycle(t!("Частота обновления", "Refresh rate", ja: "リフレッシュ レート", pt: "Taxa de atualização", zh: "刷新率").into(), hz_text, Op::Hz),
        Row::Cycle(t!("Масштаб", "Scale", ja: "拡大縮小", pt: "Escala", zh: "缩放").into(), scale_text, Op::Scale),
        Row::Cycle(t!("Ориентация", "Orientation", ja: "向き", pt: "Orientação", zh: "方向").into(), orient_text, Op::Orient),
        Row::Switch(t!("HDR", "HDR", ja: "HDR", pt: "HDR", zh: "HDR").into(), hdr_on, Op::Hdr),
        head(t!("Цвет", "Colour", ja: "色", pt: "Cor", zh: "颜色")),
        Row::Cycle(t!("Ночной свет", "Night light", ja: "夜間モード", pt: "Luz noturna", zh: "夜间模式").into(), ext::night_text, Op::Night),
    ]);
    rows
}

fn sound_rows() -> Vec<Row> {
    let head = |s: &str| Row::Header(s.into());
    let mut rows = vec![
        head(t!("Вывод", "Output", ja: "出力", pt: "Saída", zh: "输出")),
        Row::Cycle(t!("Устройство вывода", "Output device", ja: "出力デバイス", pt: "Dispositivo de saída", zh: "输出设备").into(), out_dev_text, Op::OutDev),
        Row::Slider(t!("Громкость", "Volume", ja: "音量", pt: "Volume", zh: "音量").into(), audio::Src::Out),
        Row::Switch(t!("Без звука", "Mute", ja: "ミュート", pt: "Silenciar", zh: "静音").into(), sound_muted, Op::Mute),
        head(t!("Ввод", "Input", ja: "入力", pt: "Entrada", zh: "输入")),
        Row::Cycle(t!("Устройство ввода", "Input device", ja: "入力デバイス", pt: "Dispositivo de entrada", zh: "输入设备").into(), in_dev_text, Op::InDev),
        Row::Slider(t!("Микрофон", "Microphone", ja: "マイク", pt: "Microfone", zh: "麦克风").into(), audio::Src::Mic),
        Row::Switch(t!("Микрофон выключен", "Microphone muted", ja: "マイクをミュート中", pt: "Microfone silenciado", zh: "麦克风已静音").into(), mic_muted, Op::MicMute),
        head(t!("Громкость приложений", "Volume per app", ja: "アプリごとの音量", pt: "Volume por app", zh: "应用音量")),
    ];
    let apps = audio::apps();
    if apps.is_empty() {
        rows.push(Row::Info(t!("Приложения со звуком", "Apps with sound", ja: "音を出しているアプリ", pt: "Apps com som", zh: "正在发声的应用").into(), t!("сейчас нет", "none right now", ja: "現在なし", pt: "nenhum no momento", zh: "当前没有").into()));
    }
    rows.extend(apps.into_iter().map(|(pid, name)| Row::Slider(name, audio::Src::App(pid))));
    rows
}

fn power_rows() -> Vec<Row> {
    let head = |s: &str| Row::Header(s.into());
    let bin = ext::bin_bytes();
    [
        vec![
            head(t!("Питание", "Power", ja: "電源", pt: "Energia", zh: "电源")),
            Row::Cycle(t!("Батарея", "Battery", ja: "バッテリー", pt: "Bateria", zh: "电池").into(), power::battery_text, Op::Nop),
            Row::Cycle(t!("Схема питания", "Power plan", ja: "電源プラン", pt: "Plano de energia", zh: "电源计划").into(), power::plan_text, Op::Plan),
            Row::Cycle(t!("Отключать экран через", "Turn screen off after", ja: "ディスプレイの電源を切るまでの時間", pt: "Desligar a tela após", zh: "在此时间后关闭屏幕").into(), screen_text, Op::Screen),
            Row::Cycle(t!("Переходить в сон через", "Sleep after", ja: "スリープするまでの時間", pt: "Suspender após", zh: "在此时间后进入睡眠").into(), sleep_text, Op::Sleep),
            head(t!("Хранилище", "Storage", ja: "ストレージ", pt: "Armazenamento", zh: "存储")),
            toggle_row(t!("Контроль памяти (автоочистка)", "Storage Sense (auto cleanup)", ja: "ストレージ センサー (自動クリーンアップ)", pt: "Sensor de Armazenamento (limpeza automática)", zh: "存储感知（自动清理）"), STORAGE_SENSE, "01", 1, 0),
        ],
        power::drives().into_iter().map(|(l, free, total)| Row::Drive(l, free, total)).collect(),
        vec![
            head(t!("Очистка диска", "Disk cleanup", ja: "ディスク クリーンアップ", pt: "Limpeza de disco", zh: "磁盘清理")),
            Row::Item(t!("Временные файлы (старше суток)", "Temporary files (older than a day)", ja: "一時ファイル (1 日以上前)", pt: "Arquivos temporários (com mais de um dia)", zh: "临时文件（超过一天）").into(), ext::temp_text(), Cmd::CleanTemp),
            Row::Item(t!("Корзина", "Recycle Bin", ja: "ごみ箱", pt: "Lixeira", zh: "回收站").into(), if bin == 0 { t!("пуста", "empty", ja: "空", pt: "vazia", zh: "空").into() } else { power::size(bin) }, Cmd::EmptyBin),
        ],
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn bt_rows() -> Vec<Row> {
    let s = bt::state();
    let head = |x: &str| Row::Header(x.into());
    let label = if s.bt.is_some() { "Bluetooth".into() } else { t!("Bluetooth: адаптера нет", "Bluetooth: no adapter", ja: "Bluetooth: アダプターなし", pt: "Bluetooth: sem adaptador", zh: "蓝牙：没有适配器").into() };
    let mut rows = vec![head("Bluetooth"), Row::Switch(label, bt_on, Op::Bt), Row::Switch(t!("Режим «в самолёте»", "Airplane mode", ja: "機内モード", pt: "Modo avião", zh: "飞行模式").into(), air_on, Op::Air)];
    if s.bt == Some(true) {
        rows.push(head(t!("Сопряжённые устройства", "Paired devices", ja: "ペアリング済みデバイス", pt: "Dispositivos pareados", zh: "已配对设备")));
        if s.paired.is_empty() {
            rows.push(Row::Info(t!("Устройства", "Devices", ja: "デバイス", pt: "Dispositivos", zh: "设备").into(), t!("нет", "none", ja: "なし", pt: "nenhum", zh: "无").into()));
        }
        for d in &s.paired {
            let st = if d.connected { t!("Подключено", "Connected", ja: "接続済み", pt: "Conectado", zh: "已连接") } else { t!("Сопряжено", "Paired", ja: "ペアリング済み", pt: "Pareado", zh: "已配对") };
            rows.push(Row::Item(d.name.clone(), st.into(), Cmd::BtUnpair(d.id.clone())));
        }
        rows.push(head(t!("Устройства поблизости", "Nearby devices", ja: "近くのデバイス", pt: "Dispositivos próximos", zh: "附近的设备")));
        rows.push(Row::Item(t!("Найти устройства", "Find devices", ja: "デバイスを検索", pt: "Procurar dispositivos", zh: "查找设备").into(), if s.scanning { t!("поиск…", "searching…", ja: "検索中…", pt: "procurando…", zh: "正在搜索…").into() } else { String::new() }, Cmd::BtScan));
        for d in s.nearby.iter().filter(|d| !s.paired.iter().any(|p| p.id == d.id)) {
            rows.push(Row::Item(d.name.clone(), t!("Сопрячь", "Pair", ja: "ペアリング", pt: "Parear", zh: "配对").into(), Cmd::BtPair(d.id.clone())));
        }
        // Explorer's tray icon for this is gone without Explorer (#341)
        rows.push(head(t!("Передача файлов", "File transfer", ja: "ファイル転送", pt: "Transferência de arquivos", zh: "文件传输")));
        rows.push(Row::Item(t!("Отправить файлы", "Send files", ja: "ファイルを送信", pt: "Enviar arquivos", zh: "发送文件").into(), String::new(), Cmd::BtFiles("-send")));
        rows.push(Row::Item(t!("Получить файлы", "Receive files", ja: "ファイルを受信", pt: "Receber arquivos", zh: "接收文件").into(), String::new(), Cmd::BtFiles("-receive")));
    }
    rows
}

static BY_DATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Version, size and install date, whatever of them the program registered (#357).
fn app_info(a: &ext::App) -> String {
    let size = if a.kb == 0 { String::new() } else { format!("{:.1} MB", a.kb as f64 / 1024.0) };
    let d = &a.date;
    let date = if d.len() == 8 && d.bytes().all(|c| c.is_ascii_digit()) { format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]) } else { String::new() };
    [a.version.clone(), size, date].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn apps_rows(list: &[ext::App], query: &str) -> Vec<Row> {
    let q = query.trim().to_lowercase();
    let by_date = BY_DATE.load(std::sync::atomic::Ordering::Relaxed);
    let order = if by_date { t!("по дате установки", "install date", ja: "インストール日", pt: "data de instalação", zh: "安装日期") } else { t!("по имени", "name", ja: "名前", pt: "nome", zh: "名称") };
    let mut filtered: Vec<&ext::App> = list.iter().filter(|a| q.is_empty() || a.name.to_lowercase().contains(&q)).collect();
    if by_date {
        filtered.sort_by(|a, b| b.date.cmp(&a.date)); // newest first, undated last
    }
    let header = if q.is_empty() {
        tf!("Установленные программы: {}", "Installed programs: {}", ja: "インストール済みのプログラム: {}", pt: "Programas instalados: {}", zh: "已安装程序：{}", list.len())
    } else {
        tf!("Найдено: {} из {}", "Matching: {} of {}", ja: "一致: {} / {}", pt: "Encontrados: {} de {}", zh: "筛选结果：{} / {}", filtered.len(), list.len())
    };
    let mut rows = vec![Row::Header(header)];
    rows.push(Row::Item(t!("Сортировка", "Sort by", ja: "並べ替え", pt: "Classificar por", zh: "排序方式").into(), order.into(), Cmd::AppsSort));
    rows.extend(filtered.into_iter().take(400).map(|a| Row::Item(a.name.clone(), app_info(a), Cmd::Uninstall(a.uninstall.clone()))));
    rows
}

fn wu_rows() -> Vec<Row> {
    let s = wu::state();
    let status = match (&s.busy, &s.found) {
        (Some(b), _) => b.clone(),
        (_, None) => t!("Ещё не проверялось", "Not checked yet", ja: "まだ確認していません", pt: "Ainda não verificado", zh: "尚未检查").into(),
        (_, Some(f)) if f.is_empty() => t!("Всё установлено", "Up to date", ja: "最新の状態です", pt: "Atualizado", zh: "已是最新").into(),
        (_, Some(f)) => tf!("Доступно обновлений: {}", "Updates available: {}", ja: "利用可能な更新プログラム: {}", pt: "Atualizações disponíveis: {}", zh: "可用更新：{}", f.len()),
    };
    let mut rows = vec![Row::Header(t!("Центр обновления Windows", "Windows Update", ja: "Windows Update", pt: "Windows Update", zh: "Windows 更新").into()), Row::Info(t!("Состояние", "Status", ja: "状態", pt: "Status", zh: "状态").into(), status)];
    if !s.note.is_empty() {
        rows.push(Row::Info(t!("Результат", "Result", ja: "結果", pt: "Resultado", zh: "结果").into(), s.note.clone()));
    }
    for title in s.found.iter().flatten().take(30) {
        rows.push(Row::Info(t!("Обновление", "Update", ja: "更新", pt: "Atualizar", zh: "更新").into(), title.clone()));
    }
    if s.busy.is_none() {
        rows.push(Row::Item(t!("Проверить наличие обновлений", "Check for updates", ja: "更新プログラムのチェック", pt: "Verificar atualizações", zh: "检查更新").into(), String::new(), Cmd::Check));
        if s.found.as_ref().is_some_and(|f| !f.is_empty()) {
            rows.push(Row::Item(t!("Скачать и установить", "Download and install", ja: "ダウンロードしてインストール", pt: "Baixar e instalar", zh: "下载并安装").into(), t!("нужны права администратора", "needs administrator rights", ja: "管理者権限が必要です", pt: "requer direitos de administrador", zh: "需要管理员权限").into(), Cmd::Install));
        }
    }
    rows
}

fn menu_rows() -> Vec<Row> {
    let list = menu::entries();
    let mut rows = vec![
        Row::Header(t!("Пункты программ в меню правой кнопки", "What programs add to the right-click menu", ja: "プログラムが右クリック メニューに追加する項目", pt: "O que os programas adicionam ao menu do botão direito", zh: "程序添加到右键菜单的项目").into()),
        Row::Info(t!("Когда подействует", "Takes effect", ja: "反映されるタイミング", pt: "Quando vale", zh: "生效时间").into(), t!("после перезапуска проводника или входа", "after the file manager restarts or you sign in again", ja: "ファイル マネージャーの再起動か再サインイン後", pt: "após reiniciar o gerenciador de arquivos ou entrar de novo", zh: "重启文件管理器或重新登录后").into()),
    ];
    rows.extend(list.into_iter().map(Row::Menu));
    rows
}

fn dynamic(page: usize, apps: &mut Option<Vec<ext::App>>, query: &str) -> Option<Vec<Row>> {
    match page {
        0 => Some(display_rows()),
        1 => Some(sound_rows()),
        2 => Some(power_rows()),
        NET_PAGE => Some(network_rows()),
        BT_PAGE => Some(bt_rows()),
        APPS_PAGE => Some(apps_rows(apps.get_or_insert_with(ext::programs), query)),
        WU_PAGE => Some(wu_rows()),
        MENU_PAGE => Some(menu_rows()),
        HOTKEYS_PAGE => Some(hotkeys_rows()),
        _ => None,
    }
}

fn cpu_name() -> String {
    sys::string(HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString")
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_else(|| "?".into())
}

fn uptime_text() -> String {
    let secs = unsafe { GetTickCount64() } / 1000;
    let d = secs / 86400;
    let h = (secs % 86400) / 3600;
    let m = (secs % 3600) / 60;
    if d > 0 {
        tf!("{d} д {h} ч {m} мин", "{d}d {h}h {m}m", ja: "{d}日 {h}時間 {m}分", pt: "{d}d {h}h {m}min", zh: "{d} 天 {h} 小时 {m} 分")
    } else if h > 0 {
        tf!("{h} ч {m} мин", "{h}h {m}m", ja: "{h}時間 {m}分", pt: "{h}h {m}min", zh: "{h} 小时 {m} 分")
    } else {
        tf!("{m} мин", "{m}m", ja: "{m}分", pt: "{m}min", zh: "{m} 分钟")
    }
}

fn specs_summary() -> String {
    let reg = |n| sys::string(HKEY_LOCAL_MACHINE, NT, n).unwrap_or_default();
    let build: u32 = reg("CurrentBuild").parse().unwrap_or(0);
    let mut mem: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    let ram = if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 { gb(mem.ullTotalPhys) } else { "?".into() };
    format!(
        "Device: {}\r\nCPU: {}\r\nRAM: {}\r\nOS: {} {} (Build {})\r\nUptime: {}",
        std::env::var("COMPUTERNAME").unwrap_or_default(),
        cpu_name(),
        ram,
        os_name(&reg("ProductName"), build),
        reg("DisplayVersion"),
        reg("CurrentBuild"),
        uptime_text()
    )
}

fn page_subtitle(i: usize) -> &'static str {
    match i {
        0 => t!("Разрешение, частота, масштаб, расположение и ночной свет", "Resolution, refresh rate, scale, layout and night light", ja: "解像度、リフレッシュレート、拡大縮小、配置、夜間モード", pt: "Resolução, taxa, escala, disposição e luz noturna", zh: "分辨率、刷新率、缩放、多屏排列与夜间护眼"),
        1 => t!("Устройства вывода и ввода, громкость системы и приложений", "Output and input devices, master and per-app volume", ja: "出力・入力デバイス、システムとアプリ別の音量", pt: "Dispositivos de saída/entrada e volume por aplicativo", zh: "输入输出设备、系统音量与各应用独立音量"),
        2 => t!("Батарея, схемы питания, состояние дисков и очистка", "Battery, power plans, drive capacity and disk cleanup", ja: "バッテリー、電源プラン、ドライブ容量とクリーンアップ", pt: "Bateria, planos de energia, discos e limpeza", zh: "电池状态、电源计划、磁盘容量可视化与快捷清理"),
        3 => t!("Адаптеры, Wi-Fi, мобильная точка доступа, VPN и прокси", "Adapters, Wi-Fi networks, mobile hotspot, VPN and proxy", ja: "アダプター、Wi-Fi、ホットスポット、VPN、プロキシ", pt: "Adaptadores, Wi-Fi, hotspot móvel, VPN e proxy", zh: "网络适配器、Wi-Fi、移动热点、VPN 与代理"),
        4 => t!("Беспроводные устройства, режим полёта и передача файлов", "Wireless devices, airplane mode and file transfer", ja: "Bluetooth デバイス、機内モード、ファイル転送", pt: "Dispositivos sem fio, modo avião e transferência", zh: "蓝牙设备配对管理、飞行模式与文件传输"),
        5 => t!("Просмотр, поиск и удаление установленных программ", "Browse, filter and uninstall installed programs", ja: "インストール済みアプリの検索とアンインストール", pt: "Pesquise e desinstale programas instalados", zh: "浏览、搜索筛选与卸载已安装的应用程序"),
        6 => t!("Проверка и установка обновлений Windows", "Check and install pending Windows updates", ja: "Windows 更新プログラムの確認とインストール", pt: "Verifique e instale atualizações do Windows", zh: "检查并安装可用的 Windows 系统更新"),
        7 => t!("Внешний вид WinRust, язык, обои и системная тема", "WinRust appearance, language, wallpaper and Windows theme", ja: "WinRust の外観、言語、壁紙、Windows テーマ", pt: "Aparência do WinRust, idioma, papel de parede e tema", zh: "WinRust 柔和外观、界面语言、桌面壁纸与系统主题"),
        8 => t!("Управление пунктами программ в контекстном меню", "Toggle third-party entries in the right-click context menu", ja: "右クリック メニューに追加された項目の有効・無効", pt: "Gerencie itens adicionados ao menu de contexto", zh: "管理并清理第三方程序添加到右键菜单的项目"),
        9 => t!("Нажмите на клавишу для записи новой комбинации или переключите тумблер", "Click any keycap to record a new shortcut, or toggle it on/off", ja: "キーをクリックして新しい組み合わせを記録、またはスイッチで切替", pt: "Clique em uma tecla para gravar novo atalho ou ative/desative", zh: "点击按键标签即可录制新快捷键，点击右侧开关可单独启用或禁用"),
        _ => t!("Сведения об устройстве, системе и времени работы", "Hardware summary, Windows version and uptime", ja: "デバイス情報、Windows の仕様と稼働時間", pt: "Especificações do dispositivo, Windows e tempo ligado", zh: "设备硬件概览、Windows 版本与系统运行时间"),
    }
}

fn pages() -> Vec<Page> {
    let reg = |n| sys::string(HKEY_LOCAL_MACHINE, NT, n).unwrap_or_default();
    let build: u32 = reg("CurrentBuild").parse().unwrap_or(0);
    let mut mem: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    let ram = if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 { gb(mem.ullTotalPhys) } else { "?".into() };
    let head = |s: &str| Row::Header(s.into());
    vec![
        Page { title: t!("Экран", "Display", ja: "ディスプレイ", pt: "Tela", zh: "显示器").into(), rows: display_rows() },
        Page { title: t!("Звук", "Sound", ja: "サウンド", pt: "Som", zh: "声音").into(), rows: sound_rows() },
        Page { title: t!("Питание и диски", "Power & storage", ja: "電源とストレージ", pt: "Energia e armazenamento", zh: "电源和存储").into(), rows: power_rows() },
        Page { title: t!("Сеть", "Network", ja: "ネットワーク", pt: "Rede", zh: "网络").into(), rows: network_rows() },
        Page { title: "Bluetooth".into(), rows: bt_rows() },
        Page { title: t!("Приложения", "Apps", ja: "アプリ", pt: "Apps", zh: "应用").into(), rows: vec![] }, // read when the page opens
        Page { title: t!("Центр обновления", "Windows Update", ja: "Windows Update", pt: "Windows Update", zh: "Windows 更新").into(), rows: wu_rows() },
        Page {
            title: t!("Персонализация", "Personalization", ja: "個人用設定", pt: "Personalização", zh: "个性化").into(),
            rows: vec![
                head("WinRust"),
                Row::Cycle(t!("Язык интерфейса", "Interface language", ja: "表示言語", pt: "Idioma da interface", zh: "界面语言").into(), lang_text, Op::UiLang),
                Row::Cycle(t!("Светлая / тёмная тема WinRust", "WinRust light / dark mode", ja: "WinRust のライト/ダーク", pt: "Modo claro/escuro WinRust", zh: "WinRust 深浅色模式").into(), wr_mode_text, Op::WinRustMode),
                Row::Cycle(t!("Стиль оформления WinRust", "WinRust visual style", ja: "WinRust のスタイル", pt: "Estilo visual WinRust", zh: "WinRust 主题样式").into(), wr_style_text, Op::WinRustStyle),
                Row::Cycle(t!("Размер шрифта WinRust", "WinRust font scale", ja: "WinRust の文字サイズ", pt: "Tamanho da fonte WinRust", zh: "WinRust 字体缩放").into(), wr_font_pct_text, Op::WinRustFontPct),
                head(t!("Фон рабочего стола", "Desktop background", ja: "デスクトップの背景", pt: "Plano de fundo", zh: "桌面背景")),
                Row::Item(t!("Выбрать картинку…", "Choose a picture…", ja: "画像を選択…", pt: "Escolher imagem…", zh: "选择图片…").into(), sys::wallpaper_name(), Cmd::Wallpaper),
                head(t!("Оформление Windows", "Windows appearance", ja: "Windows の外観", pt: "Aparência do Windows", zh: "Windows 系统外观")),
                toggle_row(t!("Тёмная тема для приложений", "Dark theme for apps", ja: "アプリのダーク テーマ", pt: "Tema escuro para apps", zh: "应用深色主题"), PERSONALIZE, "AppsUseLightTheme", 0, 1),
                toggle_row(t!("Тёмная тема для системы", "Dark theme for the system", ja: "システムのダーク テーマ", pt: "Tema escuro para o sistema", zh: "系统深色主题"), PERSONALIZE, "SystemUsesLightTheme", 0, 1),
                toggle_row(t!("Эффекты прозрачности", "Transparency effects", ja: "透明効果", pt: "Efeitos de transparência", zh: "透明效果"), PERSONALIZE, "EnableTransparency", 1, 1),
                toggle_row(t!("Акцентный цвет на заголовках окон", "Accent color on title bars", ja: "タイトル バーにアクセント カラーを表示", pt: "Cor de destaque nas barras de título", zh: "标题栏上的强调色"), r"Software\Microsoft\Windows\DWM", "ColorPrevalence", 1, 0),
            ],
        },
        Page { title: t!("Меню правой кнопки", "Right-click menu", ja: "右クリック メニュー", pt: "Menu do botão direito", zh: "右键菜单").into(), rows: menu_rows() },
        Page { title: t!("Горячие клавиши", "Shortcuts", ja: "ショートカット", pt: "Atalhos", zh: "快捷键").into(), rows: hotkeys_rows() },
        Page {
            title: t!("О системе", "About", ja: "バージョン情報", pt: "Sobre", zh: "关于").into(),
            rows: vec![
                head(t!("Устройство", "Device", ja: "デバイス", pt: "Dispositivo", zh: "设备")),
                Row::Info(t!("Имя компьютера", "Computer name", ja: "コンピューター名", pt: "Nome do computador", zh: "计算机名").into(), std::env::var("COMPUTERNAME").unwrap_or_default()),
                Row::Info(t!("Процессор", "Processor", ja: "プロセッサ", pt: "Processador", zh: "处理器").into(), cpu_name()),
                Row::Info(t!("Оперативная память", "Memory", ja: "メモリ", pt: "Memória", zh: "内存").into(), ram),
                Row::Info(t!("Время работы", "Uptime", ja: "稼働時間", pt: "Tempo ligado", zh: "运行时间").into(), uptime_text()),
                head("Windows"),
                Row::Info(t!("Выпуск", "Edition", ja: "エディション", pt: "Edição", zh: "发行版").into(), os_name(&reg("ProductName"), build)),
                Row::Info(t!("Версия", "Version", ja: "バージョン", pt: "Versão", zh: "版本").into(), reg("DisplayVersion")),
                Row::Info(t!("Сборка", "Build", ja: "ビルド", pt: "Compilação", zh: "内部版本").into(), reg("CurrentBuild")),
                head(t!("Действия", "Actions", ja: "操作", pt: "Ações", zh: "快捷操作")),
                Row::Item(t!("Копировать характеристики", "Copy system specifications", ja: "システム情報をコピー", pt: "Copiar especificações", zh: "复制系统配置信息").into(), String::new(), Cmd::CopySpecs),
            ],
        },
    ]
}

/// `a` -> `b` by `t` (0..1), per channel.
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| ((a >> s & 255) as f32 * (1.0 - t) + (b >> s & 255) as f32 * t) as u32;
    ch(0) | ch(8) << 8 | ch(16) << 16
}

/// The colours of the shared WinRust style (the topbar settings window picks it), derived once per paint: quiet surfaces a few
/// percent lighter than the background, hairline separators, one accent.
struct Theme {
    bg: u32,
    side: u32,
    card: u32,
    border: u32,
    sep: u32,
    hover: u32,
    sel: u32,
    accent: u32,
    fg: u32,
    dim: u32,
    off: u32,
    square: bool,
}

fn theme() -> Theme {
    let p = winrust_common::style::pal();
    let up = |t: f32| mix(p.bg, p.text, t);
    let card = winrust_common::style::card();
    let border = winrust_common::style::card_border();
    Theme { bg: p.bg, side: up(if winrust_common::style::light() { 0.028 } else { 0.025 }), card, border, sep: mix(card, p.text, 0.08), hover: mix(card, p.text, 0.045), sel: card, accent: p.accent, fg: p.text, dim: p.dim, off: up(0.18), square: winrust_common::style::style().square() }
}

use winrust_common::style::rgb;

/// Soft pastel icon colours for each page, in the order of `pages()`.
const ICONS: [(&str, u32); 11] = [
    ("\u{E7F4}", rgb(96, 152, 220)),
    ("\u{E767}", rgb(216, 108, 136)),
    ("\u{E7E8}", rgb(82, 178, 128)),
    ("\u{E774}", rgb(94, 168, 206)),
    ("\u{E702}", rgb(118, 146, 222)),
    ("\u{E71D}", rgb(216, 156, 78)),
    ("\u{E895}", rgb(92, 182, 138)),
    ("\u{E771}", rgb(172, 122, 210)),
    ("\u{E8FD}", rgb(206, 154, 88)),
    ("\u{E765}", rgb(108, 158, 214)),
    ("\u{E946}", rgb(138, 146, 160)),
];

/// Fills `r`; `d` is the corner diameter (0 = square corners). Rounded shapes go through GDI+ for smooth edges;
/// a GDI+ graphics per call keeps the order with the GDI text in between and follows the DC's clip.
unsafe fn shape(dc: HDC, r: RECT, color: u32, d: i32) {
    use windows_sys::Win32::Graphics::GdiPlus::*;
    unsafe {
        if r.right <= r.left || r.bottom <= r.top {
            return;
        }
        if d <= 0 {
            let b = CreateSolidBrush(color);
            FillRect(dc, &r, b);
            DeleteObject(b as _);
            return;
        }
        let mut g = null_mut();
        if GdipCreateFromHDC(dc, &mut g) != Ok {
            return;
        }
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        let (x, y, w, h) = (r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
        let d = (d as f32).min(w).min(h);
        let mut path = null_mut();
        GdipCreatePath(FillModeAlternate, &mut path);
        GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(path);
        let mut br = null_mut();
        GdipCreateSolidFill(0xFF00_0000 | (color & 255) << 16 | (color >> 8 & 255) << 8 | (color >> 16 & 255), &mut br);
        GdipFillPath(g, br as *mut GpBrush, path);
        GdipDeleteBrush(br as *mut GpBrush);
        GdipDeletePath(path);
        GdipDeleteGraphics(g);
    }
}

unsafe fn text(dc: HDC, font: isize, s: &str, mut r: RECT, color: u32, flags: u32) {
    unsafe {
        SelectObject(dc, font as _);
        SetBkMode(dc, TRANSPARENT as _);
        SetTextColor(dc, color);
        DrawTextW(dc, wide(s).as_ptr(), -1, &mut r, flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
    }
}

/// Width of one line of `s` in `font` (device px).
unsafe fn text_width(dc: HDC, font: isize, s: &str) -> i32 {
    unsafe {
        SelectObject(dc, font as _);
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        DrawTextW(dc, wide(s).as_ptr(), -1, &mut r, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
        r.right
    }
}

const SIDE: i32 = 264;
const ROW_H: i32 = 56;
const ROWS_TOP: i32 = 96;
const SEARCH_TOP: i32 = 16;
const SEARCH_H: i32 = 36;
const NAV_TOP: i32 = 66;
const NAV_H: i32 = 42;
const COL_MAX: i32 = 800;

/// Left and right edge of the content column (device px): at most `COL_MAX` wide, centred in the space beside the sidebar.
fn col(cw: i32, dpi: i32) -> (i32, i32) {
    let p = |v: i32| v * dpi / 96;
    let avail = cw - p(SIDE);
    let w = (avail - p(64)).min(p(COL_MAX)).max(p(200));
    let l = p(SIDE) + ((avail - w) / 2).max(p(16));
    (l, l + w)
}

/// Left and right end of the volume slider's bar for a client width `cw`.
fn track(cw: i32, dpi: i32) -> (i32, i32) {
    let p = |v: i32| v * dpi / 96;
    let (_, r) = col(cw, dpi);
    (r - p(18 + 220), r - p(18))
}

/// The volume (0..=1) a click or drag at `x` means.
fn slider_value(x: i32, l: i32, r: i32) -> f32 {
    (((x - l) as f32 / (r - l).max(1) as f32).clamp(0.0, 1.0) * 100.0).round() / 100.0
}

/// Desktop pixels <-> device pixels of the arrangement picture.
struct Map {
    s: f32,
    cx: f32,
    cy: f32,
    ox: f32,
    oy: f32,
}

impl Map {
    fn dev(&self, x: i32, y: i32) -> (i32, i32) {
        ((self.ox + (x as f32 - self.cx) * self.s) as i32, (self.oy + (y as f32 - self.cy) * self.s) as i32)
    }
    fn desk(&self, x: i32, y: i32) -> (i32, i32) {
        (((x as f32 - self.ox) / self.s + self.cx) as i32, ((y as f32 - self.oy) / self.s + self.cy) as i32)
    }
}

/// Fits the displays into `bx`, with room around them to drag a display to the other side.
fn arr_map(mons: &[display::Mon], bx: RECT) -> Map {
    let l = mons.iter().map(|m| m.x).min().unwrap_or(0);
    let t = mons.iter().map(|m| m.y).min().unwrap_or(0);
    let r = mons.iter().map(|m| m.x + m.w).max().unwrap_or(1);
    let b = mons.iter().map(|m| m.y + m.h).max().unwrap_or(1);
    let (w, h) = (((r - l) as f32 * 1.8).max(1.0), ((b - t) as f32 * 1.8).max(1.0));
    let s = ((bx.right - bx.left) as f32 / w).min((bx.bottom - bx.top) as f32 / h).max(0.0001);
    Map { s, cx: (l + r) as f32 / 2.0, cy: (t + b) as f32 / 2.0, ox: (bx.left + bx.right) as f32 / 2.0, oy: (bx.top + bx.bottom) as f32 / 2.0 }
}

/// The picture's rectangle on screen (device px), from the page's first arrangement slot.
fn arr_box(a: &App, cw: i32) -> Option<RECT> {
    let p = |v: i32| (v as f64 * (a.dpi as f64 / 96.0)) as i32;
    let i = a.pages.get(a.page)?.rows.iter().position(|r| matches!(r, Row::Arrange(0)))?;
    let (cl, cr) = col(cw, a.dpi);
    let top = p(ROWS_TOP + ROW_H * i as i32 - a.scroll);
    Some(RECT { left: cl + p(16), top: top + p(10), right: cr - p(16), bottom: top + p(ROW_H * 4) - p(10) })
}

/// The most the rows of `rows` rows can be scrolled in a client area `ch` px high (logical px).
fn max_scroll(rows: usize, ch: i32) -> i32 {
    (ROWS_TOP + ROW_H * rows as i32 + 24 - ch).max(0)
}

/// Paints the title bar and border in the style's colours (Windows 11; older Windows ignores the calls and keeps its own).
unsafe fn frame(hwnd: HWND) {
    let t = theme();
    let set = |attr: u32, v: u32| unsafe { windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(hwnd, attr, &v as *const u32 as _, 4) };
    set(20, !winrust_common::style::light() as u32); // dark caption buttons, except on the light style
    set(35, t.side); // caption colour: one surface with the sidebar
    set(36, t.fg); // caption text
    set(34, t.sep); // border
    set(33, if t.square { 1 } else { 2 }); // corners: square / round
}

/// (Re)creates the fonts when the style's face (Segoe UI Variable / Consolas) differs from the one in use.
/// 0 body, 1 page title, 2 icons, 3 small text, 4 section headers, 5 small icons.
fn refresh_fonts() {
    let mono = winrust_common::style::style().mono();
    APP.with_borrow_mut(|a| {
        if a.fonts[0] != 0 && a.mono == mono {
            return;
        }
        let font = |h: f32, w: i32, face: &str| unsafe { CreateFontW(-((h * a.dpi as f32 / 96.0).round() as i32), 0, 0, 0, w, 0, 0, 0, 1, 0, 0, 5, 0, wide(face).as_ptr()) as isize };
        let (face, icons) = (winrust_common::style::ui_face(), winrust_common::style::icon_face());
        let new = [font(14.5, 400, face), font(28.0, 600, face), font(16.0, 400, icons), font(12.0, 400, face), font(12.5, 600, face), font(13.0, 400, icons)];
        for f in a.fonts.into_iter().filter(|&f| f != 0) {
            unsafe { DeleteObject(f as _) };
        }
        (a.fonts, a.mono) = (new, mono);
    });
}

unsafe fn paint(hwnd: HWND) {
    unsafe {
        refresh_fonts();
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rc);
        let (cw, ch) = (rc.right, rc.bottom);
        let (mem, bmp) = (CreateCompatibleDC(dc), CreateCompatibleBitmap(dc, cw, ch));
        let old = SelectObject(mem, bmp);
        let t = theme();
        APP.with_borrow(|a| {
            let p = |v: i32| (v as f64 * (a.dpi as f64 / 96.0)) as i32;
            let rd = |v: i32| if t.square { 0 } else { p(v) };
            let inset = |r: RECT, n: i32| RECT { left: r.left + n, top: r.top + n, right: r.right - n, bottom: r.bottom - n };
            let [body, title, icon, small, section, icon_s] = a.fonts;
            // a switch at the right end of `inner`: None is drawn disabled
            let switch = |inner: RECT, r: RECT, on: Option<bool>| {
                let (w, h) = (p(42), p(24));
                let (l, tp) = (inner.right - w, r.top + (r.bottom - r.top - h) / 2);
                let lit = on == Some(true);
                let track = if lit { t.accent } else if on.is_none() { mix(t.card, t.off, 0.5) } else { t.off };
                shape(mem, RECT { left: l, top: tp, right: l + w, bottom: tp + h }, track, rd(h));
                let k = h - p(4);
                let kx = if lit { l + w - k - p(2) } else { l + p(2) };
                shape(mem, RECT { left: kx, top: tp + p(2), right: kx + k, bottom: tp + p(2) + k }, if on.is_none() { mix(t.fg, t.card, 0.5) } else { rgb(255, 255, 255) }, rd(k));
            };
            shape(mem, rc, t.bg, 0);
            // sidebar: soft surface with search box and pastel icon navigation
            winrust_common::style::backdrop(mem, RECT { left: p(SIDE), ..rc }, a.dpi as f32 / 96.0);
            shape(mem, RECT { left: 0, top: 0, right: p(SIDE), bottom: ch }, t.side, 0);
            shape(mem, RECT { left: p(SIDE), top: 0, right: p(SIDE) + 1, bottom: ch }, t.border, 0);

            // Search box in sidebar
            let sr = RECT { left: p(14), top: p(SEARCH_TOP), right: p(SIDE - 14), bottom: p(SEARCH_TOP + SEARCH_H) };
            shape(mem, sr, if a.search_focus { t.accent } else if a.search_hover { mix(t.border, t.accent, 0.45) } else { t.border }, rd(36));
            shape(mem, inset(sr, 1), t.card, rd(34));
            text(mem, icon_s, "\u{E721}", RECT { left: sr.left + p(10), right: sr.left + p(30), ..sr }, if a.search_focus { t.accent } else { t.dim }, DT_CENTER);
            let mut caret_x = sr.left + p(32);
            if a.query.is_empty() {
                let ph = if a.page == APPS_PAGE {
                    t!("Фильтр программ…", "Filter apps…", ja: "アプリを絞り込み…", pt: "Filtrar apps…", zh: "筛选已安装应用…")
                } else {
                    t!("Поиск параметров (Ctrl+F)…", "Search settings (Ctrl+F)…", ja: "設定を検索 (Ctrl+F)…", pt: "Buscar ajustes (Ctrl+F)…", zh: "搜索设置 (Ctrl+F)…")
                };
                text(mem, small, ph, RECT { left: sr.left + p(32), right: sr.right - p(10), ..sr }, t.dim, DT_LEFT);
            } else {
                text(mem, small, &a.query, RECT { left: sr.left + p(32), right: sr.right - p(28), ..sr }, t.fg, DT_LEFT);
                let of = SelectObject(mem, small as HGDIOBJ);
                let mut tr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                DrawTextW(mem, wide(&a.query).as_ptr(), -1, &mut tr, DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT);
                SelectObject(mem, of);
                caret_x = (sr.left + p(32) + tr.right - tr.left + p(1)).min(sr.right - p(30));
                text(mem, icon_s, "\u{E711}", RECT { left: sr.right - p(26), right: sr.right - p(6), ..sr }, t.dim, DT_CENTER);
            }
            if a.search_focus {
                let cy0 = sr.top + p(8);
                let cy1 = sr.bottom - p(8);
                if a.caret_on {
                    shape(mem, RECT { left: caret_x, top: cy0, right: caret_x + p(2).max(2), bottom: cy1 }, t.accent, 0);
                }
                SetCaretPos(caret_x, cy0);
            }

            let global_search = !a.query.trim().is_empty() && a.page != APPS_PAGE;
            let light = winrust_common::style::light();
            for (i, pg) in a.pages.iter().enumerate() {
                let r = RECT { left: p(14), top: p(NAV_TOP + NAV_H * i as i32), right: p(SIDE - 14), bottom: p(NAV_TOP + NAV_H * (i as i32 + 1) - 4) };
                let sel = !global_search && i == a.page;
                if sel {
                    if light && !t.square {
                        shape(mem, RECT { top: r.top + p(1), bottom: r.bottom + p(2), ..r }, mix(t.side, t.dim, 0.14), rd(24));
                    }
                    shape(mem, r, t.border, rd(22));
                    shape(mem, inset(r, 1), t.sel, rd(20));
                    shape(mem, RECT { left: r.left + p(4), top: r.top + p(10), right: r.left + p(7), bottom: r.bottom - p(10) }, t.accent, rd(4));
                } else if a.side_hover == Some(i) {
                    shape(mem, r, mix(t.side, t.fg, 0.05), rd(22));
                }
                let (glyph, tile) = ICONS.get(i).copied().unwrap_or(("", t.dim));
                let s = p(28);
                let tr = RECT { left: r.left + p(12), top: (r.top + r.bottom - s) / 2, right: r.left + p(12) + s, bottom: (r.top + r.bottom + s) / 2 };
                if t.square {
                    text(mem, icon_s, glyph, tr, if sel { t.accent } else { t.dim }, DT_CENTER);
                } else {
                    let ink = if light { mix(tile, rgb(24, 28, 34), 0.14) } else { tile };
                    let bg_t = mix(if sel { t.sel } else { t.side }, ink, if light { 0.15 } else { 0.20 });
                    shape(mem, tr, bg_t, p(16));
                    text(mem, icon_s, glyph, tr, ink, DT_CENTER);
                }
                text(mem, body, &pg.title, RECT { left: tr.right + p(12), right: r.right - p(8), ..r }, if sel { t.fg } else { mix(t.dim, t.fg, 0.55) }, DT_LEFT);
            }
            let Some(pg) = a.pages.get(a.page) else { return };
            let (cl, cr) = col(cw, a.dpi);
            let search_rows: Vec<Row>;
            let (page_title_str, page_sub_str, active_rows): (&str, &str, &[Row]) = if global_search {
                let q = a.query.trim().to_lowercase();
                let mut found = Vec::new();
                for (pi, page_ref) in a.pages.iter().enumerate() {
                    let title_hit = page_ref.title.to_lowercase().contains(&q);
                    let mut hits = Vec::new();
                    for rw in &page_ref.rows {
                        let lbl = match rw {
                            Row::Toggle { label, .. } | Row::Info(label, _) | Row::Cycle(label, _, _) | Row::Slider(label, _) | Row::Item(label, _, _) | Row::Switch(label, _, _) => Some(label.as_str()),
                            Row::Adapter(ad, _) => Some(ad.name.as_str()),
                            Row::Wifi(nw, _) => Some(nw.ssid.as_str()),
                            Row::Menu(e) => Some(e.name.as_str()),
                            Row::Hotkey(act) => Some(hk_label(*act)),
                            _ => None,
                        };
                        if let Some(l) = lbl {
                            if title_hit || l.to_lowercase().contains(&q) {
                                hits.push(Row::Item(l.to_string(), page_ref.title.clone(), Cmd::Jump(pi)));
                            }
                        }
                    }
                    if !hits.is_empty() {
                        found.push(Row::Header(page_ref.title.clone()));
                        found.extend(hits.into_iter().take(6));
                    }
                }
                if found.is_empty() {
                    found.push(Row::Header(t!("Ничего не найдено", "No matching settings", ja: "一致する設定はありません", pt: "Nenhum ajuste encontrado", zh: "未找到匹配的设置项").into()));
                }
                search_rows = found;
                (
                    t!("Результаты поиска", "Search results", ja: "検索結果", pt: "Resultados da busca", zh: "搜索结果"),
                    t!("Нажмите на пункт, чтобы перейти в нужный раздел (Esc — очистить)", "Click any item to jump to its page (Esc clears search)", ja: "クリックで該当ページへ移動します (Esc でクリア)", pt: "Clique em um item para ir à página (Esc limpa)", zh: "点击任意项跳转到对应页面（按 Esc 清除搜索）"),
                    &search_rows,
                )
            } else {
                (pg.title.as_str(), page_subtitle(a.page), &pg.rows)
            };
            text(mem, title, page_title_str, RECT { left: cl + p(4), top: p(16), right: cr, bottom: p(56) }, t.fg, DT_LEFT);
            text(mem, small, page_sub_str, RECT { left: cl + p(4), top: p(56), right: cr, bottom: p(78) }, t.dim, DT_LEFT);
            // rows scroll under the title: nothing is drawn above their top edge
            let saved = SaveDC(mem);
            IntersectClipRect(mem, p(SIDE) + 1, p(ROWS_TOP - 8), cw, ch);
            let ch_log = ch * 96 / a.dpi.max(1);
            let max_s = max_scroll(active_rows.len(), ch_log);
            let scroll = a.scroll.min(max_s);
            let n = active_rows.len();
            let is_head = |i: usize| matches!(active_rows.get(i), Some(Row::Header(_)));

            // Paint one soft bordered rounded card per contiguous group of non-header rows
            let mut gi = 0;
            while gi < n {
                if is_head(gi) {
                    gi += 1;
                    continue;
                }
                let start = gi;
                while gi < n && !is_head(gi) {
                    gi += 1;
                }
                let gr = RECT { left: cl, top: p(ROWS_TOP + ROW_H * start as i32 - scroll), right: cr, bottom: p(ROWS_TOP + ROW_H * gi as i32 - scroll) };
                if gr.bottom >= 0 && gr.top <= ch {
                    let rad = rd(14) * 2;
                    if light && !t.square {
                        shape(mem, RECT { top: gr.top + p(2), bottom: gr.bottom + p(3), ..gr }, mix(t.bg, t.dim, 0.12), rad + p(2));
                    }
                    shape(mem, gr, t.border, rad);
                    shape(mem, inset(gr, 1), t.card, (rad - 2).max(0));
                }
            }

            for (i, row) in active_rows.iter().enumerate() {
                let y = p(ROWS_TOP + ROW_H * i as i32 - scroll);
                let r = RECT { left: cl, top: y, right: cr, bottom: y + p(ROW_H) };
                if r.bottom < 0 || r.top > ch {
                    continue;
                }
                if let Row::Header(s) = row {
                    text(mem, section, s, RECT { left: cl + p(8), top: r.bottom - p(30), right: cr, bottom: r.bottom - p(8) }, t.dim, DT_LEFT);
                    continue;
                }
                let first = i == 0 || is_head(i - 1);
                if !first {
                    shape(mem, RECT { left: r.left + p(18), top: r.top, right: r.right - p(18), bottom: r.top + 1 }, t.sep, 0);
                }
                if a.hover == Some(i) {
                    shape(mem, inset(r, p(5)), t.hover, rd(10) * 2);
                }
                let inner = RECT { left: r.left + p(18), right: r.right - p(18), ..r };
                match row {
                    Row::Header(_) => {}
                    Row::Drive(letter, free, total) => {
                        let used = total.saturating_sub(*free);
                        let frac = if *total > 0 { (used as f64 / *total as f64).clamp(0.0, 1.0) as f32 } else { 0.0 };
                        let pct = (frac * 100.0).round() as u32;
                        let bar_c = if frac > 0.90 { winrust_common::style::BAD } else if frac > 0.75 { winrust_common::style::WARN } else { t.accent };
                        let label = tf!("Диск {}:", "Drive {}:", ja: "ドライブ {}:", pt: "Unidade {}:", zh: "驱动器 {}:", letter);
                        let detail = tf!("{} свободно из {} ({}% занято)", "{} free of {} ({}% used)", ja: "{} 空き / {} ({}% 使用)", pt: "{} livres de {} ({}% usado)", zh: "{} 可用，共 {}（已用 {}%）", power::size(*free), power::size(*total), pct);
                        text(mem, body, &label, RECT { left: inner.left, top: r.top + p(8), right: inner.left + p(140), bottom: r.top + p(30) }, t.fg, DT_LEFT);
                        text(mem, small, &detail, RECT { left: inner.left + p(130), top: r.top + p(8), right: inner.right, bottom: r.top + p(30) }, t.dim, DT_RIGHT);
                        let bh = p(6);
                        let by = r.bottom - p(16);
                        shape(mem, RECT { left: inner.left, top: by, right: inner.right, bottom: by + bh }, t.off, rd(bh));
                        let fw = ((inner.right - inner.left) as f32 * frac) as i32;
                        if fw > 0 {
                            shape(mem, RECT { left: inner.left, top: by, right: inner.left + fw.max(bh), bottom: by + bh }, bar_c, rd(bh));
                        }
                    }
                    Row::Menu(e) => {
                        text(mem, body, &e.name, RECT { right: inner.right - p(60), ..inner }, t.fg, DT_LEFT);
                        switch(inner, r, Some(e.on));
                    }
                    Row::Toggle { label, key, name, on_when, default } => {
                        text(mem, body, label, inner, t.fg, DT_LEFT);
                        switch(inner, r, Some(is_on(sys::dword(HKEY_CURRENT_USER, key, name), *on_when, *default)));
                    }
                    Row::Switch(label, value, _) => {
                        let v = value();
                        text(mem, body, label, inner, if v.is_some() { t.fg } else { t.dim }, DT_LEFT);
                        switch(inner, r, v);
                    }
                    Row::Info(label, value) => {
                        // the label keeps what it needs (up to half the row), the value gets the rest
                        let lw = text_width(mem, body, label).min((inner.right - inner.left) / 2);
                        text(mem, body, label, RECT { right: inner.left + lw, ..inner }, t.fg, DT_LEFT);
                        text(mem, body, value, RECT { left: inner.left + lw + p(16), ..inner }, t.dim, DT_RIGHT);
                    }
                    Row::Cycle(label, value, op) => {
                        text(mem, body, label, inner, if matches!(op, Op::Hidden) { t.accent } else { t.fg }, DT_LEFT);
                        let chev = !matches!(op, Op::Nop | Op::Hidden) && (listed(*op) || !matches!(op, Op::Topology));
                        let vr = RECT { right: inner.right - if chev { p(22) } else { 0 }, ..inner };
                        let open = a.pick.as_ref().is_some_and(|pk| pk.row == i);
                        text(mem, body, &value(), vr, if open { t.accent } else { t.dim }, DT_RIGHT);
                        if chev {
                            // a list opens (chevron down, up while open); other rows act on a click
                            let g = if !listed(*op) { "\u{E76C}" } else if open { "\u{E70E}" } else { "\u{E70D}" };
                            text(mem, icon_s, g, inner, if open { t.accent } else { t.dim }, DT_RIGHT);
                        }
                    }
                    Row::Adapter(ad, open) => {
                        let lit = ad.up && ad.internet != Some(false);
                        let glyph = if ad.wifi { "\u{E701}" } else { "\u{E839}" };
                        text(mem, icon, glyph, RECT { right: inner.left + p(22), ..inner }, if lit { t.accent } else { t.dim }, DT_CENTER);
                        let tl = inner.left + p(34);
                        let st = ad.status();
                        let sw = text_width(mem, small, &st);
                        let right = inner.right - p(22) - sw - p(18);
                        text(mem, body, &ad.name, RECT { left: tl, top: r.top + p(7), right, bottom: r.top + p(29) }, t.fg, DT_LEFT);
                        text(mem, small, &ad.summary(), RECT { left: tl, top: r.top + p(27), right, bottom: r.bottom - p(7) }, t.dim, DT_LEFT);
                        let sr = RECT { right: inner.right - p(22), ..inner };
                        text(mem, small, &st, sr, t.dim, DT_RIGHT);
                        let dot = p(7);
                        let (dx, cy) = (sr.right - sw - p(8) - dot, (r.top + r.bottom) / 2);
                        let dc = match (ad.up, ad.internet) {
                            (false, _) => t.off,
                            (_, Some(true)) => winrust_common::style::GOOD,
                            (_, Some(false)) => winrust_common::style::WARN,
                            _ => t.accent,
                        };
                        shape(mem, RECT { left: dx, top: cy - dot / 2, right: dx + dot, bottom: cy - dot / 2 + dot }, dc, rd(dot));
                        text(mem, icon_s, if *open { "\u{E70D}" } else { "\u{E76C}" }, inner, t.dim, DT_RIGHT);
                    }
                    Row::Wifi(nw, note) => {
                        let busy = a.connecting.as_ref().is_some_and(|c| c.0 == nw.ssid);
                        // signal: four rising bars, the lit ones in the text colour (accent when connected)
                        let (bw, gap, bh) = (p(3), p(2), p(14));
                        let (bx, by) = (inner.left + p(2), (r.top + r.bottom + bh) / 2);
                        for k in 0..4 {
                            let h = bh * (k + 1) / 4;
                            let lit = (k as u32) < bars(nw.quality);
                            let c = if !lit { t.off } else if nw.connected { t.accent } else { t.fg };
                            let x = bx + k * (bw + gap);
                            shape(mem, RECT { left: x, top: by - h, right: x + bw, bottom: by }, c, rd(2));
                        }
                        let tl = inner.left + p(34);
                        text(mem, body, &nw.ssid, RECT { left: tl, top: r.top + p(7), right: inner.right - p(52), bottom: r.top + p(29) }, t.fg, DT_LEFT);
                        let sub = if busy { t!("Подключение…", "Connecting…", ja: "接続中…", pt: "Conectando…", zh: "正在连接…").into() } else { note.clone() };
                        text(mem, small, &sub, RECT { left: tl, top: r.top + p(27), right: inner.right - p(52), bottom: r.bottom - p(7) }, if busy || nw.connected { t.accent } else { t.dim }, DT_LEFT);
                        if nw.connected {
                            text(mem, icon_s, "\u{E73E}", inner, t.accent, DT_RIGHT);
                        } else if nw.sec.is_none_or(|s| s.needs_key()) && nw.profile.is_none() {
                            text(mem, icon_s, "\u{E72E}", inner, t.dim, DT_RIGHT);
                        }
                    }
                    Row::Item(label, value, cmd) => {
                        let armed = a.armed.as_deref() == Some(label.as_str());
                        let lw = text_width(mem, body, label).min((inner.right - inner.left) * 3 / 5);
                        text(mem, body, label, RECT { right: inner.left + lw, ..inner }, if armed { winrust_common::style::BAD } else { t.fg }, DT_LEFT);
                        let value = if armed { t!("Нажмите ещё раз", "Click again", ja: "もう一度クリック", pt: "Clique de novo", zh: "再次点击").to_string() } else { value.clone() };
                        let ink = if armed { winrust_common::style::BAD } else if matches!(cmd, Cmd::Vpn(v) if v.on) || value == t!("Подключено", "Connected", ja: "接続済み", pt: "Conectado", zh: "已连接") { t.accent } else { t.dim };
                        text(mem, body, &value, RECT { left: inner.left + lw + p(16), right: inner.right - p(22), ..inner }, ink, DT_RIGHT);
                        text(mem, icon_s, "\u{E76C}", inner, t.dim, DT_RIGHT);
                    }
                    Row::Arrange(k) => {
                        // the whole picture is drawn in every slot, clipped to it: scrolling shows the right part of it
                        let top = r.top - p(ROW_H * *k as i32);
                        let bx = RECT { left: r.left + p(16), top: top + p(10), right: r.right - p(16), bottom: top + p(ROW_H * 4) - p(10) };
                        let sv = SaveDC(mem);
                        IntersectClipRect(mem, r.left, r.top, r.right, r.bottom);
                        shape(mem, RECT { left: r.left, top, right: r.right, bottom: top + p(ROW_H * 4) }, t.card, 0);
                        let map = arr_map(&a.layout, bx);
                        let sel = display::selected_index();
                        for (j, m) in a.layout.iter().enumerate() {
                            let (x, y) = match &a.arr {
                                Some(d) if d.idx == j => d.cur,
                                _ => (m.x, m.y),
                            };
                            let (x0, y0) = map.dev(x, y);
                            let (x1, y1) = map.dev(x + m.w, y + m.h);
                            let mr = RECT { left: x0, top: y0, right: x1, bottom: y1 };
                            let dragging = a.arr.as_ref().is_some_and(|d| d.idx == j);
                            shape(mem, mr, if j == sel { t.accent } else { t.off }, rd(6));
                            shape(mem, inset(mr, p(2)), if j == sel { mix(t.accent, t.bg, if dragging { 0.0 } else { 0.25 }) } else { mix(t.card, t.fg, 0.1) }, rd(5));
                            text(mem, title, &(j + 1).to_string(), mr, if j == sel { rgb(255, 255, 255) } else { t.fg }, DT_CENTER);
                            if m.primary {
                                shape(mem, RECT { left: x0 + (x1 - x0) / 2 - p(14), top: y1 - p(10), right: x0 + (x1 - x0) / 2 + p(14), bottom: y1 - p(6) }, if j == sel { rgb(255, 255, 255) } else { t.dim }, rd(4));
                            }
                        }
                        RestoreDC(mem, sv);
                    }
                    Row::Slider(label, src) => {
                        text(mem, body, label, inner, t.fg, DT_LEFT);
                        let (l, rt) = track(cw, a.dpi);
                        let v = audio::volume(*src);
                        let (cy, h) = ((r.top + r.bottom) / 2, p(4));
                        shape(mem, RECT { left: l, top: cy - h / 2, right: rt, bottom: cy + h / 2 }, t.off, rd(h));
                        let x = l + ((rt - l) as f32 * v.unwrap_or(0.0)) as i32;
                        shape(mem, RECT { left: l, top: cy - h / 2, right: x, bottom: cy + h / 2 }, t.accent, rd(h));
                        if v.is_some() {
                            shape(mem, RECT { left: x - p(11), top: cy - p(11), right: x + p(11), bottom: cy + p(11) }, t.sep, rd(22));
                            shape(mem, RECT { left: x - p(10), top: cy - p(10), right: x + p(10), bottom: cy + p(10) }, rgb(255, 255, 255), rd(20));
                        }
                        let pct = v.map_or("—".into(), |v| format!("{}%", (v * 100.0).round() as u32));
                        text(mem, body, &pct, RECT { right: l - p(16), ..inner }, t.dim, DT_RIGHT);
                    }
                    Row::Hotkey(act) => {
                        let b = winrust_common::hotkeys::get(*act);
                        let is_rec = a.recording_hk == Some(*act);
                        let custom = winrust_common::hotkeys::customizable(*act);
                        let key_str = if is_rec {
                            t!("Нажмите клавиши…", "Press shortcut…", ja: "キーを押してください…", pt: "Pressione as teclas…", zh: "请按下快捷键…").to_string()
                        } else {
                            winrust_common::hotkeys::format_binding(*act, b)
                        };
                        let sw_w = p(42);
                        let pill_pad = p(22);
                        let kw = (text_width(mem, small, &key_str) + pill_pad).max(p(64)).min(p(200));
                        let pill_r = inner.right - sw_w - p(14);
                        let pill_l = pill_r - kw;
                        let pill = RECT { left: pill_l, top: r.top + p(13), right: pill_r, bottom: r.bottom - p(13) };
                        text(mem, body, hk_label(*act), RECT { right: pill.left - p(12), ..inner }, if b.enabled || is_rec { t.fg } else { t.dim }, DT_LEFT);
                        let pill_bg = if is_rec {
                            t.accent
                        } else if custom {
                            mix(t.card, t.fg, if winrust_common::style::light() { 0.06 } else { 0.09 })
                        } else {
                            mix(t.card, t.fg, 0.03)
                        };
                        let pill_border = if is_rec { t.accent } else { t.border };
                        shape(mem, pill, pill_border, rd(14));
                        shape(mem, inset(pill, 1), pill_bg, rd(12));
                        let pill_ink = if is_rec {
                            winrust_common::style::on_accent()
                        } else if b.enabled {
                            t.fg
                        } else {
                            t.dim
                        };
                        text(mem, small, &key_str, pill, pill_ink, DT_CENTER);
                        switch(inner, r, Some(b.enabled));
                    }
                }
            }
            RestoreDC(mem, saved);
            // Thin soft floating scrollbar thumb
            if max_s > 0 {
                let vh = (ch - p(ROWS_TOP)).max(1);
                let total = (ch_log + max_s).max(1);
                let th = (vh * ch_log / total).max(p(32));
                let ty = p(ROWS_TOP) + (vh - th) * scroll / max_s;
                shape(mem, RECT { left: cw - p(12), top: ty, right: cw - p(7), bottom: ty + th }, mix(t.bg, t.dim, 0.5), rd(6));
            }
            // the floating bar at the bottom: a display change to confirm, a prompt, or a Wi-Fi message
            let (r, e) = bar(cw, ch, a.dpi);
            let rad = rd(14) * 2;
            if a.pending > 0 {
                shape(mem, r, t.accent, rad);
                let msg = tf!("Оставить этот режим? Enter: оставить, Esc или {} с: вернуть", "Keep this mode? Enter keeps it, Esc or {} s goes back", ja: "このモードを維持しますか? Enter で維持、Esc または {} 秒後に元に戻ります", pt: "Manter este modo? Enter mantém, Esc ou {} s volta ao anterior", zh: "保留此模式？按 Enter 保留，按 Esc 或 {} s 后还原", a.pending);
                text(mem, body, &msg, RECT { left: r.left + p(18), right: r.right - p(18), ..r }, rgb(255, 255, 255), DT_LEFT);
            } else if let Some(pr) = &a.prompt {
                shape(mem, r, t.sep, rad);
                shape(mem, inset(r, 1), t.card, rad);
                shape(mem, inset(e, -p(2)), t.accent, rd(8) * 2);
                shape(mem, e, t.bg, rd(6) * 2);
                let ask = match pr {
                    Prompt::HotName => t!("Имя сети точки доступа (до 32 байт)", "Hotspot network name (up to 32 bytes)", ja: "ホットスポットのネットワーク名 (32 バイトまで)", pt: "Nome da rede do hotspot (até 32 bytes)", zh: "热点网络名称（最多 32 字节）").into(),
                    Prompt::HotPass => t!("Новый пароль точки доступа (8–63 символа, латиница)", "New hotspot password (8–63 ASCII characters)", ja: "ホットスポットの新しいパスワード (ASCII 8 ～ 63 文字)", pt: "Nova senha do hotspot (8–63 caracteres ASCII)", zh: "新的热点密码（8–63 个 ASCII 字符）").into(),
                    Prompt::Ssid => t!("Имя скрытой сети", "Hidden network name", ja: "非表示のネットワーク名", pt: "Nome da rede oculta", zh: "隐藏网络名称").into(),
                    Prompt::Proxy(false) => t!("Прокси: адрес:порт (пусто: убрать)", "Proxy: host:port (empty: remove)", ja: "プロキシ: ホスト:ポート (空欄で削除)", pt: "Proxy: host:porta (vazio: remover)", zh: "代理：主机:端口（留空：移除）").into(),
                    Prompt::Proxy(true) => t!("Адрес скрипта PAC (пусто: убрать)", "PAC script address (empty: remove)", ja: "PAC スクリプトのアドレス (空欄で削除)", pt: "Endereço do script PAC (vazio: remover)", zh: "PAC 脚本地址（留空：移除）").into(),
                    Prompt::EapUser(n) => tf!("Имя пользователя для «{}» (домен\\имя)", "User name for \"{}\" (domain\\name)", ja: "「{}」のユーザー名 (ドメイン\\名前)", pt: "Nome de usuário para \"{}\" (domínio\\nome)", zh: "“{}”的用户名（域\\用户名）", n.ssid),
                    Prompt::EapPass(n, _) => tf!("Пароль «{}»", "Password for \"{}\"", ja: "「{}」のパスワード", pt: "Senha de \"{}\"", zh: "“{}”的密码", n.ssid),
                    Prompt::Key(n, true) => tf!("Пароль «{}» (пусто: открытая)", "Password for \"{}\" (empty: open)", ja: "「{}」のパスワード (空欄: オープン)", pt: "Senha de \"{}\" (vazio: aberta)", zh: "“{}”的密码（留空：开放网络）", n.ssid),
                    Prompt::Key(n, false) => tf!("Пароль «{}»", "Password for \"{}\"", ja: "「{}」のパスワード", pt: "Senha de \"{}\"", zh: "“{}”的密码", n.ssid),
                };
                let label = a.msg.clone().unwrap_or(ask);
                text(mem, body, &label, RECT { left: r.left + p(18), right: e.left - p(14), ..r }, if a.msg.is_some() { winrust_common::style::BAD } else { t.fg }, DT_LEFT);
            } else if let Some(m) = &a.msg {
                shape(mem, r, t.sep, rad);
                shape(mem, inset(r, 1), t.card, rad);
                let dot = p(8);
                let cy = (r.top + r.bottom) / 2;
                shape(mem, RECT { left: r.left + p(18), top: cy - dot / 2, right: r.left + p(18) + dot, bottom: cy + dot / 2 }, if a.connecting.is_some() { t.accent } else { t.dim }, rd(dot));
                text(mem, body, m, RECT { left: r.left + p(36), right: r.right - p(18), ..r }, t.fg, DT_LEFT);
            }
            // the open drop-down list: unfolds away from its row, items fade in, the current value has a check mark
            if let (Some((pr, n, down)), Some(pk)) = (pick_geom(a, cw, ch), a.pick.as_ref()) {
                let k = (pk.t0.elapsed().as_secs_f32() / 0.18).min(1.0);
                let k = k * k * (3.0 - 2.0 * k);
                let hh = ((pr.bottom - pr.top) as f32 * (0.35 + 0.65 * k)) as i32;
                let r = if down { RECT { bottom: pr.top + hh, ..pr } } else { RECT { top: pr.bottom - hh, ..pr } };
                let rad = rd(12) * 2;
                let light = winrust_common::style::light();
                shape(mem, RECT { left: r.left - p(2), top: r.top + p(4), right: r.right + p(2), bottom: r.bottom + p(10) }, mix(t.bg, 0, if light { 0.08 } else { 0.35 }), rad + p(8));
                shape(mem, r, t.sep, rad);
                shape(mem, inset(r, 1), t.card, rad);
                let saved = SaveDC(mem);
                IntersectClipRect(mem, r.left, r.top + p(2), r.right, r.bottom - p(2));
                let off = if down { 0 } else { r.top - pr.top }; // unfolding upward: the items ride with the top edge
                for j in 0..n {
                    let idx = pk.top + j;
                    let ir = RECT { left: pr.left + p(6), top: pr.top + off + p(6 + PICK_ROW * j as i32), right: pr.right - p(6), bottom: pr.top + off + p(6 + PICK_ROW * (j as i32 + 1)) };
                    let ink = |c: u32| mix(t.card, c, k);
                    if pk.hover == Some(idx) {
                        shape(mem, ir, ink(t.hover), rd(8) * 2);
                    }
                    let sel = pk.cur == Some(idx);
                    text(mem, body, &pk.items[idx], RECT { left: ir.left + p(12), right: ir.right - p(36), ..ir }, ink(if sel { t.accent } else { t.fg }), DT_LEFT);
                    if sel {
                        text(mem, icon_s, "\u{E73E}", RECT { right: ir.right - p(12), ..ir }, ink(t.accent), DT_RIGHT);
                    }
                }
                // a thin scroll thumb when not everything fits
                let total = pk.items.len();
                if total > n {
                    let (th, tt) = (r.bottom - r.top - p(16), r.top + p(8));
                    let (a0, a1) = (tt + th * pk.top as i32 / total as i32, tt + th * (pk.top + n) as i32 / total as i32);
                    shape(mem, RECT { left: r.right - p(6), top: a0, right: r.right - p(3), bottom: a1 }, mix(t.card, t.dim, 0.6 * k), rd(3) * 2);
                }
                RestoreDC(mem, saved);
            }
        });
        BitBlt(dc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteObject(bmp as _);
        DeleteDC(mem);
        EndPaint(hwnd, &ps);
    }
}

enum Act {
    Menu(String, bool),
    Page(usize),
    SearchBox,
    SearchClear,
    Flip(&'static str, &'static str, u32),
    Do(Op),
    Pick(Op, usize), // open the list of values of the row at this index
    Volume(f32, audio::Src),
    Cmd(Cmd),
    Arr(i32, i32),
    Wifi(wifi::Net),
    Adapter(String),
    HotkeyRebind(winrust_common::hotkeys::HkAction),
    HotkeyToggle(winrust_common::hotkeys::HkAction),
}

fn global_search_rows(a: &App) -> Vec<Row> {
    let q = a.query.trim().to_lowercase();
    let mut found = Vec::new();
    for (pi, page_ref) in a.pages.iter().enumerate() {
        let title_hit = page_ref.title.to_lowercase().contains(&q);
        let mut hits = Vec::new();
        for rw in &page_ref.rows {
            let lbl = match rw {
                Row::Toggle { label, .. } | Row::Info(label, _) | Row::Cycle(label, _, _) | Row::Slider(label, _) | Row::Item(label, _, _) | Row::Switch(label, _, _) => Some(label.as_str()),
                Row::Adapter(ad, _) => Some(ad.name.as_str()),
                Row::Wifi(nw, _) => Some(nw.ssid.as_str()),
                Row::Menu(e) => Some(e.name.as_str()),
                Row::Hotkey(act) => Some(hk_label(*act)),
                _ => None,
            };
            if let Some(l) = lbl {
                if title_hit || l.to_lowercase().contains(&q) {
                    hits.push(Row::Item(l.to_string(), page_ref.title.clone(), Cmd::Jump(pi)));
                }
            }
        }
        if !hits.is_empty() {
            found.push(Row::Header(page_ref.title.clone()));
            found.extend(hits.into_iter().take(6));
        }
    }
    found
}

/// The row under client y (device px), None above the rows or past the last one.
fn row_at_scrolled(a: &App, y: i32) -> Option<usize> {
    let p = |v: i32| (v as f64 * (a.dpi as f64 / 96.0)) as i32;
    if y < p(ROWS_TOP - 8) {
        return None;
    }
    let len = if !a.query.trim().is_empty() && a.page != APPS_PAGE {
        global_search_rows(a).len()
    } else {
        a.pages.get(a.page)?.rows.len()
    };
    row_at(y + p(a.scroll), p(ROWS_TOP), p(ROW_H), len)
}

fn click(x: i32, y: i32, cw: i32) -> Option<Act> {
    APP.with_borrow(|a| {
        let p = |v: i32| (v as f64 * (a.dpi as f64 / 96.0)) as i32;
        if x < p(SIDE) {
            let sr = RECT { left: p(14), top: p(SEARCH_TOP), right: p(SIDE - 14), bottom: p(SEARCH_TOP + SEARCH_H) };
            if x >= sr.left && x < sr.right && y >= sr.top && y < sr.bottom {
                if !a.query.is_empty() && x >= sr.right - p(28) {
                    return Some(Act::SearchClear);
                }
                return Some(Act::SearchBox);
            }
            return row_at(y, p(NAV_TOP), p(NAV_H), a.pages.len()).map(Act::Page);
        }
        if !a.query.trim().is_empty() && a.page != APPS_PAGE {
            let rows = global_search_rows(a);
            return match rows.get(row_at_scrolled(a, y)?)? {
                Row::Item(_, _, cmd) => Some(Act::Cmd(cmd.clone())),
                _ => None,
            };
        }
        let rows = &a.pages.get(a.page)?.rows;
        match rows.get(row_at_scrolled(a, y)?)? {
            Row::Cycle(_, _, op) if listed(*op) => Some(Act::Pick(*op, row_at_scrolled(a, y)?)),
            Row::Cycle(_, _, op) => Some(Act::Do(*op)),
            Row::Slider(_, src) => {
                let (l, r) = track(cw, a.dpi);
                (x >= l - p(12) && x <= r + p(12)).then(|| Act::Volume(slider_value(x, l, r), *src))
            }
            Row::Item(_, _, cmd) => Some(Act::Cmd(cmd.clone())),
            Row::Arrange(_) => Some(Act::Arr(x, y)),
            Row::Toggle { key, name, on_when, default, .. } => {
                let on = is_on(sys::dword(HKEY_CURRENT_USER, key, name), *on_when, *default);
                Some(Act::Flip(key, name, if on { 1 - on_when } else { *on_when }))
            }
            Row::Wifi(n, _) => Some(Act::Wifi(n.clone())),
            Row::Menu(e) => Some(Act::Menu(e.clsid.clone(), !e.on)),
            Row::Adapter(ad, _) => Some(Act::Adapter(ad.name.clone())),
            Row::Switch(_, _, op) => Some(Act::Do(*op)),
            Row::Hotkey(act) => {
                let (_, cr) = col(cw, a.dpi);
                let sw_left = cr - p(18) - p(42) - p(6);
                if x >= sw_left || !winrust_common::hotkeys::customizable(*act) {
                    Some(Act::HotkeyToggle(*act))
                } else {
                    Some(Act::HotkeyRebind(*act))
                }
            }
            Row::Info(..) | Row::Header(_) | Row::Drive(..) => None,
        }
    })
}

/// Ends the confirmation of a display change: `keep` saves the mode, otherwise the saved one comes back.
unsafe fn finish_confirm(hwnd: HWND, keep: bool) {
    unsafe {
        KillTimer(hwnd, 1);
        APP.with_borrow_mut(|a| a.pending = 0);
        match (keep, display::current()) {
            (true, Some(m)) => {
                display::apply(m, true);
            }
            _ => display::revert(),
        }
        InvalidateRect(hwnd, null(), 0);
    }
}

/// The rows that act on a click (the others open a list, see `choose`).
unsafe fn display_or_mute(_hwnd: HWND, op: Op) {
    match op {
        Op::Mute => audio::set_mute(false, !audio::muted(false).unwrap_or(false)),
        Op::MicMute => audio::set_mute(true, !audio::muted(true).unwrap_or(false)),
        Op::Primary => drop(display::make_primary()),
        Op::Hdr => {
            if let Some(on) = display::hdr() {
                display::set_hdr(!on);
            }
        }
        Op::Bt => {
            if let Some(on) = bt::state().bt {
                bt::set_bluetooth(!on, ping);
            }
        }
        Op::Air => {
            if let Some(on) = bt::state().air {
                bt::set_airplane(!on, ping);
            }
        }
        Op::Hot => {
            if let Some(on) = hotspot::state().on {
                hotspot::set(!on, ping);
            }
        }
        Op::HotName => unsafe { open_prompt(_hwnd, Prompt::HotName) },
        Op::HotPass => unsafe { open_prompt(_hwnd, Prompt::HotPass) },
        Op::Proxy => unsafe { open_prompt(_hwnd, Prompt::Proxy(false)) },
        Op::Pac => unsafe { open_prompt(_hwnd, Prompt::Proxy(true)) },
        _ => {}
    }
}

static MAIN: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static HK_HOOK: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
const WM_NOTE: u32 = 0x8000 + 3; // WM_APP + 3: lParam is a Box<String> for the bottom bar
const WM_REFRESH: u32 = 0x8000 + 4; // WM_APP + 4: a thread finished, read the page again
const WM_HK_RECORDED: u32 = 0x8000 + 5; // WM_APP + 5: wp = mods, lp = vk (0 = cancel)

unsafe extern "system" fn hk_record_hook(n: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if n >= 0 && (w == WM_KEYDOWN as usize || w == WM_SYSKEYDOWN as usize) {
            let k = &*(l as *const KBDLLHOOKSTRUCT);
            if k.flags & LLKHF_INJECTED == 0 {
                let vk = k.vkCode as u16;
                let held = |v: u16| GetAsyncKeyState(v as i32) < 0;
                let mods: u8 = (held(VK_CONTROL) as u8)
                    | ((held(VK_MENU) as u8) << 1)
                    | ((held(VK_SHIFT) as u8) << 2)
                    | (((held(VK_LWIN) || held(VK_RWIN)) as u8) << 3);
                if vk == VK_ESCAPE && mods == 0 {
                    let h = MAIN.load(std::sync::atomic::Ordering::Relaxed) as HWND;
                    if !h.is_null() {
                        PostMessageW(h, WM_HK_RECORDED, 0, 0);
                    }
                    return 1;
                }
                if !winrust_common::hotkeys::is_modifier_vk(vk) && (mods != 0 || (0x70..=0x7B).contains(&vk) || vk == 0x2C) {
                    if mods & winrust_common::hotkeys::MOD_WIN != 0 {
                        keybd_event(0xE8, 0, 0, 0);
                        keybd_event(0xE8, 0, KEYEVENTF_KEYUP, 0);
                    }
                    let h = MAIN.load(std::sync::atomic::Ordering::Relaxed) as HWND;
                    if !h.is_null() {
                        PostMessageW(h, WM_HK_RECORDED, mods as usize, vk as isize);
                    }
                    return 1;
                }
            }
        }
        CallNextHookEx(null_mut(), n, w, l)
    }
}

unsafe fn start_hk_record(act: winrust_common::hotkeys::HkAction) {
    unsafe {
        stop_hk_record();
        winrust_common::hotkeys::notify_recording(true);
        let h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hk_record_hook), GetModuleHandleW(null()), 0);
        HK_HOOK.store(h as isize, std::sync::atomic::Ordering::Relaxed);
        APP.with_borrow_mut(|a| {
            a.recording_hk = Some(act);
            a.msg = Some(tf!("Запись для «{}» — нажмите новую комбинацию (Esc — отмена)", "Recording “{}” — press a key combo (Esc to cancel)", ja: "「{}」を記録中 — 新しいキーを押してください (Esc で取消)", pt: "Gravando “{}” — pressione uma combinação (Esc cancela)", zh: "正在录制「{}」— 请直接按下新的快捷键组合（按 Esc 取消）", hk_label(act)));
        });
    }
}

unsafe fn stop_hk_record() {
    unsafe {
        let old = HK_HOOK.swap(0, std::sync::atomic::Ordering::Relaxed);
        if old != 0 {
            UnhookWindowsHookEx(old as HHOOK);
        }
        winrust_common::hotkeys::notify_recording(false);
        APP.with_borrow_mut(|a| a.recording_hk = None);
    }
}

/// Asks the window (from any thread) to read the page again.
fn ping() {
    unsafe { PostMessageW(MAIN.load(std::sync::atomic::Ordering::Relaxed) as HWND, WM_REFRESH, 0, 0) };
}

/// Shows `s` in the bottom bar and reads the page again (from any thread).
fn note(s: String) {
    let b = Box::into_raw(Box::new(s));
    if unsafe { PostMessageW(MAIN.load(std::sync::atomic::Ordering::Relaxed) as HWND, WM_NOTE, 0, b as isize) } == 0 {
        drop(unsafe { Box::from_raw(b) });
    }
}

/// Reads the rows of the page on screen again (not while a list is open or something is being dragged). The rows are read
/// outside the borrow of the state: the Win32/COM calls that read them can run the window procedure (STA message pumping).
unsafe fn refresh_page(hwnd: HWND) {
    unsafe {
        let (page, busy, mut apps, query) = APP.with_borrow_mut(|a| (a.page, a.pick.is_some() || a.drag.is_some() || a.arr.is_some(), a.apps.take(), a.query.clone()));
        let (rows, layout) = if busy { (None, None) } else { (dynamic(page, &mut apps, &query), (page == 0).then(display::layout)) };
        APP.with_borrow_mut(|a| {
            a.apps = apps;
            if let Some(l) = layout {
                a.layout = l;
            }
            if let Some(rows) = rows {
                if let Some(p) = a.pages.get_mut(page) {
                    p.rows = rows;
                }
                a.hover = a.hover.filter(|&i| a.pages.get(a.page).is_some_and(|p| i < p.rows.len()));
            }
        });
        clamp_scroll(hwnd, 0);
        InvalidateRect(hwnd, null(), 0);
    }
}

/// Opens page `i` (the pages that change by themselves are read fresh).
unsafe fn goto(hwnd: HWND, i: usize) {
    unsafe {
        close_prompt(hwnd);
        APP.with_borrow_mut(|a| {
            (a.pick, a.armed) = (None, None);
            (a.page, a.scroll, a.hover, a.search_focus) = (i, 0, None, false);
            a.query.clear();
            if i == APPS_PAGE {
                a.apps = None; // read the programs again
            }
        });
        match i {
            NET_PAGE => {
                wifi::scan();
                hotspot::refresh(ping);
            }
            BT_PAGE => bt::refresh(ping),
            2 => {
                if ext::TEMP_BYTES.load(std::sync::atomic::Ordering::Relaxed) == u64::MAX {
                    ext::measure_temp(ping);
                }
            }
            _ => {}
        }
        refresh_page(hwnd);
    }
}

fn once_more(label: &str) -> bool {
    APP.with_borrow_mut(|a| {
        let again = a.armed.as_deref() == Some(label);
        a.armed = if again { None } else { Some(label.to_string()) };
        again
    })
}

/// What a click on an `Item` row does.
unsafe fn run_cmd(hwnd: HWND, label: &str, cmd: Cmd) {
    unsafe {
        let say = |m: String| APP.with_borrow_mut(|a| a.msg = Some(m));
        match cmd {
            // destructive ones need a second click on the same row
            Cmd::Uninstall(c) => {
                if once_more(label) {
                    say(if ext::uninstall(&c) { tf!("Запущено удаление «{}»", "Uninstalling \"{}\"", ja: "「{}」をアンインストールしています", pt: "Desinstalando \"{}\"", zh: "正在卸载“{}”", label) } else { tf!("Не удалось запустить удаление «{}»", "Could not start uninstalling \"{}\"", ja: "「{}」のアンインストールを開始できませんでした", pt: "Não foi possível iniciar a desinstalação de \"{}\"", zh: "无法开始卸载“{}”", label) });
                }
            }
            Cmd::BtUnpair(id) => {
                if once_more(label) {
                    bt::unpair(id, ping);
                }
            }
            c => {
                APP.with_borrow_mut(|a| a.armed = None);
                match c {
                    Cmd::Vpn(v) => {
                        let name = v.name.clone();
                        if v.on {
                            std::thread::spawn(move || {
                                ext::hang_up(&name);
                                note(tf!("VPN «{}» отключён", "VPN \"{}\" disconnected", ja: "VPN「{}」を切断しました", pt: "VPN \"{}\" desconectada", zh: "VPN“{}”已断开", name));
                            });
                        } else {
                            say(tf!("Подключение к «{}»…", "Connecting to \"{}\"…", ja: "「{}」に接続中…", pt: "Conectando a \"{}\"…", zh: "正在连接“{}”…", name));
                            std::thread::spawn(move || note(ext::dial(&name, v.pbk.as_deref()).map_or_else(|e| e, |_| tf!("VPN «{}» подключён", "VPN \"{}\" connected", ja: "VPN「{}」に接続しました", pt: "VPN \"{}\" conectada", zh: "VPN“{}”已连接", name))));
                        }
                    }
                    Cmd::CleanTemp => {
                        say(t!("Очистка…", "Cleaning…", ja: "クリーンアップ中…", pt: "Limpando…", zh: "正在清理…").into());
                        ext::clean_temp(note);
                    }
                    Cmd::Wallpaper => {
                        if sys::pick_wallpaper(hwnd).is_ok() {
                            say(t!("Обои изменены", "Wallpaper changed", ja: "壁紙を変更しました", pt: "Plano de fundo alterado", zh: "壁纸已更换").into());
                        }
                    }
                    Cmd::CopySpecs => {
                        if winrust_common::copy_text(&specs_summary()) {
                            say(t!("Сведения о системе скопированы в буфер обмена", "System specifications copied to clipboard", ja: "システム情報をクリップボードにコピーしました", pt: "Especificações copiadas", zh: "系统配置信息已复制到剪贴板").into());
                        }
                    }
                    Cmd::ResetHotkeys => {
                        stop_hk_record();
                        winrust_common::hotkeys::reset_all();
                        say(t!("Все горячие клавиши восстановлены по умолчанию", "All shortcuts restored to defaults", ja: "すべてのショートカットを初期化しました", pt: "Todos os atalhos foram restaurados", zh: "已恢复全部默认快捷键").into());
                        refresh_page(hwnd);
                    }
                    Cmd::Jump(target_page) => {
                        goto(hwnd, target_page);
                        return;
                    }
                    Cmd::EmptyBin => {
                        if ext::empty_bin(hwnd) {
                            say(t!("Корзина очищена", "Recycle Bin emptied", ja: "ごみ箱を空にしました", pt: "Lixeira esvaziada", zh: "回收站已清空").into());
                        }
                    }
                    Cmd::BtPair(id) => {
                        say(t!("Сопряжение…", "Pairing…", ja: "ペアリング中…", pt: "Pareando…", zh: "正在配对…").into());
                        bt::pair(id, ping);
                    }
                    Cmd::BtScan => {
                        bt::scan(ping);
                        ping();
                    }
                    Cmd::BtFiles(arg) => {
                        if std::process::Command::new("fsquirt.exe").arg(arg).spawn().is_err() {
                            say(t!("Мастер передачи файлов Bluetooth (fsquirt.exe) не найден", "The Bluetooth file transfer wizard (fsquirt.exe) was not found", ja: "Bluetooth ファイル転送ウィザード (fsquirt.exe) が見つかりません", pt: "O assistente de transferência de arquivos Bluetooth (fsquirt.exe) não foi encontrado", zh: "找不到蓝牙文件传输向导（fsquirt.exe）").into());
                        }
                    }
                    Cmd::Check => {
                        wu::check(ping);
                        ping();
                    }
                    Cmd::AppsSort => {
                        BY_DATE.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
                        ping();
                    }
                    Cmd::Install => {
                        wu::install(ping);
                        ping();
                    }
                    Cmd::Uninstall(_) | Cmd::BtUnpair(_) => {}
                }
            }
        }
        refresh_page(hwnd);
    }
}

/// Scrolls the rows by `by` logical px, keeping them inside their range (also after a resize).
unsafe fn clamp_scroll(hwnd: HWND, by: i32) {
    unsafe {
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rc);
        APP.with_borrow_mut(|a| {
            let n = if !a.query.trim().is_empty() && a.page != APPS_PAGE {
                global_search_rows(a).len()
            } else {
                a.pages.get(a.page).map_or(0, |p| p.rows.len())
            };
            a.scroll = (a.scroll + by).clamp(0, max_scroll(n, rc.bottom * 96 / a.dpi.max(1)));
        });
    }
}

/// The floating bar at the bottom of the content column and, inside it, the text field of a prompt (device px).
fn bar(cw: i32, ch: i32, dpi: i32) -> (RECT, RECT) {
    let p = |v: i32| v * dpi / 96;
    let (cl, cr) = col(cw, dpi);
    let w = (cr - cl).min(p(620));
    let l = cl + (cr - cl - w) / 2;
    let r = RECT { left: l, top: ch - p(78), right: l + w, bottom: ch - p(24) };
    let e = RECT { left: r.left + w * 11 / 20, top: r.top + p(12), right: r.right - p(12), bottom: r.bottom - p(12) };
    (r, e)
}

const WM_EDIT_KEY: u32 = 0x8000 + 2; // WM_APP + 2: Enter or Esc in the prompt's field (wParam = the key)
const EM_LIMITTEXT: u32 = 0xC5;
const EM_SETSEL: u32 = 0xB1;
const EM_SETMARGINS: u32 = 0xD3;
static EDIT_PROC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// The field's own procedure, which keeps Enter and Esc (a single-line edit only beeps at them) for the window.
unsafe extern "system" fn edit_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_KEYDOWN if wp == VK_RETURN as usize || wp == VK_ESCAPE as usize => {
                PostMessageW(GetParent(h), WM_EDIT_KEY, wp, 0); // posted: the field is destroyed there
                0
            }
            WM_CHAR if wp == 13 || wp == 27 => 0,
            _ => CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(EDIT_PROC.load(std::sync::atomic::Ordering::Relaxed)), h, msg, wp, lp),
        }
    }
}

unsafe fn close_prompt(hwnd: HWND) {
    unsafe {
        let ed = APP.with_borrow_mut(|a| {
            a.prompt = None;
            std::mem::take(&mut a.edit)
        });
        if ed != 0 {
            SetWindowTextW(ed as HWND, wide("").as_ptr());
            DestroyWindow(ed as HWND);
            SetFocus(hwnd);
        }
    }
}

/// Shows the prompt with an empty text field (hidden characters for a password).
unsafe fn open_prompt(hwnd: HWND, pr: Prompt) {
    unsafe {
        close_prompt(hwnd);
        let key = matches!(pr, Prompt::Key(..) | Prompt::EapPass(..) | Prompt::HotPass);
        let limit = match pr {
            Prompt::Ssid => 32,
            Prompt::Proxy(_) => 300,
            Prompt::EapUser(_) => 64,
            Prompt::HotName => 32,
            Prompt::HotPass => 63,
            _ => 128,
        };
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rc);
        let (dpi, font) = APP.with_borrow(|a| (a.dpi, a.fonts[0]));
        let (_, e) = bar(rc.right, rc.bottom, dpi);
        let style = WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32 | if key { ES_PASSWORD as u32 } else { 0 };
        let ed = CreateWindowExW(0, wide("EDIT").as_ptr(), null(), style, e.left, e.top, e.right - e.left, e.bottom - e.top, hwnd, null_mut(), GetModuleHandleW(null()), null());
        if ed.is_null() {
            return;
        }
        SendMessageW(ed, WM_SETFONT, font as usize, 0);
        SendMessageW(ed, EM_LIMITTEXT, limit, 0);
        SendMessageW(ed, EM_SETMARGINS, 3, (6 * dpi / 96 * 0x10001) as isize); // left and right
        EDIT_PROC.store(SetWindowLongPtrW(ed, GWLP_WNDPROC, edit_proc as *const () as isize), std::sync::atomic::Ordering::Relaxed);
        SetFocus(ed);
        APP.with_borrow_mut(|a| (a.prompt, a.edit, a.msg) = (Some(pr), ed as isize, None));
        InvalidateRect(hwnd, null(), 0);
    }
}

/// The field's text; the buffer it passed through is wiped (it may be a password).
unsafe fn edit_text(ed: isize) -> String {
    unsafe {
        let mut buf = vec![0u16; 320];
        let n = GetWindowTextW(ed as HWND, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
        let s = String::from_utf16_lossy(&buf[..n]);
        buf.fill(0);
        s
    }
}

/// A connection was started: the bottom bar says so until its result comes (or 30 s pass).
unsafe fn start_wait(hwnd: HWND, ssid: String, profile: String, new: bool) {
    unsafe {
        APP.with_borrow_mut(|a| {
            a.msg = Some(tf!("Подключение к «{}»…", "Connecting to \"{}\"…", ja: "「{}」に接続中…", pt: "Conectando a \"{}\"…", zh: "正在连接“{}”…", ssid));
            a.connecting = Some((ssid, profile, new));
        });
        SetTimer(hwnd, 3, 30_000, None);
    }
}

/// A new network: saves its profile and connects, or shows why not.
unsafe fn add_network(hwnd: HWND, n: &wifi::Net, sec: wifi::Sec, key: &str, hidden: bool) -> bool {
    unsafe {
        match wifi::add_and_connect(&n.ssid, &n.raw, sec, key, hidden, Some(&n.iface)) {
            Ok(p) => {
                close_prompt(hwnd);
                start_wait(hwnd, n.ssid.clone(), p, true);
                true
            }
            Err(e) => {
                APP.with_borrow_mut(|a| a.msg = Some(e));
                false
            }
        }
    }
}

/// Enter in the prompt: the hidden network's name leads to its password; a password saves the network and connects.
unsafe fn submit_prompt(hwnd: HWND) {
    unsafe {
        let ed = APP.with_borrow(|a| a.edit);
        let mut s = edit_text(ed);
        match APP.with_borrow_mut(|a| a.prompt.take()) {
            Some(Prompt::Ssid) if s.trim().is_empty() || s.len() > 32 => {
                APP.with_borrow_mut(|a| (a.prompt, a.msg) = (Some(Prompt::Ssid), Some(t!("Имя сети: от 1 до 32 байт", "Network name: 1 to 32 bytes", ja: "ネットワーク名: 1 ～ 32 バイト", pt: "Nome da rede: de 1 a 32 bytes", zh: "网络名称：1 到 32 字节").into())));
            }
            Some(Prompt::Ssid) => {
                let n = wifi::Net { raw: s.as_bytes().to_vec(), ssid: s.clone(), quality: 0, connected: false, profile: None, sec: Some(wifi::Sec::Wpa2 { tkip: false }), eap: None, iface: std::mem::zeroed() };
                open_prompt(hwnd, Prompt::Key(n, true));
            }
            Some(Prompt::Proxy(pac)) => {
                let v = s.trim().to_string();
                if if pac { ext::valid_pac(&v) } else { ext::valid_proxy(&v) } {
                    ext::set_proxy(pac, &v);
                    close_prompt(hwnd);
                    refresh_page(hwnd);
                } else {
                    APP.with_borrow_mut(|a| (a.prompt, a.msg) = (Some(Prompt::Proxy(pac)), Some(t!("Неверный адрес", "Not a valid address", ja: "無効なアドレスです", pt: "Endereço inválido", zh: "地址无效").into())));
                }
            }
            Some(Prompt::HotName) if !hotspot::valid_ssid(&s) => {
                APP.with_borrow_mut(|a| (a.prompt, a.msg) = (Some(Prompt::HotName), Some(t!("Имя сети: от 1 до 32 байт", "Network name: 1 to 32 bytes", ja: "ネットワーク名: 1 ～ 32 バイト", pt: "Nome da rede: de 1 a 32 bytes", zh: "网络名称：1 到 32 字节").into())));
            }
            Some(Prompt::HotPass) if !hotspot::valid_pass(&s) => {
                APP.with_borrow_mut(|a| (a.prompt, a.msg) = (Some(Prompt::HotPass), Some(t!("Пароль: от 8 до 63 символов латиницей", "Password: 8 to 63 ASCII characters", ja: "パスワード: ASCII 8 ～ 63 文字", pt: "Senha: de 8 a 63 caracteres ASCII", zh: "密码：8 到 63 个 ASCII 字符").into())));
                SendMessageW(ed as HWND, EM_SETSEL, 0, -1);
            }
            Some(Prompt::HotName) => {
                close_prompt(hwnd);
                hotspot::configure(Some(s.trim().to_string()), None, ping);
            }
            Some(Prompt::HotPass) => {
                close_prompt(hwnd);
                hotspot::configure(None, Some(s.clone()), ping);
            }
            Some(Prompt::EapUser(n)) if s.trim().is_empty() => APP.with_borrow_mut(|a| (a.prompt, a.msg) = (Some(Prompt::EapUser(n)), Some(t!("Введите имя пользователя", "Enter the user name", ja: "ユーザー名を入力してください", pt: "Digite o nome de usuário", zh: "输入用户名").into()))),
            Some(Prompt::EapUser(n)) => open_prompt(hwnd, Prompt::EapPass(n, s.trim().to_string())),
            Some(Prompt::EapPass(n, user)) => match wifi::add_eap_and_connect(&n.ssid, &n.raw, n.eap.unwrap_or("WPA2"), &user, &s, false, Some(&n.iface)) {
                Ok(profile) => {
                    close_prompt(hwnd);
                    start_wait(hwnd, n.ssid.clone(), profile, true);
                }
                Err(e) => {
                    APP.with_borrow_mut(|a| (a.prompt, a.msg) = (Some(Prompt::EapPass(n, user)), Some(e)));
                    SendMessageW(ed as HWND, EM_SETSEL, 0, -1);
                }
            },
            Some(Prompt::Key(n, hidden)) => {
                let sec = if hidden && s.is_empty() { wifi::Sec::Open } else { n.sec.unwrap_or(wifi::Sec::Wpa2 { tkip: false }) };
                if !add_network(hwnd, &n, sec, &s, hidden) {
                    APP.with_borrow_mut(|a| a.prompt = Some(Prompt::Key(n, hidden)));
                    SendMessageW(ed as HWND, EM_SETSEL, 0, -1);
                }
            }
            None => {}
        }
        s.as_bytes_mut().fill(0);
        InvalidateRect(hwnd, null(), 0);
    }
}

/// A click on a Wi-Fi network.
unsafe fn wifi_click(hwnd: HWND, n: wifi::Net) {
    unsafe {
        close_prompt(hwnd);
        match (&n.profile, n.sec) {
            _ if n.connected => APP.with_borrow_mut(|a| a.msg = Some(t!("Отключить или забыть: правая кнопка мыши", "Disconnect or forget: right click", ja: "切断または削除: 右クリック", pt: "Desconectar ou esquecer: botão direito", zh: "断开或忘记：右键").into())),
            (Some(p), _) => {
                if wifi::connect(p, &n.iface) {
                    start_wait(hwnd, n.ssid.clone(), p.clone(), false);
                }
            }
            (None, Some(s)) if !s.needs_key() => drop(add_network(hwnd, &n, s, "", false)),
            (None, Some(_)) => open_prompt(hwnd, Prompt::Key(n, false)),
            (None, None) if n.eap.is_some() => open_prompt(hwnd, Prompt::EapUser(n)),
            (None, None) => APP.with_borrow_mut(|a| a.msg = Some(t!("Эта сеть входит сертификатом: такие сети не поддерживаются", "This network signs in with a certificate: not supported", ja: "このネットワークは証明書でサインインします: 非対応です", pt: "Esta rede entra com um certificado: sem suporte", zh: "此网络使用证书登录：不支持").into())),
        }
        SetTimer(hwnd, 2, 1500, None); // look again soon: the list changes as the connection goes
    }
}

/// Right click on a saved network: disconnect / connect, forget.
unsafe fn wifi_menu(hwnd: HWND, x: i32, y: i32) {
    unsafe {
        let hit = APP.with_borrow(|a| {
            (x >= a.dpi * SIDE / 96).then(|| row_at_scrolled(a, y)).flatten().and_then(|i| match a.pages.get(a.page)?.rows.get(i)? {
                Row::Wifi(n, _) if n.profile.is_some() => Some(n.clone()),
                _ => None,
            })
        });
        let Some(n) = hit else { return };
        let Some(profile) = n.profile.clone() else { return };
        let (on, off, forget) = (wide(t!("Подключить", "Connect", ja: "接続", pt: "Conectar", zh: "连接")), wide(t!("Отключить", "Disconnect", ja: "切断", pt: "Desconectar", zh: "断开连接")), wide(t!("Забыть сеть", "Forget network", ja: "ネットワークを削除", pt: "Esquecer rede", zh: "忘记网络")));
        let m = CreatePopupMenu();
        AppendMenuW(m, MF_STRING, 1, if n.connected { off.as_ptr() } else { on.as_ptr() });
        AppendMenuW(m, MF_STRING, 2, forget.as_ptr());
        let mut pt = POINT { x, y };
        ClientToScreen(hwnd, &mut pt);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
        DestroyMenu(m);
        match cmd {
            1 if n.connected => drop(wifi::disconnect()),
            1 => wifi_click(hwnd, n),
            2 => drop(wifi::forget(&profile)),
            _ => return,
        }
        SetTimer(hwnd, 2, 1500, None);
        InvalidateRect(hwnd, null(), 0);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == winrust_common::style::msg() {
            winrust_common::style::reload(); // the style changed in the topbar menu: repaint in it
            frame(hwnd);
            InvalidateRect(hwnd, null(), 0);
            return 0;
        }
        match msg {
            WM_PAINT => {
                paint(hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            WM_SIZE | WM_SETTINGCHANGE => {
                clamp_scroll(hwnd, 0);
                let (ed, dpi) = APP.with_borrow(|a| (a.edit, a.dpi));
                if ed != 0 {
                    let mut rc: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut rc);
                    let (_, e) = bar(rc.right, rc.bottom, dpi);
                    MoveWindow(ed as HWND, e.left, e.top, e.right - e.left, e.bottom - e.top, 1);
                }
                InvalidateRect(hwnd, null(), 0); // a changed theme repaints in it
                0
            }
            WM_CTLCOLOREDIT => {
                let t = theme();
                SetTextColor(wp as HDC, t.fg);
                SetBkColor(wp as HDC, t.bg);
                let b = CreateSolidBrush(t.bg);
                let old = APP.with_borrow_mut(|a| std::mem::replace(&mut a.brush, b as isize));
                if old != 0 {
                    DeleteObject(old as _);
                }
                b as LRESULT
            }
            WM_EDIT_KEY => {
                if wp == VK_RETURN as usize {
                    submit_prompt(hwnd);
                } else {
                    close_prompt(hwnd);
                    APP.with_borrow_mut(|a| a.msg = None);
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            wifi::WM_WIFI => {
                if wp as i32 == wlan_notification_acm_connection_complete && lp != 0 {
                    let (reason, profile) = *Box::from_raw(lp as *mut (u32, String));
                    // only the connection this window started: Windows also reports its own automatic ones
                    if let Some((ssid, prof, new)) = APP.with_borrow_mut(|a| a.connecting.take_if(|c| c.1 == profile)) {
                        KillTimer(hwnd, 3);
                        let m = (reason != 0).then(|| {
                            if new {
                                wifi::forget(&prof); // a wrong password is not kept: the next click asks again
                            }
                            tf!("Не удалось подключиться к «{}»: {}", "Could not connect to \"{}\": {}", ja: "「{}」に接続できませんでした: {}", pt: "Não foi possível conectar a \"{}\": {}", zh: "无法连接到“{}”：{}", ssid, wifi::reason_text(reason))
                        });
                        APP.with_borrow_mut(|a| a.msg = m);
                    }
                }
                if APP.with_borrow(|a| a.page == NET_PAGE) {
                    refresh_page(hwnd);
                }
                0
            }
            WM_NOTE => {
                let m = *Box::from_raw(lp as *mut String);
                APP.with_borrow_mut(|a| a.msg = Some(m));
                refresh_page(hwnd);
                0
            }
            WM_REFRESH => {
                if let Some(m) = bt::take_note() {
                    APP.with_borrow_mut(|a| a.msg = Some(m));
                }
                refresh_page(hwnd);
                0
            }
            WM_HK_RECORDED => {
                let rec = APP.with_borrow(|a| a.recording_hk);
                stop_hk_record();
                if let Some(act) = rec {
                    let (mods, vk) = (wp as u8, lp as u16);
                    if vk == 0 {
                        APP.with_borrow_mut(|a| a.msg = None);
                    } else {
                        winrust_common::hotkeys::set_combo(act, mods, vk);
                        let txt = winrust_common::hotkeys::format_binding(act, winrust_common::hotkeys::get(act));
                        APP.with_borrow_mut(|a| a.msg = Some(tf!("«{}» → {}", "“{}” → {}", ja: "「{}」→ {}", pt: "“{}” → {}", zh: "已将「{}」设为 {}", hk_label(act), txt)));
                    }
                    refresh_page(hwnd);
                }
                0
            }
            WM_KILLFOCUS => {
                if APP.with_borrow(|a| a.recording_hk.is_some()) {
                    stop_hk_record();
                    APP.with_borrow_mut(|a| a.msg = None);
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_TIMER if wp == 5 => {
                let focused = APP.with_borrow_mut(|a| {
                    if a.search_focus {
                        a.caret_on = !a.caret_on;
                        true
                    } else {
                        false
                    }
                });
                if focused {
                    InvalidateRect(hwnd, null(), 0);
                } else {
                    KillTimer(hwnd, 5);
                }
                0
            }
            WM_SETCURSOR if (lp & 0xFFFF) as u32 == HTCLIENT => {
                if APP.with_borrow(|a| a.search_hover) {
                    SetCursor(LoadCursorW(null_mut(), IDC_IBEAM));
                    return 1;
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_TIMER if wp == 3 => {
                KillTimer(hwnd, 3);
                if let Some((ssid, ..)) = APP.with_borrow_mut(|a| a.connecting.take()) {
                    APP.with_borrow_mut(|a| a.msg = Some(tf!("«{}» не ответила за 30 с", "\"{}\" did not answer in 30 s", ja: "「{}」が 30 秒以内に応答しませんでした", pt: "\"{}\" não respondeu em 30 s", zh: "“{}”在 30 s 内未响应", ssid)));
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_TIMER if wp == 4 => {
                if APP.with_borrow(|a| a.pick.as_ref().is_none_or(|pk| pk.t0.elapsed().as_millis() > 220)) {
                    KillTimer(hwnd, 4);
                }
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_MOUSEWHEEL if APP.with_borrow(|a| a.pick.is_some()) => {
                // the wheel scrolls an open list instead of the page
                let up = (wp >> 16) as i16 > 0;
                APP.with_borrow_mut(|a| {
                    if let Some(pk) = a.pick.as_mut() {
                        let max = pk.items.len().saturating_sub(PICK_MAX);
                        pk.top = if up { pk.top.saturating_sub(1) } else { (pk.top + 1).min(max) };
                    }
                });
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_MOUSEWHEEL => {
                clamp_scroll(hwnd, -((wp >> 16) as i16 as i32) / 120 * ROW_H);
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_TIMER if wp == 2 => {
                let (page, n) = APP.with_borrow_mut(|a| {
                    a.ticks += 1;
                    (a.page, a.ticks)
                });
                if page == NET_PAGE && n % 8 == 0 {
                    wifi::scan(); // about every 30 s; the result arrives as an event
                }
                if page == BT_PAGE {
                    bt::refresh(ping);
                }
                if page != APPS_PAGE {
                    refresh_page(hwnd); // the pages whose values change by themselves
                }
                SetTimer(hwnd, 2, 4000, None);
                0
            }
            WM_TIMER => {
                // the countdown of an unconfirmed display change: at 0 it goes back by itself
                if APP.with_borrow_mut(|a| (a.pending > 0).then(|| a.pending -= 1).is_some_and(|_| a.pending == 0)) {
                    finish_confirm(hwnd, false);
                } else {
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_MOUSEMOVE => {
                if let Some(src) = APP.with_borrow(|a| a.drag) {
                    let (mut rc, dpi) = (std::mem::zeroed::<RECT>(), APP.with_borrow(|a| a.dpi));
                    GetClientRect(hwnd, &mut rc);
                    let (l, r) = track(rc.right, dpi);
                    audio::set_volume(src, slider_value((lp & 0xFFFF) as i16 as i32, l, r));
                    InvalidateRect(hwnd, null(), 0);
                }
                if APP.with_borrow(|a| a.arr.is_some()) {
                    let mut rc = std::mem::zeroed::<RECT>();
                    GetClientRect(hwnd, &mut rc);
                    let (x, y) = ((lp & 0xFFFF) as i16 as i32, (lp >> 16) as i16 as i32);
                    APP.with_borrow_mut(|a| {
                        let Some(bx) = arr_box(a, rc.right) else { return };
                        let (px, py) = arr_map(&a.layout, bx).desk(x, y);
                        if let Some(d) = a.arr.as_mut() {
                            d.cur = (px - d.grab.0, py - d.grab.1);
                            let m = a.layout[d.idx];
                            d.moved |= (d.cur.0 - m.x).abs() + (d.cur.1 - m.y).abs() > 60;
                        }
                    });
                    InvalidateRect(hwnd, null(), 0);
                }
                let mut te = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                TrackMouseEvent(&mut te);
                let (x, y) = ((lp & 0xFFFF) as i16 as i32, (lp >> 16) as i16 as i32);
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let over = APP.with_borrow_mut(|a| {
                    let it = pick_item(a, rc.right, rc.bottom, x, y);
                    let pk = a.pick.as_mut()?;
                    let old = pk.hover;
                    pk.hover = it.or(old);
                    Some(old != pk.hover)
                });
                if over.is_some() {
                    if over == Some(true) {
                        InvalidateRect(hwnd, null(), 0);
                    }
                    return 0; // rows under an open list do not light up
                }
                let changed = APP.with_borrow_mut(|a| {
                    let side = a.dpi * SIDE / 96;
                    let sx0 = a.dpi * 14 / 96;
                    let sx1 = side - a.dpi * 14 / 96;
                    let sy0 = a.dpi * SEARCH_TOP / 96;
                    let sy1 = a.dpi * (SEARCH_TOP + SEARCH_H) / 96;
                    let over_search = x >= sx0 && x < sx1 && y >= sy0 && y < sy1;
                    let sc_search = std::mem::replace(&mut a.search_hover, over_search) != over_search;
                    let sh = if x < side {
                        row_at(y, a.dpi * NAV_TOP / 96, a.dpi * NAV_H / 96, a.pages.len())
                    } else {
                        None
                    };
                    let sc = std::mem::replace(&mut a.side_hover, sh) != sh;
                    let now = if x >= side {
                        if !a.query.trim().is_empty() && a.page != APPS_PAGE {
                            let sr = global_search_rows(a);
                            row_at_scrolled(a, y).filter(|&i| matches!(sr.get(i), Some(Row::Item(..))))
                        } else {
                            a.pages.get(a.page).and_then(|pg| row_at_scrolled(a, y).filter(|&i| !matches!(pg.rows[i], Row::Info(..) | Row::Header(_) | Row::Arrange(_) | Row::Drive(..))))
                        }
                    } else {
                        None
                    };
                    sc_search || sc || std::mem::replace(&mut a.hover, now) != now
                });
                if changed {
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_MOUSELEAVE => {
                if APP.with_borrow_mut(|a| a.hover.take().is_some() | a.side_hover.take().is_some() | std::mem::replace(&mut a.search_hover, false)) {
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_LBUTTONUP => {
                ReleaseCapture();
                let dropped = APP.with_borrow_mut(|a| {
                    a.drag = None;
                    a.arr.take().map(|d| (d, a.layout.clone()))
                });
                if let Some((d, mons)) = dropped {
                    let m = mons[d.idx];
                    if d.moved {
                        // flush against the nearest edge of another display; Windows refuses gaps and overlaps
                        let others: Vec<_> = mons.iter().enumerate().filter(|(j, _)| *j != d.idx).map(|(_, m)| *m).collect();
                        let (x, y) = display::snap(d.cur.0, d.cur.1, m.w, m.h, &others);
                        if (x, y) != (m.x, m.y) && !display::move_monitor(d.idx, x, y) {
                            APP.with_borrow_mut(|a| a.msg = Some(t!("Windows не приняла такое расположение", "Windows did not accept that arrangement", ja: "Windows がその配置を受け付けませんでした", pt: "O Windows não aceitou essa disposição", zh: "Windows 未接受该排列").into()));
                        }
                    } else {
                        display::select_monitor(d.idx); // a click picks the display the rows below act on
                    }
                    refresh_page(hwnd);
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_LBUTTONDOWN => {
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                // an open list takes the click: an item is chosen, anywhere else only closes it
                let (x, y) = ((lp & 0xFFFF) as i16 as i32, (lp >> 16) as i16 as i32);
                if let Some(picked) = APP.with_borrow_mut(|a| {
                    let it = pick_item(a, rc.right, rc.bottom, x, y);
                    a.pick.take().map(|pk| it.map(|i| (pk.op, i)))
                }) {
                    if let Some((op, i)) = picked {
                        choose(hwnd, op, i);
                    }
                    InvalidateRect(hwnd, null(), 0);
                    return 0;
                }
                // a finished Wi-Fi message goes with the next click; a prompt or a running connection keeps its own
                APP.with_borrow_mut(|a| {
                    a.search_focus = false;
                    if a.prompt.is_none() && a.connecting.is_none() {
                        a.msg = None;
                    }
                });
                match click((lp & 0xFFFF) as i16 as i32, (lp >> 16) as i16 as i32, rc.right) {
                    Some(Act::Do(Op::Radio)) => {
                        wifi::set_radio(!RADIO.get().is_some_and(|r| r.0));
                        SetTimer(hwnd, 2, 1500, None);
                    }
                    Some(Act::Do(Op::Hidden)) => open_prompt(hwnd, Prompt::Ssid),
                    Some(Act::Do(op)) => display_or_mute(hwnd, op),
                    Some(Act::Pick(op, row)) => open_pick(hwnd, op, row),
                    Some(Act::Volume(v, src)) => {
                        audio::set_volume(src, v);
                        SetCapture(hwnd);
                        APP.with_borrow_mut(|a| a.drag = Some(src));
                    }
                    Some(Act::Cmd(cmd)) => {
                        let label = APP.with_borrow(|a| row_at_scrolled(a, (lp >> 16) as i16 as i32).and_then(|i| match a.pages.get(a.page)?.rows.get(i)? {
                            Row::Item(l, ..) => Some(l.clone()),
                            _ => None,
                        }));
                        run_cmd(hwnd, &label.unwrap_or_default(), cmd);
                    }
                    Some(Act::Arr(x, y)) => {
                        let started = APP.with_borrow_mut(|a| {
                            let bx = arr_box(a, rc.right)?;
                            let (px, py) = arr_map(&a.layout, bx).desk(x, y);
                            let i = a.layout.iter().position(|m| px >= m.x && px < m.x + m.w && py >= m.y && py < m.y + m.h)?;
                            let m = a.layout[i];
                            a.arr = Some(ArrDrag { idx: i, grab: (px - m.x, py - m.y), cur: (m.x, m.y), moved: false });
                            Some(())
                        });
                        if started.is_some() {
                            SetCapture(hwnd);
                        }
                    }
                    Some(Act::SearchBox) => {
                        APP.with_borrow_mut(|a| {
                            a.search_focus = true;
                            a.caret_on = true;
                        });
                        CreateCaret(hwnd, null_mut(), 1, 16);
                        SetTimer(hwnd, 5, 530, None);
                    }
                    Some(Act::SearchClear) => {
                        APP.with_borrow_mut(|a| {
                            a.query.clear();
                            a.scroll = 0;
                            a.search_focus = true;
                            a.caret_on = true;
                        });
                        SetTimer(hwnd, 5, 530, None);
                        refresh_page(hwnd);
                    }
                    Some(Act::Page(i)) => goto(hwnd, i),
                    Some(Act::Flip(k, n, v)) => {
                        if sys::set_hkcu_dword(k, n, v) {
                            if k == PERSONALIZE {
                                sys::announce_theme();
                            } else if k == ext::INET {
                                ext::proxy_changed();
                            }
                        }
                    }
                    Some(Act::Menu(clsid, on)) => {
                        menu::set(&clsid, on);
                        refresh_page(hwnd);
                    }
                    Some(Act::Wifi(n)) => wifi_click(hwnd, n),
                    Some(Act::Adapter(name)) => {
                        EXPANDED.with_borrow_mut(|e| *e = if e.as_deref() == Some(name.as_str()) { None } else { Some(name) });
                        refresh_page(hwnd);
                    }
                    Some(Act::HotkeyToggle(act)) => {
                        stop_hk_record();
                        winrust_common::hotkeys::set_enabled(act, !winrust_common::hotkeys::enabled(act));
                        refresh_page(hwnd);
                    }
                    Some(Act::HotkeyRebind(act)) => {
                        if APP.with_borrow(|a| a.recording_hk == Some(act)) {
                            stop_hk_record();
                            APP.with_borrow_mut(|a| a.msg = None);
                        } else {
                            start_hk_record(act);
                        }
                    }
                    None => {
                        stop_hk_record();
                    }
                }
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_RBUTTONUP => {
                wifi_menu(hwnd, (lp & 0xFFFF) as i16 as i32, (lp >> 16) as i16 as i32);
                0
            }
            WM_CHAR => {
                let c = wp as u32;
                let active = APP.with_borrow(|a| a.prompt.is_none() && a.pick.is_none() && (a.search_focus || (c >= 32 && c != 127 && a.page == APPS_PAGE)));
                if active {
                    let mut changed = false;
                    APP.with_borrow_mut(|a| {
                        a.search_focus = true;
                        a.caret_on = true;
                        if c == 8 {
                            changed = a.query.pop().is_some();
                        } else if let Some(ch) = char::from_u32(c).filter(|_| c >= 32 && c != 127) {
                            if a.query.chars().count() < 40 {
                                a.query.push(ch);
                                changed = true;
                            }
                        }
                        if changed {
                            a.scroll = 0;
                        }
                    });
                    if changed {
                        if APP.with_borrow(|a| a.page == APPS_PAGE) {
                            refresh_page(hwnd);
                        } else {
                            InvalidateRect(hwnd, null(), 0);
                        }
                    }
                }
                0
            }
            WM_KEYDOWN => {
                if wp as u16 == b'F' as u16 && GetKeyState(VK_CONTROL as i32) < 0 {
                    APP.with_borrow_mut(|a| {
                        a.search_focus = true;
                        a.caret_on = true;
                    });
                    CreateCaret(hwnd, null_mut(), 1, 16);
                    SetTimer(hwnd, 5, 530, None);
                    InvalidateRect(hwnd, null(), 0);
                    return 0;
                }
                match wp as u16 {
                    VK_ESCAPE | VK_UP | VK_DOWN | VK_RETURN if APP.with_borrow(|a| a.pick.is_some()) => {
                        // keys in an open list: arrows move, Enter chooses, Esc closes
                        let key = wp as u16;
                        let go = APP.with_borrow_mut(|a| {
                            let pk = a.pick.as_mut()?;
                            let n = pk.items.len();
                            match key {
                                VK_UP | VK_DOWN => {
                                    let h = pk.hover.map_or(0, |h| if key == VK_UP { h.saturating_sub(1) } else { (h + 1).min(n - 1) });
                                    pk.hover = Some(h);
                                    pk.top = pk.top.min(h).max((h + 1).saturating_sub(PICK_MAX));
                                    None
                                }
                                VK_RETURN => a.pick.take().and_then(|pk| pk.hover.map(|h| (pk.op, h))),
                                _ => {
                                    a.pick = None;
                                    None
                                }
                            }
                        });
                        if let Some((op, i)) = go {
                            choose(hwnd, op, i);
                        }
                        InvalidateRect(hwnd, null(), 0);
                    }
                    VK_ESCAPE => {
                        if APP.with_borrow(|a| a.pending > 0) {
                            finish_confirm(hwnd, false);
                        } else if APP.with_borrow(|a| a.prompt.is_some()) {
                            close_prompt(hwnd);
                            InvalidateRect(hwnd, null(), 0);
                        } else if APP.with_borrow(|a| !a.query.is_empty() || a.search_focus) {
                            APP.with_borrow_mut(|a| {
                                a.query.clear();
                                a.search_focus = false;
                                a.scroll = 0;
                            });
                            refresh_page(hwnd);
                        } else {
                            DestroyWindow(hwnd);
                        }
                    }
                    VK_RETURN if APP.with_borrow(|a| a.pending > 0) => finish_confirm(hwnd, true),
                    k @ (VK_UP | VK_DOWN) => {
                        let to = APP.with_borrow(|a| if k == VK_UP { a.page.saturating_sub(1) } else { (a.page + 1).min(a.pages.len() - 1) });
                        goto(hwnd, to);
                        InvalidateRect(hwnd, null(), 0);
                    }
                    _ => {}
                }
                0
            }
            0x02E0 => {
                // WM_DPICHANGED: smoothly rescale fonts and frame when moved across monitors with different DPIs
                let new_dpi = (wp & 0xFFFF) as i32;
                if new_dpi > 0 {
                    APP.with_borrow_mut(|a| a.dpi = new_dpi);
                    refresh_fonts();
                    let r = &*(lp as *const RECT);
                    SetWindowPos(hwnd, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_DESTROY => {
                stop_hk_record();
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--nightlight") {
        return ext::night_helper(); // the colour filter's background process, see ext.rs
    }
    // the bar's quick settings tile switches the same filter as the Display page
    if let [_, cmd, k] = &std::env::args().collect::<Vec<_>>()[..] && cmd == "--nightset" {
        return ext::set_night(k.parse().unwrap_or(0));
    }
    audio::init();
    unsafe {
        let (mut token, mut input): (usize, windows_sys::Win32::Graphics::GdiPlus::GdiplusStartupInput) = (0, std::mem::zeroed());
        input.GdiplusVersion = 1;
        windows_sys::Win32::Graphics::GdiPlus::GdiplusStartup(&mut token, &input, null_mut()); // for the smooth rounded shapes
        winrust_common::style::enable_per_monitor_dpi();
        let dpi = GetDpiForSystem() as i32;
        let start = std::env::args().nth(1).map_or(0, |a| page_for(&a));
        let (pg, lay) = (pages(), display::layout()); // read before the borrow: COM calls inside can run the window procedure
        APP.with_borrow_mut(|a| (a.pages, a.page, a.dpi, a.layout) = (pg, start, dpi, lay));
        refresh_fonts();
        let (inst, class) = (GetModuleHandleW(null()), wide("WinRustSettings"));
        let wc = WNDCLASSW { style: 0, lpfnWndProc: Some(proc), cbClsExtra: 0, cbWndExtra: 0, hInstance: inst, hIcon: LoadIconW(inst, 1 as _), hCursor: LoadCursorW(null_mut(), IDC_ARROW), hbrBackground: null_mut(), lpszMenuName: null(), lpszClassName: class.as_ptr() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(0, class.as_ptr(), wide(t!("Параметры", "Settings", ja: "設定", pt: "Configurações", zh: "设置")).as_ptr(), WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN, CW_USEDEFAULT, CW_USEDEFAULT, 1020 * dpi / 96, 680 * dpi / 96, null_mut(), null_mut(), inst, null());
        frame(hwnd);
        MAIN.store(hwnd as isize, std::sync::atomic::Ordering::Relaxed);
        wifi::watch(hwnd);
        goto(hwnd, start); // reads the page fresh and starts what it needs (a Wi-Fi scan, the Bluetooth lists)
        SetTimer(hwnd, 2, 4000, None);
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_state_follows_value_and_default() {
        assert!(is_on(Some(0), 0, 1)); // dark theme: value 0 is "on"
        assert!(!is_on(Some(1), 0, 1));
        assert!(!is_on(None, 0, 1)); // no value: light theme
        assert!(!is_on(None, 1, 0)); // accent on title bars is off by default
    }

    #[test]
    fn rows_are_hit_by_position() {
        assert_eq!(row_at(10, 76, 52, 3), None); // above the first row
        assert_eq!(row_at(76, 76, 52, 3), Some(0));
        assert_eq!(row_at(76 + 52 * 2 + 51, 76, 52, 3), Some(2));
        assert_eq!(row_at(76 + 52 * 3, 76, 52, 3), None); // below the last row
    }

    #[test]
    fn short_pages_do_not_scroll_and_long_ones_stop_at_the_end() {
        assert_eq!(max_scroll(3, 620), 0);
        assert_eq!(max_scroll(20, 620), ROWS_TOP + ROW_H * 20 + 24 - 620);
    }

    #[test]
    fn every_page_has_its_keys() {
        assert_eq!(pages().len(), PAGE_KEYS.len());
        assert_eq!(page_for("ms-settings:network-status"), 3);
    }

    #[test]
    fn the_arrangement_picture_maps_both_ways_and_keeps_displays_inside() {
        let mons = [display::Mon { x: 0, y: 0, w: 1920, h: 1080, primary: true }, display::Mon { x: 1920, y: 0, w: 1280, h: 1024, primary: false }];
        let bx = RECT { left: 100, top: 20, right: 500, bottom: 180 };
        let m = arr_map(&mons, bx);
        let (x0, y0) = m.dev(0, 0);
        let (x1, y1) = m.dev(3200, 1080);
        assert!(x0 >= bx.left && y0 >= bx.top && x1 <= bx.right && y1 <= bx.bottom);
        let (bx2, by2) = m.dev(1920, 500);
        assert!((m.desk(bx2, by2).0 - 1920).abs() <= 8 && (m.desk(bx2, by2).1 - 500).abs() <= 8); // round trip within a few pixels
    }

    #[test]
    fn slider_maps_position_to_whole_percent() {
        assert_eq!(slider_value(100, 100, 300), 0.0);
        assert_eq!(slider_value(200, 100, 300), 0.5);
        assert_eq!(slider_value(900, 100, 300), 1.0); // dragged past the end
        assert_eq!(slider_value(-5, 100, 300), 0.0);
    }

    #[test]
    fn names_and_pages() {
        assert_eq!(os_name("Windows 10 Pro", 26100), "Windows 11 Pro");
        assert_eq!(os_name("Windows 10 Pro", 19045), "Windows 10 Pro");
        assert_eq!(gb(16 << 30), "16.0 GB");
        assert_eq!((page_for("ms-settings:about"), page_for("more"), page_for("ms-settings:display"), page_for("")), (10, 0, 0, 0));
        assert_eq!(page_for("shortcuts"), HOTKEYS_PAGE);
        assert_eq!((page_for("ms-settings:sound"), page_for("ms-settings:personalization-colors")), (1, 7));
        assert_eq!((page_for("bluetooth"), page_for("apps"), page_for("update"), page_for("network")), (BT_PAGE, APPS_PAGE, WU_PAGE, NET_PAGE));
        assert_eq!((page_for("ms-settings:powersleep"), page_for("ms-settings:storagesense")), (2, 2));
    }
}
