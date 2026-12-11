//! The file entry point on arbitrary bytes: no panic, no hang, and the
//! promises that hold for any input.
//!
//!     cargo +nightly fuzz run scan -- -max_total_time=60

#![no_main]

use libfuzzer_sys::fuzz_target;
use std::time::{Duration, Instant};
use targa_qr::{scan_with, Error, Kind, Options};

fuzz_target!(|bytes: &[u8]| {
    // Small limits keep each run short; the code paths are the same.
    let options = Options::new()
        .time_budget(Duration::from_millis(20))
        .max_pixels(1 << 20)
        .max_side(256);
    let start = Instant::now();
    match scan_with(bytes, &options) {
        Ok(report) => {
            assert_eq!(report.findings.len(), report.codes.len());
            assert!(report.codes.len() <= options.max_codes);
            for (finding, code) in report.findings.iter().zip(&report.codes) {
                assert_eq!(finding.kind, Kind::QrCode);
                assert_eq!(finding.value, code.text);
                assert!(!code.payload.is_empty() && !code.steps.is_empty());
                assert!(finding.span.is_none());
            }
        }
        Err(Error::TooManyPixels { width, height, max }) => {
            assert!(width as u64 * height as u64 > max || max == options.max_pixels);
        }
        Err(_) => {}
    }
    // Far over the budget means a pass that does not end.
    assert!(start.elapsed() < Duration::from_secs(5), "took {:?}", start.elapsed());
});
