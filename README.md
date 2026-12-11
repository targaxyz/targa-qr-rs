# targa-qr

[![CI](https://github.com/targaxyz/targa-qr-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/targaxyz/targa-qr-rs/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/targa-qr.svg)](https://crates.io/crates/targa-qr)
[![docs.rs](https://docs.rs/targa-qr/badge.svg)](https://docs.rs/targa-qr)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Read the QR codes in avatars and posted images, so a platform can check the links and contact details they carry, in Rust.

Scammers put a link, a phone number or a messenger handle in a QR code
because a text filter never sees it. This crate finds the codes in an
uploaded image and returns what each one says, labelled as a link, an e-mail
address, a phone number, Wi-Fi settings, a contact card or plain text. It is
for chat apps, dating apps, job boards, marketplaces and any other place
where people upload pictures.

It does not contain a new decoder. It decodes with
[rxing](https://crates.io/crates/rxing) and adds the two things a server
needs around a decoder: **image preparation**, so more real-world codes are
read, and **safety limits**, so a crafted image cannot stall or crash the
server.

## Install

```sh
cargo add targa-qr
```

Rust 1.85.1 or later. No `unsafe` in this crate.

## Example

```rust,no_run
let bytes = std::fs::read("avatar.png")?; // PNG, JPEG, WebP or GIF

let report = targa_qr::scan(&bytes)?;
for finding in &report.findings {
    // link: https://t.me/+AbCdEf  [inverted]
    let steps: Vec<&str> = finding.reasons.iter().map(|r| r.code.as_str()).collect();
    println!("{}: {}  {:?}", finding.label, finding.value, steps);
}
if report.timed_out {
    // The time budget ran out; what was found so far is in the report.
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

Each result is a [`Finding`](https://github.com/targaxyz/targa-rs), the
result type shared by the Targa tools, re-exported here:

| Field | Value |
|---|---|
| `kind` | `Kind::QrCode` |
| `label` | What the payload is: see the table below |
| `value` | The decoded payload as text |
| `span`, `field` | `None`: a code has no position in a text. Its position in the image is in `QrCode::bounds`. Set `field` yourself (`avatar`, `attachment`) if you scan several images |
| `confidence` | `High`: a payload is returned only when the code's error correction checks out. `Medium` when the payload is not valid UTF-8 and the text is therefore not exact |
| `reasons` | Which preparation was needed, as stable codes: `decoded_directly`, `inverted`, `colour_channel`, `contrast_stretched`, `thresholded`, `sharpened`, `upscaled`, `downscaled`, `quiet_zone_added`, `cropped_region`; and `lossy_text` |

| Label | Payload |
|---|---|
| `link` | `http://`, `https://` and any other `scheme://`; `bitcoin:`, `tg:`, `geo:` and similar; `www.example.com`; `t.me/abc` |
| `email` | `mailto:`, `MATMSG:`, `SMTP:`, or a bare address |
| `phone` | `tel:`, `sms:`, `smsto:`, `mms:`, `mmsto:` |
| `wifi` | `WIFI:` network settings |
| `contact_card` | vCard, `MECARD:`, `BIZCARD:` |
| `text` | Anything else, including a sentence with a link inside it |

`report.codes` holds the same codes with more detail: the payload bytes, the
four corners in the original image and the preparation steps.

```rust
use targa_qr::{scan_luma, Options, Step};

// One grey byte per pixel: use this when you have decoded the image yourself.
# let art = qrcode::QrCode::new("tel:+15550100").unwrap().render::<char>().module_dimensions(4, 4).build();
# let width = art.lines().next().unwrap().chars().count() as u32;
# let luma: Vec<u8> = art.lines().flat_map(|l| l.chars().map(|c| if c == ' ' { 255 } else { 0 })).collect();
# let height = luma.len() as u32 / width;
let report = scan_luma(width, height, &luma, &Options::default())?;

let code = &report.codes[0];
assert_eq!(code.payload, b"tel:+15550100");
assert_eq!(code.label(), "phone");
assert_eq!(code.steps, [Step::Direct]);
let (x, y, w, h) = code.rect(); // where it is, in pixels
assert!(x + w <= width && y + h <= height);
assert_eq!(report.findings[0], code.finding());
# Ok::<(), targa_qr::Error>(())
```

## What it handles

A decoder called once reads a clean, dark-on-light code with a white margin.
Images people upload are often not like that, so `scan` tries an ordered list
of preparations and gives each result to the decoder:

1. the image as it is;
2. light and dark swapped, for light codes on a dark background;
3. the red, green and blue channels on their own, for coloured codes whose
   two colours are equally bright;
4. contrast stretched, for faint codes;
5. a light margin added, and the light area cut out and given a margin, for
   codes with no quiet zone;
6. black and white by one threshold (Otsu) and by a local one;
7. enlarged two to four times, for codes with modules under two pixels;
   halved; sharpened;
8. combinations of the above;
9. windows of the image, enlarged, for a small code in a large picture.

A large image is searched as a smaller copy first, then at full size and in
windows. A code read by several passes is reported once, with the steps of
the first pass that read it. Several codes in one image are all reported.

Measured on 144 generated images, twelve in each of twelve kinds of
difficulty, against one call of each decoder on the same image turned grey
(`cargo test --release --test hard_set -- --nocapture` prints this table;
the images are made by `tests/common/mod.rs`):

| Images | Count | rqrr, one call | rxing, one call | targa-qr, 250 ms budget | targa-qr, no time limit |
|---|---|---|---|---|---|
| Inverted (light on dark) | 12 | 0 | 0 | 12 | 12 |
| Small code in a large photo | 12 | 8 | 9 | 9 | 9 |
| Tiny modules (image shrunk) | 12 | 0 | 8 | 12 | 12 |
| Low contrast | 12 | 2 | 0 | 12 | 12 |
| Coloured | 12 | 5 | 1 | 12 | 12 |
| Logo in the centre | 12 | 11 | 12 | 12 | 12 |
| Rotated and skewed | 12 | 11 | 12 | 12 | 12 |
| Blurred | 12 | 8 | 8 | 9 | 9 |
| Low-quality JPEG | 12 | 7 | 11 | 11 | 11 |
| No quiet zone | 12 | 6 | 9 | 12 | 12 |
| Two to four codes | 12 | 2 | 8 | 12 | 12 |
| Two difficulties at once | 12 | 0 | 2 | 12 | 12 |
| **All** | **144** | **60** | **80** | **137** | **137** |

An image counts as read when every code in it is read. rqrr 0.11.0, rxing
0.9.4 through its helper for several codes, on an Apple-silicon laptop. With
the default budget a call took 66 ms on average and 340 ms at most (the
largest photos are 12-megapixel JPEGs, and reading the file is part of the
call); the "250 ms" column can drop by an image or two on a slower or busier
machine.

These are generated images, built to be hard, not a sample of real uploads:
the table shows where preparation helps, not how many real codes any of the
three reads. The misses are in "Limits" below. With rxing's `AlsoInverted`
hint a plain call reads inverted codes too.

## Safety limits

The crate is meant to run on uploads from strangers.

- **Time budget.** Every call has one (`Options::time_budget`, 250 ms by
  default). It is checked between passes and between the candidate codes
  inside a pass. When it runs out the call returns what it has found and
  sets `Report::timed_out`. It is not a hard real-time limit: a call
  can run past it by one preparation step, tens of milliseconds at most in
  the tests, which include 12 megapixels of noise and sheets of finder
  patterns.
- **File size.** Files over `Options::max_encoded_bytes` (16 MiB) are
  refused before they are looked at.
- **Pixel count.** The size is read from the file's header. Images over
  `Options::max_pixels` (25 million) are refused before anything is decoded
  or allocated, which is what stops a decompression bomb: a few kilobytes
  that unpack to gigabytes. Decoding then runs under the `image` crate's
  memory limit, so a file that lies in its header fails with an error.
- **Longest side.** An image over `Options::max_side` (1280 pixels) is
  searched as a smaller copy, at full size where that is under 4.5
  megapixels, and in full-size windows; or refused, with
  `Oversize::Reject`. No prepared image is over 4.5 megapixels.
- **Number of codes.** At most `Options::max_codes` (16) are returned.
- **Formats.** Only the PNG, JPEG, WebP and GIF readers are compiled in.
- **No panics.** `#![forbid(unsafe_code)]`; the decoder and the image readers
  run inside `catch_unwind`, so a panic in either becomes "no code" or an
  error. Tests feed truncated, corrupted and random files, and two fuzz
  targets cover both entry points.

What the limits do not cover: `catch_unwind` needs the default
`panic = "unwind"` (with `panic = "abort"` a panic in a dependency still ends
the process), and a caught panic still prints its message through the panic
hook. The budget bounds the search, not the reading of the file: decoding a
25-megapixel JPEG takes its time before the first pass, and the budget is
then already spent. Lower `max_pixels` if that matters. Memory use peaks at
up to eight bytes per pixel while a file with transparency is read (200 MB
at the default pixel limit), about five for other colour files, plus the
readers' own needs: lower `max_pixels` to cap it.

## Options

`Options::default()` suits a server that scans uploads. Set fields directly
or chain the setters.

| Option | Default | What it does |
|---|---|---|
| `time_budget` | 250 ms | How long a call may search. The first pass always runs. |
| `max_encoded_bytes` | 16 MiB | Largest file accepted. |
| `max_pixels` | 25,000,000 | Largest image accepted, width times height. An image with 16 bits per channel counts up to double. |
| `max_side` | 1280 | Longest side searched whole. |
| `oversize` | `Oversize::Downscale` | What to do over `max_side`: search a smaller copy and windows, or `Oversize::Reject`. |
| `max_codes` | 16 | Stop after this many codes. Use 1 to stop at the first. |

```rust
use std::time::Duration;
use targa_qr::{scan_luma, Error, Options, Oversize};

// An avatar check: quick, one code is enough, and nothing large.
let options = Options::new()
    .time_budget(Duration::from_millis(60))
    .max_codes(1)
    .max_pixels(4_000_000)
    .oversize(Oversize::Reject);

let report = scan_luma(640, 480, &[255; 640 * 480], &options)?;
assert!(report.findings.is_empty()); // no code is not an error

let too_big = scan_luma(2000, 100, &[255; 200_000], &options);
assert_eq!(too_big, Err(Error::SideTooLong { width: 2000, height: 100, max: 1280 }));
# Ok::<(), Error>(())
```

Errors are for images that were not scanned: `EncodedTooLarge`,
`TooManyPixels`, `SideTooLong`, `UnsupportedFormat`, `Undecodable` and, for
`scan_luma`, `BadDimensions`.

| Feature | Default | What it adds |
|---|---|---|
| `image` | on | `scan` and `scan_with`, which read image files. Without it the crate has no image-format dependency and offers `scan_luma`. |
| `serde` | off | `Serialize` and `Deserialize` on `Report`, `QrCode`, `Step`, `Oversize` and the finding types. |

## Limits

- It reads QR codes (versions 1 to 40) and nothing else: no Micro QR, no
  rMQR, no Data Matrix, Aztec, PDF417 or 1D barcodes, although rxing can
  read those.
- It reads; it does not judge. Whether a link or a number is allowed is your
  decision. A `text` payload can still hold a link or a handle inside a
  sentence: give it to your text checks.
- A code blurred until neighbouring modules run together is not read, nor
  one whose modules are much under one and a half pixels. In the table
  above, the seven misses are three codes blurred with a radius close to
  their module size, three small blurred codes in large photos and one
  blurred two-pixel code in a JPEG of quality 7.
- A code with no margin is read when the image is cut at its edge or when it
  sits on a plain dark or light area. On a busy background with no margin
  at all it is often missed.
- Curved, crumpled or steeply tilted codes, and artistic codes with round or
  merged modules, are left to the decoder: no pass is aimed at them and none
  were measured.
- Only the first frame of an animated GIF is scanned (animated WebP was not
  tested). Other formats
  (HEIC, AVIF, BMP, TIFF) are refused: decode them yourself and call
  `scan_luma`.
- `scan_luma` has no colour, so it cannot separate two colours that are
  equally bright; `scan` can.
- The text of a payload that is not UTF-8 (Latin-1, Shift-JIS, binary) is
  lossy, with the reason `lossy_text`; the exact bytes are in
  `QrCode::payload`. Codes split with Structured Append are returned one by
  one, not joined.
- An image without a code costs the whole pass list or the budget, whichever
  ends first. If most of your images have no code and time matters, lower
  `time_budget`: the passes run in order of how often they help.
- Corner positions are approximate after a pass that resizes the image.

## Compared with rqrr and rxing

Both were evaluated as the decoder for this crate, at their current versions,
on the images above.

| | [rqrr](https://crates.io/crates/rqrr) 0.11.0 | [rxing](https://crates.io/crates/rxing) 0.9.4 |
|---|---|---|
| What it is | A Rust port of the quirc decoder | A Rust port of ZXing, with the QR reader of zxing-cpp |
| Licence | (MIT OR Apache-2.0) AND ISC | Apache-2.0 |
| Minimum Rust | 1.85.1 | 1.85 |
| Crates it brings (QR only, no image formats) | 10 | 26 |
| Hard images read by one call | 60 of 144 | 80 of 144 |
| Several codes in one image | yes | yes, with its multi-code helper |
| Inverted codes | no | with the `AlsoInverted` hint |
| Other barcode types | no | many |
| Time limit, size limits | none | none |

This crate uses rxing: it read more of the hard images and was the faster of
the two on them. rqrr is much smaller and would be the choice where only
clean codes matter and every dependency counts.

What using either directly leaves to you, and this crate does:

- **Preparation.** The passes above: 137 of the 144 images against
  80 and 60.
- **A time limit.** Neither decoder has one, and both slow down sharply on
  an image covered with finder patterns (the squares in a code's corners),
  because every group of three is a candidate code. One call on a 720-pixel
  sheet of 1,600 finder patterns took rqrr 21 seconds and rxing 3.4 seconds
  here; on a 540-pixel sheet of 900, 8.8 and 3.0 seconds
  (`cargo test --release --test hard_set -- --ignored --nocapture`, on a
  busy laptop, so rough figures). `scan` returned at its 250 ms budget on
  the same sheets: it runs rxing's candidate loop itself, checks the clock
  inside it, and does not search an image that is mostly finder patterns.
- **Limits before decoding** the file, a panic boundary, and one result type
  with labels.

What you give up: the other barcode types, the decoders' own options, and a
dependency-free build (rqrr alone is far lighter). rxing is pinned to an
exact version, because this crate calls its QR detector functions directly;
each upgrade is fuzzed before release.

No comparison of speed on ordinary images is made here beyond the table
above: none was measured.

## Dependencies

- [`rxing`](https://crates.io/crates/rxing) (Apache-2.0): the decoder, with
  only its QR code support compiled in.
- [`image`](https://crates.io/crates/image) (MIT OR Apache-2.0), behind the
  default `image` feature: reads PNG, JPEG, WebP and GIF, with its limits
  API. Default features off; only those four formats are on.
- [`targa-finding`](https://github.com/targaxyz/targa-rs) (MIT): the result
  type. No dependencies of its own.
- [`serde`](https://crates.io/crates/serde), optional, behind the `serde`
  feature.

The image preparation (scaling, thresholds, blur, channels) is written here
on plain byte buffers and needs no imaging library. The default build
has 49 crates besides this one (52 with `serde`); without the `image`
feature, 28, all but one of them rxing and what it needs.
The tests also use `qrcode` to make the images, `rqrr` for the comparison and
`serde_json`.

Minimum supported Rust version: 1.85.1 (rxing needs 1.85; the tests also
build rqrr, which needs 1.85.1). `Cargo.lock` is committed and holds versions
that build on it.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
cargo test --release --test hard_set -- --nocapture       # the table above
cargo test --test limits -- --ignored write_fuzz_seeds    # starting inputs for the fuzzers
cargo +nightly fuzz run scan -- -max_total_time=60        # needs cargo-fuzz
cargo +nightly fuzz run scan_luma -- -max_total_time=60
```

## Licence

MIT, see [LICENSE](LICENSE). The decoder, rxing, is under the Apache License 2.0.

Built and used by [Targa](https://targa.dev)
