use super::*;
use base64::Engine;
use windows_sys::Win32::System::{DataExchange::*, Memory::*};

/// Top-down BGRA, matching a 32-bit Windows DIB section and WIC.
#[derive(Clone)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}
impl Frame {
    pub fn open(path: &Path) -> Result<Self> {
        let mut img = if path.as_os_str().is_empty() {
            use std::io::Read;
            let mut buf = Vec::new();
            std::io::stdin().read_to_end(&mut buf)?;
            image::load_from_memory(&buf)?
        } else {
            image::open(path)?
        }
        .into_rgba8();
        let (w, h) = img.dimensions();
        for p in img.pixels_mut() {
            p.0.swap(0, 2)
        }
        Ok(Self {
            w,
            h,
            data: img.into_raw(),
        })
    }
    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Self {
        if (x, y, w, h) == (0, 0, self.w, self.h) {
            return self.clone();
        }
        let mut data = Vec::with_capacity(w as usize * h as usize * 4);
        for row in self
            .data
            .chunks_exact(self.w as usize * 4)
            .skip(y as usize)
            .take(h as usize)
        {
            data.extend_from_slice(&row[x as usize * 4..(x + w) as usize * 4])
        }
        Self { w, h, data }
    }
    pub fn png(&self) -> Result<Vec<u8>> {
        use windows::Win32::{
            Foundation::HGLOBAL,
            Graphics::Imaging::*,
            System::Com::{StructuredStorage::*, *},
        };
        ensure!(
            self.w > 0
                && self.h > 0
                && self.data.len() == self.w as usize * self.h as usize * 4
                && self.data.len() <= u32::MAX as usize,
            "Invalid image dimensions"
        );
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            let enc = factory.CreateEncoder(&GUID_ContainerFormatPng, null())?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let (mut frame, mut props) = (None, None);
            enc.CreateNewFrame(&mut frame, &mut props)?;
            let f = frame.context("WIC encoder")?;
            f.Initialize(props.as_ref())?;
            f.SetSize(self.w, self.h)?;
            f.SetResolution(96., 96.)?;
            let mut fmt = GUID_WICPixelFormat32bppBGRA;
            f.SetPixelFormat(&mut fmt)?;
            ensure!(fmt == GUID_WICPixelFormat32bppBGRA);
            f.WritePixels(self.h, self.w * 4, &self.data)?;
            f.Commit()?;
            enc.Commit()?;
            let mut len = 0;
            stream.Seek(0, STREAM_SEEK_END, Some(&mut len))?;
            stream.Seek(0, STREAM_SEEK_SET, None)?;
            let mut png = vec![0u8; len as usize];
            let mut read = 0;
            stream
                .Read(png.as_mut_ptr().cast(), len.try_into()?, Some(&mut read))
                .ok()?;
            ensure!(read as u64 == len, "Incomplete PNG");
            Ok(png)
        }
    }
    pub fn dib(&self, out: &mut [u8]) {
        let stride = self.w * 4;
        out[..40].fill(0);
        for (pos, n) in [
            (0, 40),
            (4, self.w),
            (8, self.h),
            (12, 1 + 32 * 65536),
            (20, stride * self.h),
        ] {
            out[pos..pos + 4].copy_from_slice(&n.to_le_bytes());
        }
        for (dst, src) in out[40..]
            .chunks_exact_mut(stride as usize)
            .rev()
            .zip(self.data.chunks_exact(stride as usize))
        {
            dst.copy_from_slice(src)
        }
    }
    pub fn write(&self, path: &Path, q: u8, png: Option<&[u8]>) -> Result<()> {
        use image::ExtendedColorType;
        let data = match ext(path).as_str() {
            "jpg" | "jpeg" | "bmp" => {
                let mut rgb = Vec::with_capacity(self.data.len() / 4 * 3);
                for p in self.data.as_chunks::<4>().0 {
                    rgb.extend_from_slice(&[p[2], p[1], p[0]])
                }
                let mut out = vec![];
                if ext(path) == "bmp" {
                    image::codecs::bmp::BmpEncoder::new(&mut out).encode(
                        &rgb,
                        self.w,
                        self.h,
                        ExtendedColorType::Rgb8,
                    )?
                } else {
                    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q).encode(
                        &rgb,
                        self.w,
                        self.h,
                        ExtendedColorType::Rgb8,
                    )?
                }
                out
            }
            "png" => {
                if let Some(bytes) = png {
                    return atomic(path, bytes);
                } else {
                    self.png()?
                }
            }
            _ => anyhow::bail!("Save as PNG, JPG or BMP"),
        };
        atomic(path, &data)
    }
    pub fn copy(&self, owner: HWND) -> Result<()> {
        clipboard(owner, self, &self.png()?, &[])
    }
}
fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let temp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let res = f.write_all(data);
    drop(f);
    if let Err(e) = res.and_then(|_| fs::rename(&temp, path)) {
        let _ = fs::remove_file(temp);
        return Err(e.into());
    }
    Ok(())
}
pub fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
pub fn recent(s: &Settings, n: usize) -> Vec<PathBuf> {
    let mut entries: Vec<_> = fs::read_dir(s.folder("SaveFolder"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| matches!(ext(p).as_str(), "png" | "jpg" | "jpeg" | "bmp") && p.is_file())
        .collect();
    entries.sort_by_cached_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    entries.truncate(n);
    entries
}
pub fn next(s: &Settings, video: bool) -> Result<PathBuf> {
    let folder = s.folder(if video { "RecordFolder" } else { "SaveFolder" });
    fs::create_dir_all(&folder)?;
    preview(s, video)
}
pub fn preview(s: &Settings, video: bool) -> Result<PathBuf> {
    let folder = s.folder(if video { "RecordFolder" } else { "SaveFolder" });
    let ext = if video {
        "mp4"
    } else if matches!(
        s.txt("ImageFormat").trim().to_lowercase().as_str(),
        "jpg" | "jpeg"
    ) {
        "jpg"
    } else {
        "png"
    };
    let mut t = if video {
        "Rec_{yyyy-MM-dd_HH-mm-ss}"
    } else {
        s.txt("FileNameTemplate")
    };
    if t.trim().is_empty() {
        t = "Snap_{yyyy-MM-dd_HH-mm-ss}"
    }
    let mut name = String::new();
    let now = chrono::Local::now();
    while let Some((l, r)) = t.split_once('{') {
        let Some((f, rest)) = r.split_once('}') else {
            break;
        };
        name.push_str(l);
        t = rest;
        if f == "n" || f.starts_with("n:") {
            let width = f.len().saturating_sub(2).min(20);
            name.push_str(&format!("{:0width$}", recent(s, usize::MAX).len() + 1))
        } else {
            let mut fmt = f.replace('%', "%%");
            for (a, b) in [
                ("yyyy", "%Y"),
                ("yy", "%y"),
                ("MMMM", "%B"),
                ("MMM", "%b"),
                ("MM", "%m"),
                ("dddd", "%A"),
                ("ddd", "%a"),
                ("dd", "%d"),
                ("HH", "%H"),
                ("hh", "%I"),
                ("mm", "%M"),
                ("ss", "%S"),
                ("fff", "%3f"),
                ("tt", "%p"),
            ] {
                fmt = fmt.replace(a, b)
            }
            name.push_str(&now.format(&fmt).to_string())
        }
    }
    name.push_str(t);
    name = name.replace(|c: char| c.is_control() || "<>:\"/\\|?*".contains(c), "-");
    let mut p = folder.join(format!("{name}.{ext}"));
    let mut i = 2;
    while p.exists() {
        p = folder.join(format!("{name}_{i}.{ext}"));
        i += 1
    }
    Ok(p)
}
fn html(files: &[PathBuf]) -> String {
    let head = "<html><body>\r\n<!--StartFragment-->";
    let tail = "<!--EndFragment-->\r\n</body></html>";
    let header = |a, b, c, d| {
        format!("Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n")
    };
    let mut out = header(0, 0, 0, 0);
    let a = out.len();
    out.push_str(head);
    let c = out.len();
    for p in files {
        if let Ok(bytes) = fs::read(p) {
            let mime = if ext(p) == "png" { "png" } else { "jpeg" };
            out.push_str(&format!("<p><img src=\"data:image/{mime};base64,"));
            base64::engine::general_purpose::STANDARD.encode_string(bytes, &mut out);
            out.push_str("\"></p>")
        }
    }
    let d = out.len();
    out.push_str(tail);
    out.replace_range(..a, &header(a, out.len(), c, d));
    out.push('\0');
    out
}
fn drop_list(files: &[PathBuf]) -> Vec<u8> {
    let mut buf = vec![0u8; 20];
    buf[0] = 20;
    buf[16] = 1;
    for f in files {
        for unit in wide(f) {
            buf.extend_from_slice(&unit.to_le_bytes())
        }
    }
    buf.extend_from_slice(&[0, 0]);
    buf
}
struct Block(HGLOBAL);
impl Drop for Block {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                GlobalFree(self.0);
            }
        }
    }
}
impl Block {
    fn new(n: usize, fill: impl FnOnce(&mut [u8])) -> Result<Self> {
        unsafe {
            let b = Self(GlobalAlloc(GMEM_MOVEABLE, n));
            ensure!(!b.0.is_null(), "Clipboard allocation failed");
            let p = GlobalLock(b.0);
            ensure!(!p.is_null());
            fill(std::slice::from_raw_parts_mut(p.cast(), n));
            GlobalUnlock(b.0);
            Ok(b)
        }
    }
    fn bytes(b: &[u8]) -> Result<Self> {
        Self::new(b.len(), |dst| dst.copy_from_slice(b))
    }
}
fn clipboard(owner: HWND, img: &Frame, png: &[u8], files: &[PathBuf]) -> Result<()> {
    unsafe {
        let format = |name: &str| RegisterClipboardFormatW(wide(name).as_ptr());
        let mut items = vec![];
        if files.len() > 1 {
            items.push((15, Block::bytes(&drop_list(files))?));
            items.push((format("HTML Format"), Block::bytes(html(files).as_bytes())?))
        }
        items.push((format("PNG"), Block::bytes(png)?));
        items.push((8, Block::new(img.data.len() + 40, |buf| img.dib(buf))?));
        let owner = if owner.is_null() {
            GetActiveWindow()
        } else {
            owner
        };
        ensure!(!owner.is_null(), "No clipboard owner");
        ensure!(
            (0..12).any(|_| {
                if OpenClipboard(owner) != 0 {
                    true
                } else {
                    thread::sleep(Duration::from_millis(12));
                    false
                }
            }),
            "Clipboard busy"
        );
        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                unsafe {
                    CloseClipboard();
                }
            }
        }
        let _guard = Guard;
        ensure!(EmptyClipboard() != 0);
        for (id, mut b) in items {
            ensure!(
                id != 0 && !SetClipboardData(id, b.0).is_null(),
                "Could not write clipboard"
            );
            b.0 = null_mut()
        }
        Ok(())
    }
}
#[derive(Default)]
pub struct Burst {
    unsaved: Option<std::sync::Arc<Vec<u8>>>,
    files: Vec<PathBuf>,
    last: Option<Instant>,
    seq: u32,
}
impl Burst {
    fn add(&mut self, p: PathBuf, seq: u32, seconds: u64, max: usize) {
        if seconds == 0
            || seq != self.seq
            || !self
                .last
                .is_some_and(|t| t.elapsed() <= Duration::from_secs(seconds))
        {
            self.files.clear()
        }
        if seconds > 0 {
            self.files.push(p);
            if self.files.len() > max {
                self.files.drain(..self.files.len() - max);
            }
        }
        self.last = Some(Instant::now());
    }
    pub fn edit(&self, path: &Path) -> Result<()> {
        if !path.as_os_str().is_empty() {
            return child(path);
        }
        use std::{io::Write, process::Stdio};
        let png = self
            .unsaved
            .clone()
            .context("Unsaved capture is no longer available")?;
        let mut process = Command::new(env::current_exe()?)
            .arg("--stdin-png")
            .stdin(Stdio::piped())
            .spawn()?;
        thread::spawn(move || {
            if let Some(mut input) = process.stdin.take() {
                if let Err(e) = input.write_all(&png) {
                    log(e)
                }
            }
            let _ = process.wait();
        });
        Ok(())
    }
    pub fn publish(
        &mut self,
        hwnd: HWND,
        img: &Frame,
        s: &Settings,
    ) -> Result<(PathBuf, usize, Option<String>)> {
        let png = img.png()?;
        let tmp = env::temp_dir().join("SnapTool").join("captures");
        let temp = || -> Result<PathBuf> {
            fs::create_dir_all(&tmp)?;
            for p in fs::read_dir(&tmp)?.flatten().map(|e| e.path()) {
                if ext(&p) == "png"
                    && p.file_name()
                        .unwrap()
                        .to_string_lossy()
                        .starts_with("Snap_")
                    && p.metadata()?
                        .modified()?
                        .elapsed()
                        .is_ok_and(|e| e.as_secs() > 86400)
                {
                    let _ = fs::remove_file(p);
                }
            }
            let path = tmp.join(format!(
                "Snap_{}.png",
                chrono::Utc::now().timestamp_micros()
            ));
            atomic(&path, &png)?;
            Ok(path)
        };
        // Save and copy independently. Always retain the newest image for Open Last.
        let mut warnings = Vec::new();
        if !s.on("CopyToClipboard") {
            self.files.clear();
            self.last = None;
        }
        let mut path = PathBuf::new();
        if s.on("AutoSave") {
            match next(s, false).and_then(|p| {
                img.write(&p, s.num("JpegQuality", 10, 100) as u8, Some(&png))?;
                Ok(p)
            }) {
                Ok(p) => path = p,
                Err(e) => warnings.push(format!("Save failed: {e}")),
            }
        }
        if s.on("CopyToClipboard") {
            let seconds = s.num("BurstSeconds", 0, 120) as u64;
            let item = if path.as_os_str().is_empty() && seconds > 0 {
                temp()
            } else {
                Ok(path.clone())
            };
            match item {
                Ok(item) => self.add(
                    item,
                    unsafe { GetClipboardSequenceNumber() },
                    seconds,
                    s.num("BurstMax", 2, 30) as usize,
                ),
                Err(e) => {
                    self.files.clear();
                    warnings.push(format!("Burst unavailable: {e}"))
                }
            }
            if let Err(e) = clipboard(hwnd, img, &png, &self.files) {
                self.files.clear();
                warnings.push(format!("Copy failed: {e}"));
            }
            self.seq = unsafe { GetClipboardSequenceNumber() };
        }
        self.unsaved = path
            .as_os_str()
            .is_empty()
            .then(|| std::sync::Arc::new(png));
        Ok((
            path,
            if s.on("CopyToClipboard") {
                self.files.len().max(1)
            } else {
                1
            },
            (!warnings.is_empty()).then(|| warnings.join("\n")),
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn burst() {
        let mut b = Burst::default();
        for i in 1..=4 {
            b.add(i.to_string().into(), 0, 5, 3)
        }
        assert_eq!(b.files, [Path::new("2"), Path::new("3"), Path::new("4")]);
        b.add("5".into(), 1, 5, 3);
        assert_eq!(b.files.len(), 1);
        b.add("6".into(), 1, 0, 3);
        assert!(b.files.is_empty())
    }
    #[test]
    fn retain_on_failed_save() -> Result<()> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let mut s = defaults();
        s["CopyToClipboard"] = false.into();
        s["SaveFolder"] = env::current_exe()?.to_string_lossy().to_string().into();
        let mut burst = Burst::default();
        let frame = crate::check::pixels(32, 32, false);
        let (path, _, warning) = burst.publish(null_mut(), &frame, &s)?;
        ensure!(path.as_os_str().is_empty() && warning.unwrap().contains("Save failed"));
        ensure!(burst.unsaved.as_ref().unwrap().as_ref() == &frame.png()?);
        Ok(())
    }
    #[test]
    fn formats() {
        let files = [PathBuf::from("a.png"), "b.png".into()];
        let bytes = drop_list(&files);
        assert!(bytes.ends_with(&[0; 4]));
        let h = html(&files);
        let offsets: Vec<usize> = h
            .lines()
            .skip(1)
            .take(4)
            .map(|l| l.split_once(':').unwrap().1.parse().unwrap())
            .collect();
        assert!(h[offsets[0]..offsets[1]].starts_with("<html>"));
        assert_eq!(offsets[2], offsets[3])
    }
}

#[cfg(test)]
#[test]
#[ignore = "writes to the Windows clipboard, run only in an isolated session"]
fn native_clipboard() -> Result<()> {
    use windows_sys::Win32::UI::Shell::DragQueryFileW;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let win = tray::window()?;
        let mut s = defaults();
        let dir = env::temp_dir().join(format!("SnapTool-test-{}", std::process::id()));
        s["SaveFolder"] = dir.to_string_lossy().into_owned().into();
        s["FileNameTemplate"] = "Snap_{n:000}".into();
        let mut b = Burst::default();
        for i in 1..=3 {
            let (file, count, warning) =
                b.publish(win.0, &crate::check::pixels(320, 180, false), &s)?;
            ensure!(warning.is_none());
            ensure!(count == i && file.ends_with(format!("Snap_{i:03}.png")));
        }
        ensure!(OpenClipboard(win.0) != 0);
        let files = DragQueryFileW(GetClipboardData(15), u32::MAX, null_mut(), 0);
        let png = GetClipboardData(RegisterClipboardFormatW(wide("PNG").as_ptr()));
        let html = GetClipboardData(RegisterClipboardFormatW(wide("HTML Format").as_ptr()));
        let dib = GetClipboardData(8);
        ensure!(files == 3 && !png.is_null() && !html.is_null() && !dib.is_null());
        EmptyClipboard();
        CloseClipboard();
        for p in b.files {
            fs::remove_file(p)?
        }
        fs::remove_dir(dir)?;
    }
    Ok(())
}
