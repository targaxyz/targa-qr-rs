//! The safety limits: sizes are refused before anything is allocated, broken
//! files give errors and never panics, and a call ends near its time budget
//! whatever the image holds.

mod common;

use common::{photo, qr, Rgb, Rng, BLACK, WHITE};
use qrcode::EcLevel;
use std::time::{Duration, Instant};
use targa_qr::{scan_luma, Error, Options, Oversize};

/// How far past the budget a call may run. The budget is checked between
/// passes, so a call overshoots by at most one pass; the rest of the margin
/// is for a busy test machine.
const SLACK: u32 = 4;

#[track_caller]
fn within_budget(what: &str, options: &Options, call: impl FnOnce() -> targa_qr::Report) -> targa_qr::Report {
    let start = Instant::now();
    let report = call();
    let took = start.elapsed();
    println!(
        "{what}: {} ms, {} passes, timed out: {}",
        took.as_millis(),
        report.passes,
        report.timed_out
    );
    assert!(
        took <= options.time_budget * SLACK,
        "{what}: took {took:?} with a budget of {:?}",
        options.time_budget
    );
    report
}

fn noise(w: usize, h: usize, seed: u64) -> Vec<u8> {
    let mut rng = Rng::new(seed);
    (0..w * h).map(|_| rng.below(256) as u8).collect()
}

/// A sheet covered with finder patterns, the three squares a decoder looks
/// for first: every pair and triple of them is a candidate code.
fn finder_flood(side: usize, module: usize) -> Vec<u8> {
    let mut luma = vec![255u8; side * side];
    let cell = 9 * module;
    for cy in 0..side / cell {
        for cx in 0..side / cell {
            for y in 0..7 * module {
                for x in 0..7 * module {
                    let (mx, my) = (x / module, y / module);
                    let ring = mx == 0 || my == 0 || mx == 6 || my == 6;
                    let core = (2..=4).contains(&mx) && (2..=4).contains(&my);
                    if ring || core {
                        luma[(cy * cell + module + y) * side + cx * cell + module + x] = 0;
                    }
                }
            }
        }
    }
    luma
}

#[test]
fn large_blank_and_noise_images_end_on_time() {
    let options = Options::default();
    let (w, h) = (4000u32, 3000u32);
    for (what, luma) in [
        ("blank white", vec![255u8; 12_000_000]),
        ("blank black", vec![0u8; 12_000_000]),
        ("noise", noise(4000, 3000, 7)),
    ] {
        let report = within_budget(what, &options, || scan_luma(w, h, &luma, &options).unwrap());
        assert!(report.codes.is_empty(), "{what}");
    }
}

#[test]
fn adversarial_images_end_on_time() {
    let options = Options::default();
    let mut rng = Rng::new(8);
    let random_modules: Vec<u8> = {
        let cells: Vec<u8> = (0..427 * 427)
            .map(|_| if rng.below(2) == 0 { 0 } else { 255 })
            .collect();
        (0..1281 * 1281)
            .map(|i| cells[(i / 1281 / 3) * 427 + i % 1281 / 3])
            .collect()
    };
    let checkerboard: Vec<u8> = (0..1280 * 1280)
        .map(|i| if (i / 1280 / 4 + i % 1280 / 4) % 2 == 0 { 0 } else { 255 })
        .collect();
    // Hundreds of real codes: every pass reads them all again.
    let many_codes = {
        let one = qr("https://example.com/x", EcLevel::L, 2, 2);
        let mut sheet = Rgb::filled(1280, 1280, WHITE);
        for row in 0..1280 / one.h {
            for column in 0..1280 / one.w {
                sheet.paste(&one, column * one.w, row * one.h);
            }
        }
        sheet.luma()
    };
    for (what, side, luma) in [
        ("finder patterns, 2 px", 1280u32, finder_flood(1280, 2)),
        ("finder patterns, 1 px", 1280, finder_flood(1280, 1)),
        ("finder patterns, large sheet", 3600, finder_flood(3600, 2)),
        ("random modules", 1281, random_modules),
        ("checkerboard", 1280, checkerboard),
        ("a sheet of codes", 1280, many_codes),
    ] {
        within_budget(what, &options, || scan_luma(side, side, &luma, &options).unwrap());
    }
}

#[test]
fn a_tight_budget_is_kept_and_reported() {
    let luma = noise(1280, 960, 9);
    let options = Options::new().time_budget(Duration::from_millis(40));
    let report = within_budget("noise, 40 ms", &options, || {
        scan_luma(1280, 960, &luma, &options).unwrap()
    });
    assert!(report.timed_out);

    // No budget at all: one pass, and the report says it stopped early.
    let none = Options::new().time_budget(Duration::ZERO);
    let report = scan_luma(1280, 960, &luma, &none).unwrap();
    assert_eq!(report.passes, 1);
    assert!(report.timed_out);

    // What the first pass reads is still returned.
    let code = qr("tel:+15550100", EcLevel::M, 4, 4);
    let report = scan_luma(code.w as u32, code.h as u32, &code.luma(), &none).unwrap();
    assert_eq!(report.codes[0].text, "tel:+15550100");
    assert!(report.timed_out);
}

#[test]
fn a_generous_budget_runs_every_pass() {
    let luma = noise(320, 240, 10);
    let options = Options::new().time_budget(Duration::from_secs(30));
    let report = scan_luma(320, 240, &luma, &options).unwrap();
    assert!(!report.timed_out);
    assert!(report.passes > 10);
    // The list of passes is bounded: the same image always takes the same number.
    assert_eq!(scan_luma(320, 240, &luma, &options).unwrap().passes, report.passes);
    assert!(report.passes < 80, "{} passes", report.passes);
}

#[test]
fn luma_dimensions_are_checked() {
    let options = Options::default();
    for (w, h, len) in [
        (0, 0, 0),
        (0, 5, 0),
        (5, 0, 0),
        (4, 4, 15),
        (4, 4, 17),
        (u32::MAX, u32::MAX, 1),
    ] {
        let result = scan_luma(w, h, &vec![0; len], &options);
        assert_eq!(
            result,
            Err(Error::BadDimensions {
                width: w,
                height: h,
                len
            }),
            "{w}x{h}"
        );
    }
    let result = scan_luma(100, 100, &[0; 10_000], &Options::new().max_pixels(9_999));
    assert!(matches!(result, Err(Error::TooManyPixels { max: 9_999, .. })));
    let reject = Options::new().max_side(99).oversize(Oversize::Reject);
    let result = scan_luma(100, 50, &[0; 5_000], &reject);
    assert_eq!(
        result,
        Err(Error::SideTooLong {
            width: 100,
            height: 50,
            max: 99
        })
    );
    assert!(scan_luma(99, 50, &[0; 4_950], &reject).is_ok());
    // Odd shapes are fine.
    for (w, h) in [(1, 1), (1, 500), (500, 1), (20, 20), (21, 21), (3, 3000)] {
        let report = scan_luma(w, h, &vec![7; (w * h) as usize], &options).unwrap();
        assert!(report.codes.is_empty());
    }
}

#[test]
fn options_at_their_extremes() {
    let code = qr("hello", EcLevel::M, 4, 4);
    let (side, luma) = (code.w as u32, code.luma());
    let zero_side = Options::new().max_side(0);
    assert_eq!(scan_luma(side, side, &luma, &zero_side).unwrap().codes.len(), 1);
    let no_codes = Options::new().max_codes(0);
    let report = scan_luma(side, side, &luma, &no_codes).unwrap();
    assert!(report.codes.is_empty() && report.passes == 0);
    let huge = Options::new()
        .max_side(u32::MAX)
        .max_pixels(u64::MAX)
        .max_encoded_bytes(usize::MAX);
    assert_eq!(scan_luma(side, side, &luma, &huge).unwrap().codes.len(), 1);
}

#[cfg(feature = "image")]
mod files {
    use super::*;
    use targa_qr::{scan, scan_with};

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &byte in bytes {
            crc ^= byte as u32;
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    /// A valid small PNG whose header claims another size, checksum included.
    fn png_claiming(width: u32, height: u32) -> Vec<u8> {
        let mut png = Rgb::filled(8, 8, WHITE).png();
        png[16..20].copy_from_slice(&width.to_be_bytes());
        png[20..24].copy_from_slice(&height.to_be_bytes());
        let crc = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        png
    }

    #[test]
    fn decompression_bombs_are_refused_from_the_header() {
        for (width, height) in [(60_000, 60_000), (5_001, 5_000), (1, 30_000_000), (400_000, 3)] {
            let start = Instant::now();
            let result = scan(&png_claiming(width, height));
            assert_eq!(
                result,
                Err(Error::TooManyPixels {
                    width,
                    height,
                    max: 25_000_000
                })
            );
            assert!(
                start.elapsed() < Duration::from_millis(100),
                "{width}x{height}: {:?}",
                start.elapsed()
            );
        }
        // A size no machine could hold is refused by the PNG reader itself.
        let start = Instant::now();
        let absurd = scan(&png_claiming(u32::MAX / 2, u32::MAX / 2));
        assert!(
            matches!(absurd, Err(Error::Undecodable(_) | Error::TooManyPixels { .. })),
            "{absurd:?}"
        );
        assert!(start.elapsed() < Duration::from_millis(100));
        // Under the pixel limit the lie is found while decoding: an error, no panic.
        assert!(matches!(scan(&png_claiming(4_000, 4_000)), Err(Error::Undecodable(_))));

        // A real bomb: 36 megapixels of white in a file of a few kilobytes.
        let white = image::GrayImage::from_pixel(6_000, 6_000, image::Luma([255]));
        let mut png = std::io::Cursor::new(Vec::new());
        white.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let png = png.into_inner();
        assert!(png.len() < 200_000, "{} bytes", png.len());
        let start = Instant::now();
        assert!(matches!(
            scan(&png),
            Err(Error::TooManyPixels {
                width: 6_000,
                height: 6_000,
                ..
            })
        ));
        assert!(start.elapsed() < Duration::from_millis(100));
        // The same for the other formats' headers.
        let wide = Rgb::filled(3_000, 20, WHITE);
        for bytes in [wide.jpeg(50), wide.gif(), wide.webp()] {
            let result = scan_with(&bytes, &Options::new().max_pixels(50_000));
            assert!(matches!(
                result,
                Err(Error::TooManyPixels {
                    width: 3_000,
                    height: 20,
                    ..
                })
            ));
        }
    }

    #[test]
    fn encoded_size_and_side_limits() {
        let png = qr("hello", EcLevel::M, 4, 4).png();
        let small = Options::new().max_encoded_bytes(png.len() - 1);
        assert_eq!(
            scan_with(&png, &small),
            Err(Error::EncodedTooLarge {
                bytes: png.len(),
                max: png.len() - 1
            })
        );
        assert!(scan_with(&png, &Options::new().max_encoded_bytes(png.len())).is_ok());
        // The size limit is checked first, on anything.
        assert!(matches!(
            scan(&vec![0u8; (16 << 20) + 1]),
            Err(Error::EncodedTooLarge { .. })
        ));

        let reject = Options::new().max_side(100).oversize(Oversize::Reject);
        assert!(matches!(
            scan_with(&png, &reject),
            Err(Error::SideTooLong { max: 100, .. })
        ));
    }

    #[test]
    fn other_formats_are_refused() {
        let bmp_header = b"BM\x46\x00\x00\x00\x00\x00\x00\x00\x36\x00\x00\x00\x28\x00\x00\x00";
        let tiff_header = b"II*\x00\x08\x00\x00\x00";
        let empty: &[u8] = b"";
        for bytes in [
            empty,
            b"\x00",
            b"hello",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
            bmp_header,
            tiff_header,
            b"%PDF-1.7",
        ] {
            assert_eq!(scan(bytes), Err(Error::UnsupportedFormat), "{bytes:?}");
        }
    }

    /// Truncated at every length, then with bytes overwritten at random: an
    /// error or a report, never a panic.
    #[test]
    fn broken_files_never_panic() {
        let mut rng = Rng::new(11);
        let mut canvas = photo(96, 80, &mut rng);
        canvas.paste(&qr("https://example.com", EcLevel::M, 2, 2), 10, 8);
        let options = Options::new().time_budget(Duration::from_millis(20));
        let (mut errors, mut reports) = (0, 0);
        for (format, bytes) in [
            ("png", canvas.png()),
            ("jpeg", canvas.jpeg(70)),
            ("gif", canvas.gif()),
            ("webp", canvas.webp()),
        ] {
            assert_eq!(scan_with(&bytes, &options).unwrap().codes.len(), 1, "{format}");
            let step = (bytes.len() / 150).max(1);
            for cut in (0..bytes.len()).step_by(step) {
                match scan_with(&bytes[..cut], &options) {
                    Ok(_) => reports += 1,
                    Err(_) => errors += 1,
                }
            }
            for _ in 0..300 {
                let mut broken = bytes.clone();
                for _ in 0..1 + rng.below(8) {
                    let at = rng.below(broken.len());
                    broken[at] = rng.below(256) as u8;
                }
                match scan_with(&broken, &options) {
                    Ok(_) => reports += 1,
                    Err(_) => errors += 1,
                }
            }
            // The right first bytes, then noise.
            for length in [16, 64, 512, 4096] {
                let mut fake = bytes[..12].to_vec();
                fake.extend((0..length).map(|_| rng.below(256) as u8));
                match scan_with(&fake, &options) {
                    Ok(_) => reports += 1,
                    Err(_) => errors += 1,
                }
            }
        }
        println!("broken files: {errors} errors, {reports} reports");
        assert!(errors > 100 && reports > 100);
    }

    #[test]
    fn large_files_end_on_time() {
        let options = Options::default();
        let blank = Rgb::filled(4000, 3000, [250, 250, 250]).png();
        let report = within_budget("blank 12 megapixel PNG", &options, || scan(&blank).unwrap());
        assert!(report.codes.is_empty());
        let mut rng = Rng::new(12);
        let busy = Rgb::filled(2400, 1800, [128, 128, 128]).noise(127.0, &mut rng).jpeg(80);
        within_budget("noisy 4 megapixel JPEG", &options, || scan(&busy).unwrap());
        let _ = BLACK;
    }

    /// Writes starting inputs for the fuzz targets: small images with a code
    /// in each format, and the same as grey pixels.
    ///
    ///     cargo test --test limits -- --ignored write_fuzz_seeds
    #[test]
    #[ignore = "writes files under fuzz/corpus"]
    fn write_fuzz_seeds() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/corpus");
        std::fs::create_dir_all(root.join("scan")).unwrap();
        std::fs::create_dir_all(root.join("scan_luma")).unwrap();
        let mut rng = Rng::new(13);
        let plain = qr("https://example.com", EcLevel::L, 2, 2);
        let mut busy = photo(72, 64, &mut rng);
        busy.paste(&qr("tel:+15550100", EcLevel::L, 1, 2).invert(), 20, 12);
        for (name, image) in [("plain", &plain), ("busy", &busy)] {
            for (format, bytes) in [
                ("png", image.png()),
                ("jpg", image.jpeg(60)),
                ("gif", image.gif()),
                ("webp", image.webp()),
            ] {
                std::fs::write(root.join(format!("scan/{name}.{format}")), bytes).unwrap();
            }
            // The scan_luma target reads: width - 1, max_side, reject, pixels.
            let mut seed = vec![(image.w - 1) as u8, 200, 0];
            seed.extend(image.luma());
            std::fs::write(root.join(format!("scan_luma/{name}")), seed).unwrap();
        }
    }
}
