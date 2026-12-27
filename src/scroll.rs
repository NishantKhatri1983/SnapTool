use super::output::Frame;
use super::*;

/// Sparse, evenly distributed RGB samples. Ignore the scrollbar and tolerate
/// subpixel antialiasing noise. Compare informative rows against the whole
/// assembled document, so scrolling back after a jump can recover either edge.
#[derive(Clone, Debug)]
struct Row {
    rgb: [u8; 48],
    key: i32,
    detail: bool,
}
fn rows(f: &Frame) -> Vec<Row> {
    let w = f.w as usize;
    let usable = if w > 120 { w - 32 } else { w };
    f.data
        .chunks_exact(w * 4)
        .map(|line| {
            let mut rgb = [0; 48];
            for (i, v) in rgb.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let p = 4 * ((2 * i + 1) * usable / 32);
                v.copy_from_slice(&line[p..p + 3])
            }
            let key = rgb.iter().map(|&c| c as i32).sum::<i32>() / 48;
            let detail = rgb.as_chunks::<3>().0.iter().any(|p| {
                p.iter()
                    .zip(rgb[..3].iter())
                    .any(|(a, b)| a.abs_diff(*b) > 18)
            });
            Row { rgb, key, detail }
        })
        .collect()
}
impl Row {
    fn near(&self, b: &Self) -> bool {
        (self.key - b.key).abs() <= 9
            && self
                .rgb
                .iter()
                .zip(b.rgb.iter())
                .all(|(a, b)| a.abs_diff(*b) <= 14)
    }
}
pub struct Stitch {
    pub frame: Frame,
    sig: Vec<Row>,
    last: Vec<Row>,
    top: usize,
    bottom: usize,
    limit: usize,
    position: i32,
    locked: bool,
}
#[derive(Debug, PartialEq)]
pub enum Progress {
    Same,
    Added,
    Lost,
    Limit,
}
impl Stitch {
    pub fn new(frame: Frame, limit: usize) -> Self {
        let sig = rows(&frame);
        Self {
            frame,
            last: sig.clone(),
            sig,
            top: 0,
            bottom: 0,
            position: 0,
            locked: false,
            limit,
        }
    }
    pub fn push(&mut self, next: &Frame) -> Result<Progress> {
        ensure!(self.frame.w == next.w && self.last.len() == next.h as usize);
        let new = rows(next);
        let n = new.len();
        let h = self.sig.len();
        let changed = |i: &usize| !new[*i].near(&self.last[*i]);
        let Some(a) = (0..n).find(changed) else {
            return Ok(Progress::Same);
        };
        let b = (0..n).rev().find(changed).unwrap() + 1;
        if b - a < 5 {
            return Ok(Progress::Same);
        }
        let top = if self.locked { self.top.min(a) } else { a };
        let bottom = if self.locked {
            self.bottom.min(n - b)
        } else {
            n - b
        };
        let mut votes = vec![0u16; n + h];
        // Target 160 anchors. Discard ambiguous votes from repeated rows.
        let step = (n - bottom - top).div_ceil(160).max(1);
        let mut informative = 0;
        for i in (top..n - bottom).step_by(step) {
            let row = &new[i];
            if !row.detail {
                continue;
            }
            informative += 1;
            let mut matches = Vec::new();
            for (j, old) in self.sig.iter().enumerate().take(h - bottom).skip(top) {
                if old.detail && row.near(old) {
                    matches.push(j);
                    if matches.len() > 16 {
                        break;
                    }
                }
            }
            if matches.len() <= 16 {
                for j in matches {
                    votes[n + j - i] += 1
                }
            }
        }
        let mut best = (0, 0);
        let mut second = 0;
        for (idx, &v) in votes.iter().enumerate() {
            if v > best.0 {
                second = best.0;
                best = (v, idx)
            } else {
                second = second.max(v)
            }
        }
        if best.0 < 3 || best.0 == second || informative < 3 {
            return Ok(Progress::Lost);
        }
        let offset = best.1 as i32 - n as i32;
        if offset == self.position {
            return Ok(Progress::Same);
        }
        // Reject false positives from repeated text, including overlapping
        // viewports with the same background but different glyphs.
        let mut good = 0;
        let mut total = 0;
        for (i, row) in new.iter().enumerate().take(n - bottom).skip(top) {
            let j = i as i32 + offset;
            if j < top as i32 || j >= (h - bottom) as i32 {
                continue;
            }
            let old = &self.sig[j as usize];
            if row.detail || old.detail {
                total += 1;
                if row.near(old) {
                    good += 1
                }
            }
        }
        if good < 3 || good * 4 < total * 3 {
            return Ok(Progress::Lost);
        }
        self.top = top;
        self.bottom = bottom;
        self.locked = true;
        let prepend = (-offset).max(0) as usize;
        let append = (offset + n as i32 - h as i32).max(0) as usize;
        let add = (prepend + append).min(self.limit.saturating_sub(h));
        if add > 0 {
            let stride = next.w as usize * 4;
            let (at, from) = if prepend > 0 {
                (top, top + prepend - add)
            } else {
                (h - bottom, n - bottom - append)
            };
            let buf = &mut self.frame.data;
            if buf.capacity() < buf.len() + stride * add {
                buf.try_reserve_exact(stride * add.max(n.min(self.limit - h)))?;
            }
            buf.resize((h + add) * stride, 0);
            buf.copy_within(at * stride..h * stride, (at + add) * stride);
            buf[at * stride..(at + add) * stride]
                .copy_from_slice(&next.data[from * stride..(from + add) * stride]);
            self.sig
                .splice(at..at, new[from..from + add].iter().cloned());
            self.frame.h += add as u32;
        }
        self.position = offset + prepend as i32;
        self.last = new;
        Ok(if h + add >= self.limit {
            Progress::Limit
        } else if add == 0 {
            Progress::Same
        } else {
            Progress::Added
        })
    }
}
