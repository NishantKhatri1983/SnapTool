use super::*;
use output::Frame;
use scroll::{Progress, Stitch};
use windows_sys::Win32::{Graphics::Dwm::*, System::LibraryLoader::GetModuleHandleW};
pub fn width(r: RECT) -> i32 {
    r.right - r.left
}
pub fn height(r: RECT) -> i32 {
    r.bottom - r.top
}
fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
fn contains(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}
fn cursor() -> POINT {
    unsafe {
        let mut p = POINT::default();
        GetCursorPos(&mut p);
        p
    }
}
fn down(key: u16) -> bool {
    unsafe { GetAsyncKeyState(key as i32) < 0 }
}
fn monitor(p: POINT) -> MONITORINFO {
    unsafe {
        let mut m = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut m);
        m
    }
}
unsafe extern "system" fn window(hwnd: HWND, data: LPARAM) -> i32 {
    if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
        return 1;
    }
    let mut cloak = 0i32;
    DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as _, (&mut cloak as *mut i32).cast(), 4);
    if cloak != 0 {
        return 1;
    }
    let mut r = RECT::default();
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS as _,
        (&mut r as *mut RECT).cast(),
        size_of::<RECT>() as _,
    ) != 0
    {
        GetWindowRect(hwnd, &mut r);
    }
    let mut class = [0u16; 128];
    let n = GetClassNameW(hwnd, class.as_mut_ptr(), 128);
    if width(r) > 10
        && height(r) > 10
        && !matches!(
            String::from_utf16_lossy(&class[..n as usize]).as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd"
        )
    {
        (*(data as *mut Vec<RECT>)).push(r)
    }
    1
}
pub struct Surface {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    pixels: *mut u8,
    pub bounds: RECT,
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}
impl Surface {
    pub fn new(r: RECT) -> Result<Self> {
        unsafe {
            ensure!(
                width(r) > 0 && height(r) > 0 && (width(r) as i64 * height(r) as i64) < 500_000_000
            );
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as _,
                    biWidth: width(r),
                    biHeight: -height(r),
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = CreateCompatibleDC(null_mut());
            ensure!(!dc.is_null());
            let mut pixels = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            if bmp.is_null() {
                DeleteDC(dc);
                anyhow::bail!("Cannot allocate screen buffer")
            }
            let old = SelectObject(dc, bmp);
            Ok(Self {
                dc,
                bmp,
                old,
                pixels: pixels.cast(),
                bounds: r,
            })
        }
    }
    pub fn grab(&mut self, pointer: bool) -> Result<()> {
        unsafe {
            let r = self.bounds;
            let screen = GetDC(null_mut());
            ensure!(!screen.is_null());
            let ok = BitBlt(
                self.dc,
                0,
                0,
                width(r),
                height(r),
                screen,
                r.left,
                r.top,
                SRCCOPY | CAPTUREBLT,
            );
            ReleaseDC(null_mut(), screen);
            ensure!(ok != 0, "Screen capture unavailable");
            if pointer {
                self.pointer()
            }
            GdiFlush();
            Ok(())
        }
    }
    pub unsafe fn pointer(&self) {
        let mut c = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as _,
            ..Default::default()
        };
        let mut i = ICONINFO::default();
        if GetCursorInfo(&mut c) != 0
            && c.flags == CURSOR_SHOWING
            && GetIconInfo(c.hCursor, &mut i) != 0
        {
            DrawIconEx(
                self.dc,
                c.ptScreenPos.x - self.bounds.left - i.xHotspot as i32,
                c.ptScreenPos.y - self.bounds.top - i.yHotspot as i32,
                c.hCursor,
                0,
                0,
                0,
                null_mut(),
                DI_NORMAL,
            );
            DeleteObject(i.hbmMask);
            DeleteObject(i.hbmColor);
        }
    }
    pub fn bytes(&mut self) -> &mut [u8] {
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(
                self.pixels,
                width(self.bounds) as usize * height(self.bounds) as usize * 4,
            )
        }
    }
    fn image(&mut self, r: RECT) -> Frame {
        let (w, h) = (width(r) as u32, height(r) as u32);
        let stride = width(self.bounds) as usize * 4;
        let start = ((r.top - self.bounds.top) as usize) * stride
            + (r.left - self.bounds.left) as usize * 4;
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for row in self.bytes()[start..].chunks(stride).take(h as usize) {
            data.extend_from_slice(&row[..w as usize * 4]);
        }
        for p in data.as_chunks_mut::<4>().0 {
            p[3] = 255
        }
        Frame { w, h, data }
    }
}
pub struct Window(pub HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
impl Window {
    pub fn new(r: RECT, passive: bool) -> Result<Self> {
        unsafe {
            let class = wide("SnapTool.Rust.Overlay");
            RegisterClassW(&WNDCLASSW {
                hInstance: GetModuleHandleW(null()),
                lpszClassName: class.as_ptr(),
                lpfnWndProc: Some(DefWindowProcW),
                ..Default::default()
            });
            let h = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | if passive { WS_EX_NOACTIVATE } else { 0 },
                class.as_ptr(),
                wide("SnapTool").as_ptr(),
                WS_POPUP,
                r.left,
                r.top,
                width(r),
                height(r),
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            ensure!(!h.is_null(), "Cannot create overlay");
            if passive {
                SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
            }
            ShowWindow(h, if passive { SW_SHOWNOACTIVATE } else { SW_SHOW });
            UpdateWindow(h);
            if !passive {
                SetForegroundWindow(h);
                SetFocus(h);
            }
            Ok(Self(h))
        }
    }
    fn paint(&self, f: impl FnOnce(HDC)) {
        unsafe {
            let dc = GetDC(self.0);
            if !dc.is_null() {
                f(dc);
                ReleaseDC(self.0, dc);
            }
        }
    }
}
unsafe fn fill(dc: HDC, r: RECT, color: u32) {
    let brush = CreateSolidBrush(color);
    FillRect(dc, &r, brush);
    DeleteObject(brush);
}
unsafe fn label(dc: HDC, x: i32, y: i32, text: &str) {
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, 0xffffff);
    let t = wide(text);
    TextOutW(dc, x, y, t.as_ptr(), (t.len() - 1) as _);
}
pub enum Pick {
    Image(Frame),
    Area(RECT, bool),
    Cancel,
}
pub fn pick(s: &Settings, mode: &str) -> Result<Pick> {
    unsafe {
        let all = rect(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        );
        let mut windows: Vec<RECT> = vec![];
        EnumWindows(Some(window), (&mut windows as *mut Vec<RECT>) as _);
        let mut frozen = Surface::new(all)?;
        frozen.grab(false)?;
        select(s, mode, frozen, windows)
    }
}
fn select(s: &Settings, mode: &str, mut frozen: Surface, windows: Vec<RECT>) -> Result<Pick> {
    unsafe {
        let all = frozen.bounds;
        let shade = Surface::new(rect(0, 0, 1, 1))?;
        fill(shade.dc, rect(0, 0, 1, 1), 0);
        let hud = Window::new(all, false)?;
        let accent = editor::color(s.txt("OverlayAccentColor"));
        let color = u32::from_le_bytes([accent[0], accent[1], accent[2], 0]);
        let mut scroll = mode == "ScrollCapture";
        let video = mode == "Record";
        let mut start: Option<POINT> = None;
        let mut prev = None;
        #[cfg(test)]
        PostMessageW(hud.0, WM_KEYDOWN, 0x46, 0);
        loop {
            let mut msg = MSG::default();
            let mut full = false;
            let mut finish = false;
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                match msg.message {
                    WM_RBUTTONDOWN | WM_CLOSE | WM_QUIT | WM_KILLFOCUS => return Ok(Pick::Cancel),
                    WM_LBUTTONDOWN => {
                        start = Some(cursor());
                        SetCapture(hud.0);
                    }
                    WM_LBUTTONUP if start.is_some() => {
                        ReleaseCapture();
                        finish = true
                    }
                    WM_KEYDOWN => match msg.wParam as u16 {
                        VK_ESCAPE => return Ok(Pick::Cancel),
                        VK_RETURN | 0x46 => full = true,
                        0x53 if !video => {
                            scroll = true;
                            prev = None
                        }
                        k @ (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) => {
                            let p = cursor();
                            let d = if down(VK_SHIFT) { 10 } else { 1 };
                            SetCursorPos(
                                p.x + d * ((k == VK_RIGHT) as i32 - (k == VK_LEFT) as i32),
                                p.y + d * ((k == VK_DOWN) as i32 - (k == VK_UP) as i32),
                            );
                        }
                        _ => {}
                    },
                    _ => {
                        DispatchMessageW(&msg);
                        if msg.message == WM_PAINT {
                            prev = None
                        }
                    }
                }
            }
            if IsWindow(hud.0) == 0 {
                return Ok(Pick::Cancel);
            }
            let p = cursor();
            let mon = monitor(p).rcMonitor;
            let mut r = if full {
                mon
            } else if let Some(a) = start.filter(|a| (p.x - a.x).abs().max((p.y - a.y).abs()) > 3) {
                rect(
                    a.x.min(p.x),
                    a.y.min(p.y),
                    (p.x - a.x).abs(),
                    (p.y - a.y).abs(),
                )
            } else {
                windows
                    .iter()
                    .find(|&&r| contains(r, p))
                    .copied()
                    .unwrap_or(mon)
            };
            r.left = r.left.max(all.left);
            r.top = r.top.max(all.top);
            r.right = r.right.min(all.right);
            r.bottom = r.bottom.min(all.bottom);
            if (finish || full) && width(r) > 0 && height(r) > 0 {
                return Ok(if video || scroll {
                    Pick::Area(r, video)
                } else {
                    Pick::Image(frozen.image(r))
                });
            }
            if prev != Some((p.x, p.y, start.is_some())) {
                prev = Some((p.x, p.y, start.is_some()));
                SetCursor(LoadCursorW(null_mut(), IDC_CROSS));
                let (x, y, w, h) = (r.left - all.left, r.top - all.top, width(r), height(r));
                hud.paint(|dc| {
                    BitBlt(dc, 0, 0, width(all), height(all), frozen.dc, 0, 0, SRCCOPY);
                    AlphaBlend(
                        dc,
                        0,
                        0,
                        width(all),
                        height(all),
                        shade.dc,
                        0,
                        0,
                        1,
                        1,
                        BLENDFUNCTION {
                            BlendOp: 0,
                            BlendFlags: 0,
                            SourceConstantAlpha: (s.num("OverlayDimPercent", 0, 90) * 255 / 100)
                                as _,
                            AlphaFormat: 0,
                        },
                    );
                    BitBlt(dc, x, y, w, h, frozen.dc, x, y, SRCCOPY);
                    let brush = CreateSolidBrush(color);
                    FrameRect(dc, &rect(x, y, w, h), brush);
                    DeleteObject(brush);
                    let px = (p.x + 24).min(mon.right - 330).max(mon.left) - all.left;
                    let py = (p.y + 24).min(mon.bottom - 159).max(mon.top) - all.top;
                    fill(dc, rect(px, py, 328, 42), 0x302520);
                    let name = if video {
                        "Record"
                    } else if scroll {
                        "Scrolling capture"
                    } else {
                        "Capture"
                    };
                    label(
                        dc,
                        px + 6,
                        py + 3,
                        &format!("{name}   {w} Ã— {h}   Â·   Esc cancels"),
                    );
                    label(
                        dc,
                        px + 6,
                        py + 22,
                        if video {
                            "Drag, click window or F for monitor"
                        } else {
                            "Drag, click window, F monitor, S scroll"
                        },
                    );
                    if s.on("ShowMagnifier") {
                        StretchBlt(
                            dc,
                            px,
                            py + 43,
                            108,
                            108,
                            frozen.dc,
                            p.x - all.left - 6,
                            p.y - all.top - 6,
                            13,
                            13,
                            SRCCOPY,
                        );
                        fill(dc, rect(px + 49, py + 96, 11, 1), color);
                        fill(dc, rect(px + 54, py + 91, 1, 11), color);
                    }
                });
            }
            MsgWaitForMultipleObjects(0, null(), 0, 30, QS_ALLINPUT);
        }
    }
}
pub struct Panel {
    bar: Window,
    _edges: Vec<Window>,
    video: bool,
}
impl Panel {
    pub fn new(r: RECT, video: bool) -> Result<Self> {
        unsafe {
            let m = monitor(POINT {
                x: r.left + width(r) / 2,
                y: r.top + height(r) / 2,
            })
            .rcWork;
            let x = r.left.clamp(m.left, (m.right - 440).max(m.left));
            let y = if r.bottom + 52 <= m.bottom {
                r.bottom + 4
            } else if r.top - 52 >= m.top {
                r.top - 52
            } else {
                m.bottom - 52
            };
            let mut edges = vec![];
            for b in [
                rect(r.left - 2, r.top - 2, width(r) + 4, 2),
                rect(r.left - 2, r.bottom, width(r) + 4, 2),
                rect(r.left - 2, r.top, 2, height(r)),
                rect(r.right, r.top, 2, height(r)),
            ] {
                let e = Window::new(b, true)?;
                e.paint(|dc| {
                    fill(
                        dc,
                        rect(0, 0, width(b), height(b)),
                        if video { 0x3535e5 } else { 0xe5881e },
                    )
                });
                edges.push(e)
            }
            let bar = Window::new(rect(x, y, 440, 46), true)?;
            if !video {
                for (i, k) in [VK_RETURN, VK_END, VK_ESCAPE].iter().enumerate() {
                    ensure!(
                        RegisterHotKey(bar.0, i as i32 + 1, MOD_NOREPEAT, *k as _) != 0,
                        "Cannot reserve scroll keys"
                    )
                }
            }
            Ok(Self {
                bar,
                _edges: edges,
                video,
            })
        }
    }
    pub fn poll(&self, status: &str, buttons: [&str; 4]) -> usize {
        unsafe {
            let mut cmd = 0;
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_HOTKEY {
                    cmd = if msg.wParam == 3 { 3 } else { 4 }
                } else if msg.message == WM_LBUTTONDOWN && msg.hwnd == self.bar.0 {
                    let x = (msg.lParam & 65535) as i32;
                    if x >= 120 {
                        let i = ((x - 120) / 80 + 1) as usize;
                        if self.video || i >= 3 {
                            cmd = i
                        }
                    }
                } else if msg.message == WM_CLOSE {
                    cmd = 4
                } else {
                    DispatchMessageW(&msg);
                }
            }
            self.bar.paint(|dc| {
                fill(dc, rect(0, 0, 440, 46), 0x302520);
                label(dc, 8, 14, status);
                for (i, b) in buttons.iter().enumerate() {
                    if b.is_empty() {
                        continue;
                    }
                    let x = 120 + i as i32 * 80;
                    fill(
                        dc,
                        rect(x, 5, 76, 36),
                        if i == 3 { 0x403cc0 } else { 0x584439 },
                    );
                    label(dc, x + 5, 14, b)
                }
            });
            cmd
        }
    }
}
pub fn scrolling(r: RECT, s: &Settings) -> Result<Option<Frame>> {
    unsafe {
        ensure!(
            width(r) >= 40 && height(r) >= 40,
            "Select a larger scrolling region"
        );
        let auto = s.txt("ScrollMode") == "Auto";
        let wait = s.num("ScrollSettleMs", 30, 3000) as u64;
        let pause = |n| thread::sleep(Duration::from_millis(n));
        if auto {
            SetCursorPos(r.left + width(r) / 2, r.top + height(r) / 2);
            let target = GetAncestor(WindowFromPoint(cursor()), GA_ROOT);
            SetForegroundWindow(target);
            if s.on("ScrollToTopFirst") {
                keybd_event(VK_CONTROL as u8, 0, 0, 0);
                keybd_event(VK_HOME as u8, 0, 0, 0);
                keybd_event(VK_HOME as u8, 0, KEYEVENTF_KEYUP, 0);
                keybd_event(VK_CONTROL as u8, 0, KEYEVENTF_KEYUP, 0);
                pause(wait)
            }
        }
        let mut surf = Surface::new(r)?;
        surf.grab(false)?;
        let mut st = Stitch::new(
            surf.image(r),
            s.num("ScrollMaxHeight", 1000, 60000) as usize,
        );
        let panel = Panel::new(r, false)?;
        let mut status = String::new();
        let mut idle = 0;
        let mut next = Instant::now();
        let mut count = 1;
        loop {
            match panel.poll(
                &if status.is_empty() {
                    format!("{} px", st.frame.h)
                } else {
                    status.clone()
                },
                ["", "", "Cancel", "Done"],
            ) {
                3 => return Ok(None),
                4 => break,
                _ => {}
            }
            if Instant::now() < next {
                pause(15);
                continue;
            }
            if auto && count == 1 {
                mouse_event(MOUSEEVENTF_WHEEL, 0, 0, -120, 0);
                pause(wait)
            }
            surf.grab(false)?;
            let change = st.push(&surf.image(r))?;
            status.clear();
            match change {
                Progress::Limit => break,
                Progress::Lost => {
                    status = "Scroll back".into();
                    if auto {
                        break;
                    }
                }
                Progress::Added => idle = 0,
                Progress::Same => idle += 1,
            }
            count += 1;
            if auto {
                if idle >= 3 || count >= s.num("ScrollMaxFrames", 2, 500) {
                    break;
                }
                mouse_event(MOUSEEVENTF_WHEEL, 0, 0, -120, 0);
            }
            next = Instant::now() + Duration::from_millis(if auto { wait } else { 35 });
        }
        Ok(Some(st.frame))
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires the interactive Windows desktop and shows a temporary test window"]
fn interactive_capture() -> Result<()> {
    unsafe {
        let p = cursor();
        let m = monitor(p).rcWork;
        let r = rect(m.left + 50, m.top + 50, 320, 240);
        let mut f = Surface::new(r)?;
        {
            let panel = Window::new(r, false)?;
            panel.paint(|dc| fill(dc, rect(0, 0, 320, 240), 0x2040d0));
            GdiFlush();
            DwmFlush();
            thread::sleep(Duration::from_millis(150));
            f.grab(false)?;
            ensure!(
                f.bytes()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|v| v[..3] == [32, 64, 208])
                    .count()
                    > 70000,
                "Fixture not visible"
            );
        }
        let Pick::Image(out) = select(&defaults(), "Capture", f, vec![])? else {
            anyhow::bail!("Overlay cancelled")
        };
        ensure!((out.w, out.h) == (320, 240));
        let panel = Panel::new(r, true)?;
        PostMessageW(panel.bar.0, WM_LBUTTONDOWN, 0, 390);
        ensure!(panel.poll("00:00", ["Pause", "Sound", "Mic", "Stop"]) == 4);
        drop(panel);
        let scroll = Panel::new(r, false)?;
        PostMessageW(scroll.bar.0, WM_HOTKEY, 1, 0);
        ensure!(scroll.poll("240 px", ["", "", "Cancel", "Done"]) == 4);
    }
    Ok(())
}
