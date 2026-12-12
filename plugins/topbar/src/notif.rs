//! The notifications under the calendar (#126): Windows keeps them, UserNotificationListener reads and dismisses them.
//! The calls wait, so they run in a thread; the flyout paints the last answer.
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
};
use windows::UI::Notifications::{KnownNotificationBindings, Management::UserNotificationListener, Management::UserNotificationListenerAccessStatus, NotificationKinds, UserNotification};

#[derive(Clone)]
pub struct Note {
    pub id: u32,
    pub app: String,
    pub aumid: String,
    pub text: String,
}

/// How many the panel shows.
pub const ROWS: usize = 3;

/// None: not read yet or Windows does not let us.
pub static LIST: Mutex<Option<Vec<Note>>> = Mutex::new(None);
static OS_LIST: Mutex<Option<Vec<Note>>> = Mutex::new(None);
static LOCAL: Mutex<Vec<Note>> = Mutex::new(Vec::new());
static NEXT_LOCAL_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x8000_0001);
static LAST_LOCAL: Mutex<(String, String, u64)> = Mutex::new((String::new(), String::new(), 0));
static BUSY: AtomicBool = AtomicBool::new(false);

fn rebuild_list() {
    let local = LOCAL.lock().unwrap().clone();
    let os = OS_LIST.lock().unwrap().clone();
    let merged = match (os, local.is_empty()) {
        (Some(mut v), false) => {
            let mut out = local;
            out.append(&mut v);
            Some(out)
        }
        (Some(v), true) => Some(v),
        (None, false) => Some(local),
        (None, true) => None,
    };
    *LIST.lock().unwrap() = merged;
}

/// Number of unread notifications currently waiting (Windows toasts + tray balloons).
pub fn unread_count() -> usize {
    LIST.lock().unwrap().as_ref().map_or(0, Vec::len)
}

/// Number of unread notifications in `LIST` belonging to an app (matched by AUMID or app display name / exe stem).
pub fn count_for_app(aumid: &str, exe_stem: &str) -> u32 {
    let a = aumid.to_lowercase();
    let e = exe_stem.to_lowercase();
    if a.is_empty() && e.is_empty() {
        return 0;
    }
    LIST.lock()
        .unwrap()
        .as_ref()
        .map_or(0, |list| {
            list.iter()
                .filter(|n| {
                    let na = n.aumid.to_lowercase();
                    let np = n.app.to_lowercase();
                    (!a.is_empty() && !na.is_empty() && (na == a || na.contains(&a) || a.contains(&na)))
                        || (!e.is_empty() && e.len() >= 2 && (np == e || np.contains(&e) || (!na.is_empty() && na.contains(&e))))
                })
                .count() as u32
        })
}

/// Records a local notification (e.g. from a Win32 tray balloon `NIF_INFO`) and triggers a popup toast on the bar.
pub fn push_local(app: String, text: String) {
    let app = app.trim().to_string();
    let text = text.trim().to_string();
    if text.is_empty() {
        return;
    }
    let now = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
    {
        let mut last = LAST_LOCAL.lock().unwrap();
        if last.0 == app && last.1 == text && now.saturating_sub(last.2) < 6000 {
            return; // deduplicate rapid duplicate balloon updates
        }
        *last = (app.clone(), text.clone(), now);
    }
    let id = NEXT_LOCAL_ID.fetch_add(1, Relaxed);
    let note = Note { id, app, aumid: String::new(), text };
    {
        let mut loc = LOCAL.lock().unwrap();
        loc.insert(0, note.clone());
        loc.truncate(15);
    }
    rebuild_list();
    let mut quns = 0;
    let free = unsafe { windows_sys::Win32::UI::Shell::SHQueryUserNotificationState(&mut quns) } < 0 || quns == 5;
    if free {
        FRESH.lock().unwrap().push(note);
        let bar = super::BAR.load(Relaxed);
        if bar != 0 {
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(bar as _, super::TOAST, 0, 0) };
        }
    }
}

/// One line out of a toast's text elements.
fn one_line(parts: &[String]) -> String {
    parts.iter().flat_map(|p| p.split_whitespace()).collect::<Vec<_>>().join(" ")
}

fn note(n: &UserNotification) -> windows::core::Result<Note> {
    let texts = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?.GetTextElements()?;
    let parts: Vec<String> = texts.into_iter().filter_map(|t| t.Text().ok().map(|s| s.to_string())).collect();
    let app = n.AppInfo().and_then(|a| a.DisplayInfo()).and_then(|d| d.DisplayName()).map(|s| s.to_string()).unwrap_or_default();
    let aumid = n.AppInfo().and_then(|a| a.AppUserModelId()).map(|s| s.to_string()).unwrap_or_default();
    Ok(Note { id: n.Id()?, app, aumid, text: one_line(&parts) })
}

fn read() -> windows::core::Result<Option<Vec<Note>>> {
    let l = UserNotificationListener::Current()?;
    if l.GetAccessStatus()? != UserNotificationListenerAccessStatus::Allowed {
        return Ok(None);
    }
    let all = l.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
    let mut v: Vec<Note> = all.into_iter().filter_map(|n| note(&n).ok()).collect();
    v.reverse(); // newest first
    Ok(Some(v))
}

/// Runs `f` on the listener (if given), then reads the list again. One thread at a time.
fn run(f: Option<Box<dyn FnOnce(&UserNotificationListener) + Send>>) {
    if BUSY.swap(true, Relaxed) && f.is_none() {
        return;
    }
    std::thread::spawn(move || {
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
        if let (Some(f), Ok(l)) = (f, UserNotificationListener::Current()) {
            f(&l);
        }
        *OS_LIST.lock().unwrap() = read().ok().flatten();
        rebuild_list();
        BUSY.store(false, Relaxed);
    });
}

pub fn refresh() {
    run(None);
}

/// Notifications that came since the last look, for the bar's pop-up.
pub static FRESH: Mutex<Vec<Note>> = Mutex::new(Vec::new());
static SEEN: Mutex<Option<Vec<u32>>> = Mutex::new(None);

/// What is new in `now`; the first look only remembers.
fn fresh(seen: &mut Option<Vec<u32>>, now: &[Note]) -> Vec<Note> {
    let old = seen.replace(now.iter().map(|n| n.id).collect());
    old.map(|o| now.iter().filter(|n| !o.contains(&n.id)).cloned().collect()).unwrap_or_default()
}

/// Looks for new notifications and tells the bar; nothing pops up over a game, a presentation or in quiet hours.
// shortcut: asked every 4 s; Windows gives its own event only to packaged apps
pub fn poll() {
    if BUSY.swap(true, Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
        if let Ok(Some(v)) = read() {
            let new = fresh(&mut SEEN.lock().unwrap(), &v);
            *OS_LIST.lock().unwrap() = Some(v);
            rebuild_list();
            let mut quns = 0;
            let free = unsafe { windows_sys::Win32::UI::Shell::SHQueryUserNotificationState(&mut quns) } < 0 || quns == 5; // QUNS_ACCEPTS_NOTIFICATIONS
            if !new.is_empty() && free {
                FRESH.lock().unwrap().extend(new.into_iter().take(ROWS));
                let bar = super::BAR.load(Relaxed);
                if bar != 0 {
                    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(bar as _, super::TOAST, 0, 0) };
                }
            }
        }
        BUSY.store(false, Relaxed);
    });
}

/// The row has room for one line: the whole text in a box (#339).
pub fn open(id: u32) {
    let Some(n) = LIST.lock().unwrap().iter().flatten().find(|n| n.id == id).cloned() else { return };
    std::thread::spawn(move || {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW};
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        unsafe { MessageBoxW(std::ptr::null_mut(), wide(&n.text).as_ptr(), wide(&n.app).as_ptr(), MB_TOPMOST | MB_SETFOREGROUND) };
    });
}

pub fn dismiss(id: u32) {
    if id >= 0x8000_0000 {
        LOCAL.lock().unwrap().retain(|n| n.id != id);
        rebuild_list();
        return;
    }
    if let Some(v) = OS_LIST.lock().unwrap().as_mut() {
        v.retain(|n| n.id != id);
    }
    rebuild_list();
    run(Some(Box::new(move |l| _ = l.RemoveNotification(id))));
}

pub fn clear() {
    LOCAL.lock().unwrap().clear();
    let ids: Vec<u32> = OS_LIST.lock().unwrap().as_mut().map(|v| v.drain(..).map(|n| n.id).collect()).unwrap_or_default();
    rebuild_list();
    if ids.is_empty() {
        return;
    }
    run(Some(Box::new(move |l| {
        let _ = l.ClearNotifications(); // fails for an unpackaged app like this one: they came back on the next look (#315)
        for id in ids {
            let _ = l.RemoveNotification(id);
        }
    })));
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_what_came_since_the_last_look_is_fresh() {
        let n = |id| super::Note { id, app: String::new(), aumid: String::new(), text: String::new() };
        let ids = |v: Vec<super::Note>| v.iter().map(|n| n.id).collect::<Vec<_>>();
        let mut seen = None;
        assert!(super::fresh(&mut seen, &[n(1), n(2)]).is_empty()); // the bar just started
        assert_eq!(ids(super::fresh(&mut seen, &[n(3), n(2)])), [3]);
        assert!(super::fresh(&mut seen, &[n(2)]).is_empty());
    }

    #[test]
    fn toast_lines_become_one() {
        assert_eq!(super::one_line(&["Title".into(), "two\r\n lines".into(), String::new()]), "Title two lines");
    }
}
