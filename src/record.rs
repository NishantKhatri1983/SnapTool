use super::*;
use desktop::{height, width, Panel, Surface};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use wasapi::{
    AudioCaptureClient, AudioClient, DeviceEnumerator, Direction, SampleType, StreamMode,
    WaveFormat,
};
use windows::{
    core::{Interface, PCWSTR},
    Win32::{
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
        Media::MediaFoundation::*,
    },
};

struct Runtime;
impl Runtime {
    fn start() -> Result<Self> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        }
        Ok(Self)
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}
struct Writer {
    sink: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
}
impl Writer {
    fn new(path: &Path, w: u32, h: u32, fps: u32, sound: bool) -> Result<Self> {
        unsafe {
            Self::open(path, w, h, fps, sound, true).or_else(|e| {
                log(format!("Hardware encoder unavailable: {e}"));
                Self::open(path, w, h, fps, sound, false)
            })
        }
    }
    unsafe fn open(
        path: &Path,
        w: u32,
        h: u32,
        fps: u32,
        sound: bool,
        hardware: bool,
    ) -> Result<Self> {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.unwrap();
        attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hardware as u32)?;
        let sink = MFCreateSinkWriterFromURL(PCWSTR(wide(path).as_ptr()), None, &attrs)?;
        let video_type = |compressed: bool| -> Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(
                &MF_MT_SUBTYPE,
                if compressed {
                    &MFVideoFormat_H264
                } else {
                    &MFVideoFormat_RGB32
                },
            )?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, 2)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | h as u64)?;
            t.SetUINT64(&MF_MT_FRAME_RATE, ((fps as u64) << 32) | 1)?;
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
            if compressed {
                t.SetUINT32(
                    &MF_MT_AVG_BITRATE,
                    (w as u64 * h as u64 * fps as u64 / 10).clamp(2_000_000, 24_000_000) as u32,
                )?;
                t.SetUINT32(&MF_MT_MPEG2_PROFILE, 77)?
            } else {
                t.SetUINT32(&MF_MT_DEFAULT_STRIDE, w * 4)?;
                t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?
            }
            Ok(t)
        };
        let video = sink.AddStream(&video_type(true)?)?;
        sink.SetInputMediaType(video, &video_type(false)?, None)?;
        let audio = if sound {
            let ty = |aac: bool| -> Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(
                    &MF_MT_SUBTYPE,
                    if aac {
                        &MFAudioFormat_AAC
                    } else {
                        &MFAudioFormat_PCM
                    },
                )?;
                t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                t.SetUINT32(
                    &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                    if aac { 20000 } else { 192000 },
                )?;
                if aac {
                    t.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
                    t.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?
                } else {
                    t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?
                }
                Ok(t)
            };
            let id = sink.AddStream(&ty(true)?)?;
            sink.SetInputMediaType(id, &ty(false)?, None)?;
            Some(id)
        } else {
            None
        };
        sink.BeginWriting()?;
        Ok(Self { sink, video, audio })
    }
    fn sample(&self, id: u32, bytes: &[u8], time: i64, duration: i64) -> Result<()> {
        unsafe {
            let buf = MFCreateMemoryBuffer(bytes.len().try_into()?)?;
            let mut dst = null_mut();
            buf.Lock(&mut dst, None, None)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
            buf.Unlock()?;
            buf.SetCurrentLength(bytes.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(duration)?;
            self.sink.WriteSample(id, &sample)?;
            Ok(())
        }
    }
    fn finish(self) -> Result<()> {
        unsafe {
            self.sink.Finalize()?;
        }
        Ok(())
    }
}
pub fn microphones() -> Result<Vec<(String, String)>> {
    let devices = DeviceEnumerator::new()?.get_device_collection(&Direction::Capture)?;
    let mut names = vec![];
    for i in 0..devices.get_nbr_devices()? {
        let d = devices.get_device_at_index(i)?;
        names.push((d.get_id()?, d.get_friendlyname()?))
    }
    Ok(names)
}
struct Source {
    client: AudioClient,
    reader: AudioCaptureClient,
    q: VecDeque<u8>,
}
impl Source {
    fn new(mic: bool, s: &Settings) -> Result<Self> {
        let en = DeviceEnumerator::new()?;
        let id = s.txt("RecordMicrophoneId");
        let d = if mic && !id.is_empty() {
            en.get_device(id)?
        } else {
            en.get_default_device(if mic {
                &Direction::Capture
            } else {
                &Direction::Render
            })?
        };
        let mut client = d.get_iaudioclient()?;
        let f = WaveFormat::new(16, 16, &SampleType::Int, 48000, 2, None);
        client.initialize_client(
            &f,
            &Direction::Capture,
            &StreamMode::PollingShared {
                autoconvert: true,
                buffer_duration_hns: 2_000_000,
            },
        )?;
        let reader = client.get_audiocaptureclient()?;
        client.start_stream()?;
        Ok(Self {
            client,
            reader,
            q: VecDeque::new(),
        })
    }
    fn drain(&mut self) -> Result<()> {
        while self.reader.get_next_packet_size()?.unwrap_or(0) > 0 {
            self.reader.read_from_device_to_deque(&mut self.q)?;
        }
        if self.q.len() > 48000 {
            self.q.drain(..self.q.len() - 48000);
        }
        Ok(())
    }
}
impl Drop for Source {
    fn drop(&mut self) {
        let _ = self.client.stop_stream();
    }
}
fn mix(inputs: &mut [Option<Source>; 2], n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n * 4);
    for _ in 0..n * 2 {
        let mut sum = 0i32;
        for src in inputs.iter_mut().flatten() {
            let lo = src.q.pop_front().unwrap_or(0);
            let hi = src.q.pop_front().unwrap_or(0);
            sum += i16::from_le_bytes([lo, hi]) as i32
        }
        out.extend_from_slice(&(sum.clamp(-32768, 32767) as i16).to_le_bytes())
    }
    out
}

/// Read back only the selected region. Fall back to GDI for rotated displays,
/// multi-output regions, access loss, or unsupported desktop duplication.
struct Dup {
    dup: IDXGIOutputDuplication,
    ctx: ID3D11DeviceContext,
    stage: ID3D11Texture2D,
    area: D3D11_BOX,
    ready: bool,
}
impl Dup {
    unsafe fn new(r: RECT) -> Result<Self> {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for a in 0.. {
            let adapter = factory.EnumAdapters1(a)?;
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else {
                    break;
                };
                let d = output.GetDesc()?;
                let b = d.DesktopCoordinates;
                #[cfg(test)]
                println!(
                    "attached {} rotation {} area {} x {}",
                    d.AttachedToDesktop.0,
                    d.Rotation.0,
                    b.right - b.left,
                    b.bottom - b.top
                );
                if r.left < b.left
                    || r.right > b.right
                    || r.top < b.top
                    || r.bottom > b.bottom
                    || d.Rotation != DXGI_MODE_ROTATION_IDENTITY
                {
                    continue;
                }
                let (mut dev, mut ctx) = (None, None);
                D3D11CreateDevice(
                    &adapter.cast::<IDXGIAdapter>()?,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut dev),
                    None,
                    Some(&mut ctx),
                )?;
                let dev = dev.unwrap();
                let ctx = ctx.unwrap();
                let dup = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&dev)?;
                let mut stage = None;
                dev.CreateTexture2D(
                    &D3D11_TEXTURE2D_DESC {
                        Width: width(r) as _,
                        Height: height(r) as _,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        Usage: D3D11_USAGE_STAGING,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as _,
                        ..Default::default()
                    },
                    None,
                    Some(&mut stage),
                )?;
                return Ok(Self {
                    dup,
                    ctx,
                    stage: stage.unwrap(),
                    ready: false,
                    area: D3D11_BOX {
                        left: (r.left - b.left) as _,
                        top: (r.top - b.top) as _,
                        right: (r.right - b.left) as _,
                        bottom: (r.bottom - b.top) as _,
                        front: 0,
                        back: 1,
                    },
                });
            }
        }
        anyhow::bail!("No matching display")
    }
    unsafe fn grab(&mut self, surface: &mut Surface, pointer: bool) -> Result<()> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        match self
            .dup
            .AcquireNextFrame(if self.ready { 0 } else { 100 }, &mut info, &mut resource)
        {
            Ok(()) => {
                let src = resource.context("Empty frame")?.cast::<ID3D11Texture2D>()?;
                self.ctx
                    .CopySubresourceRegion(&self.stage, 0, 0, 0, 0, &src, 0, Some(&self.area));
                self.dup.ReleaseFrame()?;
                self.ready = true;
            }
            Err(e) if self.ready && e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                if !pointer {
                    return Ok(());
                }
            }
            Err(e) => return Err(e.into()),
        }
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        self.ctx
            .Map(&self.stage, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let stride = width(surface.bounds) as usize * 4;
        for (i, line) in surface.bytes().chunks_exact_mut(stride).enumerate() {
            std::ptr::copy_nonoverlapping(
                (map.pData as *const u8).add(i * map.RowPitch as usize),
                line.as_mut_ptr(),
                stride,
            )
        }
        self.ctx.Unmap(&self.stage, 0);
        if pointer {
            surface.pointer()
        }
        Ok(())
    }
}
pub fn start(mut r: RECT, s: &Settings, stop: Arc<AtomicBool>) -> Result<PathBuf> {
    let _mf = Runtime::start()?;
    r.right -= width(r) % 2;
    r.bottom -= height(r) % 2;
    ensure!(
        width(r) >= 16 && height(r) >= 16,
        "Choose an area at least 16 × 16"
    );
    let fps = s.num("RecordFps", 5, 60) as u32;
    let mut screen = Surface::new(r)?;
    let mut dup = unsafe { Dup::new(r) }.ok();
    let path = output::next(s, true)?;
    let mut inputs: [Option<Source>; 2] = [None, None];
    let mut status = String::new();
    for (i, key) in ["RecordSystemAudio", "RecordMicrophone"].iter().enumerate() {
        if s.on(key) {
            match Source::new(i == 1, s) {
                Ok(src) => inputs[i] = Some(src),
                Err(e) => {
                    log(format!("{key}: {e}"));
                    status = "Audio error".into()
                }
            }
        }
    }
    let enabled = [s.on("RecordSystemAudio"), s.on("RecordMicrophone")];
    let writer = Writer::new(
        &path,
        width(r) as _,
        height(r) as _,
        fps,
        enabled[0] || enabled[1],
    )?;
    let panel = Panel::new(r, true)?;
    let show = s.on("RecordShowCursor");
    let mut last = Instant::now();
    let mut time = Duration::ZERO;
    let mut pause = false;
    let mut samples = 0;
    let mut due = 0;
    let mut frames = 0;
    let work = (|| -> Result<()> {
        loop {
            let elapsed = time.as_secs();
            let text = format!(
                "{:02}:{:02}:{:02}",
                elapsed / 3600,
                elapsed / 60 % 60,
                elapsed % 60
            );
            let cmd = panel.poll(
                if status.is_empty() { &text } else { &status },
                [
                    if pause { "Resume" } else { "Pause" },
                    if !enabled[0] {
                        ""
                    } else if inputs[0].is_some() {
                        "Sound on"
                    } else {
                        "Sound off"
                    },
                    if !enabled[1] {
                        ""
                    } else if inputs[1].is_some() {
                        "Mic on"
                    } else {
                        "Mic off"
                    },
                    "Stop",
                ],
            );
            if cmd == 4 || stop.load(Ordering::Relaxed) {
                break;
            }
            let dt = last.elapsed();
            last = Instant::now();
            if !pause {
                time += dt
            }
            if cmd == 1 {
                pause = !pause
            }
            if (cmd == 2 || cmd == 3) && enabled[cmd - 2] {
                let i = cmd - 2;
                status.clear();
                if inputs[i].take().is_none() {
                    match Source::new(i == 1, s) {
                        Ok(src) => inputs[i] = Some(src),
                        Err(e) => {
                            log(e);
                            status = "Audio error".into()
                        }
                    }
                }
            }
            for src in &mut inputs {
                if let Some(v) = src {
                    if let Err(e) = v.drain() {
                        log(e);
                        *src = None;
                        status = "Audio error".into()
                    } else if pause {
                        v.q.clear()
                    }
                }
            }
            if pause {
                thread::sleep(Duration::from_millis(30));
                continue;
            }
            let t = (time.as_nanos() / 100) as i64;
            if t >= due {
                if let Some(d) = dup.as_mut() {
                    if let Err(e) = unsafe { d.grab(&mut screen, show) } {
                        log(format!("Switching to GDI: {e}"));
                        dup = None
                    }
                }
                if dup.is_none() {
                    screen.grab(show)?
                }
                let period = 10_000_000 / fps as i64;
                writer.sample(writer.video, screen.bytes(), t, period)?;
                due = (due + period).max(t + period / 2);
                frames += 1;
            }
            let target = t * 48000 / 10_000_000;
            if let Some(stream) = writer.audio.filter(|_| target - samples >= 480) {
                let n = target - samples;
                let audio = mix(&mut inputs, n as usize);
                writer.sample(
                    stream,
                    &audio,
                    samples * 10_000_000 / 48000,
                    n * 10_000_000 / 48000,
                )?;
                samples = target
            }
            thread::sleep(Duration::from_millis(
                ((due - t) / 10000).clamp(1, 12) as u64
            ));
        }
        Ok(())
    })();
    let end = writer.finish();
    work?;
    end?;
    log(format!(
        "Recording: {} frames, {:.2}s, DXGI={}",
        frames,
        time.as_secs_f64(),
        dup.is_some()
    ));
    Ok(path)
}
pub fn fixture(path: &Path, sound: bool) -> Result<()> {
    let _mf = Runtime::start()?;
    let writer = Writer::new(path, 320, 240, 30, sound)?;
    let mut pixels = vec![0; 320 * 240 * 4];
    for i in 0..60i64 {
        for (j, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            p.copy_from_slice(&[i as u8 * 4, (j / 320) as u8, j as u8, 255])
        }
        let t = i * 10_000_000 / 30;
        writer.sample(writer.video, &pixels, t, 10_000_000 / 30)?;
        if let Some(id) = writer.audio {
            let mut data = Vec::new();
            for n in 0..1600 {
                let v =
                    (((i * 1600 + n) as f64 * std::f64::consts::TAU / 100.).sin() * 4000.) as i16;
                data.extend_from_slice(&v.to_le_bytes());
                data.extend_from_slice(&v.to_le_bytes())
            }
            writer.sample(id, &data, t, 10_000_000 / 30)?
        }
    }
    writer.finish()?;
    ensure!(path.metadata()?.len() > 2000);
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "needs an interactive Windows display, reads only the test window"]
fn interactive_performance() -> Result<()> {
    unsafe {
        use windows_sys::Win32::Graphics::Dwm::DwmFlush;
        let r = RECT {
            left: 50,
            top: 50,
            right: 850,
            bottom: 530,
        };
        let win = desktop::Window::new(r, false)?;
        let mut surf = Surface::new(r)?;
        let mut dup = Dup::new(r).map_err(|e| println!("Duplication: {e:#}")).ok();
        for gpu in [false, true] {
            if gpu && dup.is_none() {
                println!("DXGI unavailable, using GDI");
                continue;
            }
            let mut timings = vec![];
            for i in 0..16 {
                let dc = GetDC(win.0);
                let b = CreateSolidBrush(0x204050 + i);
                FillRect(
                    dc,
                    &RECT {
                        left: 0,
                        top: 0,
                        right: 800,
                        bottom: 480,
                    },
                    b,
                );
                DeleteObject(b);
                ReleaseDC(win.0, dc);
                GdiFlush();
                DwmFlush();
                if i == 0 {
                    thread::sleep(Duration::from_millis(200));
                }
                let start = Instant::now();
                if gpu {
                    dup.as_mut().unwrap().grab(&mut surf, false)?
                } else {
                    surf.grab(false)?
                }
                timings.push(start.elapsed().as_micros());
                ensure!(
                    surf.bytes()
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| p[0] == 32 && p[1] == 64)
                        .count()
                        > 340000,
                    "Test window was obscured or unavailable gpu={gpu} frame={i}"
                );
            }
            timings.sort();
            println!("800 x 480, DXGI={gpu} median {} us", timings[8]);
        }
    }
    Ok(())
}
