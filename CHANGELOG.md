# Changelog

All notable changes to this crate are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-11

### Added

- First release.
- `scan(bytes)` and `scan_with(bytes, &Options)`: the QR codes in a PNG,
  JPEG, WebP or GIF file (behind the default `image` feature).
- `scan_luma(width, height, luma, &Options)`: the same for an image the
  caller has already decoded, with no image-format dependency.
- `Report` with one `targa_finding::Finding` per code (kind `QrCode`; label
  `link`, `email`, `phone`, `wifi`, `contact_card` or `text`; the payload as
  value; one reason per preparation step) and the richer `QrCode` (payload
  bytes, text, corners in the original image, steps).
- Image preparation: an ordered, bounded list of passes (inversion, colour
  channels, contrast stretch, added quiet zone, thresholds, sharpening,
  scaling, windows of the image) with codes found by several passes reported
  once.
- Safety limits: a time budget per call (250 ms by default) checked between
  passes and between the decoder's candidates; limits on file size and on
  pixel count, read from the file's header before decoding; the longest side
  searched whole; no panics on any input, with the decoder and the image
  readers isolated by `catch_unwind`.
- Fuzz targets for both entry points, and tests with truncated, corrupted and
  adversarial images.
- `serde` feature: `Serialize` and `Deserialize` on the result types.

[Unreleased]: https://github.com/targaxyz/targa-qr-rs/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/targaxyz/targa-qr-rs/releases/tag/v0.1.0
