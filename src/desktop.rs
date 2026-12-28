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
// In client coordinates. A changed selection or WM_PAINT needs a full refresh.
// Otherwise only the old and new cursor hints (including the loupe) can change.
fn picker_damage(bounds: RECT, old: Option<(RECT, RECT)>, selection: RECT, hint: RECT) -> RECT {
    if let Some((last, prior)) = old {
        if (last.left, last.top, last.right, last.bottom)
            == (
                selection.left,
                selection.top,
                selection.right,
                selection.bottom,
            )
        {
            return RECT {
                left: prior.left.min(hint.left).max(bounds.left),
                top: prior.top.min(hint.top).max(bounds.top),
                right: prior.right.max(hint.right).min(bounds.right),
                bottom: prior.bottom.max(hint.bottom).min(bounds.bottom),
            };
        }
    }
    bounds
}

// Include both positions of the full-width and full-height guides without
// copying the entire desktop on each pointer move.
struct DirtyRegion(HRGN);
impl Drop for DirtyRegion {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.0);
        }
    }
}
impl DirtyRegion {
    unsafe fn new(r: RECT) -> Result<Self> {
        let region = CreateRectRgnIndirect(&r);
        ensure!(!region.is_null());
        Ok(Self(region))
    }
    unsafe fn include(&self, r: RECT) -> Result<()> {
        let extra = Self::new(r)?;
        ensure!(CombineRgn(self.0, self.0, extra.0, RGN_OR) != 0);
        Ok(())
    }
}
fn guides(bounds: RECT, p: POINT) -> [RECT; 2] {
    [
        rect(p.x, 0, 1, height(bounds)),
        rect(0, p.y, width(bounds), 1),
    ]
}
fn beside(cursor: i32, size: i32, start: i32, end: i32) -> i32 {
    let after = cursor + 24;
    let before = cursor - size - 24;
    if after + size <= end {
        after
    } else if before >= start {
        before
    } else {
        (end - size).max(start)
    }
}

struct PickerPainter<'a> {
    s: &'a Settings,
    frozen: &'a Surface,
    shade: &'a Surface,
    color: u32,
    video: bool,
    scroll: bool,
}
impl PickerPainter<'_> {
    fn draw(
        &self,
        back: &Surface,
        previous: &mut Option<(RECT, RECT, POINT)>,
        r: RECT,
        p: POINT,
        mon: RECT,
    ) -> Result<DirtyRegion> {
        let Self {
            s,
            frozen,
            shade,
            color,
            video,
            scroll,
        } = *self;
        let all = frozen.bounds;
        unsafe {
            let (x, y, w, h) = (r.left - all.left, r.top - all.top, width(r), height(r));
            let hint_height = if s.on("ShowMagnifier") { 176 } else { 42 };
            let px = beside(p.x, 328, mon.left, mon.right) - all.left;
            let py = beside(p.y, hint_height, mon.top, mon.bottom) - all.top;
            let hint = rect(px, py, 328, hint_height);
            let pointer = POINT {
                x: p.x - all.left,
                y: p.y - all.top,
            };
            let base = picker_damage(back.bounds, previous.map(|(r, h, _)| (r, h)), r, hint);
            let damage = DirtyRegion::new(base)?;
            let lines = guides(back.bounds, pointer);
            if let Some((_, _, old)) = *previous {
                for line in guides(back.bounds, old).into_iter().chain(lines) {
                    damage.include(line)?;
                }
            }
            *previous = Some((r, hint, pointer));
            let (dx, dy, dw, dh) = (0, 0, width(all), height(all));
            // Never expose the undimmed or partially composited desktop to DWM.
            let dc = back.dc;
            let saved = SaveDC(dc);
            ensure!(saved != 0);
            SelectClipRgn(dc, damage.0);
            BitBlt(dc, dx, dy, dw, dh, frozen.dc, dx, dy, SRCCOPY);
            AlphaBlend(
                dc,
                dx,
                dy,
                dw,
                dh,
                shade.dc,
                0,
                0,
                1,
                1,
                BLENDFUNCTION {
                    BlendOp: 0,
                    BlendFlags: 0,
                    SourceConstantAlpha: (s.num("OverlayDimPercent", 0, 90) * 255 / 100) as _,
                    AlphaFormat: 0,
                },
            );
            BitBlt(dc, x, y, w, h, frozen.dc, x, y, SRCCOPY);
            for line in lines {
                fill(dc, line, color);
            }
            let brush = CreateSolidBrush(color);
            FrameRect(dc, &rect(x, y, w, h), brush);
            DeleteObject(brush);
            IntersectClipRect(dc, hint.left, hint.top, hint.right, hint.bottom);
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
                &format!("{name}   {w} × {h}   ·   Esc cancels"),
            );
            label(
                dc,
                px + 6,
                py + 22,
                if video {
                    "Drag, click window or F for monitor"
                } else {
                    if scroll {
                        "Drag, click window, S for normal capture"
                    } else {
                        "Drag, click window, F monitor, S scroll"
                    }
                },
            );
            if s.on("ShowMagnifier") {
                let sample = GetPixel(frozen.dc, pointer.x, pointer.y);
                fill(dc, rect(px, py + 43, 108, 108), 0x302520);
                let sx = (pointer.x - 6).max(0);
                let sy = (pointer.y - 6).max(0);
                let sw = (pointer.x + 7).min(dw) - sx;
                let sh = (pointer.y + 7).min(dh) - sy;
                StretchBlt(
                    dc,
                    px + 2 + (sx - pointer.x + 6) * 8,
                    py + 45 + (sy - pointer.y + 6) * 8,
                    sw * 8,
                    sh * 8,
                    frozen.dc,
                    sx,
                    sy,
                    sw,
                    sh,
                    SRCCOPY,
                );
                fill(dc, rect(px, py + 151, 245, 25), 0x302520);
                fill(dc, rect(px + 5, py + 156, 15, 15), sample);
                let [red, green, blue, _] = sample.to_le_bytes();
                label(
                    dc,
                    px + 25,
                    py + 155,
                    &format!("{}, {}   #{red:02X}{green:02X}{blue:02X}", p.x, p.y),
                );
                fill(dc, rect(px + 49, py + 96, 11, 1), color);
                fill(dc, rect(px + 54, py + 91, 1, 11), color);
            }
            RestoreDC(dc, saved);
            Ok(damage)
        }
    }
}

fn select(s: &Settings, mode: &str, mut frozen: Surface, windows: Vec<RECT>) -> Result<Pick> {
    unsafe {
        let all = frozen.bounds;
        let shade = Surface::new(rect(0, 0, 1, 1))?;
        fill(shade.dc, rect(0, 0, 1, 1), 0);
        let bounds = rect(0, 0, width(all), height(all));
        let back = Surface::new(bounds)?;
        let mut previous = None;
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
                        0x53 if !video && msg.lParam & (1 << 30) == 0 => {
                            scroll = !scroll;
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
                        if msg.message == WM_PAINT && msg.hwnd == hud.0 {
                            previous = None;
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
                let painter = PickerPainter {
                    s,
                    frozen: &frozen,
                    shade: &shade,
                    color,
                    video,
                    scroll,
                };
                let damage = painter.draw(&back, &mut previous, r, p, mon)?;
                hud.paint(|screen| {
                    let saved = SaveDC(screen);
                    SelectClipRgn(screen, damage.0);
                    BitBlt(
                        screen,
                        0,
                        0,
                        width(all),
                        height(all),
                        back.dc,
                        0,
                        0,
                        SRCCOPY,
                    );
                    RestoreDC(screen, saved);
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

#[test]
fn picker_refreshes_old_and_new_hints() {
    let bounds = rect(0, 0, 2560, 1600);
    let selection = rect(-200, 30, 1800, 900);
    let edges = |r: RECT| (r.left, r.top, r.right, r.bottom);
    for h in [42, 151] {
        let old = Some((selection, rect(150, 220, 328, h)));
        let next = rect(143, 231, 328, h);
        assert_eq!(
            edges(picker_damage(bounds, old, selection, next)),
            (143, 220, 478, 231 + h)
        );
        assert_eq!(
            edges(picker_damage(bounds, None, selection, next)),
            edges(bounds)
        );
        for changed in [rect(-200, 30, 1801, 900), rect(300, 30, 1800, 900)] {
            assert_eq!(
                edges(picker_damage(bounds, old, changed, next)),
                edges(bounds)
            );
        }
        assert_eq!(
            edges(picker_damage(
                bounds,
                old,
                selection,
                rect(2500, 1580, 328, h)
            )),
            (150, 220, 2560, 1600)
        );
    }
}

#[test]
fn picker_partial_frames_match_clean_redraws() -> Result<()> {
    let bounds = rect(0, 0, 800, 480);
    let mut frozen = Surface::new(rect(-800, 0, 800, 480))?;
    for (i, b) in frozen.bytes().iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    let shade = Surface::new(rect(0, 0, 1, 1))?;
    unsafe {
        fill(shade.dc, shade.bounds, 0);
    }
    let mut back = Surface::new(bounds)?;
    let mut reference = Surface::new(bounds)?;
    let mut settings = defaults();
    for magnify in [false, true] {
        settings["ShowMagnifier"] = magnify.into();
        let painter = PickerPainter {
            s: &settings,
            frozen: &frozen,
            shade: &shade,
            color: 0xff,
            video: false,
            scroll: false,
        };
        let mut previous = None;
        for (x, y, w) in [
            (0, 0, 300),
            (799, 479, 300),
            (50, 50, 300),
            (57, 58, 300),
            (370, 130, 300),
            (580, 410, 300),
            (320, 175, 510),
            (300, 190, 510),
        ] {
            let point = POINT { x: x - 800, y };
            let selection = rect(-720, 100, w, 230);
            painter.draw(&back, &mut previous, selection, point, frozen.bounds)?;
            painter.draw(&reference, &mut None, selection, point, frozen.bounds)?;
            ensure!(
                back.bytes() == reference.bytes(),
                "stale pixels at {x},{y}, magnifier={magnify}"
            );
        }
    }
    Ok(())
}
