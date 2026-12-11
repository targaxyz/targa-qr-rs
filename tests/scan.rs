//! One test per kind of difficulty: the images are generated here, made
//! hard, and must still be read.
#![cfg(feature = "image")]

mod common;

use common::{photo, qr, qr_bytes, Rgb, Rng, BLACK, WHITE};
use qrcode::EcLevel;
use std::time::Duration;
use targa_qr::{scan, scan_luma, scan_with, Confidence, Finding, Kind, Options, Report, Step};

const LINK: &str = "https://example.com/join?ref=4417";

/// Scans with time to spare, so a slow machine does not change a result.
fn read(image: &Rgb) -> Report {
    read_bytes(&image.png())
}

fn read_bytes(bytes: &[u8]) -> Report {
    scan_with(bytes, &Options::new().time_budget(Duration::from_secs(10))).unwrap()
}

fn texts(report: &Report) -> Vec<&str> {
    let mut texts: Vec<&str> = report.codes.iter().map(|c| c.text.as_str()).collect();
    texts.sort_unstable();
    texts
}

#[track_caller]
fn assert_reads(image: &Rgb, what: &str) -> Report {
    let report = read(image);
    assert_eq!(texts(&report), [LINK], "{what}");
    report
}

fn code() -> Rgb {
    qr(LINK, EcLevel::M, 4, 4)
}

#[test]
fn plain_code_in_every_format() {
    let image = code();
    for (format, bytes) in [
        ("png", image.png()),
        ("jpeg", image.jpeg(85)),
        ("gif", image.gif()),
        ("webp", image.webp()),
    ] {
        let report = scan(&bytes).unwrap();
        assert_eq!(texts(&report), [LINK], "{format}");
        assert_eq!(report.codes[0].steps, [Step::Direct], "{format}");
        assert!(!report.timed_out, "{format}");
    }
}

#[test]
fn finding_shape() {
    let report = assert_reads(&code(), "plain");
    let finding = &report.findings[0];
    assert_eq!(finding.kind, Kind::QrCode);
    assert_eq!(finding.label, "link");
    assert_eq!(finding.value, LINK);
    assert_eq!(finding.span, None);
    assert_eq!(finding.field, None);
    assert_eq!(finding.confidence, Confidence::High);
    assert_eq!(finding.reasons.len(), 1);
    assert_eq!(finding.reasons[0].code, "decoded_directly");
    assert_eq!(*finding, Finding::from(report.codes[0].clone()));
}

#[test]
fn labels_by_payload() {
    for (payload, label) in [
        ("https://t.me/+AbCdEfGh", "link"),
        ("t.me/+AbCdEfGh", "link"),
        ("mailto:deals@example.org", "email"),
        ("MATMSG:TO:deals@example.org;SUB:Offer;BODY:Write me;;", "email"),
        ("tel:+15550100", "phone"),
        ("SMSTO:+15550100:Hi", "phone"),
        ("WIFI:T:WPA;S:CafeGuest;P:correct-horse;;", "wifi"),
        (
            "BEGIN:VCARD\nVERSION:3.0\nFN:Jo Doe\nTEL:+15550100\nEND:VCARD",
            "contact_card",
        ),
        ("MECARD:N:Doe,Jo;TEL:+15550100;;", "contact_card"),
        ("Add me on the other app: jo_8842", "text"),
    ] {
        let report = read(&qr(payload, EcLevel::M, 4, 4));
        assert_eq!(report.findings.len(), 1, "{payload}");
        assert_eq!(report.findings[0].label, label, "{payload}");
        assert_eq!(report.findings[0].value, payload);
    }
}

#[test]
fn inverted() {
    let report = assert_reads(&code().invert(), "white on black");
    assert_eq!(report.codes[0].steps, [Step::Inverted]);
    assert!(report.findings[0].has_reason("inverted"));
    assert_reads(&code().recolor([255, 230, 150], [30, 20, 80]), "cream on navy");
}

#[test]
fn small_code_in_a_large_noisy_image() {
    let mut rng = Rng::new(1);
    for (w, h, module) in [(1500, 1100, 3), (2600, 1900, 3), (3600, 2700, 4)] {
        let mut canvas = photo(w, h, &mut rng);
        let small = qr(LINK, EcLevel::M, module, 3);
        let (x, y) = (w * 2 / 3, h / 5);
        canvas.paste(&small, x, y);
        let report = read_bytes(&canvas.jpeg(92));
        assert_eq!(texts(&report), [LINK], "{w}x{h}");
        // The position is reported in the original image's pixels.
        let (rx, ry, rw, rh) = report.codes[0].rect();
        let near = |a: u32, b: usize| (a as i64 - b as i64).abs() <= 6 * module as i64;
        assert!(near(rx, x) && near(ry, y), "{w}x{h}: at {rx},{ry}, pasted at {x},{y}");
        assert!(near(rx + rw, x + small.w) && near(ry + rh, y + small.h), "{w}x{h}");
    }
}

#[test]
fn low_contrast() {
    for (dark, light) in [(110, 140), (60, 78), (200, 214), (128, 138)] {
        let image = code().recolor([dark; 3], [light; 3]);
        let report = assert_reads(&image, &format!("grey {dark} on {light}"));
        assert!(report.codes[0].steps != [Step::Direct] || light - dark > 20);
    }
}

#[test]
fn coloured() {
    for (dark, light) in [
        ([255, 235, 0], WHITE),          // yellow on white
        ([220, 40, 40], [40, 150, 40]),  // red on green, equally bright
        ([40, 90, 255], [200, 60, 40]),  // blue on red
        ([255, 190, 200], WHITE),        // pink on white
        ([120, 120, 0], [0, 120, 240]),  // olive on blue
        ([0, 60, 120], [255, 240, 220]), // navy on cream: an easy one
    ] {
        assert_reads(&code().recolor(dark, light), &format!("{dark:?} on {light:?}"));
    }
    // Equally bright colours are grey on grey to a decoder; a channel separates them.
    let report = read(&code().recolor([220, 40, 40], [40, 150, 40]));
    assert!(
        report.findings[0].has_reason("colour_channel"),
        "{:?}",
        report.codes[0].steps
    );
}

#[test]
fn logo_in_the_centre() {
    for (level, fraction) in [
        (EcLevel::H, 0.24),
        (EcLevel::H, 0.18),
        (EcLevel::Q, 0.18),
        (EcLevel::M, 0.12),
    ] {
        let image = qr(LINK, level, 5, 4).logo(fraction, [230, 30, 60]);
        assert_reads(&image, &format!("logo over {fraction} of {level:?}"));
    }
}

#[test]
fn rotated_and_skewed() {
    for degrees in [90.0, 180.0, 270.0, 3.0, 8.0, 15.0, 30.0, 45.0, 77.0] {
        assert_reads(&code().rotate(degrees, WHITE), &format!("turned {degrees} degrees"));
    }
    for slope in [0.1, -0.2, 0.3] {
        assert_reads(&code().shear(slope, WHITE), &format!("leaning {slope}"));
    }
    let mut rng = Rng::new(2);
    let mut canvas = photo(500, 500, &mut rng);
    canvas.paste(&code().shear(0.2, WHITE).rotate(12.0, WHITE), 120, 110);
    assert_reads(&canvas, "leaning and turned on a photo");
}

#[test]
fn blurred() {
    for (module, radius) in [(4, 1), (6, 2), (8, 3), (8, 2)] {
        let image = qr(LINK, EcLevel::M, module, 4).blur(radius);
        assert_reads(&image, &format!("{module} px modules, blur {radius}"));
    }
}

#[test]
fn jpeg_at_low_quality() {
    let mut rng = Rng::new(3);
    for (module, quality) in [(3, 10), (4, 5), (2, 20), (3, 3)] {
        let mut canvas = photo(420, 360, &mut rng);
        canvas.paste(&qr(LINK, EcLevel::M, module, 4), 90, 70);
        let report = read_bytes(&canvas.jpeg(quality));
        assert_eq!(texts(&report), [LINK], "{module} px modules at quality {quality}");
    }
}

#[test]
fn too_little_quiet_zone() {
    // Cut at the code's edge.
    let bare = qr(LINK, EcLevel::M, 4, 0);
    assert_reads(&bare, "no margin at all");
    assert_reads(&qr(LINK, EcLevel::M, 4, 1), "one module of margin");

    // Directly on something dark.
    let mut dark = Rgb::filled(bare.w + 100, bare.h + 60, [25, 25, 30]);
    dark.paste(&bare, 60, 20);
    let report = assert_reads(&dark, "no margin, on a dark banner");
    let steps = &report.codes[0].steps;
    assert!(steps.contains(&Step::QuietZoneAdded), "{steps:?}");
    assert!(report.findings[0].has_reason("quiet_zone_added") && report.findings[0].has_reason("cropped_region"));
    let (x, y, w, h) = report.codes[0].rect();
    assert!(x.abs_diff(60) <= 12 && y.abs_diff(20) <= 12, "at {x},{y}");
    assert!(
        w.abs_diff(bare.w as u32) <= 24 && h.abs_diff(bare.h as u32) <= 24,
        "{w} by {h}"
    );

    // A light code with no margin on a light page.
    let mut light = Rgb::filled(bare.w + 100, bare.h + 60, [240, 240, 235]);
    light.paste(&bare.invert(), 30, 30);
    assert_reads(&light, "inverted, no margin, on a light page");
}

#[test]
fn tiny_modules() {
    let big = qr(LINK, EcLevel::M, 6, 4);
    for shrink in [3.0, 3.6, 4.2] {
        let side = (big.w as f32 / shrink) as usize;
        assert_reads(&big.resize(side, side), &format!("modules of {:.1} px", 6.0 / shrink));
    }
}

#[test]
fn several_codes_in_one_image() {
    let payloads = [
        "https://example.com/a",
        "tel:+15550100",
        "WIFI:T:WPA;S:Net;P:pw;;",
        "plain words",
    ];
    let mut rng = Rng::new(4);
    for count in 2..=4 {
        let mut canvas = if count == 3 {
            photo(800, 640, &mut rng)
        } else {
            Rgb::filled(800, 640, [246, 246, 240])
        };
        for (k, payload) in payloads.iter().take(count).enumerate() {
            let mut one = qr(payload, EcLevel::M, 3 + k % 2, 3);
            if k == 1 {
                one = one.invert();
            }
            if k == 2 {
                one = one.rotate(20.0, WHITE);
            }
            canvas.paste(&one, [20, 430, 40, 440][k], [20, 30, 330, 340][k]);
        }
        let report = read(&canvas);
        let mut expected = payloads[..count].to_vec();
        expected.sort_unstable();
        assert_eq!(texts(&report), expected, "{count} codes");
        assert_eq!(report.findings.len(), count);
    }
}

#[test]
fn the_same_code_twice_is_two_codes() {
    let one = qr(LINK, EcLevel::M, 3, 4);
    let mut canvas = Rgb::filled(one.w * 2 + 60, one.h + 40, WHITE);
    canvas.paste(&one, 10, 20);
    canvas.paste(&one, one.w + 40, 20);
    let report = read(&canvas);
    assert_eq!(texts(&report), [LINK, LINK]);
    let (left, right) = (report.codes[0].rect(), report.codes[1].rect());
    assert!(left.0.abs_diff(right.0) > one.w as u32 / 2);

    // One code found by many passes stays one code.
    assert_eq!(read(&one).codes.len(), 1);
}

#[test]
fn max_codes_stops_early() {
    let mut canvas = Rgb::filled(700, 300, WHITE);
    canvas.paste(&qr("first", EcLevel::M, 4, 4), 10, 10);
    canvas.paste(&qr("second", EcLevel::M, 4, 4), 360, 10);
    let options = Options::new().max_codes(1).time_budget(Duration::from_secs(10));
    let report = scan_with(&canvas.png(), &options).unwrap();
    assert_eq!(report.codes.len(), 1);
    assert_eq!(report.passes, 1);
    assert!(!report.timed_out);
}

#[test]
fn payload_that_is_not_utf8() {
    let payload = b"\xFF\xFE binary \x00\x01\x02 payload \xC3";
    let report = read(&qr_bytes(payload, EcLevel::M, 4, 4));
    assert_eq!(report.codes.len(), 1);
    let code = &report.codes[0];
    assert_eq!(code.payload, payload);
    assert!(code.is_lossy());
    assert_eq!(code.text, String::from_utf8_lossy(payload));
    let finding = &report.findings[0];
    assert_eq!(finding.confidence, Confidence::Medium);
    assert!(finding.has_reason("lossy_text"));
    assert_eq!(finding.label, "text");
}

#[test]
fn text_in_other_scripts() {
    for payload in [
        "Привет, напиши мне: @user_8842",
        "加我微信 abc12345",
        "https://пример.рф/вход",
        "🙂 emoji",
    ] {
        let report = read(&qr(payload, EcLevel::M, 4, 4));
        assert_eq!(texts(&report), [payload]);
        assert!(!report.codes[0].is_lossy());
        assert_eq!(report.findings[0].confidence, Confidence::High);
    }
}

#[test]
fn every_version_size() {
    // From the smallest code to a dense one.
    for length in [1, 20, 60, 150, 400, 900] {
        let payload: String = (0..length).map(|i| (b'a' + (i % 26) as u8) as char).collect();
        let report = read(&qr(&payload, EcLevel::L, 3, 4));
        assert_eq!(texts(&report), [payload.as_str()], "{length} characters");
    }
}

#[test]
fn transparent_png() {
    // A black code and a white code, each on a fully transparent background
    // whose hidden colour is the code's own.
    for ink in [0u8, 255] {
        let art = code();
        let mut rgba = Vec::new();
        for p in &art.px {
            let dark = *p == BLACK;
            rgba.extend_from_slice(&[ink, ink, ink, if dark { 255 } else { 0 }]);
        }
        let buffer = image::RgbaImage::from_raw(art.w as u32, art.h as u32, rgba).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        buffer.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let report = read_bytes(&png.into_inner());
        assert_eq!(texts(&report), [LINK], "ink {ink}");
    }
}

#[test]
fn animated_gif_first_frame_only() {
    let frame = |payload: &str| {
        let art = qr(payload, EcLevel::M, 4, 4);
        let rgba: Vec<u8> = art.px.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
        image::Frame::new(image::RgbaImage::from_raw(art.w as u32, art.h as u32, rgba).unwrap())
    };
    let mut gif = Vec::new();
    image::codecs::gif::GifEncoder::new(&mut gif)
        .encode_frames([frame("first frame"), frame("later frame")])
        .unwrap();
    assert_eq!(texts(&read_bytes(&gif)), ["first frame"]);
}

#[test]
fn sixteen_bit_and_grey_files() {
    let art = code();
    let grey = image::GrayImage::from_raw(art.w as u32, art.h as u32, art.luma()).unwrap();
    let deep = image::DynamicImage::ImageLuma8(grey.clone()).into_rgb16();
    for (what, picture) in [
        ("grey", image::DynamicImage::ImageLuma8(grey)),
        ("16-bit", image::DynamicImage::ImageRgb16(deep)),
    ] {
        let mut png = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
        assert_eq!(texts(&read_bytes(&png.into_inner())), [LINK], "{what}");
    }
}

#[test]
fn larger_than_max_side_is_searched_smaller() {
    let big = qr(LINK, EcLevel::M, 24, 4);
    assert!(big.w > 800);
    let options = Options::new().max_side(400).time_budget(Duration::from_secs(10));
    let report = scan_with(&big.png(), &options).unwrap();
    assert_eq!(texts(&report), [LINK]);
    assert_eq!(report.codes[0].steps, [Step::Downscaled]);
    assert!(report.findings[0].has_reason("downscaled"));
    // The corners are in the original image's pixels.
    let (x, y, w, h) = report.codes[0].rect();
    let code_side = big.w as u32 - 2 * 4 * 24;
    assert!(x.abs_diff(96) <= 30 && y.abs_diff(96) <= 30, "at {x},{y}");
    assert!(w.abs_diff(code_side) <= 60 && h.abs_diff(code_side) <= 60, "{w} by {h}");
}

#[test]
fn luma_gives_the_same_as_a_grey_file() {
    let mut rng = Rng::new(5);
    let mut canvas = photo(640, 480, &mut rng);
    canvas.paste(&code().invert(), 200, 150);
    let luma = canvas.luma();
    let grey = Rgb {
        w: canvas.w,
        h: canvas.h,
        px: luma.iter().map(|&v| [v; 3]).collect(),
    };
    let options = Options::new().time_budget(Duration::from_secs(10));
    let from_luma = scan_luma(640, 480, &luma, &options).unwrap();
    let from_file = scan_with(&grey.png(), &options).unwrap();
    assert_eq!(texts(&from_luma), [LINK]);
    assert_eq!(from_luma.codes, from_file.codes);
    assert_eq!(from_luma.findings, from_file.findings);
}

#[test]
fn images_without_a_code() {
    let mut rng = Rng::new(6);
    for image in [
        Rgb::filled(300, 200, WHITE),
        Rgb::filled(300, 200, BLACK),
        Rgb::filled(1, 1, [9, 9, 9]),
        Rgb::filled(2000, 3, [200, 0, 0]),
        photo(700, 500, &mut rng),
        Rgb::filled(400, 400, [128, 128, 128]).noise(120.0, &mut rng),
    ] {
        let report = read(&image);
        assert!(
            report.codes.is_empty() && report.findings.is_empty(),
            "{}x{}",
            image.w,
            image.h
        );
        assert!(report.passes >= 1);
        assert!(!report.timed_out);
    }
}

#[cfg(feature = "serde")]
#[test]
fn report_as_json() {
    let report = read(&code().invert());
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["findings"][0]["kind"], "qr_code");
    assert_eq!(json["findings"][0]["label"], "link");
    assert_eq!(json["findings"][0]["confidence"], "high");
    assert_eq!(json["findings"][0]["reasons"][0]["code"], "inverted");
    assert_eq!(json["codes"][0]["steps"][0], "inverted");
    assert_eq!(json["codes"][0]["text"], LINK);
    assert_eq!(json["timed_out"], false);
    let back: Report = serde_json::from_value(json).unwrap();
    assert_eq!(back, report);
}
