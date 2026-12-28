use super::*;
use windows_sys::Win32::{System::LibraryLoader::GetModuleHandleW, UI::HiDpi::GetDpiForWindow};

pub enum Action {
    Edit(PathBuf),
    Play(PathBuf),
    Download,
    Install(update::Offer),
    None,
}

pub fn caption(
    s: &Settings,
    count: usize,
    w: u32,
    h: u32,
    path: &Path,
    scroll: bool,
) -> (String, String) {
    if count > 1 {
        return (
            format!("{count} screenshots copied"),
            format!("Ctrl+V to paste all {count}"),
        );
    }
    let title = match (s.on("CopyToClipboard"), s.on("AutoSave")) {
        (true, true) => "Copied and saved",
        (true, false) => "Copied",
        (false, true) => "Saved",
        _ => "Captured",
    };
    let mut detail = format!("{w} × {h}");
    if scroll {
        detail.push_str(" (scrolling)");
    }
    if let Some(file) = path.file_name() {
        detail.push_str("  ·  ");
        detail.push_str(&file.to_string_lossy());
    } else {
        detail.push_str("  ·  Click to edit");
    }
    (title.into(), detail)
}

struct Life {
    start: Instant,
    until: Instant,
    hovered: bool,
}
impl Life {
    fn new(now: Instant) -> Self {
        Self {
            start: now,
            until: now + Duration::from_millis(1800),
            hovered: false,
        }
    }
    fn alpha(&mut self, now: Instant, hover: bool) -> Option<u8> {
        if self.hovered && !hover {
            self.until = now + Duration::from_millis(1200);
        }
        self.hovered = hover;
        if hover {
            return Some(255);
        }
        if now >= self.until {
            let elapsed = (now - self.until).as_millis();
            return (elapsed < 140).then(|| (255 * (140 - elapsed) / 140) as u8);
        }
        Some(((now - self.start).as_millis().min(110) * 255 / 110) as u8)
    }
}

// One non-activating popup per tray thread. Replace its contents and click
// destination together. Hidden windows never keep a timer running.
#[derive(Default)]
pub struct Toast {
    window: Option<desktop::Window>,
    life: Option<Life>,
    action: Option<Action>,
    title: String,
    detail: String,
    opacity: u8,
}
impl Toast {
    pub fn visible(&self) -> bool {
        self.life.is_some()
    }
    pub fn hide(&mut self) {
        self.life = None;
        self.action = None;
        if let Some(w) = &self.window {
            unsafe {
                KillTimer(w.0, 1);
                ShowWindow(w.0, SW_HIDE);
            }
        }
    }
    pub fn show(&mut self, title: &str, detail: &str, action: Action) {
        unsafe {
            if self.window.is_none() {
                let class = wide("SnapTool.Rust.Toast");
                let inst = GetModuleHandleW(null());
                RegisterClassW(&WNDCLASSW {
                    hInstance: inst,
                    lpszClassName: class.as_ptr(),
                    lpfnWndProc: Some(DefWindowProcW),
                    hCursor: LoadCursorW(null_mut(), IDC_HAND),
                    ..Default::default()
                });
                let hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED,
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
                if hwnd.is_null() {
                    log("Cannot create notification");
                    return;
                }
                SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
                self.window = Some(desktop::Window(hwnd));
            }
            let h = self.window.as_ref().unwrap().0;
            let mut area = RECT::default();
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut area as *mut RECT).cast(), 0);
            let dpi = GetDpiForWindow(h).max(96) as i32;
            let scale = |v: i32| v * dpi / 96;
            let visible = self.life.is_some();
            let mut life = Life::new(Instant::now());
            if visible {
                life.start -= Duration::from_millis(110);
            }
            self.life = Some(life);
            self.title = title.into();
            self.detail = detail.into();
            self.action = Some(action);
            self.opacity = if visible { 255 } else { 1 };
            SetLayeredWindowAttributes(h, 0, self.opacity, LWA_ALPHA);
            SetWindowPos(
                h,
                HWND_TOPMOST,
                area.right - scale(384),
                area.bottom - scale(92),
                scale(368),
                scale(76),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            self.paint(h);
            if SetTimer(h, 1, 16, None) == 0 {
                self.hide();
            }
        }
    }
    unsafe fn paint(&self, h: HWND) {
        let mut r = RECT::default();
        GetClientRect(h, &mut r);
        ValidateRect(h, null());
        let Ok(buf) = desktop::Surface::new(r) else {
            return;
        };
        let dc = buf.dc;
        let scale = |v: i32| v * r.bottom / 76;
        let bg = CreateSolidBrush(0x30231b);
        FillRect(dc, &r, bg);
        DeleteObject(bg);
        SetBkMode(dc, TRANSPARENT as _);
        for (text, x, y, size, weight, color) in [
            ("✓", 15, 20, 25, 600, 0x97e36a),
            (self.title.as_str(), 49, 11, 18, 600, 0xffffff),
            (self.detail.as_str(), 49, 40, 14, 400, 0xead9ce),
        ] {
            let font = CreateFontW(
                -scale(size),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                wide("Segoe UI").as_ptr(),
            );
            let old = SelectObject(dc, font);
            SetTextColor(dc, color);
            let mut line = RECT {
                left: scale(x),
                top: scale(y),
                right: r.right - scale(12),
                bottom: r.bottom,
            };
            let mut text = wide(text);
            DrawTextW(
                dc,
                text.as_mut_ptr(),
                -1,
                &mut line,
                DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(dc, old);
            DeleteObject(font);
        }
        let screen = GetDC(h);
        if !screen.is_null() {
            BitBlt(screen, 0, 0, r.right, r.bottom, dc, 0, 0, SRCCOPY);
            ReleaseDC(h, screen);
        }
    }
    pub fn owns(&self, msg: &MSG) -> bool {
        self.window.as_ref().is_some_and(|w| w.0 == msg.hwnd)
    }
    pub fn handle(&mut self, msg: &MSG) -> Option<Action> {
        unsafe {
            let h = msg.hwnd;
            match msg.message {
                WM_TIMER => {
                    let life = self.life.as_mut()?;
                    let mut p = POINT::default();
                    GetCursorPos(&mut p);
                    let now = Instant::now();
                    if let Some(alpha) = life.alpha(now, WindowFromPoint(p) == h) {
                        if alpha != self.opacity {
                            SetLayeredWindowAttributes(h, 0, alpha, LWA_ALPHA);
                            self.opacity = alpha;
                        }
                        SetTimer(h, 1, if alpha == 255 { 75 } else { 16 }, None);
                    } else {
                        self.hide()
                    }
                }
                WM_PAINT => self.paint(h),
                WM_LBUTTONUP => {
                    let action = self.action.take();
                    self.hide();
                    return action;
                }
                WM_RBUTTONUP | WM_CLOSE => self.hide(),
                _ => {
                    DispatchMessageW(msg);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lifetime_and_hover() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut life = Life::new(start);
        assert_eq!(life.alpha(at(110), false), Some(255));
        assert_eq!(life.alpha(at(1800), false), Some(255));
        assert_eq!(life.alpha(at(1940), false), None);
        let mut life = Life::new(start);
        assert_eq!(life.alpha(at(900), true), Some(255));
        assert_eq!(life.alpha(at(9000), true), Some(255));
        assert_eq!(life.alpha(at(9100), false), Some(255));
        assert_eq!(life.alpha(at(10300), false), Some(255));
        assert_eq!(life.alpha(at(10440), false), None);
    }
    #[test]
    fn burst_text_and_single_modes() {
        let mut s = defaults();
        assert_eq!(
            caption(&s, 6, 80, 60, Path::new("a.png"), false),
            (
                "6 screenshots copied".into(),
                "Ctrl+V to paste all 6".into()
            )
        );
        for (copy, save, label) in [
            (true, true, "Copied and saved"),
            (true, false, "Copied"),
            (false, true, "Saved"),
            (false, false, "Captured"),
        ] {
            s["CopyToClipboard"] = copy.into();
            s["AutoSave"] = save.into();
            let (title, detail) = caption(&s, 1, 80, 60, Path::new("a.png"), true);
            assert_eq!(title, label);
            assert!(detail.contains("80 × 60 (scrolling)"));
        }
    }
    #[test]
    #[ignore = "shows temporary notifications on an interactive Windows desktop"]
    fn native_burst() {
        let mut t = Toast::default();
        let s = defaults();
        let focus = unsafe { GetForegroundWindow() };
        let mut first = null_mut();
        for n in 1..=6 {
            let path = PathBuf::from(format!("shot{n}.png"));
            let (title, detail) = caption(&s, n, 80, 60, &path, false);
            t.show(&title, &detail, Action::Edit(path));
            let h = t.window.as_ref().unwrap().0;
            if n == 1 {
                first = h;
            }
            assert_eq!(h, first);
            assert_ne!(unsafe { IsWindowVisible(h) }, 0);
            assert_ne!(unsafe { GetForegroundWindow() }, h);
            assert!(focus != h);
        }
        assert_eq!(t.title, "6 screenshots copied");
        let event = |message| MSG {
            hwnd: first,
            message,
            ..Default::default()
        };
        assert!(
            matches!(t.handle(&event(WM_LBUTTONUP)),Some(Action::Edit(p)) if p==Path::new("shot6.png"))
        );
        assert_eq!(unsafe { IsWindowVisible(first) }, 0);
        t.show("SnapTool", "Test", Action::None);
        assert!(t.handle(&event(WM_RBUTTONUP)).is_none());
        assert!(t.action.is_none());
        t.show(
            "6 screenshots copied",
            "Ctrl+V to paste all 6",
            Action::None,
        );
        let start = Instant::now();
        while t.life.is_some() && start.elapsed() < Duration::from_secs(3) {
            unsafe {
                let mut message = MSG::default();
                while PeekMessageW(&mut message, first, 0, 0, PM_REMOVE) != 0 {
                    t.handle(&message);
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(start.elapsed() >= Duration::from_millis(1900));
        assert!(t.life.is_none());
        assert_eq!(unsafe { IsWindowVisible(first) }, 0);
    }
}
