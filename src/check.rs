use super::*;
use editor::*;
use eframe::egui::{pos2, vec2, Rect};
use output::Frame;
use scroll::{Progress, Stitch};
use std::io::Write;
pub fn pixels(w: u32, h: u32, noise: bool) -> Frame {
    pattern(w, h, noise, false)
}
fn pattern(w: u32, h: u32, noise: bool, fixed: bool) -> Frame {
    let mut data = vec![0; (w * h * 4) as usize];
    for (i, p) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let mut s = (y + 1).wrapping_mul(2654435761);
        s ^= s >> 11;
        s ^= (x / (if noise { 1 } else { 9 }) + 1).wrapping_mul(2246822519);
        s ^= s >> 15;
        s = s.wrapping_mul(3266489917);
        s ^= s >> 16;
        let color = if noise {
            s & 0xffffff
        } else if y % 31 < 8
            || x < 33
            || x > w - 42 - (if fixed { 0 } else { ((y / 31) * 997) % (w / 2) })
            || s % 9 < 5
        {
            0xf6f6f6
        } else {
            s & 0x7f7f7f
        };
        p.copy_from_slice(&(color | 0xff000000).to_le_bytes());
    }
    Frame { data, w, h }
}
fn exports(dir: &Path) -> Result<()> {
    let f = pixels(900, 560, false);
    let mut dib = vec![0; 40 + f.data.len()];
    f.dib(&mut dib);
    for (a, b) in f.data.chunks(3600).zip(dib[40..].chunks(3600).rev()) {
        ensure!(a == b)
    }
    for ext in ["png", "bmp", "jpg"] {
        let file = dir.join(format!("fixture.{ext}"));
        f.write(&file, 92, None)?;
        let got = Frame::open(&file)?;
        ensure!((got.w, got.h) == (900, 560));
        if ext != "jpg" {
            ensure!(got.data == f.data)
        }
    }
    Ok(())
}
fn pages(noise: bool) -> Result<()> {
    let f = pixels(640, 3000, true);
    let stride = 640 * 4;
    let view = |y: usize| {
        let mut data = vec![35; 64 * stride];
        data.extend_from_slice(&f.data[y * stride..(y + 420) * stride]);
        data.resize(524 * stride, 98);
        if noise {
            for (i, c) in data.iter_mut().enumerate() {
                *c = c.saturating_add(((i + y) % 13) as u8)
            }
        }
        for row in data.chunks_exact_mut(stride) {
            row[stride - 64..].fill(y as u8)
        }
        Frame {
            data,
            w: 640,
            h: 524,
        }
    };
    let mut st = Stitch::new(view(300), 20_000);
    let mut lost = false;
    for y in [
        300, 340, 420, 700, 700, 1000, 1700, 1720, 1740, 1300, 1680, 2000, 2300, 2580, 2580, 1500,
        200,
    ] {
        let result = st.push(&view(y))?;
        lost |= result == Progress::Lost
    }
    ensure!(
        lost && st.frame.h == 2904,
        "unexpected scroll height {}",
        st.frame.h
    );
    for (a, b) in st
        .frame
        .data
        .chunks_exact(stride)
        .skip(64)
        .zip(f.data.chunks_exact(stride).skip(200))
    {
        ensure!(
            a[..stride - 64]
                .iter()
                .zip(b)
                .all(|(x, y)| x.abs_diff(*y) <= if noise { 12 } else { 0 }),
            "wrong row in stitch"
        )
    }
    Ok(())
}
fn long() -> Result<()> {
    for fixed in [true, false] {
        let doc = pattern(2560, 10000, false, fixed);
        for jump in [256, 533] {
            let mut st = Stitch::new(doc.crop(0, 0, 2560, 1600), 20000);
            for y in (jump..8400).step_by(jump as usize).chain([8400]) {
                let step = st.push(&doc.crop(0, y, 2560, 1600))?;
                ensure!(step != Progress::Lost, "lost at {y} (step {jump})")
            }
            ensure!(
                st.frame.data == doc.data,
                "scroll output differs, height {} (step {jump})",
                st.frame.h
            )
        }
    }
    Ok(())
}
fn markup(dir: &Path) -> Result<()> {
    let mut h = History::new(pixels(900, 560, false));
    let s = defaults();
    for (i, tool) in TOOLS[1..8].iter().enumerate() {
        h.checkpoint();
        let mut m = Mark::new(&s, tool, pos2(80. + i as f32 * 72., 140.));
        m.b = m.a + vec2(130., 95.);
        m.text = "SnapTool".into();
        h.doc.marks.push(m)
    }
    let flat = h.doc.flatten();
    flat.write(&dir.join("annotated.png"), 92, None)?;
    let pos = (141 * 900 + 514) * 4;
    ensure!(flat.data[pos..pos + 4] == flat.data[pos + 4..pos + 8]);
    h.checkpoint();
    h.doc
        .crop(Rect::from_min_size(pos2(50., 50.), vec2(560., 470.)))?;
    ensure!(h.doc.marks[0].b == pos2(160., 185.));
    h.checkpoint();
    h.doc.resize(280, 235)?;
    ensure!(h.doc.marks[0].style["Width"] == 2.5);
    h.undo(false);
    ensure!(h.doc.base.w == 560);
    h.undo(true);
    ensure!(h.doc.base.w == 280);
    h.undo(false);
    h.undo(false);
    ensure!(h.doc.flatten().data == flat.data);
    Ok(())
}
pub fn run(dir: PathBuf) -> Result<()> {
    fs::create_dir_all(&dir)?;
    let mut log = fs::File::create(dir.join("selftest.log"))?;
    let mut fail = vec![];
    for (name, test) in [
        ("PNG, DIB, JPEG, BMP", exports as fn(&Path) -> Result<()>),
        ("scroll recovery", |_| pages(false)),
        ("noisy scroll", |_| pages(true)),
        ("2560 x 10000", |_| long()),
        ("editor", markup),
        ("H264", |p| record::fixture(&p.join("video.mp4"), false)),
        ("AAC", |p| record::fixture(&p.join("sound.mp4"), true)),
    ] {
        let start = Instant::now();
        match test(&dir) {
            Ok(()) => writeln!(log, "PASS {name} {:?}", start.elapsed())?,
            Err(e) => {
                fail.push(name);
                writeln!(log, "FAIL {name}: {e:#}")?
            }
        }
    }
    ensure!(fail.is_empty(), "Failed {fail:?}");
    Ok(())
}
pub fn demo(args: &[String]) -> Result<()> {
    let dir = PathBuf::from(args.get(2).context("Demo needs an output directory")?);
    let mut s = defaults();
    s["SaveFolder"] = dir.to_string_lossy().into_owned().into();
    s["FileNameTemplate"] = "Snap_{n}".into();
    let mut burst = output::Burst::default();
    let win = desktop::Window::new(
        RECT {
            left: -200,
            top: -200,
            right: -199,
            bottom: -199,
        },
        true,
    )?;
    for i in 1..=args
        .get(3)
        .and_then(|v| v.parse().ok())
        .unwrap_or(3)
        .clamp(1, 30)
    {
        let mut doc = Document::new(pixels(320, 180, false));
        let mut m = Mark::new(&s, "Callout", pos2(80., 40.));
        m.text = i.to_string();
        m.b = pos2(200., 120.);
        doc.marks.push(m);
        if let Some(e) = burst.publish(win.0, &doc.flatten(), &s)?.2 {
            anyhow::bail!("{e}")
        }
    }
    Ok(())
}

pub fn bench(dir: &Path, n: usize, noise: bool) -> Result<()> {
    use windows::Win32::{
        Foundation::FILETIME,
        System::{ProcessStatus::*, Threading::*},
    };
    fn cpu() -> u64 {
        unsafe {
            let (mut b, mut e, mut k, mut u) = Default::default();
            GetProcessTimes(GetCurrentProcess(), &mut b, &mut e, &mut k, &mut u).unwrap();
            let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
            ticks(k) + ticks(u)
        }
    }
    fn mem() -> PROCESS_MEMORY_COUNTERS_EX {
        unsafe {
            let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
            K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            )
            .unwrap();
            m
        }
    }
    let encode = |f: &Frame| -> Result<_> {
        let png = f.png()?;
        let mut dib = vec![0; 40 + f.data.len()];
        f.dib(&mut dib);
        Ok((png, dib))
    };
    let mut img = pixels(2560, 1600, noise);
    let _ = encode(&pixels(320, 180, false))?;
    let before = mem();
    let start = Instant::now();
    let t = cpu();
    let mut out = (Vec::new(), Vec::new());
    std::hint::black_box(&out);
    for _ in 0..n {
        for px in img.data.as_chunks_mut::<4>().0 {
            px[3] = 255
        }
        out = encode(&img)?;
        std::hint::black_box(&out);
    }
    let ms = start.elapsed().as_secs_f64() * 1000.;
    let cost = (cpu() - t) as f64 / 10000.;
    let after = mem();
    let mb = |n| n as f64 / 1048576.;
    fs::create_dir_all(dir)?;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("export.csv"))?;
    writeln!(
        file,
        "{noise},{n},{cost:.2},{ms:.2},{:.2},{:.2}",
        mb(after.PeakWorkingSetSize - before.WorkingSetSize),
        mb(after.PeakPagefileUsage - before.PrivateUsage)
    )?;
    std::hint::black_box(img);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recover() {
        pages(false).unwrap();
        pages(true).unwrap()
    }
    #[test]
    fn cap() {
        let f = pixels(600, 800, true);
        let mut st = Stitch::new(f.crop(0, 0, 600, 500), 620);
        assert_eq!(st.push(&f.crop(0, 200, 600, 500)).unwrap(), Progress::Limit);
        assert_eq!(st.frame.data, f.crop(0, 0, 600, 620).data)
    }
    #[test]
    fn blank() {
        let f = Frame {
            w: 160,
            h: 200,
            data: vec![255; 160 * 200 * 4],
        };
        let mut st = Stitch::new(f.clone(), 800);
        assert_eq!(st.push(&f).unwrap(), Progress::Same)
    }
}
