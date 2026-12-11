//! The grey-image entry point on arbitrary pixels, which go straight to the
//! preparation passes and the decoder: no panic, no hang.
//!
//!     cargo +nightly fuzz run scan_luma -- -max_total_time=60

#![no_main]

use libfuzzer_sys::fuzz_target;
use std::time::{Duration, Instant};
use targa_qr::{scan_luma, Options, Oversize};

fuzz_target!(|input: (u8, u8, bool, &[u8])| {
    let (width, max_side, reject, pixels) = input;
    let width = width as u32 + 1;
    let height = pixels.len() as u32 / width;
    let luma = &pixels[..(width * height) as usize];
    let options = Options::new()
        .time_budget(Duration::from_millis(20))
        .max_side(max_side as u32)
        .oversize(if reject { Oversize::Reject } else { Oversize::Downscale });
    let start = Instant::now();
    if let Ok(report) = scan_luma(width, height, luma, &options) {
        assert_eq!(report.findings.len(), report.codes.len());
        for code in &report.codes {
            for (x, y) in code.bounds {
                assert!(x < width && y < height);
            }
            assert!(!code.steps.is_empty());
        }
    } else {
        assert!(height == 0 || (reject && width.max(height) > max_side as u32));
    }
    assert!(start.elapsed() < Duration::from_secs(5), "took {:?}", start.elapsed());
});
