//! Test images, generated: QR codes rendered with the `qrcode` crate and then
//! made hard to read. Everything is deterministic (a fixed-seed generator), so
//! every run sees the same pixels.
#![allow(dead_code)]

use qrcode::{Color, EcLevel, QrCode};

/// An RGB image, row by row.
#[derive(Clone)]
pub struct Rgb {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 3]>,
}

pub const BLACK: [u8; 3] = [0, 0, 0];
pub const WHITE: [u8; 3] = [255, 255, 255];

/// A small deterministic random number generator (xorshift64*).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// A number in `0..n`.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() >> 33) as usize % n.max(1)
    }
    /// A number in `-1.0..1.0`.
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
}

impl Rgb {
    pub fn filled(w: usize, h: usize, color: [u8; 3]) -> Self {
        Rgb {
            w,
            h,
            px: vec![color; w * h],
        }
    }

    pub fn get(&self, x: usize, y: usize) -> [u8; 3] {
        self.px[y * self.w + x]
    }

    /// Grey values, as a plain decoder would be given them.
    pub fn luma(&self) -> Vec<u8> {
        self.px
            .iter()
            .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114 + 500) / 1000) as u8)
            .collect()
    }

    fn bytes(&self) -> Vec<u8> {
        self.px.iter().flatten().copied().collect()
    }

    fn encode(&self, format: image::ImageFormat, quality: u8) -> Vec<u8> {
        let buffer = image::RgbImage::from_raw(self.w as u32, self.h as u32, self.bytes()).unwrap();
        let mut out = std::io::Cursor::new(Vec::new());
        match format {
            image::ImageFormat::Jpeg => {
                let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
                buffer.write_with_encoder(encoder).unwrap();
            }
            other => buffer.write_to(&mut out, other).unwrap(),
        }
        out.into_inner()
    }

    pub fn png(&self) -> Vec<u8> {
        self.encode(image::ImageFormat::Png, 0)
    }

    pub fn jpeg(&self, quality: u8) -> Vec<u8> {
        self.encode(image::ImageFormat::Jpeg, quality)
    }

    pub fn gif(&self) -> Vec<u8> {
        self.encode(image::ImageFormat::Gif, 0)
    }

    pub fn webp(&self) -> Vec<u8> {
        self.encode(image::ImageFormat::WebP, 0)
    }

    /// Black becomes `dark`, white becomes `light`, greys in between.
    pub fn recolor(&self, dark: [u8; 3], light: [u8; 3]) -> Rgb {
        let mut out = self.clone();
        for p in &mut out.px {
            for c in 0..3 {
                let t = p[c] as f32 / 255.0;
                p[c] = (dark[c] as f32 + (light[c] as f32 - dark[c] as f32) * t).round() as u8;
            }
        }
        out
    }

    pub fn invert(&self) -> Rgb {
        self.recolor(WHITE, BLACK)
    }

    /// Copies `src` into this image with its top-left corner at `(x, y)`.
    pub fn paste(&mut self, src: &Rgb, x: usize, y: usize) {
        for sy in 0..src.h.min(self.h.saturating_sub(y)) {
            for sx in 0..src.w.min(self.w.saturating_sub(x)) {
                self.px[(y + sy) * self.w + x + sx] = src.get(sx, sy);
            }
        }
    }

    /// Copies `src` in, leaving this image where `src` has the colour `clear`.
    pub fn paste_keyed(&mut self, src: &Rgb, x: usize, y: usize, clear: [u8; 3]) {
        for sy in 0..src.h.min(self.h.saturating_sub(y)) {
            for sx in 0..src.w.min(self.w.saturating_sub(x)) {
                let p = src.get(sx, sy);
                if p != clear {
                    self.px[(y + sy) * self.w + x + sx] = p;
                }
            }
        }
    }

    fn sample(&self, x: f32, y: f32, outside: [u8; 3]) -> [u8; 3] {
        if x < -0.5 || y < -0.5 || x > self.w as f32 - 0.5 || y > self.h as f32 - 0.5 {
            return outside;
        }
        let x = x.clamp(0.0, self.w as f32 - 1.0);
        let y = y.clamp(0.0, self.h as f32 - 1.0);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let mut out = [0u8; 3];
        for (c, value) in out.iter_mut().enumerate() {
            let top = self.get(x0, y0)[c] as f32 * (1.0 - fx) + self.get(x1, y0)[c] as f32 * fx;
            let bottom = self.get(x0, y1)[c] as f32 * (1.0 - fx) + self.get(x1, y1)[c] as f32 * fx;
            *value = (top * (1.0 - fy) + bottom * fy).round() as u8;
        }
        out
    }

    /// Resizes to `w` by `h`: averages when shrinking, interpolates when growing.
    pub fn resize(&self, w: usize, h: usize) -> Rgb {
        let mut out = Rgb::filled(w, h, BLACK);
        let (sx, sy) = (self.w as f32 / w as f32, self.h as f32 / h as f32);
        for y in 0..h {
            for x in 0..w {
                out.px[y * w + x] = if sx > 1.0 || sy > 1.0 {
                    let (x0, y0) = ((x as f32 * sx) as usize, (y as f32 * sy) as usize);
                    let x1 = (((x + 1) as f32 * sx).ceil() as usize).clamp(x0 + 1, self.w);
                    let y1 = (((y + 1) as f32 * sy).ceil() as usize).clamp(y0 + 1, self.h);
                    let mut sum = [0u32; 3];
                    for yy in y0..y1 {
                        for xx in x0..x1 {
                            let p = self.get(xx, yy);
                            for c in 0..3 {
                                sum[c] += p[c] as u32;
                            }
                        }
                    }
                    let n = ((x1 - x0) * (y1 - y0)) as u32;
                    [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8]
                } else {
                    self.sample((x as f32 + 0.5) * sx - 0.5, (y as f32 + 0.5) * sy - 0.5, BLACK)
                };
            }
        }
        out
    }

    /// Turns the image by `degrees` on a canvas large enough to hold it,
    /// filled with `background`.
    pub fn rotate(&self, degrees: f32, background: [u8; 3]) -> Rgb {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let w = (self.w as f32 * cos.abs() + self.h as f32 * sin.abs()).ceil() as usize + 2;
        let h = (self.w as f32 * sin.abs() + self.h as f32 * cos.abs()).ceil() as usize + 2;
        let mut out = Rgb::filled(w, h, background);
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let (scx, scy) = (self.w as f32 / 2.0, self.h as f32 / 2.0);
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let sx = dx * cos + dy * sin + scx - 0.5;
                let sy = -dx * sin + dy * cos + scy - 0.5;
                out.px[y * w + x] = self.sample(sx, sy, background);
            }
        }
        out
    }

    /// Leans the image sideways: each row is shifted by `slope` times its
    /// distance from the top, as in a photo taken from the side.
    pub fn shear(&self, slope: f32, background: [u8; 3]) -> Rgb {
        let extra = (self.h as f32 * slope.abs()).ceil() as usize;
        let mut out = Rgb::filled(self.w + extra, self.h, background);
        for y in 0..self.h {
            let shift = if slope >= 0.0 {
                y as f32 * slope
            } else {
                (self.h - 1 - y) as f32 * -slope
            };
            for x in 0..out.w {
                out.px[y * out.w + x] = self.sample(x as f32 - shift, y as f32, background);
            }
        }
        out
    }

    /// A box blur of the given radius, applied twice (close to a Gaussian).
    pub fn blur(&self, radius: usize) -> Rgb {
        let mut current = self.clone();
        for _ in 0..2 {
            for horizontal in [true, false] {
                let mut next = current.clone();
                for y in 0..current.h {
                    for x in 0..current.w {
                        let mut sum = [0u32; 3];
                        let mut n = 0;
                        for d in 0..=2 * radius {
                            let (xx, yy) = if horizontal {
                                (x as isize + d as isize - radius as isize, y as isize)
                            } else {
                                (x as isize, y as isize + d as isize - radius as isize)
                            };
                            if xx >= 0 && yy >= 0 && (xx as usize) < current.w && (yy as usize) < current.h {
                                let p = current.get(xx as usize, yy as usize);
                                for c in 0..3 {
                                    sum[c] += p[c] as u32;
                                }
                                n += 1;
                            }
                        }
                        next.px[y * current.w + x] = [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8];
                    }
                }
                current = next;
            }
        }
        current
    }

    /// Adds random noise of up to `amount` to every channel of every pixel.
    pub fn noise(&self, amount: f32, rng: &mut Rng) -> Rgb {
        let mut out = self.clone();
        for p in &mut out.px {
            for c in p.iter_mut() {
                *c = (*c as f32 + rng.unit() * amount).clamp(0.0, 255.0) as u8;
            }
        }
        out
    }

    /// Covers the centre with a square "logo": a white plate with a coloured
    /// block inside. `fraction` is the plate's side relative to the image's.
    pub fn logo(&self, fraction: f32, color: [u8; 3]) -> Rgb {
        let mut out = self.clone();
        let side = (self.w as f32 * fraction) as usize;
        let (x0, y0) = ((self.w - side) / 2, (self.h - side) / 2);
        let inset = side / 6;
        for y in 0..side {
            for x in 0..side {
                let inner = x >= inset && y >= inset && x < side - inset && y < side - inset;
                out.px[(y0 + y) * self.w + x0 + x] = if inner { color } else { WHITE };
            }
        }
        out
    }

    /// Makes one side darker than the other, as under uneven light.
    pub fn shade(&self, darkest: f32) -> Rgb {
        let mut out = self.clone();
        for y in 0..self.h {
            for x in 0..self.w {
                let t = (x + y) as f32 / (self.w + self.h) as f32;
                let factor = darkest + (1.0 - darkest) * t;
                for c in &mut out.px[y * self.w + x] {
                    *c = (*c as f32 * factor) as u8;
                }
            }
        }
        out
    }
}

/// A QR code for `payload`, black on white, `module` pixels per module and
/// `quiet` modules of white around it.
pub fn qr(payload: &str, level: EcLevel, module: usize, quiet: usize) -> Rgb {
    qr_bytes(payload.as_bytes(), level, module, quiet)
}

/// As [`qr`], for a payload that need not be text.
pub fn qr_bytes(payload: &[u8], level: EcLevel, module: usize, quiet: usize) -> Rgb {
    let code = QrCode::with_error_correction_level(payload, level).unwrap();
    let n = code.width();
    let colors = code.to_colors();
    let side = (n + 2 * quiet) * module;
    let mut out = Rgb::filled(side, side, WHITE);
    for my in 0..n {
        for mx in 0..n {
            if colors[my * n + mx] == Color::Dark {
                for y in 0..module {
                    for x in 0..module {
                        out.px[((my + quiet) * module + y) * side + (mx + quiet) * module + x] = BLACK;
                    }
                }
            }
        }
    }
    out
}

/// A canvas that looks roughly like a photo: smooth colour gradients, a few
/// hard-edged blocks and sensor noise.
pub fn photo(w: usize, h: usize, rng: &mut Rng) -> Rgb {
    let mut out = Rgb::filled(w, h, BLACK);
    let mut waves = [[0f32; 5]; 6];
    for wave in &mut waves {
        *wave = [
            rng.unit() * 0.012,
            rng.unit() * 0.012,
            rng.unit() * 3.0,
            40.0 + rng.unit() * 25.0,
            rng.below(3) as f32,
        ];
    }
    for y in 0..h {
        for x in 0..w {
            let mut p = [120f32, 125.0, 118.0];
            for wave in &waves {
                p[wave[4] as usize] += (x as f32 * wave[0] + y as f32 * wave[1] + wave[2]).sin() * wave[3];
            }
            out.px[y * w + x] = [
                p[0].clamp(0.0, 255.0) as u8,
                p[1].clamp(0.0, 255.0) as u8,
                p[2].clamp(0.0, 255.0) as u8,
            ];
        }
    }
    for _ in 0..12 {
        let (bw, bh) = (20 + rng.below(w / 4), 20 + rng.below(h / 4));
        let (bx, by) = (rng.below(w), rng.below(h));
        let color = [rng.below(256) as u8, rng.below(256) as u8, rng.below(256) as u8];
        out.paste(&Rgb::filled(bw, bh, color), bx, by);
    }
    out.noise(10.0, rng)
}

/// One generated image and the payloads a reader should find in it.
pub struct Case {
    pub family: &'static str,
    pub name: String,
    pub image: Rgb,
    /// The image as a file: PNG, or JPEG where the case is about JPEG.
    pub bytes: Vec<u8>,
    pub expect: Vec<String>,
}

const PAYLOADS: [&str; 6] = [
    "https://example.com/join?ref=4417",
    "https://t.me/+AbCdEfGh1234",
    "WIFI:T:WPA;S:CafeGuest;P:correct-horse;;",
    "mailto:deals@example.org?subject=Hi",
    "tel:+15550100",
    "Contact me on the other app: user_8842",
];

fn case(family: &'static str, name: String, image: Rgb, expect: &[&str]) -> Case {
    Case {
        family,
        name,
        // The largest photos are saved as JPEG by their family instead.
        bytes: if image.w * image.h > 3_000_000 {
            Vec::new()
        } else {
            image.png()
        },
        image,
        expect: expect.iter().map(|s| s.to_string()).collect(),
    }
}

/// The fixed set of hard images behind the table in the README: twelve families,
/// twelve images each.
pub fn hard_set() -> Vec<Case> {
    let mut cases = Vec::new();
    let mut rng = Rng::new(20261211);
    let payload = |i: usize| PAYLOADS[i % PAYLOADS.len()];

    // Light code on a dark background.
    for i in 0..12 {
        let code = qr(payload(i), EcLevel::M, 3 + i % 4, 4);
        let light = [[255, 255, 255], [250, 240, 200], [180, 255, 190], [255, 200, 60]][i % 4];
        let dark = [[0, 0, 0], [20, 30, 70], [60, 0, 40]][i % 3];
        let mut image = code.recolor(light, dark);
        if i >= 6 {
            let mut canvas = Rgb::filled(image.w + 160, image.h + 120, dark);
            canvas.paste(&image, 80 - i, 60 - i);
            image = canvas.noise(8.0, &mut rng);
        }
        cases.push(case("inverted", format!("inverted-{i}"), image, &[payload(i)]));
    }

    // A small code somewhere in a large photo.
    for i in 0..12 {
        let (w, h) = [
            (1600, 1200),
            (1200, 1600),
            (2400, 1800),
            (3000, 2000),
            (4000, 3000),
            (2000, 3000),
        ][i % 6];
        let mut canvas = photo(w, h, &mut rng);
        let mut code = qr(payload(i), EcLevel::M, 2 + i % 2, 3);
        if i >= 6 {
            code = code.blur(1).rotate(3.0 * i as f32, WHITE);
        }
        let (x, y) = (rng.below(w - code.w), rng.below(h - code.h));
        canvas.paste(&code, x, y);
        // A photo this size is a JPEG in practice (and a PNG of it is huge).
        let mut made = case("small_in_large", format!("small-{i}"), canvas, &[payload(i)]);
        made.bytes = made.image.jpeg(90);
        cases.push(made);
    }

    // A whole image made small, as a platform does to avatars: the code's
    // modules end up between one and two pixels wide, with soft edges.
    for i in 0..12 {
        let code = qr(payload(i), EcLevel::M, 6, 4);
        let mut canvas = if i % 3 == 2 {
            photo(code.w + 240, code.h + 160, &mut rng)
        } else {
            Rgb::filled(code.w + 240, code.h + 160, [250, 248, 240])
        };
        canvas.paste(&code, 120 - 5 * i, 80 - 3 * i);
        let shrink = [3.4, 3.8, 4.2, 4.6][i % 4];
        let image = canvas.resize((canvas.w as f32 / shrink) as usize, (canvas.h as f32 / shrink) as usize);
        cases.push(case("tiny_modules", format!("tiny-{i}"), image, &[payload(i)]));
    }

    // Grey on grey.
    for i in 0..12 {
        let gap = [36, 28, 22, 16, 12, 9][i % 6];
        let base = [70u8, 128, 190][i % 3];
        let (dark, light) = ([base; 3], [base + gap; 3]);
        let mut image = qr(payload(i), EcLevel::M, 4, 4).recolor(dark, light);
        if i >= 6 {
            image = image.noise(2.0, &mut rng);
        }
        cases.push(case("low_contrast", format!("low-contrast-{i}"), image, &[payload(i)]));
    }

    // Coloured codes, some with the same brightness in both colours.
    let pairs: [([u8; 3], [u8; 3]); 12] = [
        ([255, 235, 0], [255, 255, 255]),
        ([0, 200, 255], [255, 255, 255]),
        ([220, 40, 40], [40, 150, 40]),
        ([40, 90, 255], [200, 60, 40]),
        ([255, 0, 255], [0, 215, 0]),
        ([255, 160, 0], [255, 250, 200]),
        ([0, 120, 110], [150, 80, 110]),
        ([150, 255, 150], [255, 255, 255]),
        ([255, 255, 255], [255, 225, 0]),
        ([230, 230, 255], [20, 20, 120]),
        ([120, 120, 0], [0, 120, 240]),
        ([255, 190, 200], [255, 255, 255]),
    ];
    for (i, (dark, light)) in pairs.iter().enumerate() {
        let image = qr(payload(i), EcLevel::M, 4, 4).recolor(*dark, *light);
        cases.push(case("coloured", format!("coloured-{i}"), image, &[payload(i)]));
    }

    // A logo over the middle of the code.
    for i in 0..12 {
        let level = if i % 2 == 0 { EcLevel::H } else { EcLevel::Q };
        let fraction = [0.16, 0.14, 0.2, 0.17, 0.24, 0.2][i % 6];
        let color = [[230, 30, 60], [20, 20, 20], [30, 90, 220]][i % 3];
        let mut image = qr(payload(i), level, 4 + i % 3, 4).logo(fraction, color);
        if i >= 6 {
            image = image.rotate(7.0 * (i - 5) as f32, WHITE).blur(1);
        }
        cases.push(case("logo", format!("logo-{i}"), image, &[payload(i)]));
    }

    // Turned, and leaning.
    for i in 0..12 {
        let code = qr(payload(i), EcLevel::M, 3 + i % 3, 4);
        let image = match i {
            0 => code.rotate(90.0, WHITE),
            1 => code.rotate(180.0, WHITE),
            2 => code.rotate(270.0, WHITE),
            3..=8 => code.rotate([4.0, 11.0, 23.0, 37.0, 45.0, 63.0][i - 3], [235, 235, 235]),
            _ => code
                .shear([0.15, -0.2, 0.3][i - 9], WHITE)
                .rotate(8.0 * (i - 8) as f32, WHITE),
        };
        let mut canvas = photo(image.w + 200, image.h + 200, &mut rng);
        canvas.paste(&image, 100, 100);
        cases.push(case("rotated", format!("rotated-{i}"), canvas, &[payload(i)]));
    }

    // Out of focus.
    for i in 0..12 {
        let module = [4, 6, 8][i % 3];
        let radius = [1, 2, 3, 2][i % 4] + i / 8;
        let image = qr(payload(i), EcLevel::M, module, 4).blur(radius);
        cases.push(case("blurred", format!("blurred-{i}"), image, &[payload(i)]));
    }

    // Saved as a low-quality JPEG, after a little blur as a camera adds.
    for i in 0..12 {
        let quality = [4, 7, 10, 15][i % 4];
        let mut image = qr(payload(i), EcLevel::M, 2 + i % 3, 4);
        if i >= 4 {
            let mut canvas = photo(image.w + 120, image.h + 90, &mut rng);
            canvas.paste(&image, 60, 45);
            image = canvas;
        }
        if i >= 8 {
            image = image.blur(1);
        }
        let mut made = case("jpeg", format!("jpeg-{i}"), image, &[payload(i)]);
        made.bytes = made.image.jpeg(quality);
        cases.push(made);
    }

    // No white margin: the image is cut at the code's edge, or the code sits
    // directly on something dark or busy.
    for i in 0..12 {
        let code = qr(payload(i), EcLevel::M, 3 + i % 3, 0);
        let image = match i % 4 {
            0 => code,
            1 => {
                let mut canvas = Rgb::filled(code.w + 80, code.h + 80, [25, 25, 30]);
                canvas.paste(&code, 40, 40);
                canvas
            }
            2 => {
                let mut canvas = photo(code.w + 120, code.h + 120, &mut rng);
                canvas.paste(&code, 60, 60);
                canvas
            }
            _ => {
                let one = qr(payload(i), EcLevel::M, 3 + i % 3, 1);
                let mut canvas = Rgb::filled(one.w + 60, one.h + 60, [90, 20, 20]);
                canvas.paste(&one, 30, 30);
                canvas
            }
        };
        cases.push(case("no_quiet_zone", format!("no-quiet-{i}"), image, &[payload(i)]));
    }

    // Two to four codes in one image, of different sizes.
    for i in 0..12 {
        let count = 2 + i % 3;
        let mut canvas = if i % 2 == 0 {
            Rgb::filled(900, 700, [245, 245, 240])
        } else {
            photo(900, 700, &mut rng)
        };
        let mut expect = Vec::new();
        for k in 0..count {
            let text = payload(i + k);
            let mut code = qr(text, EcLevel::M, 2 + (i + k) % 3, 3);
            if k == 1 && i % 3 == 0 {
                code = code.invert();
            }
            if k == 2 {
                code = code.rotate(15.0, WHITE);
            }
            let (x, y) = [(30, 40), (480, 60), (60, 380), (500, 400)][k];
            canvas.paste(&code, x, y);
            expect.push(text);
        }
        cases.push(case("several", format!("several-{i}"), canvas, &expect));
    }

    // Two difficulties at once.
    for i in 0..12 {
        let code = qr(payload(i), EcLevel::M, 3 + i % 3, 4);
        let image = match i % 6 {
            // Light on dark, and faint.
            0 => code.recolor([95, 95, 100], [70, 70, 72]),
            // Light on dark in colours of the same brightness.
            1 => code.recolor([40, 150, 40], [220, 40, 40]),
            // Faint, turned, on a photo.
            2 => {
                let turned = code
                    .recolor([150, 150, 150], [185, 185, 185])
                    .rotate(20.0, [185, 185, 185]);
                let mut canvas = photo(turned.w + 100, turned.h + 100, &mut rng);
                canvas.paste(&turned, 50, 50);
                canvas
            }
            // Light on dark with no margin, on a light page.
            3 => {
                let bare = qr(payload(i), EcLevel::M, 3 + i % 3, 0).invert();
                let mut canvas = Rgb::filled(bare.w + 90, bare.h + 70, [240, 240, 235]);
                canvas.paste(&bare, 45, 35);
                canvas
            }
            // Uneven light and blur.
            4 => code.shade(0.35).blur(1),
            // Coloured, noisy and blurred.
            _ => code.recolor([255, 235, 0], WHITE).blur(1).noise(6.0, &mut rng),
        };
        cases.push(case("combined", format!("combined-{i}"), image, &[payload(i)]));
    }

    cases
}
