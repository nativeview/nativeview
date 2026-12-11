//! OSC 52 terminal clipboard codec (`ESC ] 52 ; <target> ; <base64> ST`) and
//! [`Osc52Clipboard`] [`ClipboardBackend`] implementation with bounded payload size caps,
//! ST (`\x1b\\`) termination, optional `tmux` / GNU `screen` DCS passthrough wrapping, and
//! non-blocking read timeout fallback to an in-process [`MemoryClipboard`].

use std::fmt;
use std::time::Duration;

use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::{alphabet, Engine as _};
use nativeview_abi::NvModStatus;

use crate::{
    validate_clipboard_text, ClipboardAsyncBackend, ClipboardBackend, ClipboardFormat,
    MemoryClipboard, RichClipboardPayload,
};

/// Default maximum raw UTF-8 clipboard payload size encoded/decoded over OSC 52 (`100 KiB`).
///
/// Most terminal emulators (xterm, Kitty, WezTerm, Alacritty, Ghostty, tmux) enforce an OSC
/// buffer ceiling near `100 KiB` (decoded) / `136 KiB` (base64).
pub const OSC52_MAX_TEXT_BYTES: usize = 100 * 1024;

/// Default maximum wait for a terminal OSC 52 read reply before falling back to the local buffer.
pub const OSC52_DEFAULT_READ_TIMEOUT: Duration = Duration::from_millis(80);

/// GNU `screen` enforces `MAXSTR = 768` total bytes per DCS passthrough envelope; keeping each
/// chunk payload at `<= 760` bytes leaves headroom for the `\x1bP` / `\x1b\\` framing bytes.
const SCREEN_DCS_CHUNK_BYTES: usize = 760;

/// Base64 engine for decoding OSC 52 replies tolerating omitted trailing `=` padding emitted by
/// some terminal emulators.
const OSC52_B64_DECODER: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Standard padded Base64 engine used for OSC 52 writes.
const OSC52_B64_ENCODER: GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// Target selection buffer addressed by an OSC 52 sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Osc52Target {
    /// System clipboard (`"c"`).
    #[default]
    Clipboard,
    /// X11/Wayland primary selection (`"p"`).
    Primary,
}

impl Osc52Target {
    /// Returns the wire target token (`"c"` or `"p"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Clipboard => "c",
            Self::Primary => "p",
        }
    }
}

/// Optional terminal multiplexer DCS passthrough framing for outgoing OSC 52 sequences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Osc52Passthrough {
    /// Emit raw `ESC ] 52 ; ... ESC \` directly (recommended for modern terminals and `tmux`
    /// with native `set-clipboard external` / `on`).
    #[default]
    None,
    /// Wrap in `tmux` DCS passthrough (`ESC P tmux; <doubled-ESC payload> ESC \`), for sessions
    /// configured with `set -g allow-passthrough on`.
    Tmux,
    /// Wrap in GNU `screen` DCS passthrough (`ESC P ... ESC \`), terminating the inner OSC with
    /// BEL (`\x07`) and chunking payloads at 760 bytes (under `screen`'s 768-byte `MAXSTR`).
    Screen,
}

impl Osc52Passthrough {
    /// Detects appropriate OSC 52 passthrough framing from environment variables.
    ///
    /// Honors explicit `NV_OSC52_PASSTHROUGH=none|tmux|screen` first. Otherwise selects
    /// [`Self::Screen`] when running inside GNU `screen` (`STY` set and `TMUX` unset), and
    /// [`Self::None`] elsewhere (modern `tmux` handles plain OSC 52 natively when
    /// `set-clipboard` is enabled, whereas DCS passthrough is dropped unless
    /// `allow-passthrough on` is explicitly configured).
    pub fn detect_from_env() -> Self {
        if let Ok(val) = std::env::var("NV_OSC52_PASSTHROUGH") {
            let trimmed = val.trim();
            if trimmed.eq_ignore_ascii_case("tmux") {
                return Self::Tmux;
            } else if trimmed.eq_ignore_ascii_case("screen") {
                return Self::Screen;
            } else if trimmed.eq_ignore_ascii_case("none")
                || trimmed.eq_ignore_ascii_case("off")
                || trimmed == "0"
            {
                return Self::None;
            }
        }
        let in_tmux = std::env::var_os("TMUX").is_some_and(|v| !v.is_empty());
        let in_screen = std::env::var_os("STY").is_some_and(|v| !v.is_empty());
        if in_screen && !in_tmux {
            Self::Screen
        } else {
            Self::None
        }
    }

    /// Wraps a complete raw OSC sequence in the configured multiplexer DCS passthrough envelope.
    ///
    /// For [`Self::Screen`], any inner ST (`\x1b\\`) is normalized to BEL (`\x07`) so GNU `screen`
    /// never closes its outer DCS envelope prematurely on the OSC's own terminator.
    pub fn wrap_osc(self, osc: &[u8]) -> Vec<u8> {
        match self {
            Self::None => osc.to_vec(),
            Self::Tmux => {
                let mut out = Vec::with_capacity(osc.len() + 16);
                out.extend_from_slice(b"\x1bPtmux;");
                for &b in osc {
                    if b == 0x1B {
                        out.push(0x1B);
                    }
                    out.push(b);
                }
                out.extend_from_slice(b"\x1b\\");
                out
            }
            Self::Screen => {
                // GNU `screen` has no ESC-doubling inside DCS passthrough and terminates the DCS
                // on the first `\x1b\\`, so sanitize any inner ST into BEL (`\x07`) first.
                let sanitized_owned: Vec<u8>;
                let payload: &[u8] = if osc.windows(2).any(|w| w == b"\x1b\\") {
                    let mut buf = Vec::with_capacity(osc.len());
                    let mut i = 0;
                    while i < osc.len() {
                        if i + 1 < osc.len() && osc[i] == 0x1B && osc[i + 1] == b'\\' {
                            buf.push(0x07);
                            i += 2;
                        } else {
                            buf.push(osc[i]);
                            i += 1;
                        }
                    }
                    sanitized_owned = buf;
                    &sanitized_owned
                } else {
                    osc
                };
                let mut out = Vec::with_capacity(
                    payload.len() + (payload.len() / SCREEN_DCS_CHUNK_BYTES + 1) * 4,
                );
                for chunk in payload.chunks(SCREEN_DCS_CHUNK_BYTES) {
                    out.extend_from_slice(b"\x1bP");
                    out.extend_from_slice(chunk);
                    out.extend_from_slice(b"\x1b\\");
                }
                out
            }
        }
    }

    fn wrap_osc_owned(self, osc: Vec<u8>) -> Vec<u8> {
        match self {
            Self::None => osc,
            Self::Tmux | Self::Screen => self.wrap_osc(&osc),
        }
    }
}

/// Errors returned by OSC 52 payload encoding or decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Osc52Error {
    /// Raw or decoded payload exceeded the configured byte cap.
    TooLarge {
        /// Observed payload length in bytes.
        len: usize,
        /// Configured maximum in bytes.
        max: usize,
    },
    /// Text contained an embedded NUL byte (`\0`).
    EmbeddedNul,
    /// OSC 52 reply contained invalid Base64 characters or malformed padding.
    InvalidBase64,
    /// Decoded OSC 52 payload was not valid UTF-8.
    InvalidUtf8,
}

impl fmt::Display for Osc52Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { len, max } => {
                write!(f, "OSC 52 clipboard payload too large ({len} bytes > {max} byte cap)")
            }
            Self::EmbeddedNul => write!(f, "OSC 52 clipboard text must not contain embedded NUL"),
            Self::InvalidBase64 => write!(f, "OSC 52 reply contained invalid base64"),
            Self::InvalidUtf8 => write!(f, "OSC 52 reply payload was not valid UTF-8"),
        }
    }
}

impl std::error::Error for Osc52Error {}

impl From<Osc52Error> for NvModStatus {
    #[inline]
    fn from(err: Osc52Error) -> Self {
        match err {
            Osc52Error::TooLarge { .. }
            | Osc52Error::EmbeddedNul
            | Osc52Error::InvalidBase64
            | Osc52Error::InvalidUtf8 => NvModStatus::InvalidArg,
        }
    }
}

#[inline]
const fn max_b64_bytes_for(raw_max: usize) -> usize {
    raw_max.div_ceil(3).saturating_mul(4)
}

/// Encodes an OSC 52 write sequence (`ESC ] 52 ; <target> ; <base64> ESC \`) for `text`.
///
/// Rejects embedded NULs and payloads larger than `max_bytes`.
pub fn encode_write(
    text: &str,
    target: Osc52Target,
    passthrough: Osc52Passthrough,
    max_bytes: usize,
) -> Result<Vec<u8>, Osc52Error> {
    if validate_clipboard_text(text).is_err() {
        return Err(Osc52Error::EmbeddedNul);
    }
    if text.len() > max_bytes {
        return Err(Osc52Error::TooLarge {
            len: text.len(),
            max: max_bytes,
        });
    }
    let b64_len = max_b64_bytes_for(text.len());
    let mut raw = Vec::with_capacity(10 + b64_len);
    raw.extend_from_slice(b"\x1b]52;");
    raw.extend_from_slice(target.as_str().as_bytes());
    raw.push(b';');
    let start = raw.len();
    raw.resize(start + b64_len, 0);
    let written = match OSC52_B64_ENCODER.encode_slice(text.as_bytes(), &mut raw[start..]) {
        Ok(n) => n,
        Err(_) => {
            debug_assert!(
                false,
                "max_b64_bytes_for(text.len()) must always hold base64 output"
            );
            return Err(Osc52Error::TooLarge {
                len: text.len(),
                max: max_bytes,
            });
        }
    };
    raw.truncate(start + written);
    if passthrough == Osc52Passthrough::Screen {
        raw.push(0x07);
    } else {
        raw.extend_from_slice(b"\x1b\\");
    }
    Ok(passthrough.wrap_osc_owned(raw))
}

/// Encodes an OSC 52 clear sequence (`ESC ] 52 ; <target> ; ST`, or BEL-terminated inside GNU
/// `screen` DCS passthrough).
pub fn encode_clear(target: Osc52Target, passthrough: Osc52Passthrough) -> Vec<u8> {
    let raw: &'static [u8] = match (target, passthrough) {
        (Osc52Target::Clipboard, Osc52Passthrough::Screen) => b"\x1b]52;c;\x07",
        (Osc52Target::Primary, Osc52Passthrough::Screen) => b"\x1b]52;p;\x07",
        (Osc52Target::Clipboard, _) => b"\x1b]52;c;\x1b\\",
        (Osc52Target::Primary, _) => b"\x1b]52;p;\x1b\\",
    };
    passthrough.wrap_osc(raw)
}

/// Encodes an OSC 52 read query sequence (`ESC ] 52 ; <target> ; ? ST`, or BEL-terminated inside
/// GNU `screen` DCS passthrough).
pub fn encode_query(target: Osc52Target, passthrough: Osc52Passthrough) -> Vec<u8> {
    let raw: &'static [u8] = match (target, passthrough) {
        (Osc52Target::Clipboard, Osc52Passthrough::Screen) => b"\x1b]52;c;?\x07",
        (Osc52Target::Primary, Osc52Passthrough::Screen) => b"\x1b]52;p;?\x07",
        (Osc52Target::Clipboard, _) => b"\x1b]52;c;?\x1b\\",
        (Osc52Target::Primary, _) => b"\x1b]52;p;?\x1b\\",
    };
    passthrough.wrap_osc(raw)
}

/// Extracts the OSC 52 selection target (e.g. `"c"` or `"p"`) from an encoded OSC 52 query
/// sequence (raw or wrapped in `tmux` / GNU `screen` DCS passthrough), defaulting to `"c"`.
pub fn extract_query_target(query: &[u8]) -> &str {
    if let Some(pos) = query.windows(4).position(|w| w == b"]52;") {
        let rest = &query[pos + 4..];
        if let Some(semi) = rest.iter().position(|&b| b == b';')
            && let Ok(t) = core::str::from_utf8(&rest[..semi])
            && !t.is_empty()
        {
            return t;
        }
    }
    "c"
}

/// Returns `true` when an incoming OSC 52 reply `reply_target` addresses `expected` (or is empty).
#[inline]
pub fn target_matches(reply_target: &str, expected: &str) -> bool {
    reply_target.is_empty() || reply_target.contains(expected)
}

/// Decodes an OSC 52 Base64 reply payload into plain UTF-8 text (`Ok(None)` when empty).
///
/// Enforces `max_bytes` **before** allocating the decoded buffer, ignores harmless `\r`/`\n`
/// line wraps some terminals insert, rejects invalid Base64/UTF-8 and embedded NUL bytes.
pub fn decode_payload(payload: &str, max_bytes: usize) -> Result<Option<String>, Osc52Error> {
    if payload.is_empty() {
        return Ok(None);
    }
    // Strip optional line breaks (`\r`/`\n`) without allocating when none are present.
    let has_line_breaks = payload.as_bytes().iter().any(|&b| b == b'\r' || b == b'\n');
    let clean_owned;
    let clean: &[u8] = if has_line_breaks {
        let max_b64 = max_b64_bytes_for(max_bytes);
        let mut buf = Vec::with_capacity(payload.len().min(max_b64 + 4));
        for &b in payload.as_bytes() {
            if b == b'\r' || b == b'\n' {
                continue;
            }
            if buf.len() >= max_b64 {
                return Err(Osc52Error::TooLarge {
                    len: max_bytes.saturating_add(1),
                    max: max_bytes,
                });
            }
            buf.push(b);
        }
        clean_owned = buf;
        &clean_owned
    } else {
        let bytes = payload.as_bytes();
        if bytes.len() > max_b64_bytes_for(max_bytes) {
            return Err(Osc52Error::TooLarge {
                len: bytes.len().saturating_mul(3).div_ceil(4),
                max: max_bytes,
            });
        }
        bytes
    };

    if clean.is_empty() {
        return Ok(None);
    }

    let decoded = OSC52_B64_DECODER
        .decode(clean)
        .map_err(|_| Osc52Error::InvalidBase64)?;
    if decoded.len() > max_bytes {
        return Err(Osc52Error::TooLarge {
            len: decoded.len(),
            max: max_bytes,
        });
    }
    let text = String::from_utf8(decoded).map_err(|_| Osc52Error::InvalidUtf8)?;
    if validate_clipboard_text(&text).is_err() {
        return Err(Osc52Error::EmbeddedNul);
    }
    if text.is_empty() {
        Ok(None)
    } else {
        Ok(Some(text))
    }
}

/// Transport hook connecting [`Osc52Clipboard`] to a live terminal TTY / PTY driver.
pub trait Osc52Transport: Send + Sync {
    /// Writes a complete OSC 52 escape sequence to the terminal output stream.
    fn write_sequence(&self, seq: &[u8]) -> Result<(), NvModStatus>;

    /// Sends an OSC 52 query sequence and polls up to `timeout` for a raw Base64 reply payload.
    ///
    /// Returning `Ok(None)` indicates the terminal did not reply within `timeout` (non-fatal:
    /// [`Osc52Clipboard`] falls back to its local [`MemoryClipboard`] cache).
    fn query_sequence(
        &self,
        query: &[u8],
        timeout: Duration,
    ) -> Result<Option<String>, NvModStatus>;
}

/// Terminal [`ClipboardBackend`] using OSC 52 over an [`Osc52Transport`] with automatic local
/// [`MemoryClipboard`] fallback when OSC 52 reads time out or are disabled by the terminal.
pub struct Osc52Clipboard<T> {
    transport: T,
    target: Osc52Target,
    passthrough: Osc52Passthrough,
    max_bytes: usize,
    read_timeout: Duration,
    fallback: MemoryClipboard,
}

impl<T: Osc52Transport> Osc52Clipboard<T> {
    /// Creates an [`Osc52Clipboard`] with default system-clipboard targeting (`"c"`),
    /// environment-detected passthrough, [`OSC52_MAX_TEXT_BYTES`] cap, and
    /// [`OSC52_DEFAULT_READ_TIMEOUT`] read timeout.
    pub fn new(transport: T) -> Self {
        Self::with_config(
            transport,
            Osc52Target::Clipboard,
            Osc52Passthrough::detect_from_env(),
            OSC52_MAX_TEXT_BYTES,
            OSC52_DEFAULT_READ_TIMEOUT,
        )
    }

    /// Creates an [`Osc52Clipboard`] with explicit target, passthrough, size cap, and read timeout.
    pub fn with_config(
        transport: T,
        target: Osc52Target,
        passthrough: Osc52Passthrough,
        max_bytes: usize,
        read_timeout: Duration,
    ) -> Self {
        Self {
            transport,
            target,
            passthrough,
            max_bytes,
            read_timeout,
            fallback: MemoryClipboard::new(),
        }
    }

    /// Ingests an asynchronous or delayed OSC 52 reply payload received on the input stream,
    /// updating the local fallback cache so subsequent reads observe it immediately.
    pub fn ingest_reply(&self, payload: &str) -> Result<Option<String>, Osc52Error> {
        let decoded = decode_payload(payload, self.max_bytes)?;
        self.fallback.set_text(decoded.clone());
        Ok(decoded)
    }

    /// Returns the configured [`Osc52Target`].
    #[inline]
    pub const fn target(&self) -> Osc52Target {
        self.target
    }

    /// Borrows the local fallback [`MemoryClipboard`].
    #[inline]
    pub fn fallback(&self) -> &MemoryClipboard {
        &self.fallback
    }
}

impl<T: Osc52Transport> ClipboardBackend for Osc52Clipboard<T> {
    fn read_text(&self) -> Result<Option<String>, NvModStatus> {
        let query = encode_query(self.target, self.passthrough);
        match self.transport.query_sequence(&query, self.read_timeout) {
            Ok(Some(raw_b64)) => match decode_payload(&raw_b64, self.max_bytes) {
                Ok(decoded) => {
                    self.fallback.set_text(decoded.clone());
                    Ok(decoded)
                }
                Err(_) => self.fallback.read_text(),
            },
            Ok(None) | Err(_) => self.fallback.read_text(),
        }
    }

    fn write_text(&self, text: &str) -> Result<(), NvModStatus> {
        let seq = encode_write(text, self.target, self.passthrough, self.max_bytes)
            .map_err(NvModStatus::from)?;
        // Always update the local buffer so local paste still works when the terminal blocks
        // OSC 52 reads or drops writes.
        self.fallback.write_text(text)?;
        match self.transport.write_sequence(&seq) {
            Ok(()) | Err(NvModStatus::Unsupported) => Ok(()),
            Err(err) => Err(err),
        }
    }

    fn has_text(&self) -> Result<bool, NvModStatus> {
        // Non-blocking check against local cache to avoid stalling UI polls on a TTY round-trip.
        self.fallback.has_text()
    }

    fn clear(&self) -> Result<(), NvModStatus> {
        self.fallback.clear()?;
        let seq = encode_clear(self.target, self.passthrough);
        match self.transport.write_sequence(&seq) {
            Ok(()) | Err(NvModStatus::Unsupported) => Ok(()),
            Err(err) => Err(err),
        }
    }

    fn read_rich(&self) -> Result<Option<RichClipboardPayload>, NvModStatus> {
        let query = encode_query(self.target, self.passthrough);
        match self.transport.query_sequence(&query, self.read_timeout) {
            Ok(Some(raw_b64)) => match decode_payload(&raw_b64, self.max_bytes) {
                Ok(decoded) => {
                    if let Some(cached) = self.fallback.rich()
                        && cached.plain_text == decoded
                    {
                        return Ok(Some(cached));
                    }
                    self.fallback.set_text(decoded.clone());
                    Ok(decoded.map(|plain| RichClipboardPayload {
                        plain_text: Some(plain),
                        html: None,
                        rtf: None,
                    }))
                }
                Err(_) => self.fallback.read_rich(),
            },
            Ok(None) | Err(_) => self.fallback.read_rich(),
        }
    }

    fn write_rich(&self, payload: RichClipboardPayload) -> Result<(), NvModStatus> {
        crate::validate_rich_payload(&payload).map_err(NvModStatus::from)?;
        let seq = match payload.plain_text.as_deref() {
            Some(plain) => Some(
                encode_write(plain, self.target, self.passthrough, self.max_bytes)
                    .map_err(NvModStatus::from)?,
            ),
            None => None,
        };
        self.fallback.write_rich(payload)?;
        if let Some(seq) = seq {
            match self.transport.write_sequence(&seq) {
                Ok(()) | Err(NvModStatus::Unsupported) => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    fn has_format(&self, format: ClipboardFormat) -> Result<bool, NvModStatus> {
        match format {
            ClipboardFormat::PlainText => self.has_text(),
            ClipboardFormat::Html | ClipboardFormat::Rtf => self.fallback.has_format(format),
            ClipboardFormat::ImagePng | ClipboardFormat::FileList => Ok(false),
        }
    }

    fn read_image_png(&self) -> Result<Option<Vec<u8>>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn write_image_png(&self, _png: &[u8]) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn read_files(&self) -> Result<Option<Vec<String>>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn write_files(&self, _paths: Vec<String>) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
}

impl<T: Osc52Transport> ClipboardAsyncBackend for Osc52Clipboard<T> {}

#[cfg(test)]
mod tests;
