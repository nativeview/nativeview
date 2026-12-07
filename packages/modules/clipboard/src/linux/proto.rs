//! Portable Linux Wayland/X11 clipboard protocol helpers: MIME negotiation, UTF-8/Latin-1
//! decoding, bounded X11 `INCR` chunk assembly, and Wayland serial tracking.
//! Compiled and unit-tested on every OS.

use nativeview_host_services::ServiceError;

use crate::contract::{payload_has_format, MAX_IMAGE_PNG_BYTES};
use crate::linux::uri_list::encode_uri_list;
use crate::spec::{ClipboardFormat, RichClipboardPayload};

/// Maximum clipboard payload accepted from a remote Wayland/X11 peer (64 MiB).
pub const MAX_REMOTE_CLIPBOARD_BYTES: usize = MAX_IMAGE_PNG_BYTES;

/// Build a validated plain-text-only `RichClipboardPayload` for Wayland/X11 `write_text`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn plain_text_payload(text: &str) -> Result<RichClipboardPayload, ServiceError> {
    let valid = crate::contract::validate_clipboard_text(text)?;
    Ok(RichClipboardPayload {
        plain_text: Some(valid.to_owned()),
        html: None,
        rtf: None,
    })
}

/// Preferred plain-text MIME types in priority order (shared by Wayland and X11).
pub const PREFERRED_TEXT_MIMES: &[&str] = &[
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
];

/// Preferred HTML MIME types in priority order (shared by Wayland and X11).
pub const PREFERRED_HTML_MIMES: &[&str] = &["text/html;charset=utf-8", "text/html"];

/// Preferred RTF MIME types in priority order (shared by Wayland and X11).
pub const PREFERRED_RTF_MIMES: &[&str] = &["text/rtf", "application/rtf"];

/// Preferred PNG image MIME types in priority order (shared by Wayland and X11).
pub const PREFERRED_PNG_MIMES: &[&str] = &["image/png"];

/// Preferred file-list MIME types in priority order (shared by Wayland and X11).
pub const PREFERRED_URI_LIST_MIMES: &[&str] = &["text/uri-list"];

/// Returns the preferred MIME list for a [`ClipboardFormat`].
#[must_use]
pub const fn preferred_mimes_for_format(format: ClipboardFormat) -> &'static [&'static str] {
    match format {
        ClipboardFormat::PlainText => PREFERRED_TEXT_MIMES,
        ClipboardFormat::Html => PREFERRED_HTML_MIMES,
        ClipboardFormat::Rtf => PREFERRED_RTF_MIMES,
        ClipboardFormat::ImagePng => PREFERRED_PNG_MIMES,
        ClipboardFormat::FileList => PREFERRED_URI_LIST_MIMES,
    }
}

/// Selects the highest-priority supported MIME type for `format` advertised by a remote peer.
#[must_use]
pub fn select_preferred_mime(offered: &[String], format: ClipboardFormat) -> Option<&'static str> {
    preferred_mimes_for_format(format)
        .iter()
        .copied()
        .find(|&preferred| offered.iter().any(|m| m.eq_ignore_ascii_case(preferred)))
}

/// Selects the highest-priority supported plain-text MIME type advertised by a remote peer.
#[must_use]
pub fn select_preferred_text_mime(offered: &[String]) -> Option<&'static str> {
    select_preferred_mime(offered, ClipboardFormat::PlainText)
}

/// Maps a MIME type string to the corresponding [`ClipboardFormat`], if supported.
#[must_use]
pub fn format_for_mime(mime: &str) -> Option<ClipboardFormat> {
    if PREFERRED_TEXT_MIMES.iter().any(|&m| m.eq_ignore_ascii_case(mime)) {
        Some(ClipboardFormat::PlainText)
    } else if PREFERRED_HTML_MIMES.iter().any(|&m| m.eq_ignore_ascii_case(mime)) {
        Some(ClipboardFormat::Html)
    } else if PREFERRED_RTF_MIMES.iter().any(|&m| m.eq_ignore_ascii_case(mime)) {
        Some(ClipboardFormat::Rtf)
    } else if PREFERRED_PNG_MIMES.iter().any(|&m| m.eq_ignore_ascii_case(mime)) {
        Some(ClipboardFormat::ImagePng)
    } else if PREFERRED_URI_LIST_MIMES.iter().any(|&m| m.eq_ignore_ascii_case(mime)) {
        Some(ClipboardFormat::FileList)
    } else {
        None
    }
}

/// Returns `true` if `mime` is one of the plain-text MIME types offered by NV.
#[must_use]
pub fn is_supported_text_mime(mime: &str) -> bool {
    format_for_mime(mime) == Some(ClipboardFormat::PlainText)
}

/// Returns the MIME types to advertise for a populated [`RichClipboardPayload`].
pub fn offered_mimes_for_payload(payload: &RichClipboardPayload) -> Vec<&'static str> {
    let mut out = Vec::with_capacity(7);
    if payload.plain_text.is_some() {
        out.extend_from_slice(PREFERRED_TEXT_MIMES);
    }
    if payload.html.is_some() {
        out.extend_from_slice(PREFERRED_HTML_MIMES);
    }
    if payload.rtf.is_some() {
        out.extend_from_slice(PREFERRED_RTF_MIMES);
    }
    out
}

/// Returns the UTF-8 payload string matching a requested MIME type, if present in `payload`.
#[must_use]
pub fn payload_for_mime<'a>(payload: &'a RichClipboardPayload, mime: &str) -> Option<&'a str> {
    match format_for_mime(mime)? {
        ClipboardFormat::PlainText => payload.plain_text.as_deref(),
        ClipboardFormat::Html => payload.html.as_deref(),
        ClipboardFormat::Rtf => payload.rtf.as_deref(),
        ClipboardFormat::ImagePng | ClipboardFormat::FileList => None,
    }
}

/// Unified locally-owned Linux clipboard payload shared by both Wayland and X11 workers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinuxClipboardData {
    /// Multi-format text payload (`plain_text`, `html`, and/or `rtf`).
    Rich(RichClipboardPayload),
    /// Encoded PNG image bytes.
    ImagePng(Vec<u8>),
    /// Local file list paired with its pre-encoded RFC 2483 `text/uri-list` payload.
    FileList {
        /// Validated file paths or `file://` URIs.
        paths: Vec<String>,
        /// Encoded `text/uri-list` bytes served to Wayland/X11 peers.
        uri_list: Vec<u8>,
    },
}

impl LinuxClipboardData {
    /// Constructs a [`LinuxClipboardData::FileList`] with pre-encoded `text/uri-list` bytes.
    #[must_use]
    pub fn file_list(paths: Vec<String>) -> Self {
        let uri_list = encode_uri_list(&paths);
        Self::FileList { paths, uri_list }
    }

    /// Returns the MIME types to advertise for this clipboard payload.
    #[must_use]
    pub fn offered_mimes(&self) -> Vec<&'static str> {
        match self {
            Self::Rich(p) => offered_mimes_for_payload(p),
            Self::ImagePng(_) => PREFERRED_PNG_MIMES.to_vec(),
            Self::FileList { .. } => PREFERRED_URI_LIST_MIMES.to_vec(),
        }
    }

    /// Returns `true` if this payload can serve `format`.
    #[must_use]
    pub fn has_format(&self, format: ClipboardFormat) -> bool {
        match self {
            Self::Rich(p) => payload_has_format(Some(p), format),
            Self::ImagePng(png) => format == ClipboardFormat::ImagePng && !png.is_empty(),
            Self::FileList { paths, .. } => format == ClipboardFormat::FileList && !paths.is_empty(),
        }
    }

    /// Returns the serialized bytes to send for `format`, if present in this payload.
    #[must_use]
    pub fn bytes_for_format(&self, format: ClipboardFormat) -> Option<&[u8]> {
        match (self, format) {
            (Self::Rich(p), ClipboardFormat::PlainText) => p.plain_text.as_deref().map(str::as_bytes),
            (Self::Rich(p), ClipboardFormat::Html) => p.html.as_deref().map(str::as_bytes),
            (Self::Rich(p), ClipboardFormat::Rtf) => p.rtf.as_deref().map(str::as_bytes),
            (Self::ImagePng(png), ClipboardFormat::ImagePng) => Some(png.as_slice()),
            (Self::FileList { uri_list, .. }, ClipboardFormat::FileList) => Some(uri_list.as_slice()),
            _ => None,
        }
    }

    /// Returns the serialized bytes matching a requested MIME type, if supported and present.
    #[must_use]
    pub fn bytes_for_mime(&self, mime: &str) -> Option<&[u8]> {
        self.bytes_for_format(format_for_mime(mime)?)
    }
}

/// Decodes raw bytes received from a Wayland/X11 clipboard peer into a UTF-8 `String`.
///
/// When `latin1_fallback` is `true` (X11 legacy `STRING` target), non-UTF-8 bytes are decoded as
/// ISO-8859-1; otherwise invalid UTF-8 returns [`ServiceError::Codec`].
pub fn decode_remote_text(bytes: &[u8], latin1_fallback: bool) -> Result<String, ServiceError> {
    if bytes.len() > MAX_REMOTE_CLIPBOARD_BYTES {
        return Err(ServiceError::IoError(
            "remote clipboard payload exceeds 64 MiB limit".to_owned(),
        ));
    }
    match core::str::from_utf8(bytes) {
        Ok(s) => Ok(s.to_owned()),
        Err(_) if latin1_fallback => Ok(bytes.iter().map(|&b| char::from(b)).collect()),
        Err(_) => Err(ServiceError::Codec(
            "remote clipboard payload is not valid UTF-8".to_owned(),
        )),
    }
}

/// Computes the maximum single-request X11 property payload size (clamped to `[4 KiB, 256 KiB]`)
/// before switching to ICCCM `INCR` chunked transfer.
#[must_use]
pub const fn x11_max_direct_property_bytes(max_request_bytes: usize) -> usize {
    let quarter = max_request_bytes / 4;
    if quarter < 4096 {
        4096
    } else if quarter > 256 * 1024 {
        256 * 1024
    } else {
        quarter
    }
}

/// Bounded accumulator for X11 ICCCM `INCR` chunked selection transfers.
#[derive(Debug)]
pub struct IncrAssembler {
    buf: Vec<u8>,
    max_bytes: usize,
    done: bool,
}

impl IncrAssembler {
    /// Creates an assembler pre-allocating up to `min(size_hint, max_bytes, 1 MiB)` and enforcing
    /// a hard upper bound of `max_bytes`.
    #[must_use]
    pub fn with_hint(size_hint: usize, max_bytes: usize) -> Self {
        let cap = size_hint.min(max_bytes).min(1024 * 1024);
        Self {
            buf: Vec::with_capacity(cap),
            max_bytes,
            done: false,
        }
    }

    /// Appends one `INCR` property chunk. An empty chunk completes the transfer and returns
    /// `Ok(true)`; non-empty chunks return `Ok(false)`. Exceeding `max_bytes` fails cleanly.
    pub fn push_chunk(&mut self, chunk: &[u8]) -> Result<bool, ServiceError> {
        if self.done {
            return Ok(true);
        }
        if chunk.is_empty() {
            self.done = true;
            return Ok(true);
        }
        let next_len = self.buf.len().saturating_add(chunk.len());
        if next_len > self.max_bytes {
            return Err(ServiceError::IoError(
                "X11 INCR clipboard transfer exceeded size cap".to_owned(),
            ));
        }
        self.buf.extend_from_slice(chunk);
        Ok(false)
    }

    /// Returns `true` once the terminating empty `INCR` chunk has been received.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Consumes the assembler and returns the accumulated payload bytes.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }
}

/// Splits an outgoing payload into non-empty chunks for X11 `INCR` transfer, followed by a final
/// empty terminator slice (`&[]`).
pub fn x11_incr_chunks(data: &[u8], chunk_size: usize) -> Vec<&[u8]> {
    let step = chunk_size.max(1);
    let mut chunks: Vec<&[u8]> = if data.is_empty() {
        Vec::with_capacity(1)
    } else {
        data.chunks(step).collect()
    };
    chunks.push(&[]);
    chunks
}

/// Tracks the most recent Wayland seat input serial for `wl_data_device.set_selection`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WaylandSerialTracker {
    latest: u32,
    has_serial: bool,
}

impl WaylandSerialTracker {
    /// Records the latest Wayland seat input serial.
    #[inline]
    pub fn record(&mut self, serial: u32) {
        self.latest = serial;
        self.has_serial = true;
    }

    /// Returns the most recently recorded serial (`0` if none has been recorded yet).
    #[inline]
    #[must_use]
    pub const fn latest(&self) -> u32 {
        self.latest
    }

    /// Returns `true` once at least one Wayland seat input serial has been recorded.
    #[inline]
    #[must_use]
    pub const fn has_serial(&self) -> bool {
        self.has_serial
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mime_negotiation_prefers_utf8_over_legacy_text_plain() {
        let offered = vec![
            "image/png".to_owned(),
            "text/plain".to_owned(),
            "UTF8_STRING".to_owned(),
            "text/plain;charset=utf-8".to_owned(),
        ];
        assert_eq!(
            select_preferred_text_mime(&offered),
            Some("text/plain;charset=utf-8")
        );
        assert_eq!(
            select_preferred_text_mime(&["image/png".to_owned(), "text/plain".to_owned()]),
            Some("text/plain")
        );
        assert_eq!(select_preferred_text_mime(&["image/png".to_owned()]), None);
        assert!(is_supported_text_mime("TEXT/PLAIN;CHARSET=UTF-8"));
        assert!(!is_supported_text_mime("image/png"));
    }

    #[test]
    fn rich_mime_negotiation_handles_html_and_rtf_and_payload_dispatch() {
        let offered = vec![
            "text/plain".to_owned(),
            "text/html".to_owned(),
            "application/rtf".to_owned(),
        ];
        assert_eq!(select_preferred_mime(&offered, ClipboardFormat::Html), Some("text/html"));
        assert_eq!(select_preferred_mime(&offered, ClipboardFormat::Rtf), Some("application/rtf"));
        assert_eq!(format_for_mime("TEXT/HTML;CHARSET=UTF-8"), Some(ClipboardFormat::Html));
        assert_eq!(format_for_mime("text/rtf"), Some(ClipboardFormat::Rtf));

        let payload = RichClipboardPayload {
            plain_text: Some("hi".to_owned()),
            html: Some("<b>hi</b>".to_owned()),
            rtf: None,
        };
        let mimes = offered_mimes_for_payload(&payload);
        assert!(mimes.contains(&"text/plain;charset=utf-8"));
        assert!(mimes.contains(&"text/html"));
        assert!(!mimes.contains(&"text/rtf"));
        assert_eq!(payload_for_mime(&payload, "text/html"), Some("<b>hi</b>"));
        assert_eq!(payload_for_mime(&payload, "text/rtf"), None);
    }

    #[test]
    fn remote_text_decode_handles_utf8_and_latin1_fallback() {
        assert_eq!(decode_remote_text("hello 🚀".as_bytes(), false).unwrap(), "hello 🚀");
        // Invalid UTF-8 rejected unless Latin-1 STRING fallback is requested.
        let latin1 = [0x63u8, 0x61, 0x66, 0xE9]; // "café" in ISO-8859-1
        assert!(matches!(
            decode_remote_text(&latin1, false),
            Err(ServiceError::Codec(_))
        ));
        assert_eq!(decode_remote_text(&latin1, true).unwrap(), "café");
    }

    #[test]
    fn x11_incr_assembler_roundtrip_and_size_cap() {
        let payload = vec![b'Z'; 10_000];
        let chunks = x11_incr_chunks(&payload, 3_000);
        assert_eq!(chunks.len(), 5); // 3000 + 3000 + 3000 + 1000 + 0
        assert!(chunks.last().unwrap().is_empty());

        let mut asm = IncrAssembler::with_hint(payload.len(), 16_384);
        for (idx, c) in chunks.iter().enumerate() {
            let done = asm.push_chunk(c).unwrap();
            assert_eq!(done, idx + 1 == chunks.len());
        }
        assert!(asm.is_done());
        assert_eq!(asm.into_bytes(), payload);

        let mut capped = IncrAssembler::with_hint(0, 8);
        assert!(!capped.push_chunk(b"1234").unwrap());
        assert!(matches!(
            capped.push_chunk(b"56789"),
            Err(ServiceError::IoError(_))
        ));
    }

    #[test]
    fn direct_property_limit_and_serial_tracker() {
        assert_eq!(x11_max_direct_property_bytes(1024), 4096);
        assert_eq!(x11_max_direct_property_bytes(65_536), 16_384);
        assert_eq!(x11_max_direct_property_bytes(16 * 1024 * 1024), 256 * 1024);

        let mut tracker = WaylandSerialTracker::default();
        assert!(!tracker.has_serial());
        assert_eq!(tracker.latest(), 0);
        tracker.record(42);
        assert!(tracker.has_serial());
        assert_eq!(tracker.latest(), 42);
    }
}
