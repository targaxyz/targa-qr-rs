//! The search: an ordered list of preparations, each followed by the
//! decoders, until the list or the time budget runs out.

use crate::decode::decode;
use crate::gray::{Gray, Map};
use crate::{Options, QrCode, Report, Step};
use std::time::Instant;

/// No image is prepared or given to the decoder above this many pixels, so
/// one pass has a bounded cost whatever the options say.
pub(crate) const MAX_PASS_PIXELS: usize = 4_500_000;

/// What the passes read from.
pub(crate) struct Input {
    /// The whole image at full size.
    pub full: Gray,
    /// Red, green and blue on their own, for a colour image, no larger than
    /// the working size.
    pub channels: Vec<Gray>,
}

#[derive(Clone, Copy)]
enum Source {
    /// The whole image, at the working size.
    Whole,
    /// The whole image at full size, where that is larger.
    Full,
    /// One colour channel of the whole image.
    Channel(usize),
    /// A window of the full-size image: left, top, width, height.
    Region(usize, usize, usize, usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Op {
    Invert,
    Stretch,
    Otsu,
    Local,
    Sharpen,
    Pad,
    /// Cut to the light area and put a margin around it.
    LightBox,
    /// Resize by this factor.
    Scale(f32),
    /// Resize so the longest side is this long, if it is shorter.
    Grow(usize),
}

struct Pass {
    source: Source,
    ops: Vec<Op>,
}

fn pass(source: Source, ops: &[Op]) -> Pass {
    Pass {
        source,
        ops: ops.to_vec(),
    }
}

/// The passes for an image, in the order they run: the cheap and likely
/// ones first, so a tight budget is spent where it finds the most.
fn plan(input: &Input, work: &Gray, shrunk: bool) -> Vec<Pass> {
    use Op::*;
    use Source::*;
    let channels = 0..input.channels.len();
    let side = work.longest_side();

    // Windows of the full-size image, enlarged where they are small: for
    // codes too small to read in the whole image. Each window overlaps its
    // neighbours by half, so a code on a seam is whole in another window.
    let size = if shrunk { side } else { side / 2 };
    let mut regions = Vec::new();
    if size >= 64 {
        let grow = side.clamp(640, 1280);
        let found = windows(input.full.w, input.full.h, size);
        regions.extend(found.into_iter().map(|region| pass(region, &[Grow(grow)])));
    }

    let mut passes = vec![pass(Whole, &[])];
    if shrunk {
        // What a plain decoder call would be given, where that is not too
        // large; then the windows, since in a large image a small code is
        // the likeliest reason for the first pass to find nothing.
        passes.push(pass(Full, &[]));
        passes.push(pass(Whole, &[Invert]));
        passes.append(&mut regions);
    } else {
        passes.push(pass(Whole, &[Invert]));
    }
    passes.extend(channels.clone().map(|c| pass(Channel(c), &[])));
    passes.push(pass(Whole, &[Stretch]));
    passes.push(pass(Whole, &[Pad]));
    passes.push(pass(Whole, &[LightBox]));
    passes.push(pass(Whole, &[Otsu]));
    if side <= 1000 {
        passes.push(pass(Whole, &[Scale(2.0)]));
    }
    if side >= 240 {
        passes.push(pass(Whole, &[Scale(0.5)]));
    }
    passes.push(pass(Whole, &[Sharpen]));
    passes.push(pass(Whole, &[Local]));
    passes.push(pass(Whole, &[Stretch, Invert]));
    passes.extend(channels.clone().map(|c| pass(Channel(c), &[Invert])));
    passes.push(pass(Whole, &[Invert, Pad]));
    passes.push(pass(Whole, &[Invert, LightBox]));
    passes.extend(channels.map(|c| pass(Channel(c), &[Stretch])));
    if side <= 1000 {
        passes.push(pass(Whole, &[Scale(2.0), Invert]));
        passes.push(pass(Whole, &[Sharpen, Scale(2.0)]));
    }
    if side <= 500 {
        passes.push(pass(Whole, &[Scale(3.0)]));
        passes.push(pass(Whole, &[Scale(3.0), Sharpen]));
        passes.push(pass(Whole, &[Scale(4.0), Otsu]));
        passes.push(pass(Whole, &[Scale(4.0)]));
    }
    passes.append(&mut regions);
    passes
}

/// Square windows of `size` pixels (less where the image is narrower) that
/// cover a `w` by `h` image, each overlapping the next by half.
fn windows(w: usize, h: usize, size: usize) -> Vec<Source> {
    let along = |length: usize| {
        let window = size.min(length);
        let mut starts: Vec<usize> = (0..)
            .map(|i| i * size / 2)
            .take_while(|s| s + window < length)
            .collect();
        starts.push(length - window);
        (window, starts)
    };
    let ((ww, xs), (wh, ys)) = (along(w), along(h));
    let mut regions = Vec::new();
    for &y in &ys {
        for &x in &xs {
            regions.push(Source::Region(x, y, ww, wh));
        }
    }
    regions
}

/// Builds the image for one pass. `None` when the pass would repeat an
/// earlier one (nothing to stretch, say) or be too large.
fn prepare(pass: &Pass, input: &Input, work: &Gray, to_full: Map, shrunk: bool) -> Option<(Gray, Map, Vec<Step>)> {
    let mut steps = Vec::new();
    let mut add = |step: Step| {
        if !steps.contains(&step) {
            steps.push(step);
        }
    };
    let borrowed;
    let (mut image, mut map): (std::borrow::Cow<'_, Gray>, Map) = match pass.source {
        Source::Whole => (std::borrow::Cow::Borrowed(work), to_full),
        Source::Full => {
            if input.full.px.len() > MAX_PASS_PIXELS {
                return None;
            }
            (std::borrow::Cow::Borrowed(&input.full), Map::IDENTITY)
        }
        Source::Channel(c) => {
            add(Step::ColourChannel);
            borrowed = input.channels.get(c)?;
            let map = Map::scale(
                input.full.w as f32 / borrowed.w as f32,
                input.full.h as f32 / borrowed.h as f32,
            );
            (std::borrow::Cow::Borrowed(borrowed), map)
        }
        Source::Region(x, y, w, h) => {
            add(Step::CroppedRegion);
            let (w, h) = (w.min(input.full.w - x), h.min(input.full.h - y));
            (
                std::borrow::Cow::Owned(input.full.crop(x, y, w, h)),
                Map::shift(x as f32, y as f32),
            )
        }
    };
    if shrunk && matches!(pass.source, Source::Whole | Source::Channel(_)) {
        add(Step::Downscaled);
    }
    for op in &pass.ops {
        let current: &Gray = &image;
        let next = match *op {
            Op::Invert => {
                add(Step::Inverted);
                current.invert()
            }
            Op::Stretch => {
                add(Step::ContrastStretched);
                current.stretch()?
            }
            Op::Otsu => {
                add(Step::Thresholded);
                current.otsu()
            }
            Op::Local => {
                add(Step::Thresholded);
                current.local_threshold()
            }
            Op::Sharpen => {
                add(Step::Sharpened);
                current.sharpen((current.longest_side() / 200).clamp(1, 4))
            }
            Op::Pad => {
                add(Step::QuietZoneAdded);
                let border = (current.longest_side() / 8).clamp(8, 64);
                map = map.then(Map::shift(-(border as f32), -(border as f32)));
                // A light border for a dark code; after an inversion the
                // code is dark too, so the border is always the light side.
                let (low, high) = current.range();
                let fill = if current.edge_value() as u32 * 2 > low as u32 + high as u32 {
                    current.edge_value()
                } else {
                    high
                };
                current.pad(border, fill)
            }
            Op::LightBox => {
                let (x, y, w, h) = current.light_box()?;
                add(Step::CroppedRegion);
                add(Step::QuietZoneAdded);
                let border = (w.max(h) / 8).clamp(8, 64);
                map = map.then(Map::shift(x as f32 - border as f32, y as f32 - border as f32));
                let (_, high) = current.range();
                current.crop(x, y, w, h).pad(border, high)
            }
            Op::Scale(_) | Op::Grow(_) => {
                let factor = match *op {
                    Op::Grow(side) => (side as f32 / current.longest_side() as f32).min(4.0),
                    Op::Scale(factor) => factor,
                    _ => 1.0,
                };
                if factor <= 1.0 && matches!(op, Op::Grow(_)) {
                    continue;
                }
                let w = ((current.w as f32 * factor) as usize).max(1);
                let h = ((current.h as f32 * factor) as usize).max(1);
                if w * h > MAX_PASS_PIXELS {
                    return None;
                }
                add(if factor > 1.0 { Step::Upscaled } else { Step::Downscaled });
                map = map.then(Map::scale(current.w as f32 / w as f32, current.h as f32 / h as f32));
                current.resize(w, h)
            }
        };
        image = std::borrow::Cow::Owned(next);
    }
    if steps.is_empty() {
        steps.push(Step::Direct);
    }
    Some((image.into_owned(), map, steps))
}

/// The size at which an image is searched whole: its own, or smaller when a
/// side is over `max_side` or the image is over `MAX_PASS_PIXELS`.
pub(crate) fn work_size(w: usize, h: usize, max_side: u32) -> (usize, usize) {
    let side = w.max(h) as f64;
    let by_side = (max_side.max(64) as f64 / side).min(1.0);
    let by_pixels = (MAX_PASS_PIXELS as f64 / (w as f64 * h as f64)).sqrt().min(1.0);
    let factor = by_side.min(by_pixels);
    if factor >= 1.0 {
        return (w, h);
    }
    (
        ((w as f64 * factor) as usize).max(1),
        ((h as f64 * factor) as usize).max(1),
    )
}

/// Runs the search on a prepared input.
pub(crate) fn search(input: &Input, options: &Options, start: Instant) -> Report {
    let (w, h) = (input.full.w, input.full.h);
    let (ww, wh) = work_size(w, h, options.max_side);
    let shrunk = (ww, wh) != (w, h);
    let resized;
    let (work, to_full) = if shrunk {
        resized = input.full.resize(ww, wh);
        (&resized, Map::scale(w as f32 / ww as f32, h as f32 / wh as f32))
    } else {
        (&input.full, Map::IDENTITY)
    };

    let deadline = start + options.time_budget;
    let mut report = Report::default();
    for pass in plan(input, work, shrunk) {
        if report.codes.len() >= options.max_codes {
            break;
        }
        // The first pass always runs: a call with no time left still looks once.
        if report.passes > 0 && Instant::now() >= deadline {
            report.timed_out = true;
            break;
        }
        let Some((image, map, steps)) = prepare(&pass, input, work, to_full, shrunk) else {
            continue;
        };
        report.passes += 1;
        // More than is still wanted, since some will be codes already known.
        let wanted = options.max_codes + report.codes.len();
        let (found, late) = decode(&image, wanted, deadline);
        report.timed_out |= late;
        for raw in found {
            let corners = raw.corners.map(|corner| {
                let (x, y) = map.apply(corner);
                (
                    x.round().clamp(0.0, (w - 1) as f32) as u32,
                    y.round().clamp(0.0, (h - 1) as f32) as u32,
                )
            });
            let code = QrCode::new(raw.payload, corners, steps.clone());
            if report.codes.len() < options.max_codes && !report.codes.iter().any(|known| same_code(known, &code)) {
                report.codes.push(code);
            }
        }
        if late {
            break;
        }
    }
    report.findings = report.codes.iter().map(QrCode::finding).collect();
    report
}

/// Two reads of one printed code: the same payload in overlapping places.
/// The same payload printed twice, apart, stays two codes.
fn same_code(a: &QrCode, b: &QrCode) -> bool {
    if a.payload != b.payload {
        return false;
    }
    let (ax, ay, aw, ah) = a.rect();
    let (bx, by, bw, bh) = b.rect();
    let centre = |x: u32, y: u32, w: u32, h: u32| (x as f32 + w as f32 / 2.0, y as f32 + h as f32 / 2.0);
    let ((acx, acy), (bcx, bcy)) = (centre(ax, ay, aw, ah), centre(bx, by, bw, bh));
    let reach = (aw.max(ah).max(bw).max(bh) as f32 / 2.0).max(4.0);
    (acx - bcx).abs() < reach && (acy - bcy).abs() < reach
}
