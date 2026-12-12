//! The installer window: Soft Minimalist UI (generous whitespace, rounded cards, muted palette, adaptive light/dark).
//! One back buffer per paint: GDI+ for anti-aliased rounded cards and pills, GDI ClearType for crisp text.
use crate::*;

// ---------- drawing ----------

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// COLORREF (0x00BBGGRR) + alpha -> GDI+ ARGB.
pub(crate) const fn argb(c: u32, a: u8) -> u32 {
    (a as u32) << 24 | (c & 255) << 16 | (c >> 8 & 255) << 8 | (c >> 16 & 255)
}

pub(crate) fn lerp(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let m = |sh: u32| (((a >> sh & 255) as f32) * (1.0 - t) + ((b >> sh & 255) as f32) * t).round() as u32;
    m(0) | m(8) << 8 | m(16) << 16
}

pub(crate) type Box4 = [f32; 4]; // left, top, right, bottom in logical px

#[derive(Clone, Copy)]
struct Palette {
    light: bool,
    bg: u32,
    side: u32,
    card: u32,
    card_hover: u32,
    border: u32,
    sep: u32,
    text: u32,
    dim: u32,
    accent: u32,
    accent_soft: u32,
    on_accent: u32,
    pill: u32,
    good: u32,
    bad: u32,
}

thread_local! {
    /// None = follow winrust_common::style::light(), Some(bool) = user toggled light/dark inside the installer.
    static LIGHT_OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
}

fn is_light() -> bool {
    LIGHT_OVERRIDE.get().unwrap_or_else(winrust_common::style::light)
}

fn palette() -> Palette {
    if is_light() {
        let bg = rgb(246, 245, 241);
        let accent = rgb(88, 134, 194);
        let text = rgb(36, 38, 43);
        Palette {
            light: true,
            bg,
            side: rgb(239, 237, 231),
            card: rgb(255, 255, 254),
            card_hover: rgb(249, 248, 244),
            border: rgb(225, 222, 215),
            sep: rgb(233, 230, 224),
            text,
            dim: rgb(118, 122, 132),
            accent,
            accent_soft: lerp(rgb(255, 255, 254), accent, 0.11),
            on_accent: rgb(255, 255, 255),
            pill: rgb(234, 231, 224),
            good: rgb(54, 158, 104),
            bad: rgb(206, 82, 82),
        }
    } else {
        let bg = rgb(25, 27, 31);
        let accent = rgb(110, 162, 224);
        let text = rgb(238, 240, 244);
        let card = rgb(34, 37, 43);
        Palette {
            light: false,
            bg,
            side: rgb(20, 22, 26),
            card,
            card_hover: rgb(42, 46, 54),
            border: rgb(52, 56, 65),
            sep: rgb(45, 49, 57),
            text,
            dim: rgb(146, 152, 164),
            accent,
            accent_soft: lerp(card, accent, 0.15),
            on_accent: rgb(18, 21, 26),
            pill: rgb(41, 45, 52),
            good: winrust_common::style::GOOD,
            bad: winrust_common::style::BAD,
        }
    }
}

/// Applies matching title-bar & corner styling (Windows 11; ignored gracefully on Windows 10).
pub(crate) unsafe fn apply_frame(hwnd: HWND) {
    let p = palette();
    let dark: i32 = if p.light { 0 } else { 1 };
    let cap = p.bg;
    let txt = p.text;
    let brd = p.border;
    let corner: i32 = 2; // DWMWCP_ROUND
    DwmSetWindowAttribute(hwnd, 20, &dark as *const i32 as *const _, 4);
    DwmSetWindowAttribute(hwnd, 35, &cap as *const u32 as *const _, 4);
    DwmSetWindowAttribute(hwnd, 36, &txt as *const u32 as *const _, 4);
    DwmSetWindowAttribute(hwnd, 34, &brd as *const u32 as *const _, 4);
    DwmSetWindowAttribute(hwnd, 33, &corner as *const i32 as *const _, 4);
}

pub(crate) struct Ui {
    dc: HDC,
    g: *mut GpGraphics,
    s: f32,
}
impl Ui {
    fn px(&self, v: f32) -> i32 {
        (v * self.s).round() as i32
    }
    unsafe fn shape(&self, b: Box4, rad: f32, color: u32) {
        let (s, mut path) = (self.s, null_mut::<GpPath>());
        let (x, y, w, h) = (b[0] * s, b[1] * s, (b[2] - b[0]) * s, (b[3] - b[1]) * s);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let d = (rad * 2.0 * s).min(h).min(w).max(0.01);
        GdipCreatePath(FillModeAlternate, &mut path);
        GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(path);
        let mut br = null_mut::<GpSolidFill>();
        GdipCreateSolidFill(color, &mut br);
        GdipFillPath(self.g, br as *mut GpBrush, path);
        GdipDeleteBrush(br as *mut GpBrush);
        GdipDeletePath(path);
    }
    /// Rounded box with a 1 px outline (`line` == `fill` for none).
    unsafe fn round(&self, b: Box4, rad: f32, fill: u32, line: u32) {
        if line != fill {
            self.shape(b, rad, argb(line, 255));
            let i = 1.0 / self.s;
            self.shape([b[0] + i, b[1] + i, b[2] - i, b[3] - i], (rad - i).max(0.0), argb(fill, 255));
        } else {
            self.shape(b, rad, argb(fill, 255));
        }
    }
    /// Soft card with subtle drop shadow on light mode and crisp 1px border.
    unsafe fn card(&self, b: Box4, rad: f32, fill: u32, line: u32, light: bool) {
        if light {
            self.shape([b[0], b[1] + 2.0, b[2], b[3] + 3.0], rad + 1.0, argb(rgb(40, 38, 34), 14));
        }
        self.round(b, rad, fill, line);
    }
    unsafe fn font(&self, size: f32, weight: i32, face: &str) -> HFONT {
        CreateFontW(-self.px(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide(face).as_ptr())
    }
    unsafe fn text_in(&self, s: &str, b: Box4, size: f32, weight: i32, color: u32, flags: u32, face: &str) {
        let f = self.font(size, weight, face);
        let of = SelectObject(self.dc, f);
        SetTextColor(self.dc, color);
        SetBkMode(self.dc, TRANSPARENT as i32);
        let mut r = RECT { left: self.px(b[0]), top: self.px(b[1]), right: self.px(b[2]), bottom: self.px(b[3]) };
        DrawTextW(self.dc, wide(s).as_ptr(), -1, &mut r, flags | DT_NOPREFIX);
        SelectObject(self.dc, of);
        DeleteObject(f);
    }
    unsafe fn text(&self, s: &str, b: Box4, size: f32, weight: i32, color: u32, flags: u32) {
        self.text_in(s, b, size, weight, color, flags, winrust_common::style::sans_face());
    }
    /// Width of a single line of text, logical px.
    unsafe fn width(&self, s: &str, size: f32, weight: i32) -> f32 {
        let f = self.font(size, weight, winrust_common::style::sans_face());
        let of = SelectObject(self.dc, f);
        let mut r: RECT = zeroed();
        DrawTextW(self.dc, wide(s).as_ptr(), -1, &mut r, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(self.dc, of);
        DeleteObject(f);
        r.right as f32 / self.s
    }
}

// ---------- layout (logical px) ----------

pub(crate) const WIN_W: f32 = 900.0;
pub(crate) const WIN_H: f32 = 680.0;
const SIDE_W: f32 = 228.0;
const PAD: f32 = 36.0;
const X0: f32 = SIDE_W + PAD;
const X1: f32 = WIN_W - PAD;
const TOP_BAR_Y: f32 = 20.0;
const FOOT_Y: f32 = WIN_H - 76.0;
pub(crate) const BTN_H: f32 = 38.0;
const BTN_Y: f32 = WIN_H - 56.0;
pub(crate) const BTN_W: f32 = 138.0;

pub(crate) const N_READY: usize = {
    let (mut n, mut i) = (0, 0);
    while i < PLUGINS.len() {
        if PLUGINS[i].actions.is_some() && PLUGINS[i].bulk {
            n += 1;
        }
        i += 1;
    }
    n
};
pub(crate) const N_EXTRA: usize = {
    let (mut n, mut i) = (0, 0);
    while i < PLUGINS.len() {
        if PLUGINS[i].actions.is_some() && !PLUGINS[i].bulk {
            n += 1;
        }
        i += 1;
    }
    n
};

// Component list (scrollable viewport on Page 1)
pub(crate) const ROW_H: f32 = 38.0;
const LIST_VIEW_TOP: f32 = 178.0;
const LIST_VIEW_BOT: f32 = FOOT_Y - 72.0;
const CORE_SEC_H: f32 = 24.0;
const EXTRA_GAP: f32 = 18.0;
const EXTRA_HEAD_H: f32 = 26.0;
const NOTE_Y: f32 = FOOT_Y - 62.0;

// Clickable IDs
pub(crate) const ID_MAIN: usize = 0;
pub(crate) const ID_ROLLBACK: usize = 1;
pub(crate) const ID_OK: usize = 2;
pub(crate) const ID_CANCEL: usize = 3;
pub(crate) const ID_SWITCH: usize = 4;
pub(crate) const ID_GEAR: usize = 5;
pub(crate) const ID_LANG: usize = 6;
pub(crate) const ID_SHELL: usize = 7;
pub(crate) const ID_ALL: usize = 8;
pub(crate) const ID_UPDATE: usize = 9;
const ID_BACK: usize = 10;
const ID_EXPRESS: usize = 11;
const ID_CUSTOM: usize = 12;
const ID_TRY: usize = 13;
const ID_THEME: usize = 14;
const ID_LOG: usize = 15;
const ID_PRESET_REC: usize = 16;
const ID_PRESET_MIN: usize = 17;
const ID_COPY_SUMMARY: usize = 18;
const ID_STEP_0: usize = 20;
const ID_STEP_1: usize = 21;
const ID_MODE_BASE: usize = 30; // +0..3 (Theme/Light/Dark/System)
const ID_SIDE_BASE: usize = 40; // +0..4 (Bottom/Top/Left/Right)
pub(crate) const ID_CHECK: usize = 100; // + plugin index
pub(crate) const STARTING: usize = usize::MAX - 1;

thread_local! {
    static PAGE: Cell<u8> = const { Cell::new(0) }; // 0 options, 1 components, 2 working, 3 done
    static CUSTOM: Cell<bool> = const { Cell::new(false) };
    static REMOVING_ALL: Cell<bool> = const { Cell::new(false) };
    static SCROLL: Cell<f32> = const { Cell::new(0.0) }; // Page 1 component list scroll (logical px)
}

/// What the last job did, (plugin, install?, error) in order: the done page lists it.
pub(crate) static RESULTS: Mutex<Vec<(usize, bool, Option<String>)>> = Mutex::new(Vec::new());
/// The running job's steps, (plugin, install?) in order: the progress page reads it.
pub(crate) static STEPS: Mutex<Vec<(usize, bool)>> = Mutex::new(Vec::new());

pub(crate) fn ready() -> impl Iterator<Item = usize> {
    (0..PLUGINS.len()).filter(|&i| PLUGINS[i].actions.is_some() && PLUGINS[i].bulk)
}

pub(crate) fn extras() -> impl Iterator<Item = usize> {
    (0..PLUGINS.len()).filter(|&i| PLUGINS[i].actions.is_some() && !PLUGINS[i].bulk)
}

pub(crate) fn rows() -> impl Iterator<Item = usize> {
    ready().chain(extras())
}

pub(crate) fn chosen() -> impl Iterator<Item = usize> {
    rows().filter(|&i| SELECTED[i].load(Relaxed))
}

pub(crate) fn diff() -> (Vec<usize>, Vec<usize>) {
    plan(&rows().collect::<Vec<_>>(), |i| INSTALLED[i].load(Relaxed), |i| SELECTED[i].load(Relaxed))
}

pub(crate) fn reset_selection() {
    for i in ready() {
        SELECTED[i].store(selected_by_default(PLUGINS[i].name, INSTALLED[i].load(Relaxed)), Relaxed);
    }
    for i in extras() {
        SELECTED[i].store(INSTALLED[i].load(Relaxed), Relaxed);
    }
}

fn express_adds() -> Vec<usize> {
    rows().filter(|&i| !INSTALLED[i].load(Relaxed) && express_pick(PLUGINS[i].name, PLUGINS[i].bulk, false)).collect()
}

fn list_content_h() -> f32 {
    let core_h = CORE_SEC_H + N_READY as f32 * ROW_H;
    let extra_h = if N_EXTRA > 0 { EXTRA_GAP + EXTRA_HEAD_H + N_EXTRA as f32 * ROW_H } else { 0.0 };
    core_h + extra_h + 8.0
}

fn max_list_scroll() -> f32 {
    (list_content_h() - (LIST_VIEW_BOT - LIST_VIEW_TOP)).max(0.0)
}

// ---------- geometry ----------

fn primary_box() -> Box4 {
    [X1 - BTN_W, BTN_Y, X1, BTN_Y + BTN_H]
}

fn back_box() -> Box4 {
    let p = primary_box();
    [p[0] - 12.0 - 116.0, p[1], p[0] - 12.0, p[3]]
}

pub(crate) fn rollback_box(_w: f32) -> Box4 {
    [X0, BTN_Y, X0 + 166.0, BTN_Y + BTN_H]
}

fn try_box() -> Box4 {
    [X0, BTN_Y, X0 + 250.0, BTN_Y + BTN_H]
}

fn finish_log_box() -> Box4 {
    [X0, BTN_Y, X0 + 126.0, BTN_Y + BTN_H]
}

fn finish_copy_box() -> Box4 {
    [X0 + 136.0, BTN_Y, X0 + 262.0, BTN_Y + BTN_H]
}

fn card_box(k: usize) -> Box4 {
    let t = 224.0 + k as f32 * 130.0;
    [X0, t, X1, t + 114.0]
}

/// Top-bar pills on the right: Language, Log, Light/Dark theme toggle.
pub(crate) fn lang_box(_w: f32) -> Box4 {
    [X1 - 134.0, TOP_BAR_Y, X1, TOP_BAR_Y + 32.0]
}

fn theme_box() -> Box4 {
    [X1 - 134.0 - 10.0 - 34.0, TOP_BAR_Y, X1 - 134.0 - 10.0, TOP_BAR_Y + 32.0]
}

fn log_top_box() -> Box4 {
    let tb = theme_box();
    [tb[0] - 10.0 - 82.0, TOP_BAR_Y, tb[0] - 10.0, TOP_BAR_Y + 32.0]
}

/// Sidebar step pill box.
fn step_box(k: usize) -> Box4 {
    let y = 112.0 + k as f32 * 52.0;
    [16.0, y, SIDE_W - 16.0, y + 42.0]
}

pub(crate) fn update_box(_w: f32) -> Box4 {
    [18.0, WIN_H - 96.0, SIDE_W - 18.0, WIN_H - 64.0]
}

/// Preset pills above the component list on Page 1.
fn preset_box(idx: usize) -> Box4 {
    // right-aligned: [Rec] [Min] [All/None]
    let ws = [74.0, 74.0, 86.0];
    let gap = 8.0;
    let total: f32 = ws.iter().sum::<f32>() + gap * 2.0;
    let mut x = X1 - total;
    for k in 0..idx {
        x += ws[k] + gap;
    }
    [x, LIST_VIEW_TOP - 32.0, x + ws[idx], LIST_VIEW_TOP - 8.0]
}

pub(crate) fn row_box(k: usize, _w: f32) -> Box4 {
    let sc = SCROLL.get();
    let y = if k < N_READY {
        LIST_VIEW_TOP + CORE_SEC_H + k as f32 * ROW_H - sc
    } else {
        LIST_VIEW_TOP + CORE_SEC_H + N_READY as f32 * ROW_H + EXTRA_GAP + EXTRA_HEAD_H + (k - N_READY) as f32 * ROW_H - sc
    };
    [X0, y, X1 - 8.0, y + ROW_H]
}

const NAME_X: f32 = X0 + 74.0;
const DESC_X: f32 = X0 + 252.0;

pub(crate) fn gear_box(w: f32) -> Option<(usize, Box4)> {
    let (k, i) = ready().enumerate().find(|&(_, i)| PLUGINS[i].settings)?;
    let r = row_box(k, w);
    Some((i, [DESC_X - 34.0, r[1] + 6.0, DESC_X - 8.0, r[3] - 6.0]))
}

pub(crate) fn dialog_boxes(w: f32) -> (Box4, Box4, Box4) {
    let (dw, dh) = (560.0, 460.0);
    let (l, t) = ((w - dw) / 2.0, (WIN_H - dh) / 2.0);
    let (bt, r) = (t + dh - 24.0 - BTN_H, l + dw - 24.0);
    ([l, t, l + dw, t + dh], [r - BTN_W - 10.0 - 116.0, bt, r - BTN_W - 10.0, bt + BTN_H], [r - BTN_W, bt, r, bt + BTN_H])
}

pub(crate) fn switch_box(w: f32) -> Box4 {
    let (d, _, _) = dialog_boxes(w);
    let mid = d[1] + 74.0 + 30.0;
    [d[2] - 28.0 - 16.0 - 44.0, mid - 12.0, d[2] - 28.0 - 16.0, mid + 12.0]
}

pub(crate) fn shell_switch_box(w: f32) -> Box4 {
    let b = switch_box(w);
    [b[0], b[1] + 60.0, b[2], b[3] + 60.0]
}

fn modal_chip_box(w: f32, row_y: f32, idx: usize, count: usize) -> Box4 {
    let (d, _, _) = dialog_boxes(w);
    let (l, r) = (d[0] + 28.0 + 16.0, d[2] - 28.0 - 16.0);
    let gap = 8.0;
    let cw = (r - l - gap * (count as f32 - 1.0)) / count as f32;
    let x = l + idx as f32 * (cw + gap);
    [x, row_y, x + cw, row_y + 30.0]
}

fn explorer_idx() -> Option<usize> {
    PLUGINS.iter().position(|p| p.name == crate::selection::RUST_EXPLORER)
}

const LANG_ITEM_H: f32 = 30.0;
const LANG_LIST: &str = "WinRustLangList";

pub(crate) fn scale() -> f32 {
    unsafe {
        let dc = GetDC(null_mut());
        let mut s = GetDeviceCaps(dc, LOGPIXELSX as i32) as f32 / 96.0;
        ReleaseDC(null_mut(), dc);
        let mut wa: RECT = zeroed();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut _ as *mut _, 0) != 0 {
            let frame = GetSystemMetrics(SM_CYCAPTION) + 2 * GetSystemMetrics(SM_CYFIXEDFRAME) + 12;
            s = s.min(((wa.bottom - wa.top - frame) as f32 / WIN_H).max(0.5));
        }
        s
    }
}

// ---------- soft controls ----------

/// Button: 0 = primary accent pill, 1 = soft secondary pill, 2 = danger coral pill, 3 = disabled, 4 = soft tonal ghost.
unsafe fn button(ui: &Ui, p: &Palette, b: Box4, label: &str, kind: u8, hot: bool) {
    let (fill, line, fg, wt) = match kind {
        0 => (p.accent, p.accent, p.on_accent, 600),
        1 => (p.card, p.border, p.text, 500),
        2 => (p.bad, p.bad, rgb(255, 255, 255), 600),
        4 => (p.pill, p.pill, p.accent, 600),
        _ => (p.pill, p.pill, lerp(p.dim, p.bg, 0.25), 500),
    };
    let (fill, line) = if hot && kind != 3 {
        if kind == 0 || kind == 2 {
            (lerp(fill, if p.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) }, 0.10), lerp(line, if p.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) }, 0.10))
        } else {
            (lerp(fill, p.accent, 0.10), lerp(line, p.accent, 0.35))
        }
    } else {
        (fill, line)
    };
    let rad = (b[3] - b[1]) * 0.48;
    ui.round(b, rad, fill, line);
    ui.text(label, b, 13.0, wt, fg, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
}

unsafe fn switch(ui: &Ui, p: &Palette, b: Box4, on: bool, dim: bool) {
    let track = if on { p.accent } else { lerp(p.border, p.dim, 0.35) };
    let track = if dim { lerp(track, p.card, 0.5) } else { track };
    let h = b[3] - b[1];
    ui.round(b, h / 2.0, track, track);
    let k = h - 6.0;
    let x = if on { b[2] - 3.0 - k } else { b[0] + 3.0 };
    ui.round([x, b[1] + 3.0, x + k, b[3] - 3.0], k / 2.0, rgb(255, 255, 255), rgb(255, 255, 255));
}

unsafe fn check(ui: &Ui, p: &Palette, b: Box4, on: bool, dim: bool) {
    let c = if dim { lerp(p.accent, p.bg, 0.45) } else { p.accent };
    if on {
        ui.round(b, 6.0, c, c);
        ui.text_in("\u{E73E}", b, 11.0, 700, p.on_accent, DT_CENTER | DT_VCENTER | DT_SINGLELINE, winrust_common::style::icon_face());
    } else {
        ui.round(b, 6.0, p.card, if dim { p.sep } else { lerp(p.border, p.dim, 0.45) });
    }
}

unsafe fn radio(ui: &Ui, p: &Palette, x: f32, y: f32, on: bool) {
    let r = 9.5;
    ui.round([x - r, y - r, x + r, y + r], r, if on { p.accent } else { p.card }, if on { p.accent } else { lerp(p.border, p.dim, 0.4) });
    if on {
        ui.round([x - 3.8, y - 3.8, x + 3.8, y + 3.8], 3.8, p.on_accent, p.on_accent);
    }
}

/// Soft pastel icon tint for each component.
fn tile_color(name: &str, light: bool) -> u32 {
    let c = match name {
        "rust-search" => rgb(96, 152, 220),
        "rtaskmgr-win32" => rgb(82, 178, 128),
        "topbar" => rgb(128, 126, 212),
        "rust-explorer" | "rust-explorer-app" => rgb(216, 156, 78),
        "wiztree" => rgb(172, 118, 210),
        "photoview" => rgb(216, 108, 136),
        "rust-settings" => rgb(98, 168, 186),
        "debloat" => rgb(96, 172, 206),
        "purge" => rgb(214, 102, 100),
        _ => rgb(142, 146, 156),
    };
    if light { lerp(c, rgb(24, 28, 34), 0.14) } else { c }
}

unsafe fn pill_badge(ui: &Ui, b: Box4, label: &str, fg: u32, bg: u32) {
    let rad = (b[3] - b[1]) / 2.0;
    ui.round(b, rad, bg, bg);
    ui.text(label, b, 11.5, 600, fg, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
}

unsafe fn page_title(ui: &Ui, p: &Palette, t: &str, sub: &str) {
    ui.text(t, [X0, 74.0, X1, 108.0], 24.0, 600, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    ui.text(sub, [X0, 110.0, X1, 134.0], 13.0, 400, p.dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
}

unsafe fn note_card(ui: &Ui, p: &Palette, text: &str, tone: Option<bool>) {
    let box4 = [X0, NOTE_Y, X1, FOOT_Y - 10.0];
    let (bg, brd, fg) = match tone {
        Some(true) => (lerp(p.card, p.good, 0.10), lerp(p.border, p.good, 0.35), p.good),
        Some(false) => (lerp(p.card, p.bad, 0.10), lerp(p.border, p.bad, 0.35), p.bad),
        None => (p.card, p.border, p.dim),
    };
    ui.round(box4, 10.0, bg, brd);
    ui.text(text, [box4[0] + 14.0, box4[1] + 7.0, box4[2] - 14.0, box4[3] - 7.0], 12.0, 400, fg, DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS);
}

fn names(v: &[usize]) -> String {
    v.iter().map(|&i| PLUGINS[i].name).collect::<Vec<_>>().join(", ")
}

fn log_path() -> PathBuf {
    program_data().join("plugin-launcher").join("install.log")
}

fn open_install_log() -> Result<(), String> {
    let path = log_path();
    if !path.is_file() {
        return Err(t!("Файл журнала ещё не создан.", "No install log has been created yet.", ja: "インストール ログはまだ作成されていません。", pt: "Nenhum log de instalação foi criado ainda.", zh: "尚未生成安装日志文件。").into());
    }
    Command::new("notepad.exe").arg(&path).spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn build_summary_text() -> String {
    let mut lines = vec![format!("WinRust {}", update::current())];
    let (msg, ok) = MSG.lock().unwrap().clone();
    lines.push(format!("Status: {}", if ok { "OK" } else { "FAILED" }));
    if !msg.is_empty() {
        lines.push(msg);
    }
    for (i, install, err) in RESULTS.lock().unwrap().iter() {
        let act = if *install { "install" } else { "remove" };
        match err {
            Some(e) => lines.push(format!("- {} ({act}): FAILED - {e}", PLUGINS[*i].name)),
            None => lines.push(format!("- {} ({act}): OK", PLUGINS[*i].name)),
        }
    }
    lines.join("\r\n")
}

// ---------- paint ----------

pub(crate) unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = zeroed();
    GetClientRect(hwnd, &mut rc);
    let (cw, ch) = (rc.right, rc.bottom);
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, cw, ch);
    let ob = SelectObject(mem, bmp);
    let s = scale();
    let p = palette();
    let bgb = CreateSolidBrush(p.bg);
    FillRect(mem, &rc, bgb);
    DeleteObject(bgb);
    let mut g = null_mut::<GpGraphics>();
    GdipCreateFromHDC(mem, &mut g);
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    let ui = Ui { dc: mem, g, s };
    let w = cw as f32 / s;
    let hover = HOVER.get();
    let hot = |id: usize| hover == Some(id);
    let icons = winrust_common::style::icon_face();
    let hair = 1.0 / s;
    let page = PAGE.get();
    let custom = CUSTOM.get();
    let n_inst = rows().filter(|&i| INSTALLED[i].load(Relaxed)).count();

    // ---------- Left Navigation Rail ----------
    ui.shape([0.0, 0.0, SIDE_W, WIN_H + 1.0], 0.0, argb(p.side, 255));
    ui.shape([SIDE_W - hair, 0.0, SIDE_W, WIN_H + 1.0], 0.0, argb(p.border, 255));

    // Brand emblem (soft rounded squircle)
    let mark = [22.0, 24.0, 58.0, 60.0];
    ui.round(mark, 11.0, p.accent, p.accent);
    ui.text("W", mark, 18.0, 700, p.on_accent, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    ui.text("WinRust", [68.0, 22.0, SIDE_W - 14.0, 44.0], 17.5, 700, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    ui.text(t!("Мастер установки", "Setup Assistant", ja: "セットアップ", pt: "Assistente", zh: "安装与管理"), [68.0, 43.0, SIDE_W - 14.0, 60.0], 11.5, 400, p.dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

    // Subtle vertical connector line behind steps
    ui.shape([37.5, 134.0, 39.0, 134.0 + 3.0 * 52.0], 0.0, argb(p.border, 255));

    let steps_names = [
        t!("Параметры", "Options", ja: "オプション", pt: "Opções", zh: "安装选项"),
        t!("Компоненты", "Components", ja: "コンポーネント", pt: "Componentes", zh: "组件管理"),
        t!("Установка", "Installing", ja: "インストール", pt: "Instalação", zh: "执行进度"),
        t!("Готово", "Summary", ja: "完了", pt: "Resumo", zh: "完成摘要"),
    ];
    for (k, label) in steps_names.iter().enumerate() {
        let sb = step_box(k);
        let cur = k as u8 == page;
        let done = (k as u8) < page;
        let clickable = !BUSY.load(Relaxed) && k <= 1 && page <= 1;
        let hovered = clickable && hot(ID_STEP_0 + k);
        if cur {
            ui.round(sb, 12.0, p.card, p.border);
        } else if hovered {
            ui.round(sb, 12.0, lerp(p.side, p.text, 0.05), lerp(p.side, p.text, 0.05));
        }
        let c = [sb[0] + 11.0, sb[1] + 10.0, sb[0] + 33.0, sb[1] + 32.0];
        if done {
            ui.round(c, 11.0, p.accent, p.accent);
            ui.text_in("\u{E73E}", c, 9.5, 700, p.on_accent, DT_CENTER | DT_VCENTER | DT_SINGLELINE, icons);
        } else if cur {
            ui.round(c, 11.0, p.accent_soft, p.accent);
            ui.text(&(k + 1).to_string(), c, 11.0, 700, p.accent, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        } else {
            ui.round(c, 11.0, p.side, p.border);
            ui.text(&(k + 1).to_string(), c, 11.0, 500, p.dim, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
        let fg = if cur { p.text } else if done { lerp(p.text, p.dim, 0.35) } else { p.dim };
        ui.text(label, [sb[0] + 44.0, sb[1], sb[2] - 10.0, sb[3]], 13.5, if cur { 600 } else { 400 }, fg, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    }

    // Bottom rail: update pill + status card
    if let Some(v) = update::NEWER.lock().unwrap().clone() {
        let ub = update_box(w);
        ui.round(ub, 10.0, if hot(ID_UPDATE) { lerp(p.accent_soft, p.accent, 0.16) } else { p.accent_soft }, lerp(p.border, p.accent, 0.35));
        let t = tf!("Обновление {} ›", "Update {} ›", ja: "更新 {} ›", pt: "Atualizar {} ›", zh: "新版本 {} ›", v);
        ui.text(&t, [ub[0] + 10.0, ub[1], ub[2] - 10.0, ub[3]], 12.0, 600, p.accent, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    }
    let foot_card = [18.0, WIN_H - 56.0, SIDE_W - 18.0, WIN_H - 18.0];
    ui.round(foot_card, 10.0, p.card, p.border);
    let inst_badge = tf!("Уст.: {}", "{} installed", ja: "{} 導入済", pt: "{} inst.", zh: "已装 {} 项", n_inst);
    ui.text(&update::current(), [foot_card[0] + 12.0, foot_card[1], foot_card[0] + 74.0, foot_card[3]], 11.5, 600, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    ui.text(&inst_badge, [foot_card[0] + 74.0, foot_card[1], foot_card[2] - 12.0, foot_card[3]], 11.5, 400, p.dim, DT_RIGHT | DT_SINGLELINE | DT_VCENTER);

    // ---------- Top Utility Pills (right side of main area) ----------
    // Open Log pill
    let lgb = log_top_box();
    ui.round(lgb, 16.0, if hot(ID_LOG) { p.card_hover } else { p.card }, if hot(ID_LOG) { lerp(p.border, p.accent, 0.4) } else { p.border });
    ui.text_in("\u{E8A5}", [lgb[0] + 10.0, lgb[1], lgb[0] + 26.0, lgb[3]], 12.0, 400, p.dim, DT_CENTER | DT_VCENTER | DT_SINGLELINE, icons);
    ui.text(t!("Лог", "Log", ja: "ログ", pt: "Log", zh: "日志"), [lgb[0] + 28.0, lgb[1], lgb[2] - 10.0, lgb[3]], 12.0, 500, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER);

    // Light/Dark toggle pill
    let thb = theme_box();
    ui.round(thb, 16.0, if hot(ID_THEME) { p.card_hover } else { p.card }, if hot(ID_THEME) { lerp(p.border, p.accent, 0.4) } else { p.border });
    ui.text_in(if p.light { "\u{E708}" } else { "\u{E706}" }, thb, 13.0, 400, p.text, DT_CENTER | DT_VCENTER | DT_SINGLELINE, icons);

    // Language dropdown pill
    let lb = lang_box(w);
    let open = LANG_OPEN.get().is_some();
    ui.round(lb, 16.0, if hot(ID_LANG) || open { p.card_hover } else { p.card }, if open { p.accent } else if hot(ID_LANG) { lerp(p.border, p.accent, 0.4) } else { p.border });
    ui.text_in("\u{E774}", [lb[0] + 10.0, lb[1], lb[0] + 26.0, lb[3]], 12.0, 400, p.dim, DT_CENTER | DT_VCENTER | DT_SINGLELINE, icons);
    ui.text(i18n::lang().name(), [lb[0] + 28.0, lb[1], lb[2] - 24.0, lb[3]], 12.5, 500, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    ui.text_in(if open { "\u{E70E}" } else { "\u{E70D}" }, [lb[2] - 22.0, lb[1], lb[2] - 8.0, lb[3]], 9.0, 400, p.dim, DT_RIGHT | DT_SINGLELINE | DT_VCENTER, icons);

    // Subtle footer divider
    ui.shape([SIDE_W + 24.0, FOOT_Y, w - 24.0, FOOT_Y + hair], 0.0, argb(p.sep, 255));

    // ---------- Page Content ----------
    match page {
        0 => {
            let sub = if n_inst == 0 {
                t!("Выберите, как установить WinRust на этот компьютер.", "Choose how you would like to install WinRust on this PC.", ja: "WinRust のインストール方法を選んでください。", pt: "Escolha como instalar a WinRust neste computador.", zh: "选择将 WinRust 安装到此电脑的方式。").to_string()
            } else {
                tf!("Сейчас установлено компонентов: {}. Выберите дальнейшее действие.", "{} components are currently installed. Choose how to proceed.", ja: "現在 {} 個のコンポーネントが導入済みです。操作を選んでください。", pt: "{} componentes estão instalados. Escolha o que fazer.", zh: "当前已安装 {} 个组件，请选择接下来的操作。", n_inst)
            };
            page_title(&ui, &p, t!("Добро пожаловать", "Welcome to WinRust", ja: "WinRust セットアップ", pt: "Bem-vindo ao WinRust", zh: "安装选项"), &sub);

            // Environment status pills
            let admin = winrust_common::proc::elevated();
            let chips = [
                (
                    if admin { "\u{E73E}" } else { "\u{E7BA}" },
                    if admin { t!("Права администратора", "Administrator ready", ja: "管理者権限あり", pt: "Administrador", zh: "已获管理员权限") } else { t!("Нет прав администратора", "Admin required", ja: "管理者権限なし", pt: "Sem administrador", zh: "需要管理员权限") },
                    if admin { p.good } else { p.bad },
                ),
                (
                    "\u{E81C}",
                    t!("Авто-точка восстановления", "Auto restore point", ja: "復元ポイントを自動作成", pt: "Ponto de restauração", zh: "自动创建系统还原点"),
                    p.accent,
                ),
                (
                    "\u{E777}",
                    t!("Полностью обратимо", "Fully reversible", ja: "完全に元に戻せます", pt: "Totalmente reversível", zh: "改动均可一键还原"),
                    p.dim,
                ),
            ];
            let mut cx = X0;
            for (glyph, label, col) in chips {
                let cw_chip = ui.width(label, 12.0, 500) + 38.0;
                if cx + cw_chip > X1 {
                    break;
                }
                let cb = [cx, 152.0, cx + cw_chip, 182.0];
                ui.round(cb, 15.0, lerp(p.card, col, 0.08), lerp(p.border, col, 0.25));
                ui.text_in(glyph, [cb[0] + 10.0, cb[1], cb[0] + 26.0, cb[3]], 11.0, 600, col, DT_CENTER | DT_VCENTER | DT_SINGLELINE, icons);
                ui.text(label, [cb[0] + 28.0, cb[1], cb[2] - 10.0, cb[3]], 12.0, 500, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                cx += cw_chip + 10.0;
            }

            let adds = express_adds();
            let express_text = if adds.is_empty() {
                t!("Всё рекомендуемое уже установлено: компоненты обновятся из этой версии, а все ваши настройки сохранятся.", "Everything recommended is already installed: existing components will be updated from this version while keeping your settings.", ja: "推奨コンポーネントはすべて導入済みです。設定を保ったままこのバージョンへ更新します。", pt: "Tudo o que é recomendado já está instalado: os componentes serão atualizados mantendo suas configurações.", zh: "推荐组件均已安装：将使用此版本原地更新已安装组件，保留你的全部配置。").to_string()
            } else {
                tf!("Установит: {}. Обычный Проводник и очистка Windows не затрагиваются.", "Installs {}. Regular Explorer and Windows clean-up are left untouched.", ja: "導入対象: {}。エクスプローラーとクリーンアップには触れません。", pt: "Instala: {}. O Explorer comum e a limpeza do Windows ficam intactos.", zh: "将安装：{}。不替换系统资源管理器，也不执行系统清理。", names(&adds))
            };
            let cards = [
                (
                    "\u{E945}",
                    t!("Экспресс-установка", "Express Setup", ja: "クイック インストール", pt: "Instalação Expressa", zh: "快速安装"),
                    t!("Рекомендуется", "Recommended", ja: "おすすめ", pt: "Recomendado", zh: "推荐"),
                    express_text,
                ),
                (
                    "\u{E9E9}",
                    t!("Выборочная установка", "Custom Setup", ja: "カスタム インストール", pt: "Personalizada", zh: "自定义管理"),
                    t!("Гибкий выбор", "Flexible", ja: "詳細設定", pt: "Flexível", zh: "自由勾选"),
                    t!("Выберите компоненты вручную: включая замену Проводника, дополнительные инструменты и удаление уже установленных.", "Pick components yourself, including the Explorer shell replacement, extra cleanup utilities, or removing installed modules.", ja: "エクスプローラーの置換、追加ツール、導入済みコンポーネントの削除まで自由に選べます。", pt: "Escolha cada componente manualmente, incluindo substituir o Explorer, extras ou remover módulos.", zh: "自由勾选或卸载任意组件，包含替换资源管理器外壳、去臃肿及清理工具。").to_string(),
                ),
            ];
            for (k, (glyph, head, tag, text)) in cards.iter().enumerate() {
                let b = card_box(k);
                let sel = custom == (k == 1);
                let h = hot(ID_EXPRESS + k);
                let fill = if sel { p.accent_soft } else if h { p.card_hover } else { p.card };
                let brd = if sel { p.accent } else if h { lerp(p.border, p.accent, 0.45) } else { p.border };
                ui.card(b, 16.0, fill, brd, p.light);

                // Soft circular icon badge
                let icb = [b[0] + 20.0, b[1] + 20.0, b[0] + 62.0, b[1] + 62.0];
                ui.round(icb, 21.0, if sel { p.accent } else { p.pill }, if sel { p.accent } else { p.pill });
                ui.text_in(glyph, icb, 17.0, 400, if sel { p.on_accent } else { p.accent }, DT_CENTER | DT_VCENTER | DT_SINGLELINE, icons);

                // Title + tag pill
                let hw = ui.width(head, 15.5, 600);
                ui.text(head, [b[0] + 78.0, b[1] + 18.0, b[2] - 54.0, b[1] + 42.0], 15.5, 600, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
                let tw = ui.width(tag, 11.0, 600) + 16.0;
                let tx = (b[0] + 78.0 + hw + 10.0).min(b[2] - 46.0 - tw);
                pill_badge(&ui, [tx, b[1] + 20.0, tx + tw, b[1] + 40.0], tag, if sel { p.accent } else { p.dim }, if sel { lerp(p.card, p.accent, 0.16) } else { p.pill });

                // Radio on the right
                radio(&ui, &p, b[2] - 28.0, b[1] + 30.0, sel);

                // Description
                ui.text(text, [b[0] + 78.0, b[1] + 48.0, b[2] - 24.0, b[3] - 14.0], 12.5, 400, p.dim, DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS);
            }

            let (m, ok) = MSG.lock().unwrap().clone();
            if !m.is_empty() {
                note_card(&ui, &p, &m, Some(ok));
            } else {
                note_card(&ui, &p, t!("Все системные параметры сохраняются перед изменением и восстанавливаются при удалении.", "System defaults are backed up before any change and restored cleanly if you uninstall.", ja: "変更前のシステム設定は保存され、アンインストール時に元へ戻ります。", pt: "As configurações originais do sistema são salvas antes de qualquer alteração e restauradas ao remover.", zh: "所有系统默认项都会在更改前备份，卸载时自动恢复原状。"), None);
            }

            if n_inst == 0 {
                button(&ui, &p, try_box(), t!("Попробовать 15 мин без установки", "Try 15 min without installing", ja: "15 分間インストールなしで試す", pt: "Testar 15 min sem instalar", zh: "免安装试用 15 分钟"), 4, hot(ID_TRY));
            } else {
                let rb = rollback_box(w);
                let rf = if hot(ID_ROLLBACK) { lerp(p.card, p.bad, 0.16) } else { lerp(p.card, p.bad, 0.08) };
                ui.round(rb, 19.0, rf, lerp(p.border, p.bad, 0.35));
                ui.text(t!("Удалить WinRust", "Remove WinRust", ja: "WinRust を削除", pt: "Remover WinRust", zh: "全部移除 WinRust"), rb, 13.0, 600, p.bad, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
            let label = if custom {
                t!("Далее →", "Next →", ja: "次へ →", pt: "Avançar →", zh: "下一步 →")
            } else if adds.is_empty() && n_inst > 0 {
                t!("Обновить", "Update", ja: "更新", pt: "Atualizar", zh: "立即更新")
            } else {
                t!("Установить", "Install", ja: "インストール", pt: "Instalar", zh: "开始安装")
            };
            button(&ui, &p, primary_box(), label, 0, hot(ID_MAIN));
        }
        1 => {
            page_title(
                &ui,
                &p,
                t!("Выбор компонентов", "Choose components", ja: "コンポーネントの選択", pt: "Escolher componentes", zh: "自定义组件"),
                t!("Отметьте нужные модули. Снятие галочки с установленного компонента удалит его.", "Select the modules you want. Unticking an installed component will remove it.", ja: "必要なモジュールを選びます。導入済みのチェックを外すと削除されます。", pt: "Marque os módulos desejados. Desmarcar um instalado irá removê-lo.", zh: "勾选要安装的组件；取消勾选已安装组件将执行卸载。"),
            );

            // Preset pills bar above scrollable list
            let presets = [
                (ID_PRESET_REC, t!("Реком.", "Recom.", ja: "推奨", pt: "Recom.", zh: "推荐方案")),
                (ID_PRESET_MIN, t!("Минимум", "Minimal", ja: "最小", pt: "Mínimo", zh: "极简方案")),
                (ID_ALL, if chosen().filter(|&i| PLUGINS[i].bulk).count() == N_READY { t!("Снять все", "Clear all", ja: "全解除", pt: "Limpar", zh: "全不选") } else { t!("Выбрать все", "Select all", ja: "全選択", pt: "Todos", zh: "全选核心") }),
            ];
            let sel_count = chosen().count();
            let count_txt = tf!("Выбрано: {} / {}", "{} of {} selected", ja: "{} / {} 選択中", pt: "{} de {} selecionados", zh: "已选择 {} / {} 项", sel_count, N_READY + N_EXTRA);
            ui.text(&count_txt, [X0, LIST_VIEW_TOP - 32.0, X0 + 220.0, LIST_VIEW_TOP - 8.0], 12.0, 500, p.dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            for (idx, (id, lbl)) in presets.into_iter().enumerate() {
                let pb = preset_box(idx);
                let h = hot(id);
                ui.round(pb, 12.0, if h { p.accent_soft } else { p.card }, if h { p.accent } else { p.border });
                ui.text(lbl, pb, 11.5, 500, if h { p.accent } else { p.text }, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }

            // Scrollable viewport
            let sc = SCROLL.get().clamp(0.0, max_list_scroll());
            SCROLL.set(sc);
            let saved = SaveDC(mem);
            IntersectClipRect(mem, ui.px(X0 - 4.0), ui.px(LIST_VIEW_TOP - 2.0), ui.px(X1 + 4.0), ui.px(LIST_VIEW_BOT + 2.0));

            // Core group caption + card
            let core_head_y = LIST_VIEW_TOP - sc;
            ui.text(t!("Основные модули", "Core modules", ja: "コア モジュール", pt: "Módulos principais", zh: "核心模块"), [X0 + 4.0, core_head_y, X1, core_head_y + CORE_SEC_H - 4.0], 12.0, 600, p.dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            let core_card = [X0, core_head_y + CORE_SEC_H, X1 - 8.0, core_head_y + CORE_SEC_H + N_READY as f32 * ROW_H];
            ui.card(core_card, 14.0, p.card, p.border, p.light);

            // Extras group caption + card
            if N_EXTRA > 0 {
                let ex_head_y = core_card[3] + EXTRA_GAP;
                ui.text(t!("Дополнительные инструменты", "Extra utilities", ja: "追加ツール", pt: "Utilitários extras", zh: "附加与高级工具"), [X0 + 4.0, ex_head_y, X0 + 260.0, ex_head_y + EXTRA_HEAD_H - 4.0], 12.0, 600, p.dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                ui.text(t!("Не входят в быструю установку", "Opt-in only", ja: "手動選択のみ", pt: "Somente manual", zh: "仅在手动勾选时应用"), [X0 + 260.0, ex_head_y, X1 - 12.0, ex_head_y + EXTRA_HEAD_H - 4.0], 11.5, 400, lerp(p.dim, p.bg, 0.2), DT_RIGHT | DT_SINGLELINE | DT_VCENTER);
                let ex_card = [X0, ex_head_y + EXTRA_HEAD_H, X1 - 8.0, ex_head_y + EXTRA_HEAD_H + N_EXTRA as f32 * ROW_H];
                ui.card(ex_card, 14.0, p.card, p.border, p.light);
            }

            let (to_rm, to_add) = diff();
            let gear = gear_box(w);
            for (k, i) in rows().enumerate() {
                let pl = &PLUGINS[i];
                let r = row_box(k, w);
                if r[3] < LIST_VIEW_TOP - 8.0 || r[1] > LIST_VIEW_BOT + 8.0 {
                    continue;
                }
                let mid = (r[1] + r[3]) / 2.0;
                let is_first_in_group = k == 0 || k == N_READY;
                if !is_first_in_group {
                    ui.shape([r[0] + 16.0, r[1], r[2] - 16.0, r[1] + hair], 0.0, argb(p.sep, 255));
                }
                if hot(ID_CHECK + i) {
                    ui.round([r[0] + 4.0, r[1] + 2.0, r[2] - 4.0, r[3] - 2.0], 10.0, p.card_hover, p.card_hover);
                }
                check(&ui, &p, [r[0] + 14.0, mid - 9.0, r[0] + 32.0, mid + 9.0], SELECTED[i].load(Relaxed), locked(i));

                // Soft pastel circular icon badge
                let tc = tile_color(pl.name, p.light);
                let ic = [r[0] + 42.0, mid - 12.0, r[0] + 66.0, mid + 12.0];
                ui.round(ic, 8.0, lerp(p.card, tc, if p.light { 0.14 } else { 0.18 }), lerp(p.card, tc, if p.light { 0.14 } else { 0.18 }));
                ui.text_in(pl.glyph, ic, 12.5, 400, tc, DT_CENTER | DT_VCENTER | DT_SINGLELINE, icons);

                ui.text(pl.name, [NAME_X, r[1], DESC_X - 38.0, r[3]], 13.5, 600, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

                if let Some((_, gb)) = gear.filter(|&(gi, _)| gi == i) {
                    if hot(ID_GEAR) {
                        ui.round(gb, 8.0, p.accent_soft, p.accent_soft);
                    }
                    ui.text_in("\u{E713}", gb, 13.5, 400, if hot(ID_GEAR) { p.accent } else { p.dim }, DT_CENTER | DT_VCENTER | DT_SINGLELINE, icons);
                }

                let installed = INSTALLED[i].load(Relaxed);
                let status = if to_rm.contains(&i) {
                    Some((t!("Удалить", "Remove", ja: "削除", pt: "Remover", zh: "将移除"), p.bad))
                } else if to_add.contains(&i) {
                    Some((t!("Установить", "Install", ja: "追加", pt: "Instalar", zh: "将安装"), p.accent))
                } else if installed {
                    Some((if pl.bulk { t!("Установлен", "Installed", ja: "導入済", pt: "Instalado", zh: "已安装") } else { t!("Применён", "Applied", ja: "適用済", pt: "Aplicado", zh: "已应用") }, p.good))
                } else {
                    None
                };

                let mut right = r[2] - 12.0;
                if let Some((st, col)) = status {
                    let sw = ui.width(st, 11.5, 600) + 16.0;
                    let pb = [right - sw, mid - 10.5, right, mid + 10.5];
                    pill_badge(&ui, pb, st, col, lerp(p.card, col, if p.light { 0.12 } else { 0.16 }));
                    right -= sw + 12.0;
                }
                let desc = pl.desc.get();
                let short = desc.split(['.', '。']).next().unwrap_or(desc);
                ui.text(short, [DESC_X, r[1], right, r[3]], 12.0, 400, p.dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
            }
            RestoreDC(mem, saved);

            // Thin soft scrollbar thumb when list overflows
            let max_s = max_list_scroll();
            if max_s > 0.5 {
                let vh = LIST_VIEW_BOT - LIST_VIEW_TOP;
                let total = list_content_h();
                let th = (vh * vh / total).max(32.0);
                let ty = LIST_VIEW_TOP + (vh - th) * (sc / max_s);
                ui.round([X1 - 3.5, ty, X1, ty + th], 2.0, lerp(p.border, p.dim, 0.5), lerp(p.border, p.dim, 0.5));
            }

            // Hovered component inspector card
            match hover.filter(|&h| h >= ID_CHECK).map(|h| h - ID_CHECK) {
                Some(i) => {
                    let txt = format!("{} — {}", PLUGINS[i].name, PLUGINS[i].desc.get());
                    note_card(&ui, &p, &txt, None);
                }
                None => {
                    let (m, ok) = MSG.lock().unwrap().clone();
                    if !m.is_empty() {
                        note_card(&ui, &p, &m, Some(ok));
                    } else {
                        note_card(&ui, &p, t!("Наведите курсор на компонент, чтобы увидеть подробности. Нажмите на шестерёнку у topbar для преднастройки.", "Hover any component to read full details. Click the gear next to topbar to pre-configure appearance and shell.", ja: "コンポーネントにカーソルを合わせると詳細が表示されます。topbar の歯車から外観を事前設定できます。", pt: "Passe o mouse sobre um componente para ler os detalhes. Use a engrenagem da topbar para pré-configurar.", zh: "鼠标悬停组件可查看完整说明；点击 topbar 旁的齿轮可提前配置外观与外壳选项。"), None);
                    }
                }
            }

            button(&ui, &p, back_box(), t!("← Назад", "← Back", ja: "← 戻る", pt: "← Voltar", zh: "← 上一步"), 1, hot(ID_BACK));
            let (label, kind) = match (to_rm.len(), to_add.len()) {
                (0, 0) if n_inst == 0 => (t!("Ничего не выбрано", "Nothing selected", ja: "未選択", pt: "Nada selecionado", zh: "未选择").to_string(), 3),
                (0, 0) => (t!("Обновить", "Update", ja: "更新", pt: "Atualizar", zh: "更新已安装").to_string(), 0),
                (0, a) => (tf!("Установить ({a})", "Install ({a})", ja: "導入 ({a})", pt: "Instalar ({a})", zh: "安装（{a}）"), 0),
                (r, 0) => (tf!("Удалить ({r})", "Remove ({r})", ja: "削除 ({r})", pt: "Remover ({r})", zh: "移除（{r}）"), 2),
                (r, a) => (tf!("Применить +{a} −{r}", "Apply +{a} −{r}", ja: "適用 +{a} −{r}", pt: "Aplicar +{a} −{r}", zh: "应用 +{a} −{r}"), 0),
            };
            button(&ui, &p, primary_box(), &label, kind, hot(ID_MAIN) && kind != 3);
        }
        2 => {
            let all = REMOVING_ALL.get();
            page_title(
                &ui,
                &p,
                if all { t!("Удаление WinRust", "Removing WinRust", ja: "WinRust を削除しています", pt: "Removendo WinRust", zh: "正在移除 WinRust") } else { t!("Установка WinRust", "Installing WinRust", ja: "WinRust をインストールしています", pt: "Instalando WinRust", zh: "正在安装 WinRust") },
                t!("Пожалуйста, не закрывайте окно. При переключении оболочки экран может ненадолго мигнуть.", "Please keep this window open. The screen may briefly flicker while shell components switch.", ja: "完了するまでウィンドウを閉じないでください。切り替え時に画面が一瞬ちらつくことがあります。", pt: "Mantenha a janela aberta. A tela pode piscar brevemente durante a troca dos componentes.", zh: "完成前请勿关闭窗口，替换系统部件时屏幕可能会短暂闪烁。"),
            );

            let steps = STEPS.lock().unwrap().clone();
            let job = JOB.load(Relaxed);
            let pos = steps.iter().position(|&(i, _)| i == job);
            let total = steps.len().max(1);

            // Progress summary card
            let pcard = [X0, 154.0, X1, 224.0];
            ui.card(pcard, 14.0, p.card, p.border, p.light);
            let bar = [pcard[0] + 18.0, pcard[1] + 44.0, pcard[2] - 18.0, pcard[1] + 54.0];
            ui.round(bar, 5.0, p.pill, p.pill);
            let (now_text, frac) = if all || pos.is_none() {
                let t = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()) % 1400) as f32 / 1400.0;
                let (a, b) = ((-0.28 + 1.28 * t).max(0.0), (1.28 * t).min(1.0));
                let bw = bar[2] - bar[0];
                ui.round([bar[0] + bw * a, bar[1], bar[0] + bw * b, bar[3]], 5.0, p.accent, p.accent);
                (if all { t!("Восстанавливаются стандартные компоненты Windows…", "Restoring stock Windows components…", ja: "Windows 標準コンポーネントを復元しています…", pt: "Restaurando componentes originais do Windows…", zh: "正在恢复系统自带的 Windows 部件…").to_string() } else { t!("Подготовка и создание точки восстановления…", "Preparing and creating a restore point…", ja: "準備と復元ポイントを作成中…", pt: "Preparando e criando ponto de restauração…", zh: "正在准备并创建系统还原点…").to_string() }, None)
            } else {
                let q = pos.unwrap_or(0);
                let f = (q as f32 + 0.5) / total as f32;
                ui.round([bar[0], bar[1], (bar[0] + (bar[2] - bar[0]) * f).max(bar[0] + 10.0), bar[3]], 5.0, p.accent, p.accent);
                let (i, install) = steps[q];
                let verb = if install { t!("Установка", "Installing", ja: "インストール中", pt: "Instalando", zh: "正在安装") } else { t!("Удаление", "Removing", ja: "削除中", pt: "Removendo", zh: "正在移除") };
                (format!("{verb}: {}  ({} / {total})", PLUGINS[i].name, q + 1), Some(f))
            };
            ui.text(&now_text, [pcard[0] + 18.0, pcard[1] + 14.0, pcard[2] - 78.0, pcard[1] + 36.0], 13.5, 600, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
            if let Some(f) = frac {
                ui.text(&format!("{}%", (f * 100.0) as u32), [pcard[2] - 72.0, pcard[1] + 14.0, pcard[2] - 18.0, pcard[1] + 36.0], 13.5, 700, p.accent, DT_RIGHT | DT_SINGLELINE | DT_VCENTER);
            }

            if !steps.is_empty() {
                let max_vis = ((FOOT_Y - 24.0 - 242.0) / 36.0).floor().max(1.0) as usize;
                let shown = steps.len().min(max_vis);
                let list_card = [X0, 240.0, X1, 240.0 + shown as f32 * 36.0];
                ui.card(list_card, 14.0, p.card, p.border, p.light);
                for (k, &(i, install)) in steps.iter().take(shown).enumerate() {
                    let y = list_card[1] + k as f32 * 36.0;
                    if k > 0 {
                        ui.shape([list_card[0] + 16.0, y, list_card[2] - 16.0, y + hair], 0.0, argb(p.sep, 255));
                    }
                    let (glyph, gc, word) = match pos {
                        Some(q) if k < q => ("\u{E73E}", p.good, if install { t!("Готово", "Done", ja: "完了", pt: "Concluído", zh: "已完成") } else { t!("Удалён", "Removed", ja: "削除済", pt: "Removido", zh: "已移除") }),
                        Some(q) if k == q => ("\u{E768}", p.accent, if install { t!("Выполняется…", "Working…", ja: "処理中…", pt: "Aplicando…", zh: "进行中…") } else { t!("Удаление…", "Removing…", ja: "削除中…", pt: "Removendo…", zh: "正在移除…") }),
                        _ => ("\u{E915}", p.dim, t!("В очереди", "Queued", ja: "待機中", pt: "Na fila", zh: "排队中")),
                    };
                    ui.text_in(glyph, [list_card[0] + 16.0, y, list_card[0] + 36.0, y + 36.0], 11.5, 700, gc, DT_CENTER | DT_SINGLELINE | DT_VCENTER, icons);
                    ui.text(PLUGINS[i].name, [list_card[0] + 44.0, y, list_card[2] - 120.0, y + 36.0], 13.0, 500, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                    let sw = ui.width(word, 11.5, 600) + 16.0;
                    pill_badge(&ui, [list_card[2] - 14.0 - sw, y + 8.0, list_card[2] - 14.0, y + 28.0], word, gc, lerp(p.card, gc, 0.14));
                }
            }
        }
        _ => {
            let (msg, ok) = MSG.lock().unwrap().clone();
            let all = REMOVING_ALL.get();
            let results = RESULTS.lock().unwrap().clone();

            // Hero status card
            let hero = [X0, 74.0, X1, 152.0];
            let col = if ok { p.good } else { p.bad };
            ui.card(hero, 16.0, lerp(p.card, col, 0.08), lerp(p.border, col, 0.35), p.light);
            let c = [hero[0] + 20.0, hero[1] + 17.0, hero[0] + 64.0, hero[1] + 61.0];
            ui.round(c, 22.0, col, col);
            ui.text_in(if ok { "\u{E73E}" } else { "\u{E711}" }, c, 18.0, 700, rgb(255, 255, 255), DT_CENTER | DT_VCENTER | DT_SINGLELINE, icons);
            let head = match (ok, all) {
                (true, true) => t!("WinRust удалён", "WinRust has been removed", ja: "WinRust を削除しました", pt: "WinRust foi removido", zh: "WinRust 已全部移除"),
                (true, false) => t!("Установка завершена", "Setup completed", ja: "セットアップ完了", pt: "Instalação concluída", zh: "安装已完成"),
                (false, _) => t!("Завершено с ошибками", "Finished with issues", ja: "一部エラーがありました", pt: "Concluído com erros", zh: "已完成，但存在错误"),
            };
            ui.text(head, [c[2] + 16.0, hero[1] + 15.0, hero[2] - 16.0, hero[1] + 41.0], 19.5, 600, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
            let sub = if !ok {
                t!("Подробности ниже. Остальные компоненты установлены — можно вернуться и повторить.", "Details are shown below. Other components succeeded; you can go back and retry.", ja: "詳細は下をご覧ください。他のコンポーネントは完了しています。", pt: "Veja os detalhes abaixo. Os demais foram instalados.", zh: "错误详情见下方；其余组件已正常生效，可返回重试。")
            } else if all {
                t!("Стандартные компоненты Windows восстановлены.", "Stock Windows Search, Task Manager, taskbar and Explorer are back.", ja: "Windows 標準の検索・タスクバー・エクスプローラーが戻りました。", pt: "Pesquisa, Gerenciador de Tarefas, barra e Explorer originais restaurados.", zh: "Windows 搜索、任务管理器、任务栏与资源管理器均已恢复。")
            } else {
                t!("Компоненты уже запущены. Перезагрузка не требуется.", "Components are already active. No restart is required.", ja: "コンポーネントはすでに動作しています。再起動は不要です。", pt: "Os componentes já estão ativos. Não é necessário reiniciar.", zh: "所有组件已在运行，无需重启电脑。")
            };
            ui.text(sub, [c[2] + 16.0, hero[1] + 43.0, hero[2] - 16.0, hero[1] + 64.0], 12.5, 400, p.dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

            if !results.is_empty() {
                let max_vis = ((NOTE_Y - 14.0 - 172.0) / 34.0).floor().max(1.0) as usize;
                let shown = results.len().min(max_vis);
                let rcard = [X0, 170.0, X1, 170.0 + shown as f32 * 34.0];
                ui.card(rcard, 14.0, p.card, p.border, p.light);
                for (k, (i, install, err)) in results.iter().take(shown).enumerate() {
                    let y = rcard[1] + k as f32 * 34.0;
                    if k > 0 {
                        ui.shape([rcard[0] + 16.0, y, rcard[2] - 16.0, y + hair], 0.0, argb(p.sep, 255));
                    }
                    ui.text(PLUGINS[*i].name, [rcard[0] + 16.0, y, rcard[2] - 130.0, y + 34.0], 13.0, 500, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                    let (word, c) = match err {
                        Some(_) => (t!("Ошибка", "Failed", ja: "失敗", pt: "Falhou", zh: "失败"), p.bad),
                        None if *install => (t!("Установлен", "Installed", ja: "完了", pt: "Instalado", zh: "已安装"), p.good),
                        None => (t!("Удалён", "Removed", ja: "削除済", pt: "Removido", zh: "已移除"), p.dim),
                    };
                    let sw = ui.width(word, 11.5, 600) + 16.0;
                    pill_badge(&ui, [rcard[2] - 14.0 - sw, y + 7.0, rcard[2] - 14.0, y + 27.0], word, c, lerp(p.card, c, 0.14));
                }
            }

            if !msg.is_empty() {
                note_card(&ui, &p, &msg, Some(ok));
            }
            button(&ui, &p, finish_log_box(), t!("Открыть лог", "Open log", ja: "ログを開く", pt: "Abrir log", zh: "打开日志"), 1, hot(ID_LOG));
            button(&ui, &p, finish_copy_box(), t!("Копировать", "Copy report", ja: "結果をコピー", pt: "Copiar resumo", zh: "复制摘要"), 1, hot(ID_COPY_SUMMARY));
            button(&ui, &p, back_box(), t!("К параметрам", "Options", ja: "オプション", pt: "Opções", zh: "返回选项"), 1, hot(ID_BACK));
            button(&ui, &p, primary_box(), t!("Готово", "Close", ja: "閉じる", pt: "Fechar", zh: "完成关闭"), 0, hot(ID_MAIN));
        }
    }

    // ---------- Confirmation Dialog Modal ----------
    let dialog = DIALOG.with_borrow(|d| d.as_ref().map(|d| (d.title.clone(), d.text.clone(), d.ok.clone(), d.danger)));
    if let Some((title, text, ok_label, danger)) = dialog {
        ui.shape([0.0, 0.0, w, WIN_H + 1.0], 0.0, argb(rgb(10, 12, 16), if p.light { 90 } else { 155 }));
        let (d, cancel, okb) = dialog_boxes(w);
        ui.card(d, 18.0, p.card, p.border, p.light);
        let badge = [d[0] + 24.0, d[1] + 24.0, d[0] + 58.0, d[1] + 58.0];
        let col = if danger { p.bad } else { p.accent };
        ui.round(badge, 17.0, lerp(p.card, col, 0.14), lerp(p.card, col, 0.14));
        ui.text_in(if danger { "\u{E7BA}" } else { "\u{E946}" }, badge, 15.0, 400, col, DT_CENTER | DT_VCENTER | DT_SINGLELINE, icons);
        ui.text(&title, [badge[2] + 14.0, d[1] + 24.0, d[2] - 24.0, d[1] + 58.0], 17.0, 600, p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        ui.text(&text, [d[0] + 26.0, d[1] + 72.0, d[2] - 26.0, cancel[1] - 18.0], 12.5, 400, p.dim, DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS);
        button(&ui, &p, cancel, t!("Отмена", "Cancel", ja: "キャンセル", pt: "Cancelar", zh: "取消"), 1, hot(ID_CANCEL));
        button(&ui, &p, okb, &ok_label, if danger { 2 } else { 0 }, hot(ID_OK));
    }

    // ---------- Enhanced Plugin Settings Modal (topbar) ----------
    if let Some(i) = SETTINGS.get() {
        ui.shape([0.0, 0.0, w, WIN_H + 1.0], 0.0, argb(rgb(10, 12, 16), if p.light { 90 } else { 155 }));
        let (d, _, closeb) = dialog_boxes(w);
        ui.card(d, 18.0, p.card, p.border, p.light);
        ui.text(&tf!("Настройки {}", "{} preferences", ja: "{} の事前設定", pt: "Preferências de {}", zh: "{} 预配置", PLUGINS[i].name), [d[0] + 28.0, d[1] + 24.0, d[2] - 28.0, d[1] + 54.0], 17.0, 600, p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);

        let group = [d[0] + 28.0, d[1] + 74.0, d[2] - 28.0, d[1] + 74.0 + 120.0];
        ui.round(group, 14.0, p.bg, p.border);
        ui.shape([group[0] + 16.0, group[1] + 60.0, group[2] - 16.0, group[1] + 60.0 + hair], 0.0, argb(p.sep, 255));
        let sw_rows = [
            (t!("Скрыть значок OneDrive", "Hide the OneDrive icon", ja: "OneDrive アイコンを隠す", pt: "Ocultar ícone do OneDrive", zh: "隐藏 OneDrive 图标"), t!("Синхронизация продолжает работать", "Sync keeps working in the background", ja: "同期はそのまま動作します", pt: "A sincronização continua ativa", zh: "同步功能在后台照常运行"), od_hidden(), switch_box(w)),
            (t!("Заменить Проводник", "Replace Explorer shell", ja: "エクスプローラーを置換", pt: "Substituir o Explorer", zh: "替换资源管理器外壳"), t!("Оболочкой становится rust-explorer", "rust-explorer becomes the desktop shell", ja: "rust-explorer がシェルになります", pt: "rust-explorer vira o shell", zh: "由 rust-explorer 接管桌面与文件夹"), explorer_idx().is_some_and(|e| SELECTED[e].load(Relaxed)), shell_switch_box(w)),
        ];
        for (k, (name, note, on, sw)) in sw_rows.into_iter().enumerate() {
            let t = group[1] + k as f32 * 60.0;
            ui.text(name, [group[0] + 16.0, t + 10.0, sw[0] - 12.0, t + 30.0], 13.5, 600, p.text, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            ui.text(note, [group[0] + 16.0, t + 30.0, sw[0] - 12.0, t + 48.0], 11.5, 400, p.dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
            switch(&ui, &p, sw, on, false);
        }

        // Pre-configure WinRust Appearance Mode
        let m_top = group[3] + 16.0;
        let m_card = [d[0] + 28.0, m_top, d[2] - 28.0, m_top + 158.0];
        ui.round(m_card, 14.0, p.bg, p.border);
        ui.text(t!("Светлая / тёмная тема WinRust", "WinRust appearance mode", ja: "WinRust の外観モード", pt: "Aparência do WinRust", zh: "WinRust 界面深浅模式"), [m_card[0] + 16.0, m_card[1] + 12.0, m_card[2] - 16.0, m_card[1] + 32.0], 12.5, 600, p.dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        let cur_mode = winrust_common::style::mode();
        let modes = [
            (winrust_common::style::Mode::Light, t!("Светлая", "Light", ja: "ライト", pt: "Clara", zh: "柔和浅色")),
            (winrust_common::style::Mode::Dark, t!("Тёмная", "Dark", ja: "ダーク", pt: "Escura", zh: "柔和深色")),
            (winrust_common::style::Mode::System, t!("Система", "System", ja: "システム", pt: "Sistema", zh: "跟随系统")),
        ];
        for (idx, (m, lbl)) in modes.into_iter().enumerate() {
            let cb = modal_chip_box(w, m_card[1] + 38.0, idx, 3);
            let on = cur_mode == m;
            ui.round(cb, 10.0, if on { p.accent } else if hot(ID_MODE_BASE + idx) { p.card_hover } else { p.card }, if on { p.accent } else { p.border });
            ui.text(lbl, cb, 12.0, if on { 600 } else { 400 }, if on { p.on_accent } else { p.text }, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }

        // Pre-configure Taskbar Position
        ui.text(t!("Положение панели задач", "Taskbar position", ja: "タスクバーの位置", pt: "Posição da barra", zh: "任务栏默认位置"), [m_card[0] + 16.0, m_card[1] + 82.0, m_card[2] - 16.0, m_card[1] + 102.0], 12.5, 600, p.dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        let cur_side = winrust_common::style::side();
        let sides = [
            (winrust_common::style::Side::Bottom, t!("Снизу", "Bottom", ja: "下", pt: "Baixo", zh: "底部")),
            (winrust_common::style::Side::Top, t!("Сверху", "Top", ja: "上", pt: "Topo", zh: "顶部")),
            (winrust_common::style::Side::Left, t!("Слева", "Left", ja: "左", pt: "Esq.", zh: "左侧")),
            (winrust_common::style::Side::Right, t!("Справа", "Right", ja: "右", pt: "Dir.", zh: "右侧")),
        ];
        for (idx, (sd, lbl)) in sides.into_iter().enumerate() {
            let cb = modal_chip_box(w, m_card[1] + 108.0, idx, 4);
            let on = cur_side == sd;
            ui.round(cb, 10.0, if on { p.accent } else if hot(ID_SIDE_BASE + idx) { p.card_hover } else { p.card }, if on { p.accent } else { p.border });
            ui.text(lbl, cb, 12.0, if on { 600 } else { 400 }, if on { p.on_accent } else { p.text }, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }

        button(&ui, &p, closeb, t!("Готово", "Done", ja: "完了", pt: "Concluído", zh: "完成"), 0, hot(ID_CANCEL));
    }

    GdipDeleteGraphics(g);
    BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
    SelectObject(mem, ob);
    DeleteObject(bmp);
    DeleteDC(mem);
    EndPaint(hwnd, &ps);
}

// ---------- interaction & jobs ----------

#[derive(Clone, Copy)]
pub(crate) enum Act {
    InstallAll,
    Rollback,
}
pub(crate) struct Dialog {
    title: String,
    text: String,
    ok: String,
    danger: bool,
    act: Act,
}
thread_local! { pub(crate) static DIALOG: std::cell::RefCell<Option<Dialog>> = const { std::cell::RefCell::new(None) }; }

pub(crate) unsafe fn hit(hwnd: HWND, lp: isize) -> Option<usize> {
    let (x, y) = ((lp & 0xFFFF) as i16 as f32, ((lp >> 16) & 0xFFFF) as i16 as f32);
    let mut rc: RECT = zeroed();
    let s = scale();
    GetClientRect(hwnd, &mut rc);
    let w = rc.right as f32 / s;
    let inside = |b: Box4| x >= b[0] * s && x <= b[2] * s && y >= b[1] * s && y <= b[3] * s;
    if SETTINGS.get().is_some() {
        let (d, _, closeb) = dialog_boxes(w);
        if inside(switch_box(w)) {
            return Some(ID_SWITCH);
        }
        if inside(shell_switch_box(w)) {
            return Some(ID_SHELL);
        }
        let m_top = d[1] + 74.0 + 120.0 + 16.0;
        for idx in 0..3 {
            if inside(modal_chip_box(w, m_top + 38.0, idx, 3)) {
                return Some(ID_MODE_BASE + idx);
            }
        }
        for idx in 0..4 {
            if inside(modal_chip_box(w, m_top + 108.0, idx, 4)) {
                return Some(ID_SIDE_BASE + idx);
            }
        }
        return inside(closeb).then_some(ID_CANCEL);
    }
    if DIALOG.with_borrow(|d| d.is_some()) {
        let (_, cancel, ok) = dialog_boxes(w);
        return if inside(ok) { Some(ID_OK) } else if inside(cancel) { Some(ID_CANCEL) } else { None };
    }
    if BUSY.load(Relaxed) {
        return None;
    }
    if inside(lang_box(w)) {
        return Some(ID_LANG);
    }
    if inside(theme_box()) {
        return Some(ID_THEME);
    }
    if inside(log_top_box()) {
        return Some(ID_LOG);
    }
    if update::NEWER.lock().unwrap().is_some() && inside(update_box(w)) {
        return Some(ID_UPDATE);
    }
    let page = PAGE.get();
    if page <= 1 {
        if inside(step_box(0)) {
            return Some(ID_STEP_0);
        }
        if inside(step_box(1)) {
            return Some(ID_STEP_1);
        }
    }
    let n_inst = rows().any(|i| INSTALLED[i].load(Relaxed));
    match page {
        0 => {
            if inside(card_box(0)) {
                return Some(ID_EXPRESS);
            }
            if inside(card_box(1)) {
                return Some(ID_CUSTOM);
            }
            if n_inst && inside(rollback_box(w)) {
                return Some(ID_ROLLBACK);
            }
            if !n_inst && inside(try_box()) {
                return Some(ID_TRY);
            }
            inside(primary_box()).then_some(ID_MAIN)
        }
        1 => {
            if inside(preset_box(0)) {
                return Some(ID_PRESET_REC);
            }
            if inside(preset_box(1)) {
                return Some(ID_PRESET_MIN);
            }
            if inside(preset_box(2)) {
                return Some(ID_ALL);
            }
            if y >= LIST_VIEW_TOP * s && y <= LIST_VIEW_BOT * s {
                if gear_box(w).is_some_and(|(_, b)| inside(b)) {
                    return Some(ID_GEAR);
                }
                if let Some(i) = rows().enumerate().find_map(|(k, i)| inside(row_box(k, w)).then_some(i)) {
                    return Some(ID_CHECK + i);
                }
            }
            if inside(back_box()) {
                return Some(ID_BACK);
            }
            (inside(primary_box()) && !(diff() == (vec![], vec![]) && !n_inst)).then_some(ID_MAIN)
        }
        3 => {
            if inside(finish_log_box()) {
                return Some(ID_LOG);
            }
            if inside(finish_copy_box()) {
                return Some(ID_COPY_SUMMARY);
            }
            if inside(back_box()) {
                return Some(ID_BACK);
            }
            inside(primary_box()).then_some(ID_MAIN)
        }
        _ => None,
    }
}

pub(crate) fn start(hwnd: HWND, which: usize, job: impl FnOnce() -> Result<String, String> + Send + 'static) {
    JOB.store(which, Relaxed);
    BUSY.store(true, Relaxed);
    REMOVING_ALL.set(which == PLUGINS.len());
    RESULTS.lock().unwrap().clear();
    MSG.lock().unwrap().0.clear();
    HOVER.set(None);
    PAGE.set(2);
    unsafe {
        SetTimer(hwnd, 1, 40, None);
        InvalidateRect(hwnd, null(), 0);
    }
    let h = hwnd as isize;
    thread::spawn(move || {
        *MSG.lock().unwrap() = match job() {
            Ok(m) => (m, true),
            Err(e) => (tf!("Ошибка: {e}", "Error: {e}", ja: "エラー: {e}", pt: "Erro: {e}", zh: "错误：{e}"), false),
        };
        refresh();
        BUSY.store(false, Relaxed);
        unsafe { PostMessageW(h as HWND, WM_DONE, 0, 0) };
    });
}

pub(crate) unsafe fn finished(hwnd: HWND) {
    KillTimer(hwnd, 1);
    PAGE.set(3);
    InvalidateRect(hwnd, null(), 0);
}

pub(crate) fn apply(h: isize) -> Result<String, String> {
    let (rm, add) = diff();
    let update = rm.is_empty() && add.is_empty();
    let steps: Vec<(usize, bool)> = if update {
        ready().filter(|&i| INSTALLED[i].load(Relaxed)).map(|i| (i, true)).collect()
    } else {
        rm.iter().rev().map(|&i| (i, false)).chain(add.iter().map(|&i| (i, true))).collect()
    };
    *STEPS.lock().unwrap() = steps.clone();
    let (mut added, mut removed, mut failed, mut warned) = (Vec::new(), Vec::new(), Vec::new(), false);
    for (i, install) in steps {
        JOB.store(i, Relaxed);
        unsafe { InvalidateRect(h as HWND, null(), 0) };
        let r = if install { install_plugin(i) } else { uninstall_plugin(i) };
        match r {
            Ok(_) => {
                warned |= !WARN.lock().unwrap().is_empty();
                if install { added.push(PLUGINS[i].name) } else { removed.push(PLUGINS[i].name) }
                RESULTS.lock().unwrap().push((i, install, None));
            }
            Err(e) => {
                failed.push(format!("{}: {e}", PLUGINS[i].name));
                RESULTS.lock().unwrap().push((i, install, Some(e)));
            }
        }
        refresh();
    }
    STEPS.lock().unwrap().clear();
    let mut done = vec![];
    if !added.is_empty() {
        done.push(format!("{} {}", if update { t!("Обновлено:", "Updated:", ja: "更新:", pt: "Atualizados:", zh: "已更新：") } else { t!("Установлено:", "Installed:", ja: "インストール:", pt: "Instalados:", zh: "已安装：") }, added.join(", ")));
    }
    if !removed.is_empty() {
        done.push(format!("{} {}", t!("Удалено:", "Removed:", ja: "削除:", pt: "Removidos:", zh: "已移除："), removed.join(", ")));
    }
    let done = done.join(". ");
    if !failed.is_empty() {
        return Err(format!("{}.{}", failed.join("; "), if done.is_empty() { String::new() } else { format!(" {done}.") }));
    }
    let note = if warned { t!(" Есть предупреждения (см. %ProgramData%\\plugin-launcher\\install.log).", " There are warnings (see %ProgramData%\\plugin-launcher\\install.log).", ja: " 警告があります (%ProgramData%\\plugin-launcher\\install.log を参照)。", pt: " Há avisos (veja %ProgramData%\\plugin-launcher\\install.log).", zh: " 有警告（见 %ProgramData%\\plugin-launcher\\install.log）。") } else { "" };
    Ok(format!("{done}.{note}"))
}

fn locked(i: usize) -> bool {
    PLUGINS[i].name == "purge" && INSTALLED[i].load(Relaxed)
}

pub(crate) unsafe fn ask(hwnd: HWND, d: Dialog) {
    DIALOG.set(Some(d));
    HOVER.set(None);
    InvalidateRect(hwnd, null(), 0);
}

pub(crate) unsafe fn close_dialog(hwnd: HWND, run: bool) {
    let Some(d) = DIALOG.take() else { return };
    HOVER.set(None);
    InvalidateRect(hwnd, null(), 0);
    if !run {
        return;
    }
    match d.act {
        Act::Rollback => start(hwnd, PLUGINS.len(), rollback),
        Act::InstallAll => {
            let h = hwnd as isize;
            start(hwnd, STARTING, move || apply(h))
        }
    }
}

pub(crate) unsafe fn click(hwnd: HWND, id: usize) {
    if SETTINGS.get().is_some() {
        if id == ID_SWITCH {
            if let Err(e) = set_od_hidden(!od_hidden()) {
                *MSG.lock().unwrap() = (tf!("Ошибка: {e}", "Error: {e}", ja: "エラー: {e}", pt: "Erro: {e}", zh: "错误：{e}"), false);
            }
        } else if id == ID_SHELL {
            if let Some(e) = explorer_idx() {
                let on = !SELECTED[e].fetch_xor(true, Relaxed);
                if let Some((other, v)) = linked(PLUGINS[e].name, on) {
                    PLUGINS.iter().position(|p| p.name == other).inspect(|&o| SELECTED[o].store(v, Relaxed));
                }
            }
        } else if (ID_MODE_BASE..ID_MODE_BASE + 3).contains(&id) {
            let m = [winrust_common::style::Mode::Light, winrust_common::style::Mode::Dark, winrust_common::style::Mode::System][id - ID_MODE_BASE];
            winrust_common::style::set_mode(m);
            LIGHT_OVERRIDE.set(None);
            apply_frame(hwnd);
        } else if (ID_SIDE_BASE..ID_SIDE_BASE + 4).contains(&id) {
            let sd = [winrust_common::style::Side::Bottom, winrust_common::style::Side::Top, winrust_common::style::Side::Left, winrust_common::style::Side::Right][id - ID_SIDE_BASE];
            winrust_common::style::set_side(sd);
        } else if id == ID_CANCEL {
            SETTINGS.set(None);
        }
        HOVER.set(None);
        InvalidateRect(hwnd, null(), 0);
        return;
    }
    if id == ID_OK || id == ID_CANCEL {
        return close_dialog(hwnd, id == ID_OK);
    }
    if BUSY.load(Relaxed) {
        return;
    }
    let repaint = || InvalidateRect(hwnd, null(), 0);
    match (PAGE.get(), id) {
        (_, ID_LANG) => {
            open_lang_list(hwnd);
            HOVER.set(None);
            repaint();
        }
        (_, ID_THEME) => {
            let next = !is_light();
            LIGHT_OVERRIDE.set(Some(next));
            apply_frame(hwnd);
            repaint();
        }
        (_, ID_LOG) => {
            if let Err(e) = open_install_log() {
                *MSG.lock().unwrap() = (e, false);
                repaint();
            }
        }
        (_, ID_UPDATE) => {
            let _ = Command::new("explorer.exe").arg(format!("{}/latest", update::BASE)).spawn();
        }
        (0 | 1, ID_STEP_0) => {
            PAGE.set(0);
            HOVER.set(None);
            repaint();
        }
        (0 | 1, ID_STEP_1) => {
            CUSTOM.set(true);
            PAGE.set(1);
            HOVER.set(None);
            repaint();
        }
        (0, ID_EXPRESS) | (0, ID_CUSTOM) => {
            CUSTOM.set(id == ID_CUSTOM);
            repaint();
        }
        (0, ID_MAIN) if CUSTOM.get() => {
            MSG.lock().unwrap().0.clear();
            PAGE.set(1);
            HOVER.set(None);
            repaint();
        }
        (0, ID_MAIN) => {
            for i in rows() {
                SELECTED[i].store(express_pick(PLUGINS[i].name, PLUGINS[i].bulk, INSTALLED[i].load(Relaxed)), Relaxed);
            }
            let h = hwnd as isize;
            start(hwnd, STARTING, move || apply(h));
        }
        (0, ID_TRY) => {
            match env::current_exe().and_then(|e| Command::new(e).arg("try").spawn()) {
                Ok(_) => {
                    ShowWindow(hwnd, SW_MINIMIZE);
                }
                Err(e) => *MSG.lock().unwrap() = (tf!("Ошибка: {e}", "Error: {e}", ja: "エラー: {e}", pt: "Erro: {e}", zh: "错误：{e}"), false),
            }
            repaint();
        }
        (0, ID_ROLLBACK) => ask(
            hwnd,
            Dialog {
                title: t!("Удалить WinRust?", "Remove WinRust?", ja: "WinRust を削除しますか?", pt: "Remover a WinRust?", zh: "移除 WinRust？").into(),
                text: t!("Все компоненты будут удалены. Вернутся поиск Windows, стандартный диспетчер задач, панель задач и обычный Проводник.", "All components will be removed. Windows Search, the stock Task Manager, the taskbar and regular Explorer come back.", ja: "すべてのコンポーネントが削除されます。Windows 検索、標準のタスク マネージャー、タスクバー、通常のエクスプローラーが元に戻ります。", pt: "Todos os componentes serão removidos. A Pesquisa do Windows, o Gerenciador de Tarefas padrão, a barra de tarefas e o Explorer comum voltam.", zh: "所有组件都将被移除。Windows 搜索、系统自带的任务管理器、任务栏和常规资源管理器都会恢复。").into(),
                ok: t!("Удалить всё", "Remove all", ja: "すべて削除", pt: "Remover tudo", zh: "全部移除").into(),
                danger: true,
                act: Act::Rollback,
            },
        ),
        (1, ID_BACK) => {
            PAGE.set(0);
            HOVER.set(None);
            repaint();
        }
        (1, ID_GEAR) => {
            SETTINGS.set(PLUGINS.iter().position(|p| p.settings));
            HOVER.set(None);
            repaint();
        }
        (1, ID_PRESET_REC) => {
            reset_selection();
            repaint();
        }
        (1, ID_PRESET_MIN) => {
            for i in rows() {
                if !locked(i) {
                    let keep = matches!(PLUGINS[i].name, "rust-search" | "rtaskmgr-win32");
                    SELECTED[i].store(keep, Relaxed);
                }
            }
            repaint();
        }
        (1, ID_ALL) => {
            let on = chosen().filter(|&i| PLUGINS[i].bulk).count() < N_READY;
            ready().for_each(|i| SELECTED[i].store(on, Relaxed));
            repaint();
        }
        (1, i) if i >= ID_CHECK => {
            let i = i - ID_CHECK;
            if !locked(i) {
                let on = !SELECTED[i].fetch_xor(true, Relaxed);
                if let Some((other, v)) = linked(PLUGINS[i].name, on) {
                    PLUGINS.iter().position(|p| p.name == other).inspect(|&o| SELECTED[o].store(v, Relaxed));
                }
            }
            repaint();
        }
        (1, ID_MAIN) if diff() == (vec![], vec![]) => ask(
            hwnd,
            Dialog {
                title: t!("Обновить WinRust?", "Update WinRust?", ja: "WinRust を更新しますか?", pt: "Atualizar a WinRust?", zh: "更新 WinRust？").into(),
                text: t!("Установленные компоненты будут переустановлены из этой версии установщика. Настройки сохранятся.", "The installed components will be reinstalled from this version of the installer. Settings are kept.", ja: "インストール済みのコンポーネントを、このバージョンのインストーラーから再インストールします。設定は保持されます。", pt: "Os componentes instalados serão reinstalados a partir desta versão do instalador. As configurações são mantidas.", zh: "已安装的组件将用此版本的安装程序重新安装。设置会被保留。").into(),
                ok: t!("Обновить", "Update", ja: "更新", pt: "Atualizar", zh: "更新").into(),
                danger: false,
                act: Act::InstallAll,
            },
        ),
        (1, ID_MAIN) => {
            let (rm, add) = diff();
            let mut text = String::new();
            if !add.is_empty() {
                text.push_str(&tf!("Будет установлено: {}.", "To be installed: {}.", ja: "インストールされるもの: {}。", pt: "Serão instalados: {}.", zh: "将安装：{}。", names(&add)));
            }
            if !rm.is_empty() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&tf!("Будет удалено: {} (вернутся стандартные части Windows).", "To be removed: {} (the stock Windows parts come back).", ja: "削除されるもの: {} (Windows 標準の部品が元に戻ります)。", pt: "Serão removidos: {} (as partes originais do Windows voltam).", zh: "将移除：{}（系统自带的 Windows 部件会恢复）。", names(&rm)));
            }
            for &i in add.iter().filter(|&&i| PLUGINS[i].name == RUST_EXPLORER || !PLUGINS[i].bulk) {
                text.push_str(&format!("\n\n{}: {}", PLUGINS[i].name, PLUGINS[i].warn.get()));
            }
            if !add.is_empty() {
                text.push_str(t!("\n\nТочка восстановления создаётся, если включена защита системы.", "\n\nA restore point is made if System Protection is on.", ja: "\n\nシステムの保護が有効なら復元ポイントを作成します。", pt: "\n\nUm ponto de restauração é criado se a Proteção do Sistema estiver ativa.", zh: "\n\n如果已开启系统保护，安装前会创建还原点。"));
            }
            let purge = add.iter().any(|&i| PLUGINS[i].name == "purge");
            let (title, ok, danger) = if purge {
                (t!("Удалить приложения навсегда?", "Remove apps for good?", ja: "アプリを完全に削除しますか?", pt: "Remover os apps de vez?", zh: "永久删除应用？"), t!("Удалить навсегда", "Remove for good", ja: "完全に削除", pt: "Remover de vez", zh: "永久删除"), true)
            } else if add.is_empty() {
                (t!("Удалить выбранное?", "Remove the selected?", ja: "選択したものを削除しますか?", pt: "Remover os selecionados?", zh: "移除所选项目？"), t!("Удалить", "Remove", ja: "削除", pt: "Remover", zh: "移除"), true)
            } else if rm.is_empty() {
                (t!("Установить выбранное?", "Install the selected?", ja: "選択したものをインストールしますか?", pt: "Instalar os selecionados?", zh: "安装所选项目？"), t!("Установить", "Install", ja: "インストール", pt: "Instalar", zh: "安装"), false)
            } else {
                (t!("Применить изменения?", "Apply the changes?", ja: "変更を適用しますか?", pt: "Aplicar as alterações?", zh: "应用更改？"), t!("Применить", "Apply", ja: "適用", pt: "Aplicar", zh: "应用"), false)
            };
            ask(hwnd, Dialog { title: title.into(), text, ok: ok.into(), danger, act: Act::InstallAll });
        }
        (3, ID_COPY_SUMMARY) => {
            if winrust_common::copy_text(&build_summary_text()) {
                *MSG.lock().unwrap() = (t!("Сводка скопирована в буфер обмена.", "Summary copied to clipboard.", ja: "結果をクリップボードにコピーしました。", pt: "Resumo copiado para a área de transferência.", zh: "安装摘要已复制到剪贴板。").into(), true);
                repaint();
            }
        }
        (3, ID_BACK) => {
            reset_selection();
            MSG.lock().unwrap().0.clear();
            PAGE.set(0);
            HOVER.set(None);
            repaint();
        }
        (3, ID_MAIN) => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

// ---------- Language Popup ----------

thread_local! { static LANG_OPEN: Cell<Option<HWND>> = const { Cell::new(None) }; }
thread_local! { static LANG_PARENT: Cell<Option<HWND>> = const { Cell::new(None) }; }
thread_local! { static LANG_HOVER: Cell<usize> = const { Cell::new(usize::MAX) }; }
thread_local! { static LANG_ANIM: Cell<Option<(std::time::Instant, i32, i32)>> = const { Cell::new(None) }; }
const LANG_ANIM_MS: f32 = 160.0;
pub(crate) const WM_LANG_DONE: u32 = WM_APP + 9;
const LANGS: [i18n::Lang; 6] = [i18n::Lang::En, i18n::Lang::Ru, i18n::Lang::Ja, i18n::Lang::Pt, i18n::Lang::Zh, i18n::Lang::Cs];

unsafe fn lang_scale() -> f32 {
    scale()
}

fn lang_item_at(y: i32, s: f32) -> Option<usize> {
    let pad = (6.0 * s) as i32;
    let h = (LANG_ITEM_H * s) as i32;
    let i = (y - pad) / h.max(1);
    (y >= pad && (i as usize) < LANGS.len()).then_some(i as usize)
}

unsafe fn paint_lang_list(h: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(h, &mut ps);
    let mut rc: RECT = zeroed();
    GetClientRect(h, &mut rc);
    let s = lang_scale();
    let p = palette();
    let (cw, ch) = (rc.right, rc.bottom);
    let mem = CreateCompatibleDC(dc);
    let bmp = CreateCompatibleBitmap(dc, cw, ch);
    let ob = SelectObject(mem, bmp);
    let bgb = CreateSolidBrush(p.card);
    FillRect(mem, &rc, bgb);
    DeleteObject(bgb);
    let mut g = null_mut::<GpGraphics>();
    GdipCreateFromHDC(mem, &mut g);
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    let ui = Ui { dc: mem, g, s };
    let (w, ht) = (cw as f32 / s, ch as f32 / s);
    ui.round([0.0, 0.0, w, ht], 12.0, p.card, p.border);
    let hover = LANG_HOVER.get();
    for (i, l) in LANGS.iter().enumerate() {
        let r = [6.0, 6.0 + LANG_ITEM_H * i as f32, w - 6.0, 6.0 + LANG_ITEM_H * (i as f32 + 1.0)];
        if i == hover {
            ui.round(r, 8.0, p.card_hover, p.card_hover);
        }
        let cur = *l == i18n::lang();
        ui.text(l.name(), [r[0] + 10.0, r[1], r[2] - 24.0, r[3]], 12.5, if cur { 600 } else { 400 }, if cur { p.accent } else { p.text }, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        if cur {
            ui.text_in("\u{E73E}", [r[2] - 24.0, r[1], r[2] - 8.0, r[3]], 11.0, 700, p.accent, DT_RIGHT | DT_SINGLELINE | DT_VCENTER, winrust_common::style::icon_face());
        }
    }
    GdipDeleteGraphics(g);
    BitBlt(dc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
    SelectObject(mem, ob);
    DeleteObject(bmp);
    DeleteDC(mem);
    EndPaint(h, &mut ps);
}

unsafe extern "system" fn lang_list_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint_lang_list(h);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE => {
            let s = lang_scale();
            let y = (lp >> 16) as i16 as i32;
            let i = lang_item_at(y, s).unwrap_or(usize::MAX);
            if i != LANG_HOVER.get() {
                LANG_HOVER.set(i);
                InvalidateRect(h, null(), 0);
            }
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
            0
        }
        WM_MOUSELEAVE => {
            LANG_HOVER.set(usize::MAX);
            InvalidateRect(h, null(), 0);
            0
        }
        WM_LBUTTONUP => {
            let s = lang_scale();
            let y = (lp >> 16) as i16 as i32;
            if let Some(i) = lang_item_at(y, s) {
                let written = i18n::set_lang(LANGS[i]);
                if let Some(parent) = LANG_PARENT.get() {
                    PostMessageW(parent, WM_LANG_DONE, written as usize, 0);
                }
            }
            DestroyWindow(h);
            0
        }
        WM_KEYDOWN if wp as u16 == VK_ESCAPE => {
            DestroyWindow(h);
            0
        }
        WM_KILLFOCUS => {
            DestroyWindow(h);
            0
        }
        WM_TIMER => {
            if let Some((t0, x, y)) = LANG_ANIM.get() {
                let t = (t0.elapsed().as_secs_f32() * 1000.0 / LANG_ANIM_MS).min(1.0);
                let e = 1.0 - (1.0 - t).powi(3);
                SetLayeredWindowAttributes(h, 0, (255.0 * e) as u8, LWA_ALPHA);
                SetWindowPos(h, null_mut(), x, y - (8.0 * lang_scale() * (1.0 - e)) as i32, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                if t >= 1.0 {
                    KillTimer(h, 1);
                    LANG_ANIM.set(None);
                }
            }
            0
        }
        WM_DESTROY => {
            LANG_OPEN.set(None);
            LANG_ANIM.set(None);
            if let Some(p) = LANG_PARENT.get() {
                InvalidateRect(p, null(), 0);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

pub(crate) unsafe fn open_lang_list(hwnd: HWND) {
    if LANG_OPEN.get().is_some() {
        return;
    }
    let s = lang_scale();
    let hi = GetModuleHandleW(null());
    let cls = wide(LANG_LIST);
    let wc = WNDCLASSW { lpfnWndProc: Some(lang_list_proc), hInstance: hi, hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: cls.as_ptr(), ..zeroed() };
    RegisterClassW(&wc);
    let b = lang_box(WIN_W);
    let mut pt = POINT { x: (b[0] * s) as i32, y: (b[3] * s) as i32 + (4.0 * s) as i32 };
    ClientToScreen(hwnd, &mut pt);
    let w = ((b[2] - b[0]) * s) as i32;
    let h = ((LANG_ITEM_H * LANGS.len() as f32 + 12.0) * s) as i32;
    let list = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED, cls.as_ptr(), null(), WS_POPUP, pt.x, pt.y, w, h, null_mut(), null_mut(), hi, null());
    let rad = (12.0 * s) as i32;
    SetWindowRgn(list, CreateRoundRectRgn(0, 0, w + 1, h + 1, rad * 2, rad * 2), 1);
    LANG_HOVER.set(usize::MAX);
    LANG_PARENT.set(Some(hwnd));
    LANG_OPEN.set(Some(list));
    SetLayeredWindowAttributes(list, 0, 0, LWA_ALPHA);
    LANG_ANIM.set(Some((std::time::Instant::now(), pt.x, pt.y)));
    SetTimer(list, 1, 10, None);
    ShowWindow(list, SW_SHOW);
    SetForegroundWindow(list);
    InvalidateRect(hwnd, null(), 0);
}

pub(crate) fn lang_changed(hwnd: HWND, written: bool) {
    let (text, ok) = if written {
        (
            t!(
                "Язык изменён во всех программах WinRust.",
                "Language changed in every WinRust program.",
                ja: "すべての WinRust プログラムの言語を変更しました。",
                pt: "Idioma alterado em todos os programas da WinRust.",
                zh: "所有 WinRust 程序的语言都已切换。"
            ),
            true,
        )
    } else {
        (
            t!(
                "Язык переключён только в этом окне: %ProgramData%\\WinRust\\lang.txt защищён от записи. Запустите установщик от имени администратора, чтобы он применился везде.",
                "Only this window switched: %ProgramData%\\WinRust\\lang.txt could not be written. Run the installer as administrator to apply the language everywhere.",
                ja: "このウィンドウだけが切り替わりました: %ProgramData%\\WinRust\\lang.txt に書き込めません。すべてに反映するにはインストーラーを管理者として実行してください。",
                pt: "Somente esta janela mudou: não foi possível gravar %ProgramData%\\WinRust\\lang.txt. Execute o instalador como administrador para aplicar o idioma em todos.",
                zh: "只有这个窗口切换了：无法写入 %ProgramData%\\WinRust\\lang.txt。请以管理员身份运行安装程序，才能让所有程序都生效。"
            ),
            false,
        )
    };
    *MSG.lock().unwrap() = (text.into(), ok);
    unsafe { InvalidateRect(hwnd, null(), 0) };
}

pub(crate) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == winrust_common::style::msg() {
        winrust_common::style::reload();
        apply_frame(hwnd);
        InvalidateRect(hwnd, null(), 0);
        return 0;
    }
    match msg {
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return 1,
        WM_MOUSEMOVE => {
            let h = hit(hwnd, lp);
            if h != HOVER.get() {
                HOVER.set(h);
                InvalidateRect(hwnd, null(), 0);
            }
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
        }
        WM_MOUSEWHEEL if PAGE.get() == 1 && SETTINGS.get().is_none() && DIALOG.with_borrow(|d| d.is_none()) => {
            let d = (wp >> 16) as i16 as f32;
            let next = (SCROLL.get() - d / 120.0 * ROW_H * 1.5).clamp(0.0, max_list_scroll());
            SCROLL.set(next);
            HOVER.set(None);
            InvalidateRect(hwnd, null(), 0);
        }
        WM_SETCURSOR if (lp & 0xFFFF) as u32 == HTCLIENT => {
            SetCursor(LoadCursorW(null_mut(), if HOVER.get().is_some() { IDC_HAND } else { IDC_ARROW }));
            return 1;
        }
        WM_MOUSELEAVE => {
            HOVER.set(None);
            InvalidateRect(hwnd, null(), 0);
        }
        WM_LBUTTONUP => {
            if let Some(i) = hit(hwnd, lp) {
                click(hwnd, i);
            }
        }
        WM_KEYDOWN if SETTINGS.get().is_some() && wp as u16 == VK_ESCAPE => {
            SETTINGS.set(None);
            InvalidateRect(hwnd, null(), 0);
        }
        WM_KEYDOWN if DIALOG.with_borrow(|d| d.is_some()) => match wp as u16 {
            VK_ESCAPE => close_dialog(hwnd, false),
            VK_RETURN if DIALOG.with_borrow(|d| d.as_ref().is_some_and(|d| !d.danger)) => close_dialog(hwnd, true),
            _ => {}
        },
        WM_KEYDOWN if !BUSY.load(Relaxed) => match wp as u16 {
            VK_ESCAPE if PAGE.get() == 1 => click(hwnd, ID_BACK),
            VK_RETURN if matches!(PAGE.get(), 0 | 3) => click(hwnd, ID_MAIN),
            _ => {}
        },
        WM_LANG_DONE => lang_changed(hwnd, wp != 0),
        WM_DONE => finished(hwnd),
        WM_TIMER if wp == 1 => {
            InvalidateRect(hwnd, null(), 0);
        }
        WM_CLOSE if BUSY.load(Relaxed) => {}
        WM_DESTROY => {
            LANG_OPEN.with(|o| {
                if let Some(h) = o.take() {
                    DestroyWindow(h);
                }
            });
            PostQuitMessage(0)
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}
