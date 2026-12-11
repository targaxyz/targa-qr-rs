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
    println!(
        "default budget: {:.0} ms a call on average, {} ms the slowest",
        total.as_secs_f64() * 1000.0 / cases.len() as f64,
        slowest.as_millis()
    );
}
