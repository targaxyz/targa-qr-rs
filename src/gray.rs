//! Grey images and the preparations applied to them before a decoder runs.
//! Every function here is plain arithmetic on bytes: no decoder, no file
//! format, and nothing that can fail on any size the callers pass.

/// A grey image, one byte per pixel, row by row.
#[derive(Clone)]
pub(crate) struct Gray {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

/// Where a pixel of a prepared image sits in the original one:
/// `x' = m[0] x + m[1] y + m[2]`, `y' = m[3] x + m[4] y + m[5]`.
#[derive(Clone, Copy)]
pub(crate) struct Map(pub [f32; 6]);

impl Map {
    pub const IDENTITY: Map = Map([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);

    pub fn apply(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let m = &self.0;
        (m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5])
    }

    /// The map for an image made from this one by `inner`, where `inner`
    /// takes the new image's coordinates to this image's.
    pub fn then(&self, inner: Map) -> Map {
        let (a, b) = (&self.0, &inner.0);
        Map([
            a[0] * b[0] + a[1] * b[3],
            a[0] * b[1] + a[1] * b[4],
            a[0] * b[2] + a[1] * b[5] + a[2],
            a[3] * b[0] + a[4] * b[3],
            a[3] * b[1] + a[4] * b[4],
            a[3] * b[2] + a[4] * b[5] + a[5],
        ])
    }

    pub fn scale(sx: f32, sy: f32) -> Map {
        Map([sx, 0.0, 0.0, 0.0, sy, 0.0])
    }

    pub fn shift(dx: f32, dy: f32) -> Map {
        Map([1.0, 0.0, dx, 0.0, 1.0, dy])
    }
}

impl Gray {
    pub fn get(&self, x: usize, y: usize) -> u8 {
        self.px[y * self.w + x]
    }

    pub fn longest_side(&self) -> usize {
        self.w.max(self.h)
    }

    pub fn invert(&self) -> Gray {
        Gray {
            w: self.w,
            h: self.h,
            px: self.px.iter().map(|p| 255 - p).collect(),
        }
    }

    /// The grey values below which 1% and 99% of the pixels lie.
    pub fn range(&self) -> (u8, u8) {
        let mut histogram = [0usize; 256];
        for &p in &self.px {
            histogram[p as usize] += 1;
        }
        let cut = self.px.len() / 100;
        let (mut low, mut high) = (0usize, 255usize);
        let mut seen = 0;
        for (value, &count) in histogram.iter().enumerate() {
            seen += count;
            if seen > cut {
                low = value;
                break;
            }
        }
        seen = 0;
        for (value, &count) in histogram.iter().enumerate().rev() {
            seen += count;
            if seen > cut {
                high = value;
                break;
            }
        }
        (low as u8, high.max(low) as u8)
    }

    /// Spreads the grey values over the whole range. `None` when the image
    /// already uses the whole range or is flat, so the pass would add nothing.
    pub fn stretch(&self) -> Option<Gray> {
        let (low, high) = self.range();
        if high - low < 3 || (low <= 12 && high >= 243) {
            return None;
        }
        let span = (high - low) as u32;
        let mut table = [0u8; 256];
        for (value, slot) in table.iter_mut().enumerate() {
            let above = (value as u32).saturating_sub(low as u32).min(span);
            *slot = (above * 255 / span) as u8;
        }
        Some(Gray {
            w: self.w,
            h: self.h,
            px: self.px.iter().map(|&p| table[p as usize]).collect(),
        })
    }

    /// Black and white by one threshold for the whole image, chosen by Otsu's
    /// method (the split that separates the two groups of grey values best).
    pub fn otsu(&self) -> Gray {
        let mut histogram = [0u64; 256];
        for &p in &self.px {
            histogram[p as usize] += 1;
        }
        let total = self.px.len() as f64;
        let sum: f64 = histogram.iter().enumerate().map(|(v, &c)| v as f64 * c as f64).sum();
        let (mut below, mut sum_below) = (0f64, 0f64);
        let (mut best, mut threshold) = (-1f64, 127usize);
        for (value, &count) in histogram.iter().enumerate() {
            below += count as f64;
            sum_below += value as f64 * count as f64;
            let above = total - below;
            if below == 0.0 || above == 0.0 {
                continue;
            }
            let gap = sum_below / below - (sum - sum_below) / above;
            let between = below * above * gap * gap;
            if between > best {
                best = between;
                threshold = value;
            }
        }
        Gray {
            w: self.w,
            h: self.h,
            px: self
                .px
                .iter()
                .map(|&p| if p as usize <= threshold { 0 } else { 255 })
                .collect(),
        }
    }

    /// Sums of all pixels above and left of each point, for box averages.
    /// The sums fit in 32 bits for images of up to 16 megapixels; the passes
    /// that use this work on at most `scan::MAX_PASS_PIXELS`.
    fn integral(&self) -> Vec<u32> {
        let stride = self.w + 1;
        let mut sums = vec![0u32; stride * (self.h + 1)];
        for y in 0..self.h {
            let mut row = 0u32;
            for x in 0..self.w {
                row += self.px[y * self.w + x] as u32;
                sums[(y + 1) * stride + x + 1] = sums[y * stride + x + 1] + row;
            }
        }
        sums
    }

    /// The average of the square of pixels within `radius` of each pixel.
    pub fn box_blur(&self, radius: usize) -> Gray {
        let sums = self.integral();
        let stride = self.w + 1;
        let mut px = Vec::with_capacity(self.px.len());
        for y in 0..self.h {
            let (y0, y1) = (y.saturating_sub(radius), (y + radius + 1).min(self.h));
            for x in 0..self.w {
                let (x0, x1) = (x.saturating_sub(radius), (x + radius + 1).min(self.w));
                let sum = (sums[y1 * stride + x1] - sums[y0 * stride + x1])
                    - (sums[y1 * stride + x0] - sums[y0 * stride + x0]);
                px.push((sum / ((x1 - x0) * (y1 - y0)) as u32) as u8);
            }
        }
        Gray {
            w: self.w,
            h: self.h,
            px,
        }
    }

    /// Black and white by comparing each pixel with the average around it,
    /// which copes with uneven light where one threshold cannot.
    pub fn local_threshold(&self) -> Gray {
        let (low, high) = self.range();
        let margin = ((high - low) as i32 / 10).max(1);
        let radius = (self.w.min(self.h) / 16).max(6);
        let average = self.box_blur(radius);
        let px = self
            .px
            .iter()
            .zip(&average.px)
            .map(|(&p, &a)| if (p as i32) < a as i32 - margin { 0 } else { 255 })
            .collect();
        Gray {
            w: self.w,
            h: self.h,
            px,
        }
    }

    /// Makes edges crisper: adds back the difference from a blurred copy.
    pub fn sharpen(&self, radius: usize) -> Gray {
        let soft = self.box_blur(radius).box_blur(radius);
        let px = self
            .px
            .iter()
            .zip(&soft.px)
            .map(|(&p, &s)| (p as i32 + 2 * (p as i32 - s as i32)).clamp(0, 255) as u8)
            .collect();
        Gray {
            w: self.w,
            h: self.h,
            px,
        }
    }

    /// A copy with `border` pixels of `value` on every side.
    pub fn pad(&self, border: usize, value: u8) -> Gray {
        let (w, h) = (self.w + 2 * border, self.h + 2 * border);
        let mut px = vec![value; w * h];
        for y in 0..self.h {
            let at = (y + border) * w + border;
            px[at..at + self.w].copy_from_slice(&self.px[y * self.w..(y + 1) * self.w]);
        }
        Gray { w, h, px }
    }

    /// The most common grey value on the image's outer edge.
    pub fn edge_value(&self) -> u8 {
        let mut histogram = [0u32; 256];
        for x in 0..self.w {
            histogram[self.get(x, 0) as usize] += 1;
            histogram[self.get(x, self.h - 1) as usize] += 1;
        }
        for y in 0..self.h {
            histogram[self.get(0, y) as usize] += 1;
            histogram[self.get(self.w - 1, y) as usize] += 1;
        }
        // The median, which a few stray pixels do not move.
        let half = histogram.iter().sum::<u32>() / 2;
        let mut seen = 0;
        for (value, &count) in histogram.iter().enumerate() {
            seen += count;
            if seen > half {
                return value as u8;
            }
        }
        255
    }

    /// The box around the light part of an image that is dark around it:
    /// left, top, width, height. `None` when the light part reaches the
    /// image's edge all round or is too small to hold a code.
    pub fn light_box(&self) -> Option<(usize, usize, usize, usize)> {
        let binary = self.otsu();
        let mut columns = vec![0usize; self.w];
        let mut rows = vec![0usize; self.h];
        for (row, line) in rows.iter_mut().zip(binary.px.chunks_exact(self.w)) {
            for (column, &p) in columns.iter_mut().zip(line) {
                if p != 0 {
                    *column += 1;
                    *row += 1;
                }
            }
        }
        // A line belongs to the box when a few percent of it is light.
        let span = |counts: &[usize], across: usize| {
            let enough = (across / 40).max(2);
            let first = counts.iter().position(|&c| c >= enough)?;
            let last = counts.iter().rposition(|&c| c >= enough)?;
            Some((first, last + 1 - first))
        };
        let (x, w) = span(&columns, self.h)?;
        let (y, h) = span(&rows, self.w)?;
        let whole = w == self.w && h == self.h;
        (!whole && w >= 21 && h >= 21).then_some((x, y, w, h))
    }

    /// The part of the image starting at `(x, y)`, `w` by `h` pixels. The
    /// caller keeps the rectangle inside the image.
    pub fn crop(&self, x: usize, y: usize, w: usize, h: usize) -> Gray {
        let mut px = Vec::with_capacity(w * h);
        for row in y..y + h {
            px.extend_from_slice(&self.px[row * self.w + x..row * self.w + x + w]);
        }
        Gray { w, h, px }
    }

    /// Resizes to `w` by `h`: averages blocks of pixels when shrinking,
    /// interpolates between neighbours when growing.
    pub fn resize(&self, w: usize, h: usize) -> Gray {
        let (w, h) = (w.max(1), h.max(1));
        let mut px = Vec::with_capacity(w * h);
        if w <= self.w && h <= self.h {
            // Each new pixel is the average of the block of old ones it covers.
            let columns: Vec<(usize, usize)> = (0..w)
                .map(|x| {
                    let x0 = x * self.w / w;
                    (x0, ((x + 1) * self.w / w).clamp(x0 + 1, self.w))
                })
                .collect();
            let mut sums = vec![0u32; w];
            for y in 0..h {
                let y0 = y * self.h / h;
                let y1 = ((y + 1) * self.h / h).clamp(y0 + 1, self.h);
                sums.fill(0);
                for row in y0..y1 {
                    let line = &self.px[row * self.w..(row + 1) * self.w];
                    for (sum, &(x0, x1)) in sums.iter_mut().zip(&columns) {
                        *sum += line[x0..x1].iter().map(|&p| p as u32).sum::<u32>();
                    }
                }
                for (sum, &(x0, x1)) in sums.iter().zip(&columns) {
                    px.push((sum / ((x1 - x0) * (y1 - y0)) as u32) as u8);
                }
            }
        } else {
            let (sx, sy) = (self.w as f32 / w as f32, self.h as f32 / h as f32);
            for y in 0..h {
                let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (self.h - 1) as f32);
                for x in 0..w {
                    let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (self.w - 1) as f32);
                    px.push(self.sample(fx, fy));
                }
            }
        }
        Gray { w, h, px }
    }

    /// The grey value at a point between pixels. The point is inside the image.
    fn sample(&self, x: f32, y: f32) -> u8 {
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let top = self.get(x0, y0) as f32 * (1.0 - fx) + self.get(x1, y0) as f32 * fx;
        let bottom = self.get(x0, y1) as f32 * (1.0 - fx) + self.get(x1, y1) as f32 * fx;
        (top * (1.0 - fy) + bottom * fy + 0.5) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(w: usize, h: usize) -> Gray {
        Gray {
            w,
            h,
            px: (0..w * h).map(|i| (i * 7 % 256) as u8).collect(),
        }
    }

    #[test]
    fn sizes_hold() {
        let image = ramp(37, 23);
        assert_eq!(image.resize(10, 5).px.len(), 50);
        assert_eq!(image.resize(74, 69).px.len(), 74 * 69);
        assert_eq!(image.resize(0, 0).px.len(), 1);
        assert_eq!(image.pad(4, 255).px.len(), 45 * 31);
        assert_eq!(image.crop(3, 2, 8, 9).px.len(), 72);
        assert_eq!(image.box_blur(50).px.len(), image.px.len());
        for one in [ramp(1, 1), ramp(1, 9), ramp(9, 1)] {
            let _ = (
                one.otsu(),
                one.local_threshold(),
                one.sharpen(2),
                one.stretch(),
                one.edge_value(),
                one.light_box(),
            );
            let _ = (one.resize(3, 3), one.invert());
        }
    }

    #[test]
    fn stretch_and_threshold() {
        let low = Gray {
            w: 4,
            h: 1,
            px: vec![100, 100, 120, 120],
        };
        assert_eq!(low.stretch().unwrap().px, [0, 0, 255, 255]);
        assert_eq!(low.otsu().px, [0, 0, 255, 255]);
        assert!(low.stretch().unwrap().stretch().is_none());
        assert_eq!(low.invert().px, [155, 155, 135, 135]);
    }

    #[test]
    fn maps_compose() {
        // A window at (5, 7), enlarged twice, with a border of 3.
        let map = Map::shift(5.0, 7.0)
            .then(Map::scale(0.5, 0.5))
            .then(Map::shift(-3.0, -3.0));
        assert_eq!(map.apply((3.0, 3.0)), (5.0, 7.0));
        assert_eq!(map.apply((13.0, 23.0)), (10.0, 17.0));
        assert_eq!(Map::IDENTITY.then(map).apply((13.0, 23.0)), (10.0, 17.0));
    }
}
