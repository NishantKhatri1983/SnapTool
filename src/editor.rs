use super::*;
use eframe::egui::{vec2, Pos2, Rect, Vec2};
use output::Frame;
use std::sync::{Arc, OnceLock};
use tiny_skia as sk;
pub const TOOLS: [&str; 9] = [
    "Select",
    "Arrow",
    "Line",
    "Rectangle",
    "Highlight",
    "Text",
    "Callout",
    "Blur",
    "Crop",
];
pub fn color(s: &str) -> [u8; 4] {
    let s = s.trim_start_matches('#');
    let [a, r, g, b] = u32::from_str_radix(s, 16)
        .unwrap_or(0xffe53935)
        .to_be_bytes();
    [r, g, b, if s.len() == 6 { 255 } else { a }]
}
#[derive(Clone)]
pub struct Mark {
    pub tool: String,
    pub style: Settings,
    pub a: Pos2,
    pub b: Pos2,
    pub tail: Pos2,
    pub text: String,
}
impl Mark {
    pub fn new(s: &Settings, tool: &str, p: Pos2) -> Self {
        Self {
            tool: tool.into(),
            style: s["ToolDefaults"][tool].clone(),
            a: p,
            b: p,
            tail: p + vec2(-24., 64.),
            text: String::new(),
        }
    }
    pub fn bounds(&self) -> Rect {
        Rect::from_two_pos(self.a, self.b)
    }
    pub fn line(&self) -> bool {
        matches!(self.tool.as_str(), "Arrow" | "Line")
    }
    pub fn translate(&mut self, v: Vec2) {
        self.a += v;
        self.b += v;
        self.tail += v
    }
    pub fn set_end(&mut self, p: Pos2, shift: bool) {
        let d = p - self.a;
        self.b = if !shift {
            p
        } else if self.line() {
            let step = std::f32::consts::FRAC_PI_4;
            self.a + Vec2::angled((d.angle() / step).round() * step) * d.length()
        } else {
            self.a + vec2(d.x.signum(), d.y.signum()) * d.abs().max_elem()
        }
    }
    pub fn hit(&self, p: Pos2, t: f32) -> bool {
        if self.line() {
            let d = self.b - self.a;
            let n = ((p - self.a).dot(d) / d.length_sq().max(0.01)).clamp(0., 1.);
            p.distance(self.a + d * n) <= t + self.style.num("Width", 1, 80) as f32 / 2.
        } else {
            self.bounds().expand(t).contains(p)
        }
    }
    fn scale(&mut self, x: f32, y: f32) {
        for p in [&mut self.a, &mut self.b, &mut self.tail] {
            p.x *= x;
            p.y *= y
        }
        if self.style.is_object() {
            for key in ["Width", "FontSize", "BlurBlock"] {
                if let Some(v) = self.style[key].as_f64() {
                    self.style[key] = (v * (x + y) as f64 / 2.).into()
                }
            }
        }
    }
    fn paint(&self, f: &mut Frame) {
        let r = self.bounds();
        let s = &self.style;
        let mut c = color(s.txt("Color"));
        let w = s["Width"].as_f64().unwrap_or(4.).clamp(0., 150.) as f32;
        if self.tool == "Blur" {
            pixelate(f, r, s.num("BlurBlock", 2, 256) as usize);
            return;
        }
        let mut map = sk::PixmapMut::from_bytes(&mut f.data, f.w, f.h).unwrap();
        let mut draw = |path: sk::Path, rgba: [u8; 4], fill: bool| {
            let mut paint = sk::Paint::default();
            paint.set_color_rgba8(rgba[2], rgba[1], rgba[0], rgba[3]);
            if fill {
                map.fill_path(
                    &path,
                    &paint,
                    sk::FillRule::Winding,
                    sk::Transform::identity(),
                    None,
                )
            } else if w > 0. {
                let mut stroke = sk::Stroke {
                    width: w,
                    ..Default::default()
                };
                if s.on("Dashed") {
                    stroke.dash = sk::StrokeDash::new(vec![3. * w, 2. * w], 0.)
                }
                map.stroke_path(&path, &paint, &stroke, sk::Transform::identity(), None)
            }
        };
        if self.line() {
            let mut path = sk::PathBuilder::new();
            path.move_to(self.a.x, self.a.y);
            path.line_to(self.b.x, self.b.y);
            if let Some(line) = path.finish() {
                draw(line, c, false)
            }
            for (p, q, k) in [(self.a, self.b, "StartCap"), (self.b, self.a, "EndCap")] {
                let d = (q - p).normalized() * w.max(2.);
                let v = vec2(-d.y, d.x);
                let path = match s.txt(k) {
                    "Arrow" => poly(&[p, p + d * 4. + v * 1.8, p + d * 3., p + d * 4. - v * 1.8]),
                    "Dot" => sk::PathBuilder::from_circle(p.x, p.y, w * 1.5),
                    "Square" => poly(&[p + d + v, p + d - v, p - d - v, p - d + v]),
                    _ => None,
                };
                if let Some(cap) = path {
                    draw(cap, c, true)
                }
            }
            return;
        }
        let Some(bounds) = sk::Rect::from_xywh(r.left(), r.top(), r.width(), r.height()) else {
            return;
        };
        let path = match s.txt("Shape") {
            "Ellipse" => sk::PathBuilder::from_oval(bounds),
            "Rounded" => rounded(r),
            _ if self.tool == "Callout" => rounded(r),
            _ => Some(sk::PathBuilder::from_rect(bounds)),
        };
        if let Some(path) = path {
            if self.tool == "Highlight" {
                c[3] = 100;
                draw(path, c, true);
                return;
            }
            if let Some(fill) = s["Fill"].as_str() {
                let fill = color(fill);
                if self.tool == "Callout" {
                    let p = r.center();
                    let d = (self.tail - p).normalized();
                    let side = vec2(-d.y, d.x) * r.height().min(r.width()).min(32.) * 0.42;
                    if let Some(path) = poly(&[p - side, self.tail, p + side]) {
                        draw(path, fill, true)
                    }
                }
                draw(path.clone(), fill, true)
            }
            if self.tool != "Text" {
                draw(path, c, false)
            }
        }
        if matches!(self.tool.as_str(), "Text" | "Callout") {
            text(
                f,
                r,
                &self.text,
                c,
                s.num("FontSize", 4, 512) as f32,
                s.on("Bold"),
            )
        }
    }
}
fn poly(p: &[Pos2]) -> Option<sk::Path> {
    let mut b = sk::PathBuilder::new();
    b.move_to(p[0].x, p[0].y);
    for v in &p[1..] {
        b.line_to(v.x, v.y)
    }
    b.close();
    b.finish()
}
fn rounded(r: Rect) -> Option<sk::Path> {
    let d = (r.width().min(r.height()) / 3.).min(12.);
    let (x, y, a, b) = (r.min.x, r.min.y, r.max.x, r.max.y);
    let mut p = sk::PathBuilder::new();
    p.move_to(x + d, y);
    p.line_to(a - d, y);
    p.quad_to(a, y, a, y + d);
    p.line_to(a, b - d);
    p.quad_to(a, b, a - d, b);
    p.line_to(x + d, b);
    p.quad_to(x, b, x, b - d);
    p.line_to(x, y + d);
    p.quad_to(x, y, x + d, y);
    p.close();
    p.finish()
}
fn pixelate(f: &mut Frame, r: Rect, size: usize) {
    let (w, h) = (f.w as usize, f.h as usize);
    let (x2, y2) = ((r.max.x as usize).min(w), (r.max.y as usize).min(h));
    for y in (r.min.y as usize..y2).step_by(size) {
        for x in (r.min.x as usize..x2).step_by(size) {
            let mut sum = [0usize; 3];
            let mut count = 0;
            for j in y..(y + size).min(y2) {
                for i in x..(x + size).min(x2) {
                    for (k, s) in sum.iter_mut().enumerate() {
                        *s += f.data[(j * w + i) * 4 + k] as usize
                    }
                    count += 1
                }
            }
            let rgb = sum.map(|c| (c / count) as u8);
            for j in y..(y + size).min(y2) {
                for i in x..(x + size).min(x2) {
                    let at = (j * w + i) * 4;
                    f.data[at..at + 3].copy_from_slice(&rgb);
                    f.data[at + 3] = 255
                }
            }
        }
    }
}
fn text(f: &mut Frame, r: Rect, value: &str, c: [u8; 4], size: f32, bold: bool) {
    static REG: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    static BOLD: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    let Some(font) = (if bold { &BOLD } else { &REG }).get_or_init(|| {
        let path = PathBuf::from(env::var_os("WINDIR")?)
            .join("Fonts")
            .join(if bold { "segoeuib.ttf" } else { "segoeui.ttf" });
        fontdue::Font::from_bytes(fs::read(path).ok()?, Default::default()).ok()
    }) else {
        return;
    };
    let left = r.left() + 4.;
    let mut x = left;
    let mut y = r.top() + size + 2.;
    for ch in value.chars() {
        let (m, mask) = font.rasterize(ch, size);
        if ch == '\n' || x > left && x + m.advance_width > r.right() {
            x = left;
            y += size * 1.24
        }
        if ch == '\n' {
            continue;
        }
        for (i, a) in mask.into_iter().enumerate() {
            let px = x as i32 + m.xmin + (i % m.width) as i32;
            let py = y as i32 - m.ymin - m.height as i32 + (i / m.width) as i32;
            if px < 0 || py < 0 || px >= f.w as i32 || py >= f.h as i32 || py >= r.bottom() as i32 {
                continue;
            }
            let idx = (py as usize * f.w as usize + px as usize) * 4;
            let a = a as u32 * c[3] as u32 / 255;
            for k in 0..3 {
                f.data[idx + k] =
                    ((f.data[idx + k] as u32 * (255 - a) + c[2 - k] as u32 * a) / 255) as u8
            }
        }
        x += m.advance_width
    }
}
#[derive(Clone)]
pub struct Document {
    pub base: Arc<Frame>,
    pub marks: Vec<Mark>,
}
impl Document {
    pub fn new(f: Frame) -> Self {
        Self {
            base: Arc::new(f),
            marks: vec![],
        }
    }
    pub fn flatten(&self) -> Frame {
        let mut f = (*self.base).clone();
        for m in &self.marks {
            m.paint(&mut f)
        }
        f
    }
    pub fn crop(&mut self, r: Rect) -> Result<()> {
        let x = (r.left() as u32).min(self.base.w);
        let y = (r.top() as u32).min(self.base.h);
        let w = (r.right() as u32).min(self.base.w) - x;
        let h = (r.bottom() as u32).min(self.base.h) - y;
        ensure!(w > 0 && h > 0, "Crop must contain pixels");
        self.base = Arc::new(self.base.crop(x, y, w, h));
        self.marks.retain(|m| m.bounds().intersects(r));
        for m in &mut self.marks {
            m.translate(-vec2(x as f32, y as f32))
        }
        Ok(())
    }
    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        ensure!(
            w > 0 && h > 0 && (w as u64 * h as u64) <= 150_000_000,
            "Invalid resize dimensions"
        );
        let f = &self.base;
        let src = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(f.w, f.h, f.data.as_slice())
            .unwrap();
        let data =
            image::imageops::resize(&src, w, h, image::imageops::FilterType::Triangle).into_raw();
        for m in &mut self.marks {
            m.scale(w as f32 / f.w as f32, h as f32 / f.h as f32)
        }
        self.base = Arc::new(Frame { w, h, data });
        Ok(())
    }
}
pub struct History {
    pub doc: Document,
    past: Vec<Document>,
    future: Vec<Document>,
}
impl History {
    pub fn new(f: Frame) -> Self {
        Self {
            doc: Document::new(f),
            past: vec![],
            future: vec![],
        }
    }
    pub fn checkpoint(&mut self) {
        if self.past.len() >= 80 {
            self.past.remove(0);
        }
        self.past.push(self.doc.clone());
        self.future.clear()
    }
    pub fn undo(&mut self, redo: bool) {
        let (a, b) = if redo {
            (&mut self.future, &mut self.past)
        } else {
            (&mut self.past, &mut self.future)
        };
        if let Some(prev) = a.pop() {
            b.push(std::mem::replace(&mut self.doc, prev))
        }
    }
}
