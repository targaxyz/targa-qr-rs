//! The decoder, behind one function.
//!
//! rxing's QR reader works in three steps: find the finder patterns (the
//! three squares in a code's corners), group them into candidate codes, then
//! sample and decode each candidate. The first two take time in proportion to
//! the image. The third is where a crafted image hurts: a sheet covered with
//! finder patterns yields tens of thousands of candidates, and reading them
//! all takes seconds. So the candidate loop is run here, with the deadline
//! checked inside it, instead of by rxing's own reader, which has no limit.
//!
//! Everything from rxing is called inside `catch_unwind`: decoders have
//! panicked on crafted images before, and a panic here must not take down
//! the caller.

use crate::gray::Gray;
use rxing::common::{DetectorRXingResult, HybridBinarizer};
use rxing::qrcode::cpp_port::decoder::Decode;
use rxing::qrcode::cpp_port::detector::{FindFinderPatterns, GenerateFinderPatternSets, SampleQR};
use rxing::{BinaryBitmap, Luma8LuminanceSource};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

/// A code as the decoder reports it, in the coordinates of the image it was given.
pub(crate) struct Raw {
    pub payload: Vec<u8>,
    pub corners: [(f32, f32); 4],
}

/// The largest payload a QR code can hold is 2,953 bytes (version 40, level L).
/// Anything a decoder returns beyond a generous multiple of that is dropped.
const MAX_PAYLOAD: usize = 8 * 1024;

/// A pass tries this many candidates before it looks at the clock, so that a
/// call with no time left still reads a plain code.
const CANDIDATES_BEFORE_DEADLINE: usize = 16;

/// Every code read in `image`, up to `wanted` of them, and whether the
/// deadline cut the search short. Never panics.
pub(crate) fn decode(image: &Gray, wanted: usize, deadline: Instant) -> (Vec<Raw>, bool) {
    if image.w < 21 || image.h < 21 {
        // Smaller than the smallest code at one pixel per module.
        return (Vec::new(), false);
    }
    let mut found = Vec::new();
    let mut late = false;
    // The codes read before a panic are kept.
    let _ = catch_unwind(AssertUnwindSafe(|| late = read(image, wanted, deadline, &mut found)));
    found.retain(|raw| {
        !raw.payload.is_empty()
            && raw.payload.len() <= MAX_PAYLOAD
            && raw.corners.iter().all(|(x, y)| x.is_finite() && y.is_finite())
    });
    (found, late)
}

fn read(image: &Gray, wanted: usize, deadline: Instant, found: &mut Vec<Raw>) -> bool {
    let Ok(source) = Luma8LuminanceSource::new(image.px.clone(), image.w as u32, image.h as u32) else {
        return false;
    };
    let bitmap = BinaryBitmap::new(HybridBinarizer::new(source));
    let bits = bitmap.get_black_matrix();
    let mut patterns = FindFinderPatterns(bits, true, 0);
    let mut used = Vec::new();
    for (tried, set) in GenerateFinderPatternSets(&mut patterns).into_iter().enumerate() {
        if found.len() >= wanted {
            break;
        }
        if tried >= CANDIDATES_BEFORE_DEADLINE && Instant::now() >= deadline {
            return true;
        }
        // A finder pattern belongs to one code.
        if [set.bl, set.tl, set.tr].iter().any(|pattern| used.contains(pattern)) {
            continue;
        }
        let Ok(sampled) = SampleQR(bits, &set) else {
            continue;
        };
        let Ok(decoded) = Decode(sampled.getBits()) else {
            continue;
        };
        // Valid means the error correction checked out.
        if !decoded.isValid() {
            continue;
        }
        used.extend([set.bl, set.tl, set.tr]);
        let corners = match sampled.getPoints() {
            [a, b, c, d, ..] => [a, b, c, d].map(|p| (p.x, p.y)),
            // Fewer than four corners: the box around the finder patterns.
            _ => {
                let centres = [set.bl, set.tl, set.tr].map(|pattern| (pattern.p.x, pattern.p.y));
                let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for (x, y) in centres {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
                [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
            }
        };
        found.push(Raw {
            payload: decoded.content().bytes().to_vec(),
            corners,
        });
    }
    false
}
