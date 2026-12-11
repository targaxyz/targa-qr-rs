//! Read the QR codes in avatars and posted images, so a platform can check
//! what they carry.
//!
//! Scammers put links and contact details in QR codes because a text filter
//! never sees them. This crate finds the codes in an image and returns each
//! payload as a [`Finding`], labelled `link`, `email`, `phone`, `wifi`,
//! `contact_card` or `text`. It decodes with an existing decoder and adds two
//! things around it:
//!
//! - **Image preparation.** A bounded, ordered list of passes (colour
//!   channels, contrast stretch, thresholds, inversion, scaling, a quiet
//!   zone, windows of the image) so that small, inverted, coloured,
//!   low-contrast or tightly cropped codes are read too.
//! - **Safety limits.** A time budget per call, limits on file size and pixel
//!   count checked before anything is allocated, and no panics on any input.
//!
//! ```
//! # let art = qrcode::QrCode::new("https://example.com/join").unwrap()
//! #     .render::<char>().module_dimensions(4, 4).build();
//! # let width = art.lines().next().unwrap().chars().count() as u32;
//! # let luma: Vec<u8> = art.lines().flat_map(|l| l.chars().map(|c| if c == ' ' { 255 } else { 0 })).collect();
//! # let height = luma.len() as u32 / width;
//! use targa_qr::{scan_luma, Confidence, Kind, Options};
//!
//! // `luma` holds one grey byte per pixel; `scan` takes a PNG, JPEG, WebP or GIF file.
//! let report = scan_luma(width, height, &luma, &Options::default())?;
//!
//! let finding = &report.findings[0];
//! assert_eq!(finding.kind, Kind::QrCode);
//! assert_eq!(finding.label, "link");
//! assert_eq!(finding.value, "https://example.com/join");
//! assert_eq!(finding.confidence, Confidence::High);
//! assert!(finding.has_reason("decoded_directly"));
//! assert!(!report.timed_out);
//! # Ok::<(), targa_qr::Error>(())
//! ```
//!
//! # Labels
//!
//! | Label | Payload |
//! |---|---|
//! | `link` | `http://`, `https://` and any other `scheme://`; `bitcoin:`, `tg:`, `geo:` and similar; `www.example.com`; `t.me/abc` |
//! | `email` | `mailto:`, `MATMSG:`, `SMTP:`, or a bare address |
//! | `phone` | `tel:`, `sms:`, `smsto:`, `mms:`, `mmsto:` |
//! | `wifi` | `WIFI:` network settings |
//! | `contact_card` | vCard, `MECARD:`, `BIZCARD:` |
//! | `text` | anything else |
//!
//! # Reason codes
//!
//! Each finding says which preparation made the code readable, as stable
//! codes: `decoded_directly`, `colour_channel`, `contrast_stretched`,
//! `thresholded`, `sharpened`, `inverted`, `upscaled`, `downscaled`,
//! `quiet_zone_added`, `cropped_region` (see [`Step`]), and
//! `lossy_text` when the payload was not valid UTF-8.
//!
//! # Features
//!
//! - `image` (on by default): [`scan`] and [`scan_with`], which read PNG,
//!   JPEG, WebP and GIF files. Without it the crate has no image-format
//!   dependency and offers [`scan_luma`] only.
//! - `serde`: `Serialize` and `Deserialize` on the result types.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod classify;
mod decode;
mod gray;
#[cfg(feature = "image")]
mod load;
mod scan;

pub use targa_finding::{self, Confidence, Finding, Kind, Reason, Span};

use std::fmt;
use std::time::{Duration, Instant};

/// What to do with an image whose longest side is over [`Options::max_side`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Oversize {
    /// Search a smaller copy, then windows of the full-size image for as long
    /// as the time budget lasts.
    ///
    /// ```
    /// assert_eq!(targa_qr::Options::default().oversize, targa_qr::Oversize::Downscale);
    /// ```
    #[default]
    Downscale,
    /// Return [`Error::SideTooLong`] without searching.
    ///
    /// ```
    /// use targa_qr::{scan_luma, Error, Options, Oversize};
    ///
    /// let options = Options::new().max_side(64).oversize(Oversize::Reject);
    /// let result = scan_luma(100, 10, &[0; 1000], &options);
    /// assert!(matches!(result, Err(Error::SideTooLong { width: 100, .. })));
    /// ```
    Reject,
}

/// The limits and the time budget of a scan.
///
/// The defaults suit a server that scans uploads: 250 ms per call, files up
/// to 16 MiB and 25 megapixels. Set fields directly or chain the setters.
///
/// ```
/// use std::time::Duration;
/// use targa_qr::Options;
///
/// let options = Options::new().time_budget(Duration::from_millis(100)).max_codes(1);
/// assert_eq!(options.max_pixels, 25_000_000);
///
/// let mut same = Options::default();
/// same.time_budget = Duration::from_millis(100);
/// same.max_codes = 1;
/// assert_eq!(options, same);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Options {
    /// How long a call may search. It is checked between passes and between
    /// the candidate codes inside a pass: when it runs out, the call returns
    /// what it has with [`Report::timed_out`] set. The first pass always
    /// starts. Default 250 ms.
    pub time_budget: Duration,
    /// The largest file accepted, in bytes. Default 16 MiB.
    pub max_encoded_bytes: usize,
    /// The largest image accepted, in pixels (width times height), read from
    /// the file's header before anything is decoded. Default 25,000,000.
    pub max_pixels: u64,
    /// The longest side, in pixels, that is searched whole. A larger image is
    /// handled as [`Options::oversize`] says. Default 1280; values under 64
    /// count as 64.
    pub max_side: u32,
    /// What happens to an image over [`Options::max_side`]. Default
    /// [`Oversize::Downscale`].
    pub oversize: Oversize,
    /// Stop after this many codes. Set it to 1 to stop at the first code.
    /// Default 16.
    pub max_codes: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            time_budget: Duration::from_millis(250),
            max_encoded_bytes: 16 << 20,
            max_pixels: 25_000_000,
            max_side: 1280,
            oversize: Oversize::Downscale,
            max_codes: 16,
        }
    }
}

impl Options {
    /// The default options.
    ///
    /// ```
    /// assert_eq!(targa_qr::Options::new(), targa_qr::Options::default());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`Options::time_budget`].
    ///
    /// ```
    /// use std::time::Duration;
    /// let options = targa_qr::Options::new().time_budget(Duration::from_millis(50));
    /// assert_eq!(options.time_budget.as_millis(), 50);
    /// ```
    #[must_use]
    pub fn time_budget(mut self, budget: Duration) -> Self {
        self.time_budget = budget;
        self
    }

    /// Sets [`Options::max_encoded_bytes`].
    ///
    /// ```
    /// # #[cfg(feature = "image")] {
    /// use targa_qr::{scan_with, Error, Options};
    /// let result = scan_with(&[0; 2000], &Options::new().max_encoded_bytes(1000));
    /// assert_eq!(result, Err(Error::EncodedTooLarge { bytes: 2000, max: 1000 }));
    /// # }
    /// ```
    #[must_use]
    pub fn max_encoded_bytes(mut self, bytes: usize) -> Self {
        self.max_encoded_bytes = bytes;
        self
    }

    /// Sets [`Options::max_pixels`].
    ///
    /// ```
    /// use targa_qr::{scan_luma, Error, Options};
    /// let result = scan_luma(100, 100, &[0; 10_000], &Options::new().max_pixels(5_000));
    /// assert_eq!(result, Err(Error::TooManyPixels { width: 100, height: 100, max: 5_000 }));
    /// ```
    #[must_use]
    pub fn max_pixels(mut self, pixels: u64) -> Self {
        self.max_pixels = pixels;
        self
    }

    /// Sets [`Options::max_side`].
    ///
    /// ```
    /// assert_eq!(targa_qr::Options::new().max_side(800).max_side, 800);
    /// ```
    #[must_use]
    pub fn max_side(mut self, side: u32) -> Self {
        self.max_side = side;
        self
    }

    /// Sets [`Options::oversize`].
    ///
    /// ```
    /// use targa_qr::{Options, Oversize};
    /// assert_eq!(Options::new().oversize(Oversize::Reject).oversize, Oversize::Reject);
    /// ```
    #[must_use]
    pub fn oversize(mut self, oversize: Oversize) -> Self {
        self.oversize = oversize;
        self
    }

    /// Sets [`Options::max_codes`].
    ///
    /// ```
    /// assert_eq!(targa_qr::Options::new().max_codes(1).max_codes, 1);
    /// ```
    #[must_use]
    pub fn max_codes(mut self, codes: usize) -> Self {
        self.max_codes = codes;
        self
    }
}

/// A preparation that was applied to the image before a code could be read.
/// Each has a stable code, used for the reasons of a [`Finding`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum Step {
    /// `decoded_directly`: no preparation was needed.
    Direct,
    /// `colour_channel`: read in the red, green or blue channel alone, where
    /// the code's two colours differ more than in grey.
    ColourChannel,
    /// `contrast_stretched`: the grey values were spread over the full range.
    ContrastStretched,
    /// `thresholded`: the image was turned black and white first.
    Thresholded,
    /// `sharpened`: edges were made crisper, for a blurred code.
    Sharpened,
    /// `inverted`: light and dark were swapped, for a light code on dark.
    Inverted,
    /// `upscaled`: the image was enlarged, for a code with tiny modules.
    Upscaled,
    /// `downscaled`: the image was made smaller, because it was over
    /// [`Options::max_side`] or to smooth out noise.
    Downscaled,
    /// `quiet_zone_added`: a light border was put around the image, for a
    /// code cut at its edge.
    QuietZoneAdded,
    /// `cropped_region`: read in a window of the image rather than the whole.
    CroppedRegion,
}

impl Step {
    /// The stable code of this step.
    ///
    /// ```
    /// assert_eq!(targa_qr::Step::QuietZoneAdded.as_str(), "quiet_zone_added");
    /// ```
    pub const fn as_str(self) -> &'static str {
        match self {
            Step::Direct => "decoded_directly",
            Step::ColourChannel => "colour_channel",
            Step::ContrastStretched => "contrast_stretched",
            Step::Thresholded => "thresholded",
            Step::Sharpened => "sharpened",
            Step::Inverted => "inverted",
            Step::Upscaled => "upscaled",
            Step::Downscaled => "downscaled",
            Step::QuietZoneAdded => "quiet_zone_added",
            Step::CroppedRegion => "cropped_region",
        }
    }

    /// One sentence for a moderator. The wording may change between releases.
    ///
    /// ```
    /// assert!(targa_qr::Step::Inverted.detail().contains("light"));
    /// ```
    pub const fn detail(self) -> &'static str {
        match self {
            Step::Direct => "the code was read without preparing the image",
            Step::ColourChannel => "the code was read in a single colour channel",
            Step::ContrastStretched => "the code was read after stretching the image's contrast",
            Step::Thresholded => "the code was read after turning the image black and white",
            Step::Sharpened => "the code was read after sharpening the image",
            Step::Inverted => "the code is light on a dark background",
            Step::Upscaled => "the code was read after enlarging the image",
            Step::Downscaled => "the code was read in a smaller copy of the image",
            Step::QuietZoneAdded => "the code was read after adding a margin around the image",
            Step::CroppedRegion => "the code was read in a part of the image",
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One QR code read from an image, with more detail than its [`Finding`].
///
/// ```
/// # let art = qrcode::QrCode::new("tel:+15550100").unwrap()
/// #     .render::<char>().module_dimensions(3, 3).build();
/// # let width = art.lines().next().unwrap().chars().count() as u32;
/// # let luma: Vec<u8> = art.lines().flat_map(|l| l.chars().map(|c| if c == ' ' { 255 } else { 0 })).collect();
/// # let height = luma.len() as u32 / width;
/// use targa_qr::{scan_luma, Options, Step};
///
/// let report = scan_luma(width, height, &luma, &Options::default())?;
/// let code = &report.codes[0];
/// assert_eq!(code.payload, b"tel:+15550100");
/// assert_eq!(code.text, "tel:+15550100");
/// assert_eq!(code.label(), "phone");
/// assert_eq!(code.steps, [Step::Direct]);
/// let (x, y, w, h) = code.rect();
/// assert!(x + w <= width && y + h <= height);
/// # Ok::<(), targa_qr::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct QrCode {
    /// The decoded payload, byte for byte.
    pub payload: Vec<u8>,
    /// The payload as text. Bytes that are not valid UTF-8 are replaced with
    /// U+FFFD; [`QrCode::is_lossy`] says whether that happened.
    pub text: String,
    /// The four corners of the code in the original image, in pixels as
    /// `(x, y)`. They are approximate after a preparation that resizes or
    /// turns the image, and their order depends on the decoder.
    pub bounds: [(u32, u32); 4],
    /// The preparations that were applied before the code was read; in the
    /// simplest case [`Step::Direct`] alone. When several passes read the
    /// same code, these are the steps of the first.
    pub steps: Vec<Step>,
}

impl QrCode {
    pub(crate) fn new(payload: Vec<u8>, bounds: [(u32, u32); 4], steps: Vec<Step>) -> Self {
        let text = String::from_utf8_lossy(&payload).into_owned();
        QrCode {
            payload,
            text,
            bounds,
            steps,
        }
    }

    /// What the payload is: `link`, `email`, `phone`, `wifi`, `contact_card`
    /// or `text`. The crate documentation lists what each covers.
    ///
    /// ```
    /// # let art = qrcode::QrCode::new("WIFI:T:WPA;S:Cafe;P:secret;;").unwrap()
    /// #     .render::<char>().module_dimensions(3, 3).build();
    /// # let width = art.lines().next().unwrap().chars().count() as u32;
    /// # let luma: Vec<u8> = art.lines().flat_map(|l| l.chars().map(|c| if c == ' ' { 255 } else { 0 })).collect();
    /// # let report = targa_qr::scan_luma(width, luma.len() as u32 / width, &luma, &Default::default()).unwrap();
    /// assert_eq!(report.codes[0].label(), "wifi");
    /// ```
    pub fn label(&self) -> &'static str {
        classify::label(&self.text)
    }

    /// True when the payload is not valid UTF-8, so [`QrCode::text`] is not
    /// exactly what the code holds.
    ///
    /// ```
    /// # let art = qrcode::QrCode::new(b"caf\xE9 at 5").unwrap()
    /// #     .render::<char>().module_dimensions(3, 3).build();
    /// # let width = art.lines().next().unwrap().chars().count() as u32;
    /// # let luma: Vec<u8> = art.lines().flat_map(|l| l.chars().map(|c| if c == ' ' { 255 } else { 0 })).collect();
    /// # let report = targa_qr::scan_luma(width, luma.len() as u32 / width, &luma, &Default::default()).unwrap();
    /// // The code holds "café at 5" in Latin-1.
    /// let code = &report.codes[0];
    /// assert!(code.is_lossy());
    /// assert_eq!(code.payload, b"caf\xE9 at 5");
    /// assert_eq!(code.text, "caf\u{FFFD} at 5");
    /// assert!(code.finding().has_reason("lossy_text"));
    /// ```
    pub fn is_lossy(&self) -> bool {
        std::str::from_utf8(&self.payload).is_err()
    }

    /// The box around the code in the original image: left, top, width, height.
    ///
    /// ```
    /// # let art = qrcode::QrCode::new("hello").unwrap().render::<char>().module_dimensions(3, 3).build();
    /// # let width = art.lines().next().unwrap().chars().count() as u32;
    /// # let luma: Vec<u8> = art.lines().flat_map(|l| l.chars().map(|c| if c == ' ' { 255 } else { 0 })).collect();
    /// # let report = targa_qr::scan_luma(width, luma.len() as u32 / width, &luma, &Default::default()).unwrap();
    /// let (x, y, w, h) = report.codes[0].rect();
    /// // A 21-module code at 3 pixels a module, inside a 4-module margin.
    /// assert!((10..=14).contains(&x) && (10..=14).contains(&y));
    /// assert!((58..=66).contains(&w) && (58..=66).contains(&h));
    /// ```
    pub fn rect(&self) -> (u32, u32, u32, u32) {
        let xs = self.bounds.map(|(x, _)| x);
        let ys = self.bounds.map(|(_, y)| y);
        let (x0, x1) = (xs.into_iter().min().unwrap_or(0), xs.into_iter().max().unwrap_or(0));
        let (y0, y1) = (ys.into_iter().min().unwrap_or(0), ys.into_iter().max().unwrap_or(0));
        (x0, y0, x1 - x0, y1 - y0)
    }

    /// The code as a [`Finding`]: kind [`Kind::QrCode`], the label, the text
    /// as value, and one reason per preparation step.
    ///
    /// The confidence is [`Confidence::High`]: a decoder returns a payload
    /// only when the code's error correction checks out. It is
    /// [`Confidence::Medium`] when the text is lossy, with the reason
    /// `lossy_text`: the code is real, the value is not exact.
    ///
    /// ```
    /// # let art = qrcode::QrCode::new("mailto:deals@example.org").unwrap()
    /// #     .render::<char>().module_dimensions(3, 3).build();
    /// # let width = art.lines().next().unwrap().chars().count() as u32;
    /// # let luma: Vec<u8> = art.lines().flat_map(|l| l.chars().map(|c| if c == ' ' { 0 } else { 255 })).collect();
    /// # let report = targa_qr::scan_luma(width, luma.len() as u32 / width, &luma, &Default::default()).unwrap();
    /// use targa_qr::{Confidence, Finding, Kind};
    ///
    /// // A white code on black.
    /// let finding: Finding = report.codes[0].finding();
    /// assert_eq!((finding.kind, finding.label.as_str()), (Kind::QrCode, "email"));
    /// assert_eq!(finding.value, "mailto:deals@example.org");
    /// assert_eq!(finding.confidence, Confidence::High);
    /// assert_eq!(finding.reasons[0].code, "inverted");
    /// assert_eq!(finding.span, None);
    /// assert_eq!(finding, Finding::from(&report.codes[0]));
    /// ```
    pub fn finding(&self) -> Finding {
        let mut finding = Finding::new(Kind::QrCode, self.label(), self.text.clone());
        for step in &self.steps {
            finding = finding.because(step.as_str(), step.detail());
        }
        if self.is_lossy() {
            finding.confidence(Confidence::Medium).because(
                "lossy_text",
                "the payload is not valid UTF-8; unreadable bytes were replaced",
            )
        } else {
            finding.confidence(Confidence::High)
        }
    }
}

impl From<&QrCode> for Finding {
    fn from(code: &QrCode) -> Finding {
        code.finding()
    }
}

impl From<QrCode> for Finding {
    fn from(code: QrCode) -> Finding {
        code.finding()
    }
}

/// What a scan found.
///
/// ```
/// # let art = qrcode::QrCode::new("https://example.com").unwrap()
/// #     .render::<char>().module_dimensions(3, 3).build();
/// # let width = art.lines().next().unwrap().chars().count() as u32;
/// # let luma: Vec<u8> = art.lines().flat_map(|l| l.chars().map(|c| if c == ' ' { 255 } else { 0 })).collect();
/// # let height = luma.len() as u32 / width;
/// use targa_qr::{scan_luma, Options};
///
/// let report = scan_luma(width, height, &luma, &Options::default())?;
/// assert_eq!(report.findings.len(), 1);
/// assert_eq!(report.codes.len(), 1);
/// assert_eq!(report.findings[0], report.codes[0].finding());
/// assert!(report.passes >= 1 && !report.timed_out);
///
/// // No code: an empty report, not an error.
/// let blank = scan_luma(100, 100, &[255; 10_000], &Options::default())?;
/// assert!(blank.findings.is_empty() && blank.codes.is_empty());
/// # Ok::<(), targa_qr::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Report {
    /// One finding per code, in the order the codes were found.
    pub findings: Vec<Finding>,
    /// The same codes with payload bytes, position and steps.
    pub codes: Vec<QrCode>,
    /// True when the time budget ran out before every pass had run. The
    /// findings are valid; a longer budget might find more.
    pub timed_out: bool,
    /// How many prepared images were given to the decoder.
    pub passes: usize,
}

/// Why an image was not scanned. An image without a QR code is not an error:
/// it gives an empty [`Report`].
///
/// ```
/// # #[cfg(feature = "image")] {
/// use targa_qr::{scan, Error};
///
/// assert_eq!(scan(b"not an image"), Err(Error::UnsupportedFormat));
/// assert!(matches!(scan(b"\x89PNG\r\n\x1a\ncut short"), Err(Error::Undecodable(_))));
/// assert_eq!(Error::UnsupportedFormat.to_string(), "not a PNG, JPEG, WebP or GIF image");
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The file is larger than [`Options::max_encoded_bytes`].
    EncodedTooLarge {
        /// The file's size in bytes.
        bytes: usize,
        /// The limit it is over.
        max: usize,
    },
    /// The image has more pixels than [`Options::max_pixels`]. For a file
    /// this is read from the header, before the image is decoded. An image
    /// with 16 bits per channel counts up to double.
    TooManyPixels {
        /// The image's width in pixels.
        width: u32,
        /// The image's height in pixels.
        height: u32,
        /// The limit it is over.
        max: u64,
    },
    /// The image's longest side is over [`Options::max_side`] and
    /// [`Options::oversize`] is [`Oversize::Reject`].
    SideTooLong {
        /// The image's width in pixels.
        width: u32,
        /// The image's height in pixels.
        height: u32,
        /// The limit it is over.
        max: u32,
    },
    /// The file is not a PNG, JPEG, WebP or GIF image.
    UnsupportedFormat,
    /// The file is one of the supported formats but could not be decoded:
    /// truncated, corrupted, or over a decoder limit. The text says what the
    /// image decoder reported and may change between releases.
    Undecodable(String),
    /// The buffer given to [`scan_luma`] does not hold `width * height`
    /// bytes, or a dimension is zero.
    BadDimensions {
        /// The width passed.
        width: u32,
        /// The height passed.
        height: u32,
        /// The length of the buffer passed.
        len: usize,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::EncodedTooLarge { bytes, max } => write!(f, "the file is {bytes} bytes, over the limit of {max}"),
            Error::TooManyPixels { width, height, max } => {
                write!(
                    f,
                    "the image is {width} by {height} pixels, over the limit of {max} pixels"
                )
            }
            Error::SideTooLong { width, height, max } => {
                write!(
                    f,
                    "the image is {width} by {height} pixels, over the limit of {max} for a side"
                )
            }
            Error::UnsupportedFormat => f.write_str("not a PNG, JPEG, WebP or GIF image"),
            Error::Undecodable(why) => write!(f, "the image could not be decoded: {why}"),
            Error::BadDimensions { width, height, len } => {
                write!(f, "{len} bytes do not make a {width} by {height} grey image")
            }
        }
    }
}

impl std::error::Error for Error {}

/// Scans an image file (PNG, JPEG, WebP, or the first frame of a GIF) with
/// the default [`Options`].
///
/// ```no_run
/// let bytes = std::fs::read("avatar.png").unwrap();
/// match targa_qr::scan(&bytes) {
///     Ok(report) => {
///         for finding in &report.findings {
///             println!("{}: {}", finding.label, finding.value);
///         }
///     }
///     Err(error) => println!("not scanned: {error}"),
/// }
/// ```
///
/// A PNG made on the spot:
///
/// ```
/// # let art = qrcode::QrCode::new("https://t.me/+AbCdEf").unwrap()
/// #     .render::<char>().module_dimensions(4, 4).build();
/// # let width = art.lines().next().unwrap().chars().count() as u32;
/// # let luma: Vec<u8> = art.lines().flat_map(|l| l.chars().map(|c| if c == ' ' { 255 } else { 0 })).collect();
/// # let mut png = std::io::Cursor::new(Vec::new());
/// # image::GrayImage::from_raw(width, luma.len() as u32 / width, luma).unwrap()
/// #     .write_to(&mut png, image::ImageFormat::Png).unwrap();
/// # let bytes = png.into_inner();
/// let report = targa_qr::scan(&bytes)?;
/// assert_eq!(report.findings[0].label, "link");
/// assert_eq!(report.findings[0].value, "https://t.me/+AbCdEf");
/// # Ok::<(), targa_qr::Error>(())
/// ```
///
/// # Errors
///
/// [`Error`] when the file is not a supported image, cannot be decoded, or is
/// over a limit.
#[cfg(feature = "image")]
pub fn scan(bytes: &[u8]) -> Result<Report, Error> {
    scan_with(bytes, &Options::default())
}

/// Scans an image file under the given limits and time budget.
///
/// The budget covers the whole call, decoding the file included; the limits
/// on file size and pixel count are checked before the image is decoded.
///
/// ```
/// # let art = qrcode::QrCode::new("https://example.com").unwrap()
/// #     .render::<char>().module_dimensions(4, 4).build();
/// # let width = art.lines().next().unwrap().chars().count() as u32;
/// # let luma: Vec<u8> = art.lines().flat_map(|l| l.chars().map(|c| if c == ' ' { 255 } else { 0 })).collect();
/// # let mut png = std::io::Cursor::new(Vec::new());
/// # image::GrayImage::from_raw(width, luma.len() as u32 / width, luma).unwrap()
/// #     .write_to(&mut png, image::ImageFormat::Png).unwrap();
/// # let bytes = png.into_inner();
/// use std::time::Duration;
/// use targa_qr::{scan_with, Error, Options};
///
/// let quick = Options::new().time_budget(Duration::from_millis(50)).max_codes(1);
/// assert_eq!(scan_with(&bytes, &quick)?.findings.len(), 1);
///
/// // The pixel limit is checked on the header, before decoding.
/// let tiny = Options::new().max_pixels(1_000);
/// assert!(matches!(scan_with(&bytes, &tiny), Err(Error::TooManyPixels { .. })));
/// # Ok::<(), targa_qr::Error>(())
/// ```
///
/// # Errors
///
/// [`Error`] when the file is not a supported image, cannot be decoded, or is
/// over a limit.
#[cfg(feature = "image")]
pub fn scan_with(bytes: &[u8], options: &Options) -> Result<Report, Error> {
    let start = Instant::now();
    let input = load::load(bytes, options)?;
    Ok(scan::search(&input, options, start))
}

/// Scans an image the caller has already decoded: `luma` holds one grey byte
/// per pixel, row by row, `width * height` in all.
///
/// The colour-channel passes need colour, so a coloured code whose two
/// colours are equally bright is read by [`scan`] and not here.
///
/// ```
/// use targa_qr::{scan_luma, Error, Options};
///
/// let report = scan_luma(64, 48, &[128; 64 * 48], &Options::default())?;
/// assert!(report.findings.is_empty());
///
/// let wrong = scan_luma(64, 48, &[128; 100], &Options::default());
/// assert_eq!(wrong, Err(Error::BadDimensions { width: 64, height: 48, len: 100 }));
/// # Ok::<(), Error>(())
/// ```
///
/// # Errors
///
/// [`Error::BadDimensions`] when the buffer does not match the dimensions,
/// [`Error::TooManyPixels`] and [`Error::SideTooLong`] when the image is over
/// a limit.
pub fn scan_luma(width: u32, height: u32, luma: &[u8], options: &Options) -> Result<Report, Error> {
    let start = Instant::now();
    let pixels = width as u64 * height as u64;
    if width == 0 || height == 0 || pixels != luma.len() as u64 {
        return Err(Error::BadDimensions {
            width,
            height,
            len: luma.len(),
        });
    }
    if pixels > options.max_pixels {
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
    let input = scan::Input {
        full: gray::Gray {
            w: width as usize,
            h: height as usize,
            px: luma.to_vec(),
        },
        channels: Vec::new(),
    };
    Ok(scan::search(&input, options, start))
}

#[cfg(all(doctest, feature = "image"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
