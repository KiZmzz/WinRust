//! topbar: a bar on every other monitor (#124), like Windows 11's: Start, the same pins and windows, the clock, and the
//! tray icons chosen for that monitor (#305). The system group stays on the primary one.
//! shortcut: always horizontal (a side bar or the dock is a plain strip here), the primary monitor's scale, no tooltips,
//! previews or app menus; a button with several windows steps through them.
use super::*;
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, HMONITOR};

thread_local! {
    static BARS: RefCell<Vec<(HWND, [i32; 4])>> = const { RefCell::new(Vec::new()) }; // window and its monitor (l, t, r, b)
    static HOT: Cell<(HWND, i32)> = const { Cell::new((null_mut(), NONE)) };
}

fn off_marker() -> PathBuf {
    appdata_file("topbar-primary-only.txt")
}

pub(crate) fn enabled() -> bool {
    !off_marker().exists()
}

pub(crate) fn set_enabled(on: bool) {
    let _ = if on { std::fs::remove_file(off_marker()) } else { std::fs::write(off_marker(), "1") };
    if !on {
        for &t in unsafe { tray() }.iter().skip(1) {
            unsafe { ShowWindow(t, SW_SHOWNA) }; // our bars go: explorer's own come back on those monitors
        }
    }
}

/// True when the pointer is currently resting on app button `btn` on any secondary monitor's taskbar.
pub(crate) fn is_hot(btn: i32) -> bool {
    let (h, b) = HOT.get();
    !h.is_null() && b == btn
}

/// Screen x center of app button `btn` on secondary bar `hwnd`, or None if not shown on it.
unsafe fn btn_screen_cx(hwnd: HWND, btn: i32) -> Option<i32> {
    let mut wr: RECT = zeroed();
    GetWindowRect(hwnd, &mut wr);
    let list = shown(hwnd);
    let slot = list.iter().position(|&i| i as i32 == btn)?;
    let (x0, bw, _) = geometry(wr.right - wr.left, list.len() as i32);
    Some(wr.left + x0 + slot as i32 * (bw + sc(4)) + bw / 2)
}
fn bars() -> Vec<(HWND, [i32; 4])> {
    BARS.with_borrow(|b| b.clone())
}

fn rect([left, top, right, bottom]: [i32; 4]) -> RECT {
    RECT { left, top, right, bottom }
}

/// Every monitor but the primary one.
pub unsafe fn others() -> Vec<[i32; 4]> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> i32 {
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(m, &mut mi) != 0 && mi.dwFlags & 1 == 0 {
            // MONITORINFOF_PRIMARY
            let r = mi.rcMonitor;
            (*(lp as *mut Vec<[i32; 4]>)).push([r.left, r.top, r.right, r.bottom]);
        }
        1
    }
    let mut v: Vec<[i32; 4]> = Vec::new();
    EnumDisplayMonitors(null_mut(), null(), Some(each), &mut v as *mut _ as LPARAM);
    v
}

fn height() -> i32 {
    if vert() { sc(BAR_H) } else { bar_h() }
}

/// The bar's rectangle on a monitor.
fn bar_rect(m: [i32; 4], h: i32, top: bool) -> [i32; 4] {
    if top { [m[0], m[1], m[2], m[1] + h] } else { [m[0], m[3] - h, m[2], m[3]] }
}

/// What stays for maximized windows when the bar takes `strip` pixels.
fn work(m: [i32; 4], strip: i32, top: bool) -> [i32; 4] {
    if top { [m[0], m[1] + strip, m[2], m[3]] } else { [m[0], m[1], m[2], m[3] - strip] }
}

/// Creates, moves or removes the bars to match the monitors and settings. Called whenever the main bar is placed.
pub(crate) unsafe fn sync() {
    let want = if enabled() { others() } else { Vec::new() };
    if bars().iter().map(|b| b.1).ne(want.iter().copied()) {
        release();
        let hi = GetModuleHandleW(null());
        let class = wide("topbar_second");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: class.as_ptr(), ..zeroed() });
        let ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let made: Vec<(HWND, [i32; 4])> = want
            .iter()
            .map(|&m| {
                let w = CreateWindowExW(ex, class.as_ptr(), null(), WS_POPUP, m[0], m[1], 1, 1, null_mut(), null_mut(), hi, null());
                if !w.is_null() {
                    let mut ab: APPBARDATA = zeroed();
                    ab.cbSize = size_of::<APPBARDATA>() as u32;
                    ab.hWnd = w;
                    ab.uCallbackMessage = CALLBACK;
                    SHAppBarMessage(ABM_NEW, &mut ab);
                }
                (w, m)
            })
            .collect();
        BARS.set(made);
    }
    let strip = if i18n::style::autohide() { 0 } else { height() };
    let top = at_top();
    for (w, m) in bars() {
        apply_opacity(w);
        let b = bar_rect(m, height(), top);
        // Reserve the edge as a real Windows AppBar on this secondary monitor AND set its work area directly
        let mut ab: APPBARDATA = zeroed();
        ab.cbSize = size_of::<APPBARDATA>() as u32;
        ab.hWnd = w;
        ab.uEdge = if top { ABE_TOP } else { ABE_BOTTOM };
        ab.rc = if top { RECT { left: m[0], top: m[1], right: m[2], bottom: m[1] + strip } } else { RECT { left: m[0], top: m[3] - strip, right: m[2], bottom: m[3] } };
        SHAppBarMessage(ABM_QUERYPOS, &mut ab);
        if top {
            ab.rc.top = m[1];
            ab.rc.bottom = m[1] + strip;
        } else {
            ab.rc.bottom = m[3];
            ab.rc.top = m[3] - strip;
        }
        SHAppBarMessage(ABM_SETPOS, &mut ab);
        set_work_area(rect(work(m, strip, top)));

        let mut cur: RECT = zeroed();
        GetWindowRect(w, &mut cur);
        if (cur.left, cur.top, cur.right, cur.bottom) != (b[0], b[1], b[2], b[3]) {
            let flags = SWP_NOACTIVATE | if IsWindowVisible(w) != 0 { SWP_NOZORDER } else { 0 };
            SetWindowPos(w, HWND_TOPMOST, b[0], b[1], b[2] - b[0], b[3] - b[1], flags);
        }
        InvalidateRect(w, null(), 0);
    }
    update(BAR.load(Relaxed) as HWND);
}

/// True if any secondary monitor's work area was reset (e.g. by Explorer hiding its own secondary taskbar).
pub(crate) unsafe fn work_area_drifted() -> bool {
    let list = bars();
    if list.is_empty() {
        return false;
    }
    let strip = if i18n::style::autohide() { 0 } else { height() };
    let top = at_top();
    for (_, m) in list {
        let want = work(m, strip, top);
        let r = rect(m);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut mi) != 0 {
            let cur = mi.rcWork;
            if (cur.left, cur.top, cur.right, cur.bottom) != (want[0], want[1], want[2], want[3]) {
                return true;
            }
        }
    }
    false
}

/// Hidden under a fullscreen window of its monitor (when fullscreen hiding is enabled), and with auto-hide while the pointer is away.
pub(crate) unsafe fn update(main: HWND) {
    let list = bars();
    if list.is_empty() {
        return;
    }
    let covered = if i18n::style::hides_fullscreen() { fg_covers(main).map(|m| [m.left, m.top, m.right, m.bottom]) } else { None };
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    let hide_away = i18n::style::autohide();
    let top = at_top();
    let h = height();
    for (w, m) in list {
        let shown = IsWindowVisible(w) != 0;
        let b = bar_rect(m, h, top);
        let edge = if top { pt.y <= m[1] } else { pt.y >= m[3] - 1 };
        let over = pt.x >= b[0] && pt.x < b[2] && (edge || (shown && pt.y >= b[1] && pt.y < b[3]));
        let show = covered != Some(m) && (!hide_away || over || fly::any_open());
        if show != shown {
            if show {
                SetWindowPos(w, HWND_TOPMOST, b[0], b[1], b[2] - b[0], b[3] - b[1], SWP_NOACTIVATE | SWP_SHOWWINDOW);
                InvalidateRect(w, null(), 0);
            } else {
                ShowWindow(w, SW_HIDE);
            }
        }
    }
}

pub(crate) unsafe fn invalidate() {
    for (w, _) in bars() {
        InvalidateRect(w, null(), 0);
    }
}

/// Removes the bars and gives their strips back.
pub(crate) unsafe fn release() {
    for (w, _) in BARS.take() {
        let mut ab: APPBARDATA = zeroed();
        ab.cbSize = size_of::<APPBARDATA>() as u32;
        ab.hWnd = w;
        SHAppBarMessage(ABM_REMOVE, &mut ab);
        DestroyWindow(w);
    }
    restore_work_areas();
}

/// Also for `--restore`: a killed bar's strips are still reserved.
pub(crate) unsafe fn restore_work_areas() {
    for m in others() {
        set_work_area(rect(m));
    }
}

/// (left of the first button, button width) for `n` buttons on a bar `w` wide with `side` kept free at both ends.
fn row(w: i32, n: i32, gap: i32, max: i32, side: i32, left: bool) -> (i32, i32) {
    let n = n.max(1);
    let room = w - 2 * side;
    let bw = ((room + gap) / n - gap).clamp(max / 3, max);
    let used = n * (bw + gap) - gap;
    (if left { gap } else { ((w - used) / 2).max(gap) }, bw)
}

fn clock_w() -> i32 {
    sc(96)
}

const CHEV: i32 = -20; // chooses the tray icons of this monitor
const TRAY_W: i32 = 28; // one tray cell, logical px

/// topbar-tray-monitors.txt: one "left,top<TAB>icon key" line per icon kept on a monitor.
fn kept(file: &str, monitor: [i32; 4]) -> Vec<String> {
    let id = format!("{},{}\t", monitor[0], monitor[1]);
    file.lines().filter_map(|l| l.strip_prefix(&id)).map(str::to_string).collect()
}

fn flipped(file: &str, monitor: [i32; 4], key: &str) -> String {
    let line = format!("{},{}\t{key}", monitor[0], monitor[1]);
    let mut v: Vec<&str> = file.lines().filter(|l| *l != line).collect();
    if v.len() == file.lines().count() {
        v.push(&line);
    }
    v.join("\n")
}

fn tray_file() -> PathBuf {
    appdata_file("topbar-tray-monitors.txt")
}

thread_local! {
    static KEPT: RefCell<Option<String>> = const { RefCell::new(None) }; // the file, read once: paint asks all the time
}

fn kept_file() -> String {
    KEPT.with_borrow_mut(|k| k.get_or_insert_with(|| std::fs::read_to_string(tray_file()).unwrap_or_default()).clone())
}

fn monitor_of(hwnd: HWND) -> [i32; 4] {
    bars().into_iter().find(|b| b.0 == hwnd).map_or([0; 4], |b| b.1)
}

/// Indices into TAPPS of the running icons this bar shows.
fn icons(hwnd: HWND) -> Vec<usize> {
    let keys = kept(&kept_file(), monitor_of(hwnd));
    TAPPS.with_borrow(|t| (0..t.len()).filter(|&i| !t[i].hidden && keys.contains(&t[i].key)).collect())
}

/// Left edge of tray cell `k` (the chevron is the leftmost, k = 0) on a bar `width` wide with `n` icons.
fn tray_x(width: i32, n: usize, k: usize) -> i32 {
    width - clock_w() - (n as i32 + 1 - k as i32) * sc(TRAY_W)
}

unsafe fn choose(hwnd: HWND) {
    let monitor = monitor_of(hwnd);
    let keys = kept(&kept_file(), monitor);
    let all: Vec<(String, String)> = TAPPS.with_borrow(|t| t.iter().filter(|x| !x.hidden).map(|x| (x.key.clone(), x.tip.lines().next().unwrap_or("").trim().to_string())).collect());
    let items = all.iter().map(|(key, tip)| fly::MItem::new(if tip.is_empty() { key.clone() } else { tip.clone() }).on(keys.contains(key))).collect();
    let head = (null_mut(), "\u{E7F4}", t!("Значки на этом мониторе", "Icons on this monitor", ja: "このモニターのアイコン", pt: "Ícones neste monitor", zh: "此显示器上的图标").to_string(), t!("Нажмите, чтобы показать или убрать", "Click to show or hide", ja: "クリックで表示 / 非表示", pt: "Clique para mostrar ou ocultar", zh: "点击显示或隐藏").to_string());
    let mut b: RECT = zeroed();
    GetWindowRect(hwnd, &mut b);
    fly::menu((b.left + b.right) / 2, Some(head), items, move |i| {
        if let Some((key, _)) = all.get(i) {
            let new = flipped(&kept_file(), monitor, key);
            let _ = std::fs::write(tray_file(), &new);
            KEPT.set(Some(new));
            invalidate();
        }
    });
    fly::move_to_bar(fly::Kind::Menu, b, at_top());
}

/// The BTNS indices this bar shows, Start first.
unsafe fn shown(w: HWND) -> Vec<usize> {
    if crate::opt(crate::Opt::OwnMonitor) == 0 {
        return (0..BTNS.with_borrow(|b| b.len())).collect();
    }
    let m = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) as isize;
    BTNS.with_borrow(|b| {
        let own = |i: &usize| b[*i].mon == m;
        // Start, then pins with no window here (their primary entry launches), then this monitor's buttons
        let idle = |i: &usize| *i > 0 && b[*i].mon == 0 && b[*i].pin.is_some() && !b.iter().any(|o| o.mon == m && o.pin == b[*i].pin);
        std::iter::once(0).chain((0..b.len()).filter(idle)).chain((0..b.len()).filter(own)).collect()
    })
}

unsafe fn geometry(width: i32, n: i32) -> (i32, i32, i32) {
    let tray = TAPPS.with_borrow(|t| t.len().min(8)) as i32 * sc(TRAY_W); // shortcut: room for 8 kept icons before they meet the buttons
    // #458: the buttons used to be capped at a fixed 44 px here while the primary bar grows with its "Bar" size setting
    // (38 / 44 / 52), so the icons sat closer together on the other monitors. Take the primary bar's own width and gap
    // as the reference; this bar only narrows them when its own screen has less room.
    let (bw, gap) = crate::bar_btn_metrics();
    let (x0, bw) = row(width, n, gap, bw, clock_w() + tray, i18n::style::align_left());
    (x0, bw, n)
}

/// CLOCK, CHEV, TAPP + the icon's place on this bar, a button index (0 = Start) or NONE.
unsafe fn hit(w: HWND, x: i32) -> i32 {
    let mut r: RECT = zeroed();
    GetClientRect(w, &mut r);
    if x >= r.right - clock_w() {
        return CLOCK;
    }
    let n_icons = icons(w).len();
    if x >= tray_x(r.right, n_icons, 0) {
        let k = ((x - tray_x(r.right, n_icons, 0)) / sc(TRAY_W).max(1)) as usize;
        return if k == 0 { CHEV } else { TAPP + k as i32 - 1 };
    }
    let list = shown(w);
    let (x0, bw, n) = geometry(r.right, list.len() as i32);
    let (d, step) = (x - x0, bw + sc(4));
    if d < 0 || d % step >= bw || d / step >= n { NONE } else { list[(d / step) as usize] as i32 }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let wdc = BeginPaint(hwnd, &mut ps);
    let mut cr: RECT = zeroed();
    GetClientRect(hwnd, &mut cr);
    if cr.right <= 0 || cr.bottom <= 0 {
        EndPaint(hwnd, &ps);
        return;
    }
    let op = i18n::style::bar_opacity();
    let glass = op < 100 && i18n::style::bar_glass();
    let translucent = op < 100;
    let [f_txt, f_small, _, f_bold] = bar_fonts();
    let edge = if at_top() { cr.bottom - 1 } else { 0 };
    let (top, bot) = (sc(4), cr.bottom - sc(4));
    let mid = (top + bot) / 2;
    let hot = if HOT.get().0 == hwnd { HOT.get().1 } else { NONE };
    let fg = GetForegroundWindow();
    let list = shown(hwnd);
    let (x0, bw, _) = geometry(cr.right, list.len() as i32);
    let kept = icons(hwnd);
    let (tm, dt) = clock_texts();
    let unread_total = notif::unread_count() as u32;
    let pulse = ((now_ms() as f32 / 320.0).sin() * 0.5 + 0.5).powf(0.75);
    let any_flash = std::cell::Cell::new(false);

    let draw_fg = |dc: HDC, bg_base: u32| {
        SetBkMode(dc, TRANSPARENT as i32);
        let of = SelectObject(dc, f_txt);
        let hover_col = if translucent { mix(bg_base, pal().text, 0.11) } else { pal().hover };
        let act_col = if translucent { mix(mix(bg_base, pal().text, 0.14), pal().accent, 0.16) } else { mix(pal().active, pal().accent, 0.12) };

        BTNS.with_borrow(|btns| {
            for (slot, &i) in list.iter().enumerate() {
                let Some(b) = btns.get(i) else { continue };
                let x = x0 + slot as i32 * (bw + sc(4));
                let r = RECT { left: x, top, right: x + bw, bottom: bot };
                let away = crate::opt(crate::Opt::OwnMonitor) != 0 && b.mon == 0;
                let act = !away && b.wins.contains(&fg);
                let att = i > 0 && btn_flashing(b, act);
                let unread = if i > 0 { btn_unread_count(b) } else { 0 };
                if att {
                    any_flash.set(true);
                    fill(dc, r, mix(bg_base, FLASH_ORANGE, 0.28 + 0.52 * pulse), rr(12));
                } else if act {
                    fill(dc, r, act_col, rr(12));
                } else if hot == i as i32 {
                    fill(dc, r, hover_col, rr(12));
                }
                if i == 0 {
                    let (t, g, cx) = (sc(8), sc(1).max(1), (r.left + r.right) / 2);
                    for (dx, dy) in [(-1, -1), (0, -1), (-1, 0), (0, 0)] {
                        let (px, py) = (cx + if dx < 0 { -t - g } else { g }, mid + if dy < 0 { -t - g } else { g });
                        fill(dc, RECT { left: px, top: py, right: px + t, bottom: py + t }, pal().accent, sc(3));
                    }
                    continue;
                }
                let ic = match b.pin {
                    Some(p) => PINS.with_borrow(|pins| pins.get(p).map_or(null_mut(), |p| p.icon)),
                    None => b.icon,
                };
                let ic = if ic.is_null() { b.wins.first().map_or(ic, |&w| icon_of(w)) } else { ic };
                let isz = icon_px().min(bw - sc(6));
                let ix = x + (bw - isz) / 2;
                let iy = mid - isz / 2 - sc(2);
                if !ic.is_null() {
                    DrawIconEx(dc, ix, iy, ic, isz, isz, 0, null_mut(), DI_NORMAL);
                }
                if unread > 0 || att {
                    paint_badge(dc, (ix + isz - sc(1)).min(r.right - sc(7)), (iy + sc(2)).max(r.top + sc(7)), unread, bg_base, BADGE_RED);
                }
                if !away && !b.wins.is_empty() {
                    let pw = if att { sc(16) } else if act { sc(18) } else { sc(6) };
                    let pcol = if att { FLASH_ORANGE } else if act { pal().accent } else { pal().dim };
                    fill(dc, RECT { left: x + (bw - pw) / 2, top: bot - sc(4), right: x + (bw + pw) / 2, bottom: bot - sc(1) }, pcol, sc(3));
                }
            }
        });

        let cell = |k: usize| {
            let left = tray_x(cr.right, kept.len(), k);
            RECT { left, top, right: left + sc(TRAY_W), bottom: bot }
        };
        if hot == CHEV {
            fill(dc, cell(0), hover_col, sc(8));
        }
        // #458: the "⌄" / "⌃" text glyphs sat at the bottom of the cell. Draw the same vector chevron the primary bar
        // draws, centred on the bar's middle line.
        let c0 = cell(0);
        chevron(dc, (c0.left + c0.right) / 2, mid, icon_sc(5), if at_top() { 180.0 } else { 0.0 }, pal().dim);
        TAPPS.with_borrow(|t| {
            for (k, &i) in kept.iter().enumerate() {
                let r = cell(k + 1);
                if hot == TAPP + k as i32 {
                    fill(dc, r, hover_col, sc(8));
                }
                let s = sc(16);
                if !t[i].icon.is_null() {
                    DrawIconEx(dc, r.left + (sc(TRAY_W) - s) / 2, mid - s / 2, t[i].icon, s, s, 0, null_mut(), DI_NORMAL);
                }
            }
        });

        let cb = RECT { left: cr.right - clock_w(), top, right: cr.right - sc(6), bottom: bot };
        if hot == CLOCK {
            fill(dc, cb, hover_col, sc(8));
        }
        SelectObject(dc, f_bold);
        text(dc, &tm, RECT { bottom: mid + sc(1), ..cb }, pal().text, DT_CENTER);
        SelectObject(dc, f_small);
        text(dc, &dt, RECT { top: mid - sc(1), ..cb }, mix(pal().dim, pal().text, 0.35), DT_CENTER);
        if unread_total > 0 {
            paint_badge(dc, cb.right - sc(8), cb.top + sc(7), unread_total, bg_base, BADGE_RED);
        }
        SelectObject(dc, of);
    };

    if op >= 100 {
        let (dc, bmp) = (CreateCompatibleDC(wdc), CreateCompatibleBitmap(wdc, cr.right, cr.bottom));
        let old = SelectObject(dc, bmp);
        fill(dc, cr, pal().bg, 0);
        fill(dc, RECT { left: 0, top: edge, right: cr.right, bottom: edge + 1 }, pal().line, 0);
        draw_fg(dc, pal().bg);
        BitBlt(wdc, 0, 0, cr.right, cr.bottom, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
    } else {
        crate::present_dual(hwnd, wdc, cr.right, cr.bottom, op, glass, false, draw_fg);
    }
    if any_flash.get() {
        SetTimer(hwnd, 4, 80, None); // rhythmic Windows-style orange flash pulse on secondary bars
    } else {
        KillTimer(hwnd, 4);
    }
    EndPaint(hwnd, &ps);
}

/// Start and the calendar open next to this bar instead of the primary one.
unsafe fn panel(hwnd: HWND, kind: fly::Kind) {
    fly::toggle_click(kind);
    let mut b: RECT = zeroed();
    GetWindowRect(hwnd, &mut b);
    fly::move_to_bar(kind, b, at_top());
}

unsafe fn press_button(hwnd: HWND, i: i32, msg: u32) {
    match i {
        CLOCK if msg == WM_LBUTTONDOWN => panel(hwnd, fly::Kind::Cal),
        CHEV if msg == WM_LBUTTONDOWN => choose(hwnd),
        0 if msg == WM_LBUTTONDOWN => panel(hwnd, fly::Kind::Start),
        1.. => {
            let mut wins = BTNS.with_borrow(|b| b.get(i as usize).map(|b| b.wins.clone())).unwrap_or_default();
            if crate::opt(crate::Opt::OwnMonitor) != 0 {
                wins.retain(|&w| MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) == MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST));
            }
            let at = wins.iter().position(|&w| w == GetForegroundWindow());
            match msg {
                // several windows: the next one each click (the list menu belongs to the primary bar)
                WM_LBUTTONDOWN if wins.len() > 1 => {
                    let w = wins[at.map_or(0, |a| (a + 1) % wins.len())];
                    if IsIconic(w) != 0 {
                        ShowWindow(w, SW_RESTORE);
                    }
                    SetForegroundWindow(w);
                }
                // idle here but maybe open elsewhere: launch, and never touch that monitor's windows
                WM_LBUTTONDOWN | WM_MBUTTONDOWN if wins.is_empty() && crate::opt(crate::Opt::OwnMonitor) != 0 => {
                    if msg == WM_LBUTTONDOWN {
                        let pin = BTNS.with_borrow(|b| b.get(i as usize).and_then(|b| b.pin));
                        if let Some(l) = pin.and_then(|p| PINS.with_borrow(|v| v.get(p).map(|x| x.lnk.clone()))) {
                            crate::open(&l);
                        }
                    }
                }
                WM_LBUTTONDOWN => click(i, true, false),
                WM_MBUTTONDOWN => click(i, false, true),
                _ => {}
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = (lp & 0xffff) as i16 as i32;
    match msg {
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return 1,
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut tme);
            let now = (hwnd, hit(hwnd, x));
            if HOT.replace(now) != now {
                KillTimer(hwnd, 2);
                if now.1 > 0 && !fly::any_open() {
                    SetTimer(hwnd, 2, 240, None); // show live DWM preview on secondary bar hover
                }
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_TIMER if wp == 4 => {
            InvalidateRect(hwnd, null(), 0);
        }
        WM_TIMER if wp == 2 => {
            KillTimer(hwnd, 2);
            let (hh, h) = HOT.get();
            if hh == hwnd && h > 0 && !fly::any_open() {
                if let Some(cx) = btn_screen_cx(hwnd, h) {
                    let mut bar_r: RECT = zeroed();
                    GetWindowRect(hwnd, &mut bar_r);
                    let own = (crate::opt(crate::Opt::OwnMonitor) != 0).then(|| MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) as isize);
                    if !thumbs::show_preview_at(h, cx, bar_r, monitor_of(hwnd), at_top(), own) {
                        thumbs::hide_preview();
                    }
                }
            }
        }
        WM_MOUSELEAVE => {
            KillTimer(hwnd, 2);
            HOT.set((null_mut(), NONE));
            InvalidateRect(hwnd, null(), 0);
        }
        WM_LBUTTONUP | WM_RBUTTONUP if (TAPP..TAPP + 64).contains(&hit(hwnd, x)) => {
            let k = (hit(hwnd, x) - TAPP) as usize;
            if let Some(&i) = icons(hwnd).get(k) {
                let t = TAPPS.with_borrow(|t| t.get(i).map(|x| (x.hwnd, x.uid, x.cb, x.ver)));
                t.into_iter().for_each(|t| tray_click(t, msg == WM_LBUTTONUP));
            }
        }
        WM_RBUTTONUP => {
            let h = hit(hwnd, x);
            if h >= 1 {
                KillTimer(hwnd, 2);
                thumbs::hide_preview();
                if let Some(cx) = btn_screen_cx(hwnd, h) {
                    crate::app_menu_at(hwnd, h, cx, true);
                }
            }
        }
        WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            KillTimer(hwnd, 2);
            thumbs::hide_preview();
            press_button(hwnd, hit(hwnd, x), msg);
            InvalidateRect(hwnd, null(), 0);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_at_the_monitors_edge() {
        let m = [1920, -200, 3840, 880]; // right of the primary, higher up
        assert_eq!(bar_rect(m, 40, false), [1920, 840, 3840, 880]);
        assert_eq!(bar_rect(m, 40, true), [1920, -200, 3840, -160]);
        assert_eq!(work(m, 40, false), [1920, -200, 3840, 840]);
        assert_eq!(work(m, 0, true), m); // auto-hide reserves nothing
    }

    #[test]
    fn each_monitor_keeps_its_own_tray_icons() {
        let (a, b) = ([1920, 0, 3840, 1080], [-1280, 0, 0, 1024]);
        let f = flipped("", a, "steam");
        let f = flipped(&f, b, "discord");
        assert_eq!(kept(&f, a), ["steam"]);
        assert_eq!(kept(&f, b), ["discord"]);
        assert_eq!(kept(&flipped(&f, a, "steam"), a), Vec::<String>::new());
    }

    #[test]
    fn buttons_centered_and_shrinking() {
        assert_eq!(row(1000, 3, 4, 44, 96, false), (430, 44));
        assert_eq!(row(1000, 3, 4, 44, 96, true), (4, 44));
        let (x0, bw) = row(1000, 40, 4, 44, 96, false);
        assert!(bw < 44 && x0 >= 96 && x0 + 40 * (bw + 4) <= 1000 - 96 + 4);
    }
}
