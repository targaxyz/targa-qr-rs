//! From an image file to grey planes, with the limits applied before any
//! large allocation.

use crate::gray::Gray;
use crate::scan::Input;
use crate::{Error, Options, Oversize};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::Cursor;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Decodes `bytes` under the limits in `options`.
pub(crate) fn load(bytes: &[u8], options: &Options) -> Result<Input, Error> {
    if bytes.len() > options.max_encoded_bytes {
        return Err(Error::EncodedTooLarge {
            bytes: bytes.len(),
            max: options.max_encoded_bytes,
        });
    }
    let format = match image::guess_format(bytes) {
        Ok(format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif)) => format,
        _ => return Err(Error::UnsupportedFormat),
    };
    // Image decoders are large and take untrusted bytes: a panic in one is
    // reported as an undecodable file.
    match catch_unwind(AssertUnwindSafe(|| decode(bytes, format, options))) {
        Ok(result) => result,
        Err(_) => Err(Error::Undecodable("the image decoder failed".into())),
    }
}

fn decode(bytes: &[u8], format: ImageFormat, options: &Options) -> Result<Input, Error> {
    let undecodable = |error: image::ImageError| Error::Undecodable(error.to_string());
    // Opening the decoder reads the file's header and allocates nothing for
    // the pixels; the limits go on once the size is known to be acceptable,
    // so that an oversized image is reported as that, with its size.
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.no_limits();
    let mut decoder = reader.into_decoder().map_err(undecodable)?;

    // The size comes from the file's header: nothing is decoded yet.
    let (width, height) = decoder.dimensions();
    let pixels = width as u64 * height as u64;
    if width == 0 || height == 0 {
        return Err(Error::Undecodable("the image has no pixels".into()));
    }
    if pixels > options.max_pixels || decoder.total_bytes() > options.max_pixels.saturating_mul(4) {
        return Err(Error::TooManyPixels {
            width,
            height,
            max: options.max_pixels,
        });
    }
    if options.oversize == Oversize::Reject && width.max(height) > options.max_side {
        return Err(Error::SideTooLong {
            width,
            height,
            max: options.max_side,
        });
    }

    // Room for the pixels (up to four bytes each) and the decoder's own tables.
    let mut limits = Limits::default();
    limits.max_alloc = Some(options.max_pixels.saturating_mul(4).saturating_add(32 << 20));
    decoder.set_limits(limits).map_err(undecodable)?;
    let image = DynamicImage::from_decoder(decoder).map_err(undecodable)?;
    let (w, h) = (image.width() as usize, image.height() as usize);
    if !image.color().has_color() && !image.color().has_alpha() {
        let full = Gray {
            w,
            h,
            px: image.into_luma8().into_raw(),
        };
        return Ok(Input {
            full,
            channels: Vec::new(),
        });
    }

    let rgb = if image.color().has_alpha() {
        flatten(image.into_rgba8().into_raw())
    } else {
        image.into_rgb8().into_raw()
    };
    let mut luma = Vec::with_capacity(w * h);
    let mut colourful = 0usize;
    for p in rgb.chunks_exact(3) {
        let (r, g, b) = (p[0] as u32, p[1] as u32, p[2] as u32);
        luma.push(((r * 299 + g * 587 + b * 114 + 500) / 1000) as u8);
        if r.max(g).max(b) - r.min(g).min(b) > 40 {
            colourful += 1;
        }
    }
    let full = Gray { w, h, px: luma };

    // The colour channels matter only where the image has colour to speak of.
    let mut channels = Vec::new();
    if colourful * 100 > w * h {
        let (cw, ch) = crate::scan::work_size(w, h, options.max_side);
        for c in 0..3 {
            let plane = Gray {
                w,
                h,
                px: rgb.iter().skip(c).step_by(3).copied().collect(),
            };
            channels.push(if (cw, ch) != (w, h) {
                plane.resize(cw, ch)
            } else {
                plane
            });
        }
    }
    Ok(Input { full, channels })
}

/// RGBA to RGB over a plain background: white, or black when what is drawn
/// is itself light (a white code on a transparent background).
fn flatten(rgba: Vec<u8>) -> Vec<u8> {
    let (mut weight, mut light) = (0u64, 0u64);
    for p in rgba.chunks_exact(4) {
        let a = p[3] as u64;
        weight += a;
        light += a * (p[0] as u64 * 299 + p[1] as u64 * 587 + p[2] as u64 * 114) / 1000;
    }
    let background: u32 = if weight > 0 && light / weight > 200 { 0 } else { 255 };
    let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
    for p in rgba.chunks_exact(4) {
        let a = p[3] as u32;
        for &c in &p[..3] {
            rgb.push(((c as u32 * a + background * (255 - a) + 127) / 255) as u8);
        }
    }
    rgb
}
