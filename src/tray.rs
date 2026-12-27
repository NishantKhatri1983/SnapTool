use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use windows_sys::Win32::{
    Storage::FileSystem::*,
    System::{LibraryLoader::GetModuleHandleW, Registry::*, Threading::*},
    UI::Shell::*,
};
pub const KEYS: [&str; 3] = ["CaptureHotkey", "ScrollCaptureHotkey", "RecordHotkey"];
pub const ACTIONS: [&str; 5] = ["Capture", "ScrollCapture", "Record", "OpenEditor", "None"];
const EVENT: u32 = WM_APP + 2;
const DONE: u32 = WM_APP + 3;
const CHECK: u32 = WM_APP + 4;
const TIMER: usize = 101;
const CLICK: usize = 102;
const DELAY: usize = 103;
const IDLE: usize = 104;
const RELOAD: usize = 105;
const RESUME: u32 = WM_APP + 5;
const TRIM: usize = 106;
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub fn startup() -> bool {
    unsafe {
        let mut len = 0;
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN).as_ptr(),
            wide("SnapTool").as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut len,
        ) == 0
    }
}
pub fn set_startup(on: bool) -> Result<()> {
    unsafe {
        let name = wide("SnapTool");
        let key = wide(RUN);
        if on {
            let path = wide(format!("\"{}\"", env::current_exe()?.display()));
            ensure!(
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    REG_SZ,
                    path.as_ptr().cast(),
                    (path.len() * 2) as u32
                ) == 0,
                "Cannot enable startup"
            )
        } else if startup() {
            ensure!(
                RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) == 0,
                "Cannot disable startup"
            )
        }
        Ok(())
    }
}
pub fn hotkey(s: &str) -> Option<(u32, u32)> {
    let mut mods = MOD_NOREPEAT;
    let mut vk = None;
    for t in s.split('+').map(|s| s.trim().to_ascii_lowercase()) {
        let code = match t.as_str() {
            "ctrl" | "control" => {
                mods |= MOD_CONTROL;
                continue;
            }
            "alt" => {
                mods |= MOD_ALT;
                continue;
            }
            "shift" => {
                mods |= MOD_SHIFT;
                continue;
            }
            "win" | "windows" => {
                mods |= MOD_WIN;
                continue;
            }
            "printscreen" | "prtsc" | "print" => VK_SNAPSHOT,
            "space" => VK_SPACE,
            "tab" => VK_TAB,
            "enter" | "return" => VK_RETURN,
            "escape" | "esc" => VK_ESCAPE,
            "insert" => VK_INSERT,
            "delete" => VK_DELETE,
            "home" => VK_HOME,
            "end" => VK_END,
            "pageup" => VK_PRIOR,
            "pagedown" => VK_NEXT,
            "left" => VK_LEFT,
            "right" => VK_RIGHT,
            "up" => VK_UP,
            "down" => VK_DOWN,
            "pause" => VK_PAUSE,
            "back" | "backspace" => VK_BACK,
            _ if t.len() == 1 && t.as_bytes()[0].is_ascii_alphanumeric() => {
                t.as_bytes()[0].to_ascii_uppercase() as u16
            }
            _ if t.starts_with('f') => {
                VK_F1
                    + t[1..]
                        .parse::<u16>()
                        .ok()
                        .filter(|k| (1..=24).contains(k))?
                    - 1
            }
            _ if t.starts_with("numpad") => {
                VK_NUMPAD0 + t[6..].parse::<u16>().ok().filter(|k| *k < 10)?
            }
            _ if t.starts_with('d') && t.len() == 2 && t.as_bytes()[1].is_ascii_digit() => {
                t.as_bytes()[1] as u16
            }
            _ => return None,
        };
        if vk.replace(code as u32).is_some() {
            return None;
        }
    }
    Some((mods, vk?))
}
unsafe fn register(h: HWND, s: &Settings) {
    for i in 1..=3 {
        UnregisterHotKey(h, i);
    }
    for (i, key) in KEYS.iter().enumerate() {
        let text = s.txt(key);
        if text.is_empty() {
            continue;
        }
        if !hotkey(text).is_some_and(|(m, k)| RegisterHotKey(h, i as i32 + 1, m, k) != 0) {
            let msg = format!("Shortcut unavailable: {text}. Open Settings to change it.");
            log(&msg);
            notify(h, "SnapTool", &msg)
        } else {
            log(format!("Hotkey registered: {text}"))
        }
    }
}
fn copy(dst: &mut [u16], s: &str) {
    let len = dst.len() - 1;
    for (x, y) in dst[..len].iter_mut().zip(s.encode_utf16()) {
        *x = y
    }
}
fn icon(h: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as _,
        hWnd: h,
        uID: 1,
        ..Default::default()
    }
}
unsafe fn add(h: HWND) {
    let mut d = icon(h);
    d.uFlags = NIF_TIP | NIF_MESSAGE | NIF_ICON;
    d.uCallbackMessage = EVENT;
    d.hIcon = LoadIconW(GetModuleHandleW(null()), 1usize as _);
    if d.hIcon.is_null() {
        d.hIcon = LoadIconW(null_mut(), IDI_APPLICATION)
    }
    copy(&mut d.szTip, "SnapTool");
    if Shell_NotifyIconW(NIM_ADD, &d) == 0 {
        log("Unable to add notification icon")
    }
}
fn notify(h: HWND, title: &str, body: &str) {
    unsafe {
        let mut d = icon(h);
        d.uFlags = NIF_INFO;
        d.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
        copy(&mut d.szInfoTitle, title);
        copy(&mut d.szInfo, body);
        Shell_NotifyIconW(NIM_MODIFY, &d);
    }
}
unsafe fn menu(h: HWND, s: &Settings, recording: bool, files: &[PathBuf]) -> usize {
    let menu = CreatePopupMenu();
    let recent = CreatePopupMenu();
    let mut p = POINT::default();
    GetCursorPos(&mut p);
    for (i, path) in files.iter().enumerate() {
        AppendMenuW(
            recent,
            MF_STRING,
            100 + i,
            wide(path.file_name().unwrap()).as_ptr(),
        );
    }
    let items = [
        "Capture",
        "Scrolling capture",
        if recording {
            "Stop recording"
        } else {
            "Record screen"
        },
        "Open last capture in editor",
        "Recent captures",
        "Open image in editor…",
        "Open captures folder",
        "Settings…",
        "Edit settings.json (advanced)…",
        "Start with Windows",
        "Check for updates…",
        "Exit SnapTool",
    ];
    for (i, title) in items.iter().enumerate() {
        if [3, 7, 11].contains(&i) {
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
        }
        let mut name = title.to_string();
        if i < 3 {
            name.push_str(&format!("\t{}", s.txt(KEYS[i])))
        }
        if i == 10 {
            name.push_str(&format!("  v{}", update::VERSION))
        }
        if i == 4 {
            AppendMenuW(menu, MF_POPUP, recent as _, wide(name).as_ptr());
            continue;
        }
        AppendMenuW(
            menu,
            MF_STRING | if i == 9 && startup() { MF_CHECKED } else { 0 },
            i + 1,
            wide(name).as_ptr(),
        );
    }
    SetForegroundWindow(h);
    let result = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        p.x,
        p.y,
        0,
        h,
        null(),
    );
    PostMessageW(h, WM_NULL, 0, 0);
    DestroyMenu(menu);
    result as usize
}
unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == EVENT {
        PostMessageW(h, EVENT, w, l);
        return 0;
    }
    if msg == WM_CLOSE || msg == WM_ENDSESSION && w != 0 {
        PostQuitMessage(0);
        return 0;
    }
    if msg == WM_QUERYENDSESSION {
        return 1;
    }
    DefWindowProcW(h, msg, w, l)
}
pub fn window() -> Result<desktop::Window> {
    unsafe {
        let class = wide("SnapTool.Rust.Tray");
        let inst = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            hInstance: inst,
            lpszClassName: class.as_ptr(),
            lpfnWndProc: Some(proc),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("SnapTool").as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            inst,
            null(),
        );
        ensure!(!h.is_null());
        Ok(desktop::Window(h))
    }
}
pub fn busy_guard() -> HANDLE {
    unsafe { CreateMutexW(null(), 0, wide(r"Local\SnapTool.Editors").as_ptr()) }
}
fn busy() -> bool {
    unsafe {
        let handle = busy_guard();
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        if !handle.is_null() {
            CloseHandle(handle);
        }
        exists
    }
}
enum Event {
    Image(output::Frame),
    Video(PathBuf),
    Cancel,
}
pub fn run(args: &[String]) -> Result<()> {
    unsafe {
        let mutex = CreateMutexW(null(), 1, wide(r"Local\SnapTool.SingleInstance").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if args.iter().any(|a| a == "--capture") {
                PostMessageW(
                    FindWindowW(wide("SnapTool.Rust.Tray").as_ptr(), null()),
                    WM_COMMAND,
                    1,
                    0,
                );
            }
            return Ok(());
        }
        ensure!(!mutex.is_null());
        let mut s = load()?;
        if !home().join("settings.json").exists() {
            save(&s)?
        }
        let window = window()?;
        let h = window.0;
        let taskbar = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        add(h);
        register(h, &s);
        let changes = FindFirstChangeNotificationW(
            wide(home()).as_ptr(),
            0,
            FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME,
        );
        let mut stamp = fs::metadata(home().join("settings.json"))
            .and_then(|m| m.modified())
            .ok();
        if !args.iter().any(|a| a == "--quiet") {
            notify(
                h,
                "SnapTool is running",
                &format!("Press {} to capture", s.txt(KEYS[0])),
            )
        }
        if args.iter().any(|a| a == "--updated") {
            notify(h, "SnapTool updated", update::VERSION)
        }
        if args.iter().any(|a| a == "--capture") {
            SetTimer(h, DELAY, 300, None);
        }
        SetTimer(h, TIMER, 45000, None);
        SetTimer(h, TRIM, 2500, None);
        let mut last = None;
        let mut target: Option<PathBuf> = None;
        let mut burst = output::Burst::default();
        let (tx, rx) = mpsc::channel::<Result<Event>>();
        let (utx, urx) = mpsc::channel::<Result<update::Outcome>>();
        let stop = Arc::new(AtomicBool::new(false));
        let mut active = false;
        let mut recording = false;
        let mut settings_open = false;
        let mut checking = false;
        let mut pending: Option<(PathBuf, String)> = None;
        let mut quit = false;
        let mut suppress = false;
        let mut msg = MSG::default();
        loop {
            if changes != INVALID_HANDLE_VALUE
                && MsgWaitForMultipleObjectsEx(
                    1,
                    &changes,
                    u32::MAX,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                ) == 0
            {
                FindNextChangeNotification(changes);
                SetTimer(h, RELOAD, 250, None);
                continue;
            }
            if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                if changes == INVALID_HANDLE_VALUE {
                    WaitMessage();
                }
                continue;
            }
            if msg.message == WM_QUIT {
                stop.store(true, Ordering::Relaxed);
                if recording {
                    let _ = rx.recv_timeout(Duration::from_secs(10));
                }
                break;
            }
            let result = (|| -> Result<()> {
                let mut cmd = 0;
                let mut manual = false;
                let action = |key: &str| {
                    ACTIONS
                        .iter()
                        .position(|a| *a == s.txt(key))
                        .map_or(0, |i| if i < 4 { i + 1 } else { 0 })
                };
                match msg.message {
                    WM_COMMAND | WM_HOTKEY => cmd = msg.wParam,
                    EVENT => match msg.lParam as u32 {
                        WM_RBUTTONUP => {
                            let files = output::recent(&s, 12);
                            cmd = menu(h, &s, recording, &files);
                            if cmd >= 100 {
                                if let Some(p) = files.get(cmd - 100) {
                                    child(p)?
                                }
                                return Ok(());
                            }
                        }
                        WM_LBUTTONDBLCLK => {
                            KillTimer(h, CLICK);
                            suppress = true;
                            cmd = action("TrayDoubleClickAction")
                        }
                        WM_LBUTTONUP => {
                            if suppress {
                                suppress = false
                            } else if action("TrayDoubleClickAction") == 0 {
                                cmd = action("TrayClickAction")
                            } else {
                                SetTimer(h, CLICK, GetDoubleClickTime(), None);
                            }
                        }
                        NIN_BALLOONUSERCLICK => {
                            if let Some(p) = &target {
                                if output::ext(p) == "mp4" {
                                    shell(p)
                                } else if p == Path::new(update::PAGE) {
                                    shell(update::PAGE)
                                } else {
                                    burst.edit(p)?
                                }
                            }
                        }
                        _ => {}
                    },
                    WM_TIMER => {
                        KillTimer(h, msg.wParam);
                        match msg.wParam {
                            CLICK => cmd = action("TrayClickAction"),
                            DELAY => cmd = 1,
                            TIMER => {
                                SetTimer(h, TIMER, 86400000, None);
                                if s.on("CheckForUpdates") {
                                    cmd = 11
                                }
                            }
                            RELOAD => {
                                let current = fs::metadata(home().join("settings.json"))
                                    .and_then(|m| m.modified())
                                    .ok();
                                if current != stamp {
                                    let fresh = load()?;
                                    if !settings_open
                                        && KEYS.iter().any(|k| s.txt(k) != fresh.txt(k))
                                    {
                                        register(h, &fresh)
                                    }
                                    s = fresh;
                                    stamp = current
                                }
                            }
                            TRIM => {
                                if !active {
                                    let _ =
                                        windows::Win32::System::ProcessStatus::K32EmptyWorkingSet(
                                            windows::Win32::System::Threading::GetCurrentProcess(),
                                        );
                                }
                            }
                            IDLE => {
                                if active || settings_open || busy() {
                                    SetTimer(h, IDLE, 10000, None);
                                } else if let Some((path, digest)) = pending.take() {
                                    if s.on("InstallUpdatesAutomatically") {
                                        update::install(&path, &digest)?;
                                        quit = true
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    RESUME => {
                        settings_open = false;
                        if let Ok(fresh) = load() {
                            s = fresh
                        }
                        register(h, &s);
                    }
                    DONE => {
                        let Ok(event) = rx.try_recv() else {
                            return Ok(());
                        };
                        active = false;
                        recording = false;
                        SetTimer(h, TRIM, 2500, None);
                        match event? {
                            Event::Cancel => {}
                            Event::Image(f) => {
                                let (path, count) = burst.publish(h, &f, &s)?;
                                target = Some(path.clone());
                                last = target.clone();
                                if s.on("OpenEditorAfterCapture") {
                                    burst.edit(&path)?
                                }
                                if s.on("ShowNotification") {
                                    notify(
                                        h,
                                        &if count > 1 {
                                            format!("SnapTool ×{count}")
                                        } else {
                                            "SnapTool".into()
                                        },
                                        &format!("{} × {}  ·  Click to edit", f.w, f.h),
                                    )
                                }
                            }
                            Event::Video(p) => {
                                target = Some(p);
                                notify(h, "Recording saved", "Click to play the MP4")
                            }
                        }
                    }
                    CHECK => {
                        let Ok(response) = urx.try_recv() else {
                            return Ok(());
                        };
                        checking = false;
                        match response {
                            Err(e) if msg.wParam == 0 => log(e),
                            Err(e) => return Err(e),
                            Ok(update::Outcome::Current) => {
                                if msg.wParam != 0 {
                                    notify(h, "SnapTool", "You're up to date")
                                }
                            }
                            Ok(update::Outcome::Notify(tag)) => {
                                target = Some(PathBuf::from(update::PAGE));
                                notify(
                                    h,
                                    "SnapTool update",
                                    &format!("{tag} is available. Click to download."),
                                )
                            }
                            Ok(update::Outcome::Ready(path, hash)) => {
                                pending = Some((path, hash));
                                SetTimer(h, IDLE, 1000, None);
                            }
                        }
                    }
                    m if m == taskbar => add(h),
                    _ => {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                if msg.message != WM_TIMER && cmd == 11 {
                    manual = true
                }
                match cmd {
                    3 if recording => stop.store(true, Ordering::Relaxed),
                    1..=3 if !active && !quit => {
                        let delay = msg.message == EVENT || msg.wParam == CLICK;
                        let s = s.clone();
                        let addr = h as usize;
                        let tx = tx.clone();
                        let stop = stop.clone();
                        stop.store(false, Ordering::Relaxed);
                        active = true;
                        recording = cmd == 3;
                        thread::spawn(move || {
                            let res = std::panic::catch_unwind(|| -> Result<Event> {
                                CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
                                if delay {
                                    thread::sleep(Duration::from_millis(250));
                                }
                                let pick = desktop::pick(&s, ACTIONS[cmd - 1])?;
                                match pick {
                                    desktop::Pick::Cancel => Ok(Event::Cancel),
                                    desktop::Pick::Image(f) => Ok(Event::Image(f)),
                                    desktop::Pick::Area(r, recording) => {
                                        thread::sleep(Duration::from_millis(100));
                                        if recording {
                                            Ok(Event::Video(record::start(r, &s, stop)?))
                                        } else {
                                            Ok(desktop::scrolling(r, &s)?
                                                .map_or(Event::Cancel, Event::Image))
                                        }
                                    }
                                }
                            })
                            .unwrap_or_else(|_| Err(anyhow::anyhow!("Capture interrupted")));
                            let _ = tx.send(res);
                            PostMessageW(addr as _, DONE, 0, 0);
                        });
                    }
                    4 => {
                        if let Some(p) = last
                            .clone()
                            .filter(|p| p.as_os_str().is_empty() || p.is_file())
                            .or_else(|| output::recent(&s, 1).pop())
                        {
                            burst.edit(&p)?
                        } else {
                            cmd = 6
                        }
                    }
                    7 => {
                        let dir = s.folder("SaveFolder");
                        fs::create_dir_all(&dir)?;
                        shell(dir)
                    }
                    8 if !settings_open => {
                        let mut editor = Command::new(env::current_exe()?)
                            .arg("--settings")
                            .spawn()?;
                        for i in 1..=3 {
                            UnregisterHotKey(h, i);
                        }
                        settings_open = true;
                        let addr = h as usize;
                        thread::spawn(move || {
                            let _ = editor.wait();
                            PostMessageW(addr as _, RESUME, 0, 0);
                        });
                    }
                    9 => {
                        Command::new("notepad.exe")
                            .arg(home().join("settings.json"))
                            .spawn()?;
                    }
                    10 => set_startup(!startup())?,
                    11 if !checking => {
                        checking = true;
                        let s = s.clone();
                        let addr = h as usize;
                        let tx = utx.clone();
                        thread::spawn(move || {
                            let _ = tx.send(update::check(&s));
                            PostMessageW(addr as _, CHECK, manual as _, 0);
                        });
                    }
                    12 => {
                        if active && !recording {
                            notify(h, "SnapTool", "Finish or cancel capture before exiting")
                        } else {
                            quit = true;
                            stop.store(true, Ordering::Relaxed)
                        }
                    }
                    _ => {}
                }
                if cmd == 6 {
                    if let Some(p) = ui::file(None) {
                        child(p)?
                    }
                }
                Ok(())
            })();
            if let Err(e) = result {
                log(format!("{e:#}"));
                notify(h, "SnapTool", &format!("{e:#}"))
            }
            if quit && !active {
                break;
            }
        }
        if changes != INVALID_HANDLE_VALUE {
            FindCloseChangeNotification(changes);
        }
        Shell_NotifyIconW(NIM_DELETE, &icon(h));
        ReleaseMutex(mutex);
        CloseHandle(mutex);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys() {
        assert_eq!(hotkey("Ctrl+S"), Some((MOD_CONTROL | MOD_NOREPEAT, 83)));
        assert_eq!(hotkey("PrintScreen").unwrap().1, 44);
        assert!(hotkey("F0").is_none());
        assert!(hotkey("Ctrl+Shift").is_none());
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a Windows session with Explorer"]
fn interactive_hotkeys() -> Result<()> {
    unsafe {
        let window = window()?;
        let h = window.0;
        let mut d = icon(h);
        d.uFlags = NIF_ICON;
        d.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        ensure!(Shell_NotifyIconW(NIM_ADD, &d) != 0, "Icon");
        Shell_NotifyIconW(NIM_DELETE, &d);
        let mut s = defaults();
        s["CaptureHotkey"] = "Ctrl+Shift+F10".into();
        s["ScrollCaptureHotkey"] = "".into();
        s["RecordHotkey"] = "".into();
        register(h, &s);
        ensure!(UnregisterHotKey(h, 1) != 0, "Shortcut registration");
        register(h, &s);
        s["CaptureHotkey"] = "Ctrl+Shift+F11".into();
        register(h, &s);
        ensure!(
            RegisterHotKey(h, 10, MOD_CONTROL | MOD_SHIFT, VK_F10 as _) != 0,
            "Old binding released"
        );
        ensure!(
            UnregisterHotKey(h, 1) != 0,
            "Replacement binding registered"
        );
        UnregisterHotKey(h, 10);
    }
    Ok(())
}
