//! The measurement behind the table in the README: a fixed set of generated
//! hard images, read once by a plain decoder call and once by this crate.
//!
//!     cargo test --release --test hard_set -- --nocapture
#![cfg(feature = "image")]

mod common;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use targa_qr::{scan_with, Options};

/// One plain call of rqrr on the grey image, as its README shows.
fn plain_rqrr(width: usize, height: usize, luma: &[u8]) -> Vec<String> {
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| luma[y * width + x]);
    let mut texts = Vec::new();
    for grid in prepared.detect_grids() {
        let mut payload = Vec::new();
        if grid.decode_to(&mut payload).is_ok() {
            texts.push(String::from_utf8_lossy(&payload).into_owned());
        }
    }
    texts
}

/// One plain call of rxing's helper for several codes in a grey image.
fn plain_rxing(width: usize, height: usize, luma: &[u8]) -> Vec<String> {
    let mut hints = rxing::DecodeHints {
        PossibleFormats: Some([rxing::BarcodeFormat::QR_CODE].into_iter().collect()),
        ..Default::default()
    };
    rxing::helpers::detect_multiple_in_luma_with_hints(luma.to_vec(), width as u32, height as u32, &mut hints)
        .map(|results| results.iter().map(|r| r.getText().to_string()).collect())
        .unwrap_or_default()
}

#[derive(Default)]
struct Row {
    images: usize,
    rqrr: usize,
    rxing: usize,
    ours: usize,
    ours_default: usize,
}

#[test]
fn hard_set_table() {
    let cases = common::hard_set();
    assert!(cases.len() >= 100);
    let patient = Options::new().time_budget(Duration::from_secs(3));
    let mut rows: BTreeMap<&str, Row> = BTreeMap::new();
    let mut order = Vec::new();
    let mut missed = Vec::new();
    let mut slowest = Duration::ZERO;
    let mut total = Duration::ZERO;

    for case in &cases {
        if !order.contains(&case.family) {
            order.push(case.family);
        }
        let row = rows.entry(case.family).or_default();
        row.images += 1;
        let all = |texts: &[String]| case.expect.iter().all(|e| texts.contains(e));

        // The plain calls get what a caller would give them: the file,
        // decoded and turned grey.
        let decoded = image::load_from_memory(&case.bytes).unwrap().to_luma8();
        let (w, h) = (decoded.width() as usize, decoded.height() as usize);
        row.rqrr += all(&plain_rqrr(w, h, decoded.as_raw())) as usize;
        row.rxing += all(&plain_rxing(w, h, decoded.as_raw())) as usize;

        let texts = |report: &targa_qr::Report| report.codes.iter().map(|c| c.text.clone()).collect::<Vec<_>>();
        let report = scan_with(&case.bytes, &patient).unwrap();
        // Nothing is ever read that is not there.
        for text in texts(&report) {
            assert!(case.expect.contains(&text), "{}: read {text:?}", case.name);
        }
        if all(&texts(&report)) {
            row.ours += 1;
        } else {
            missed.push(case.name.as_str());
        }

        let start = Instant::now();
        let report = scan_with(&case.bytes, &Options::default()).unwrap();
        let took = start.elapsed();
        slowest = slowest.max(took);
        total += took;
        row.ours_default += all(&texts(&report)) as usize;
        if std::env::var_os("TARGA_QR_VERBOSE").is_some() {
            let steps: Vec<String> = report.codes.iter().map(|c| format!("{:?}", c.steps)).collect();
            println!(
                "{:18} {:4} ms, {:3} passes  {}",
                case.name,
                took.as_millis(),
                report.passes,
                steps.join(" ")
            );
        }
    }

    println!("| Images | Count | rqrr, one call | rxing, one call | targa-qr, 250 ms | targa-qr, no time limit |");
    println!("|---|---|---|---|---|---|");
    let mut sum = Row::default();
    for family in order {
        let row = &rows[family];
        println!(
            "| {family} | {} | {} | {} | {} | {} |",
            row.images, row.rqrr, row.rxing, row.ours_default, row.ours
        );
        sum.images += row.images;
        sum.rqrr += row.rqrr;
        sum.rxing += row.rxing;
        sum.ours += row.ours;
        sum.ours_default += row.ours_default;
    }
    println!(
        "| all | {} | {} | {} | {} | {} |",
        sum.images, sum.rqrr, sum.rxing, sum.ours_default, sum.ours
    );
    println!("missed without a time limit: {missed:?}");
    // The README's table: a change that reads fewer of these is a regression.
    assert!(sum.ours >= 137, "read {} of {}", sum.ours, sum.images);
    assert!(sum.ours > sum.rxing && sum.ours > sum.rqrr);
    println!(
        "default budget: {:.0} ms a call on average, {} ms the slowest",
        total.as_secs_f64() * 1000.0 / cases.len() as f64,
        slowest.as_millis()
    );
}

/// How long one plain call of each decoder takes on a sheet covered with
/// finder patterns, against this crate with its default budget. Slow by
/// design, so it runs only when asked:
///
///     cargo test --release --test hard_set -- --ignored --nocapture
#[test]
#[ignore = "takes about half a minute"]
fn decoders_on_a_sheet_of_finder_patterns() {
    for (side, module) in [(360usize, 2usize), (540, 2), (720, 2)] {
        let cell = 9 * module;
        let mut luma = vec![255u8; side * side];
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
        let patterns = (side / cell).pow(2);
        let time = |call: &dyn Fn()| {
            let start = Instant::now();
            call();
            start.elapsed().as_secs_f64()
        };
        let rqrr = time(&|| drop(plain_rqrr(side, side, &luma)));
        let rxing = time(&|| drop(plain_rxing(side, side, &luma)));
        let ours = time(&|| {
            let report = targa_qr::scan_luma(side as u32, side as u32, &luma, &Options::default()).unwrap();
            assert!(report.timed_out && report.codes.is_empty());
        });
        println!("| {side} x {side}, {patterns} finder patterns | {rqrr:.2} s | {rxing:.2} s | {ours:.2} s |");
    }
}
