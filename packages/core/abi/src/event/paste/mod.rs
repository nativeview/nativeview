//! Zero-copy clipboard paste event payload wire format (`InteractionEvent::Paste`), bounded
//! ingress validation, and rich-HTML sanitization.
//!
//! # `NvEvent` 6-Word Payload Layout (`table == NV_TABLE_INTERACTION && event == Paste`)
//! - `payload[0]`: `paste_flags: u32` (`NV_PASTE_FLAG_*`)
//! - `payload[1]`: `file_count: u32` (`<= NV_PASTE_MAX_FILES`)
//! - `payload[2]`: `text_len: u32` (UTF-8 byte length of plain text)
//! - `payload[3]`: `html_len: u32` (UTF-8 byte length of raw HTML)
//! - `payload[4..6]`: reserved (`0`)
//! - `bytes`: empty when `text_len == 0 && html_len == 0 && file_count == 0`, else contiguous
//!   little-endian binary record:
//!   `[magic: u32][text_len: u32][html_len: u32][file_count: u32][text UTF-8][html UTF-8]`
//!   followed by `file_count` records of
//!   `[name_len: u32][mime_len: u32][data_len: u32][name UTF-8][mime UTF-8][data bytes]`.

mod sanitize;

use std::borrow::Cow;

use crate::id::{EventFlags, NodeId, SurfaceId, TimestampUs};
use crate::num::starts_with_ignore_ascii_case;

use super::{
    EventBatchBuf, EventValidationError, InteractionEvent, NvEvent, NV_TABLE_INTERACTION,
};

pub use sanitize::sanitize_paste_html;

nativeview_abi_macros::abi_consts! {
    pub(crate) const PASTE_ABI_CONSTS;

    /// Magic word (`"PAST"` = `0x5041_5354`) starting a non-empty binary paste payload.
    #[nativeview_abi(hex)]
    pub const NV_PASTE_WIRE_MAGIC: u32 = 0x5041_5354;
    /// Fixed binary header size in bytes (`magic + text_len + html_len + file_count`).
    pub const NV_PASTE_HEADER_BYTES: u32 = 16;
    /// Per-file binary header size in bytes (`name_len + mime_len + data_len`).
    pub const NV_PASTE_FILE_HEADER_BYTES: u32 = 12;
    /// Hard ingress cap on pasted file/image entries per paste event (`64`).
    pub const NV_PASTE_MAX_FILES: u32 = 64;
    /// Hard ingress cap on serialized paste payload byte size (`8 MiB`).
    pub const NV_PASTE_MAX_PAYLOAD_BYTES: u32 = 8 * 1024 * 1024;
    /// Paste payload flag bit 0: plain text was supplied (`Some(...)`, even if empty).
    #[nativeview_abi(hex)]
    pub const NV_PASTE_FLAG_HAS_TEXT: u32 = 1 << 0;
    /// Paste payload flag bit 1: HTML markup was supplied (`Some(...)`).
    #[nativeview_abi(hex)]
    pub const NV_PASTE_FLAG_HAS_HTML: u32 = 1 << 1;
    /// Paste payload flag bit 2: at least one pasted file or image entry is attached.
    #[nativeview_abi(hex)]
    pub const NV_PASTE_FLAG_HAS_FILES: u32 = 1 << 2;
    /// Paste payload flag bit 3: host truncated excess files/bytes past ABI limits.
    #[nativeview_abi(hex)]
    pub const NV_PASTE_FLAG_TRUNCATED: u32 = 1 << 3;
}

/// Hard ingress cap on pasted file entries per event (`64`).
pub const MAX_PASTE_FILES: usize = NV_PASTE_MAX_FILES as usize;

/// Hard ingress cap on serialized paste payload byte length (`8 MiB`).
pub const MAX_PASTE_PAYLOAD_BYTES: usize = NV_PASTE_MAX_PAYLOAD_BYTES as usize;

const PASTE_KNOWN_FLAGS: u32 = NV_PASTE_FLAG_HAS_TEXT
    | NV_PASTE_FLAG_HAS_HTML
    | NV_PASTE_FLAG_HAS_FILES
    | NV_PASTE_FLAG_TRUNCATED;

const PASTE_FORBIDDEN_EVENT_FLAGS: u32 = EventFlags::UTF8_BYTES.0
    | EventFlags::INLINE_KEY_UTF8.0
    | EventFlags::KEY_SPLIT_BYTES.0
    | EventFlags::CUSTOM_NAMED.0
    | EventFlags::TARGET_LOCAL_NORM.0
    | EventFlags::RAW_POINTER.0
    | EventFlags::POINTER_EXT.0
    | EventFlags::SCRUB.0;

/// One borrowed file or image entry to serialize into an [`InteractionEvent::Paste`] event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasteFileInput<'a> {
    /// File name (may be empty for unnamed pasted images such as screenshots).
    pub name: &'a str,
    /// MIME type (e.g. `"image/png"`, `"application/pdf"`).
    pub mime: &'a str,
    /// Raw file bytes borrowed directly without an intermediate copy.
    pub bytes: &'a [u8],
}

/// Input fields for pushing an [`InteractionEvent::Paste`] event into [`EventBatchBuf`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasteEventInput<'a> {
    /// Target surface identifier.
    pub surface: SurfaceId,
    /// Target node identifier.
    pub node: NodeId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Optional plain-text clipboard content (`text/plain`).
    pub text: Option<&'a str>,
    /// Optional rich HTML clipboard content (`text/html`).
    pub html: Option<&'a str>,
    /// Optional slice of pasted file or image entries.
    pub files: &'a [PasteFileInput<'a>],
    /// `true` when the host omitted additional files or bytes that exceeded paste caps.
    pub truncated: bool,
    /// Modifier and framing flags (`NO_BUBBLE`, modifiers, `IN_TEXT_INPUT`).
    pub flags: EventFlags,
}

impl<'a> PasteEventInput<'a> {
    /// Creates a plain-text-only paste event input.
    #[inline]
    pub const fn text(
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: &'a str,
    ) -> Self {
        Self {
            surface,
            node,
            timestamp,
            text: Some(text),
            html: None,
            files: &[],
            truncated: false,
            flags: EventFlags::EMPTY,
        }
    }
}

/// Zero-copy borrowed reference to one pasted file or image inside [`PastePayloadView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasteFileRef<'a> {
    /// Validated UTF-8 file name (may be empty for clipboard bitmaps).
    pub name: &'a str,
    /// Validated UTF-8 MIME type (e.g. `"image/png"`).
    pub mime: &'a str,
    /// Borrowed raw file bytes inside the event batch arena.
    pub bytes: &'a [u8],
}

impl<'a> PasteFileRef<'a> {
    /// Returns `true` when [`Self::mime`] starts with `"image/"` (ASCII case-insensitive).
    #[inline]
    pub fn is_image(&self) -> bool {
        starts_with_ignore_ascii_case(self.mime, "image/")
    }
}

/// Zero-cost byte length of a validated paste text/HTML span.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct PasteByteLen(usize);

impl PasteByteLen {
    #[inline(always)]
    const fn raw(self) -> usize {
        self.0
    }
}

/// Zero-copy, zero-allocation view over a validated [`InteractionEvent::Paste`] payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PastePayloadView<'a> {
    bytes: &'a [u8],
    flags: u32,
    text_len: PasteByteLen,
    html_len: PasteByteLen,
    file_count: usize,
}

impl<'a> PastePayloadView<'a> {
    /// Constructs a view from an already ingress-validated `InteractionEvent::Paste` event.
    #[inline]
    pub(crate) const fn from_validated(ev: &NvEvent, bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            flags: ev.payload[0],
            file_count: ev.payload[1] as usize,
            text_len: PasteByteLen(ev.payload[2] as usize),
            html_len: PasteByteLen(ev.payload[3] as usize),
        }
    }

    /// Raw `NV_PASTE_FLAG_*` bitmask.
    #[inline(always)]
    pub const fn flags(&self) -> u32 {
        self.flags
    }

    /// Returns `true` when the host truncated files/bytes past ABI payload limits.
    #[inline(always)]
    pub const fn is_truncated(&self) -> bool {
        (self.flags & NV_PASTE_FLAG_TRUNCATED) != 0
    }

    /// Returns the number of attached pasted files/images.
    #[inline(always)]
    pub const fn file_count(&self) -> usize {
        self.file_count
    }

    /// Returns `true` when the paste carries no text, no HTML, and zero files.
    #[inline(always)]
    pub const fn is_empty(&self) -> bool {
        self.text_len.raw() == 0
            && self.html_len.raw() == 0
            && self.file_count == 0
            && (self.flags & (NV_PASTE_FLAG_HAS_TEXT | NV_PASTE_FLAG_HAS_HTML | NV_PASTE_FLAG_HAS_FILES))
                == 0
    }

    /// Zero-copy plain-text payload (`None` when the clipboard provided no `text/plain`).
    #[inline]
    pub fn text(&self) -> Option<&'a str> {
        if self.text_len.raw() == 0 {
            return ((self.flags & NV_PASTE_FLAG_HAS_TEXT) != 0).then_some("");
        }
        let start = NV_PASTE_HEADER_BYTES as usize;
        let end = start.checked_add(self.text_len.raw())?;
        let slice = self.bytes.get(start..end)?;
        // SAFETY: Validated as UTF-8 in `validate_paste_event` at ingress.
        Some(unsafe { core::str::from_utf8_unchecked(slice) })
    }

    /// Zero-copy raw opt-in HTML payload (`None` when the clipboard provided no `text/html`).
    #[inline]
    pub fn html_raw(&self) -> Option<&'a str> {
        if self.html_len.raw() == 0 {
            return ((self.flags & NV_PASTE_FLAG_HAS_HTML) != 0).then_some("");
        }
        let start = (NV_PASTE_HEADER_BYTES as usize).checked_add(self.text_len.raw())?;
        let end = start.checked_add(self.html_len.raw())?;
        let slice = self.bytes.get(start..end)?;
        // SAFETY: Validated as UTF-8 in `validate_paste_event` at ingress.
        Some(unsafe { core::str::from_utf8_unchecked(slice) })
    }

    /// Sanitized rich HTML payload stripping scripts, event handlers, and unsafe URLs.
    ///
    /// Returns [`Cow::Borrowed`] with zero heap allocations when the HTML is already clean.
    #[inline]
    pub fn html_sanitized(&self) -> Option<Cow<'a, str>> {
        self.html_raw().map(sanitize_paste_html)
    }

    /// Zero-allocation iterator over every pasted file or image entry.
    #[inline]
    pub fn files(&self) -> PasteFilesIter<'a> {
        let start = if self.file_count == 0 {
            self.bytes.len()
        } else {
            (NV_PASTE_HEADER_BYTES as usize)
                .saturating_add(self.text_len.raw())
                .saturating_add(self.html_len.raw())
        };
        PasteFilesIter {
            bytes: self.bytes.get(start..).unwrap_or(&[]),
            remaining: self.file_count,
        }
    }

    /// Zero-allocation iterator over pasted image entries (`mime` starting with `"image/"`).
    #[inline]
    pub fn images(&self) -> impl Iterator<Item = PasteFileRef<'a>> {
        self.files().filter(PasteFileRef::is_image)
    }
}

/// Zero-allocation iterator over [`PasteFileRef`] entries inside a [`PastePayloadView`].
#[derive(Debug, Clone)]
pub struct PasteFilesIter<'a> {
    bytes: &'a [u8],
    remaining: usize,
}

impl<'a> Iterator for PasteFilesIter<'a> {
    type Item = PasteFileRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let hdr = self.bytes.get(..NV_PASTE_FILE_HEADER_BYTES as usize)?;
        let name_len = read_u32_le(hdr, 0) as usize;
        let mime_len = read_u32_le(hdr, 4) as usize;
        let data_len = read_u32_le(hdr, 8) as usize;
        let cursor = NV_PASTE_FILE_HEADER_BYTES as usize;
        let name_end = cursor.checked_add(name_len)?;
        let name_bytes = self.bytes.get(cursor..name_end)?;
        let mime_end = name_end.checked_add(mime_len)?;
        let mime_bytes = self.bytes.get(name_end..mime_end)?;
        let data_end = mime_end.checked_add(data_len)?;
        let data = self.bytes.get(mime_end..data_end)?;
        let cursor = data_end;
        self.bytes = self.bytes.get(cursor..).unwrap_or(&[]);
        self.remaining -= 1;
        // SAFETY: `name_bytes` was validated as UTF-8 in `validate_paste_event`.
        let name = unsafe { core::str::from_utf8_unchecked(name_bytes) };
        // SAFETY: `mime_bytes` was validated as UTF-8 in `validate_paste_event`.
        let mime = unsafe { core::str::from_utf8_unchecked(mime_bytes) };
        Some(PasteFileRef { name, mime, bytes: data })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for PasteFilesIter<'_> {}

#[inline(always)]
fn read_u32_le(slice: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([slice[off], slice[off + 1], slice[off + 2], slice[off + 3]])
}

#[inline(always)]
fn write_u32_le(dst: &mut [u8], off: usize, v: u32) {
    dst[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn validate_utf8_span(
    index: usize,
    slice: &[u8],
    cursor: &mut usize,
    len: usize,
) -> Result<(), EventValidationError> {
    let end = cursor
        .checked_add(len)
        .ok_or(EventValidationError::InvalidPaste { index })?;
    let sub = slice
        .get(*cursor..end)
        .ok_or(EventValidationError::InvalidPaste { index })?;
    if core::str::from_utf8(sub).is_err() {
        return Err(EventValidationError::InvalidUtf8 { index });
    }
    *cursor = end;
    Ok(())
}

/// Validates an [`InteractionEvent::Paste`] event record and binary payload in one linear pass.
pub(crate) fn validate_paste_event(
    index: usize,
    ev: &NvEvent,
    slice: &[u8],
) -> Result<(), EventValidationError> {
    if ev.table != NV_TABLE_INTERACTION || ev.event != InteractionEvent::Paste.event_id() {
        return Ok(());
    }
    if (ev.flags.0 & PASTE_FORBIDDEN_EVENT_FLAGS) != 0 {
        return Err(EventValidationError::ConflictingFlags { index });
    }
    let (paste_flags, file_count, text_len, html_len) =
        (ev.payload[0], ev.payload[1], ev.payload[2], ev.payload[3]);
    if (paste_flags & !PASTE_KNOWN_FLAGS) != 0
        || ev.payload[4] != 0
        || ev.payload[5] != 0
        || file_count > NV_PASTE_MAX_FILES
        || (text_len > 0 && (paste_flags & NV_PASTE_FLAG_HAS_TEXT) == 0)
        || (html_len > 0 && (paste_flags & NV_PASTE_FLAG_HAS_HTML) == 0)
        || ((file_count > 0) != ((paste_flags & NV_PASTE_FLAG_HAS_FILES) != 0))
    {
        return Err(EventValidationError::InvalidPaste { index });
    }
    if slice.len() > MAX_PASTE_PAYLOAD_BYTES {
        return Err(EventValidationError::PastePayloadTooLarge {
            index,
            len: slice.len(),
            max: MAX_PASTE_PAYLOAD_BYTES,
        });
    }
    if file_count == 0 && text_len == 0 && html_len == 0 {
        return if slice.is_empty() {
            Ok(())
        } else {
            Err(EventValidationError::InvalidPaste { index })
        };
    }
    if slice.is_empty() {
        return Err(EventValidationError::InvalidPaste { index });
    }
    if slice.len() < NV_PASTE_HEADER_BYTES as usize
        || read_u32_le(slice, 0) != NV_PASTE_WIRE_MAGIC
        || read_u32_le(slice, 4) != text_len
        || read_u32_le(slice, 8) != html_len
        || read_u32_le(slice, 12) != file_count
    {
        return Err(EventValidationError::InvalidPaste { index });
    }
    let mut cursor = NV_PASTE_HEADER_BYTES as usize;
    validate_utf8_span(index, slice, &mut cursor, text_len as usize)?;
    validate_utf8_span(index, slice, &mut cursor, html_len as usize)?;

    for _ in 0..file_count {
        let fhdr = slice
            .get(cursor..cursor + NV_PASTE_FILE_HEADER_BYTES as usize)
            .ok_or(EventValidationError::InvalidPaste { index })?;
        let (nlen, mlen, dlen) = (
            read_u32_le(fhdr, 0) as usize,
            read_u32_le(fhdr, 4) as usize,
            read_u32_le(fhdr, 8) as usize,
        );
        cursor += NV_PASTE_FILE_HEADER_BYTES as usize;
        validate_utf8_span(index, slice, &mut cursor, nlen)?;
        validate_utf8_span(index, slice, &mut cursor, mlen)?;
        let d_end = cursor
            .checked_add(dlen)
            .ok_or(EventValidationError::InvalidPaste { index })?;
        if d_end > slice.len() {
            return Err(EventValidationError::InvalidPaste { index });
        }
        cursor = d_end;
    }
    if cursor != slice.len() {
        return Err(EventValidationError::InvalidPaste { index });
    }
    Ok(())
}

impl EventBatchBuf {
    /// Serializes a paste event directly into this batch's companion byte arena without staging
    /// file buffers: `files` supplies `(name, mime, byte_len)` for each entry, and
    /// `write_file(file_idx, dst)` writes each file's bytes straight into the final arena slice.
    #[allow(clippy::too_many_arguments)]
    pub fn try_push_paste_in_place<F>(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        text: Option<&str>,
        html: Option<&str>,
        files: &[(&str, &str, usize)],
        truncated: bool,
        flags: EventFlags,
        mut write_file: F,
    ) -> Result<usize, EventValidationError>
    where
        F: FnMut(usize, &mut [u8]),
    {
        let index = self.events.len();
        if files.len() > MAX_PASTE_FILES {
            return Err(EventValidationError::InvalidPaste { index });
        }
        let text_bytes = text.map_or(&[][..], str::as_bytes);
        let html_bytes = html.map_or(&[][..], str::as_bytes);
        let mut paste_flags = 0u32;
        if text.is_some() { paste_flags |= NV_PASTE_FLAG_HAS_TEXT; }
        if html.is_some() { paste_flags |= NV_PASTE_FLAG_HAS_HTML; }
        if !files.is_empty() { paste_flags |= NV_PASTE_FLAG_HAS_FILES; }
        if truncated { paste_flags |= NV_PASTE_FLAG_TRUNCATED; }
        let too_large = |len| EventValidationError::PastePayloadTooLarge {
            index,
            len,
            max: MAX_PASTE_PAYLOAD_BYTES,
        };
        let has_wire_body = !text_bytes.is_empty() || !html_bytes.is_empty() || !files.is_empty();
        let total_len = if !has_wire_body {
            0usize
        } else {
            let mut sum = (NV_PASTE_HEADER_BYTES as usize)
                .checked_add(text_bytes.len())
                .and_then(|n| n.checked_add(html_bytes.len()))
                .ok_or_else(|| too_large(usize::MAX))?;
            for &(name, mime, data_len) in files {
                sum = sum
                    .checked_add(NV_PASTE_FILE_HEADER_BYTES as usize)
                    .and_then(|n| n.checked_add(name.len()))
                    .and_then(|n| n.checked_add(mime.len()))
                    .and_then(|n| n.checked_add(data_len))
                    .ok_or_else(|| too_large(usize::MAX))?;
            }
            if sum > MAX_PASTE_PAYLOAD_BYTES {
                return Err(too_large(sum));
            }
            sum
        };

        let text_len_u32 = u32::try_from(text_bytes.len())
            .map_err(|_| EventValidationError::BytesLengthOverflow)?;
        let html_len_u32 = u32::try_from(html_bytes.len())
            .map_err(|_| EventValidationError::BytesLengthOverflow)?;
        let file_count_u32 = files.len() as u32;
        let ev_flags = EventFlags(flags.0 & !PASTE_FORBIDDEN_EVENT_FLAGS);
        let ev = NvEvent::new(
            NV_TABLE_INTERACTION,
            surface,
            node,
            timestamp,
            InteractionEvent::Paste.event_id(),
        )
        .with_flags(ev_flags)
        .with_payload([paste_flags, file_count_u32, text_len_u32, html_len_u32, 0, 0]);

        self.try_push_raw_in_place(ev, total_len, |dst| {
            if total_len == 0 {
                return;
            }
            write_u32_le(dst, 0, NV_PASTE_WIRE_MAGIC);
            write_u32_le(dst, 4, text_len_u32);
            write_u32_le(dst, 8, html_len_u32);
            write_u32_le(dst, 12, file_count_u32);
            let mut cursor = NV_PASTE_HEADER_BYTES as usize;
            dst[cursor..cursor + text_bytes.len()].copy_from_slice(text_bytes);
            cursor += text_bytes.len();
            dst[cursor..cursor + html_bytes.len()].copy_from_slice(html_bytes);
            cursor += html_bytes.len();
            for (file_idx, &(name, mime, data_len)) in files.iter().enumerate() {
                let (nb, mb) = (name.as_bytes(), mime.as_bytes());
                write_u32_le(dst, cursor, nb.len() as u32);
                write_u32_le(dst, cursor + 4, mb.len() as u32);
                write_u32_le(dst, cursor + 8, data_len as u32);
                cursor += NV_PASTE_FILE_HEADER_BYTES as usize;
                dst[cursor..cursor + nb.len()].copy_from_slice(nb);
                cursor += nb.len();
                dst[cursor..cursor + mb.len()].copy_from_slice(mb);
                cursor += mb.len();
                write_file(file_idx, &mut dst[cursor..cursor + data_len]);
                cursor += data_len;
            }
        })?;
        Ok(index)
    }

    /// Serializes a paste event directly into this batch's companion byte arena (zero extra copy),
    /// returning the pushed event index or an [`EventValidationError`] if ABI caps are exceeded.
    pub fn try_push_paste(
        &mut self,
        input: PasteEventInput<'_>,
    ) -> Result<usize, EventValidationError> {
        if input.files.len() > MAX_PASTE_FILES {
            return Err(EventValidationError::InvalidPaste { index: self.events.len() });
        }
        let mut meta = [("", "", 0usize); MAX_PASTE_FILES];
        for (slot, f) in meta.iter_mut().zip(input.files.iter()) {
            *slot = (f.name, f.mime, f.bytes.len());
        }
        self.try_push_paste_in_place(
            input.surface,
            input.node,
            input.timestamp,
            input.text,
            input.html,
            &meta[..input.files.len()],
            input.truncated,
            input.flags,
            |i, dst| dst.copy_from_slice(input.files[i].bytes),
        )
    }

    /// Pushes an [`InteractionEvent::Paste`] event, returning `false` if ABI limits are exceeded.
    #[inline]
    pub fn push_paste(&mut self, input: PasteEventInput<'_>) -> bool {
        self.try_push_paste(input).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_roundtrip_text_html_and_files() {
        let mut buf = EventBatchBuf::new();
        let png = [0x89u8, b'P', b'N', b'G', 1, 2, 3, 4];
        let pdf = *b"%PDF";
        let files = [
            PasteFileInput { name: "shot.png", mime: "image/png", bytes: &png },
            PasteFileInput { name: "doc.pdf", mime: "application/pdf", bytes: &pdf },
        ];
        let idx = buf
            .try_push_paste(PasteEventInput {
                surface: SurfaceId::ROOT,
                node: NodeId::new(5, 1),
                timestamp: TimestampUs(42),
                text: Some("hello world"),
                html: Some("<p><b>hello</b> <script>alert(1)</script><a href=\"javascript:evil()\">x</a></p>"),
                files: &files,
                truncated: false,
                flags: EventFlags::EMPTY,
            })
            .expect("push paste");
        assert_eq!(idx, 0);

        let validated = buf.as_validated();
        let ev = validated.get(0).expect("event 0");
        assert_eq!(ev.interaction(), Some(InteractionEvent::Paste));
        let view = ev.paste_payload().expect("paste view");
        assert_eq!(view.text(), Some("hello world"));
        assert_eq!(
            view.html_raw(),
            Some("<p><b>hello</b> <script>alert(1)</script><a href=\"javascript:evil()\">x</a></p>")
        );
        assert_eq!(
            view.html_sanitized().as_deref(),
            Some("<p><b>hello</b> <a>x</a></p>")
        );
        assert_eq!(view.file_count(), 2);
        let collected: Vec<_> = view.files().collect();
        assert_eq!(collected.len(), 2);
        assert_eq!(collected[0], PasteFileRef { name: "shot.png", mime: "image/png", bytes: &png });
        assert_eq!(collected[1], PasteFileRef { name: "doc.pdf", mime: "application/pdf", bytes: &pdf });
        let imgs: Vec<_> = view.images().collect();
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].name, "shot.png");
    }

    #[test]
    fn paste_validation_rejects_oversize_and_corrupt_wire() {
        let mut buf = EventBatchBuf::new();
        let too_many: Vec<PasteFileInput<'_>> = (0..MAX_PASTE_FILES + 1)
            .map(|_| PasteFileInput { name: "a", mime: "text/plain", bytes: b"x" })
            .collect();
        let inp = PasteEventInput {
            surface: SurfaceId::ROOT, node: NodeId::new(1, 1), timestamp: TimestampUs::ZERO,
            text: None, html: None, files: &too_many, truncated: false, flags: EventFlags::EMPTY,
        };
        assert!(matches!(buf.try_push_paste(inp), Err(EventValidationError::InvalidPaste { index: 0 })));
        let mut bad_ev = NvEvent::new(
            NV_TABLE_INTERACTION, SurfaceId::ROOT, NodeId::new(1, 1),
            TimestampUs::ZERO, InteractionEvent::Paste.event_id(),
        );
        bad_ev.payload = [NV_PASTE_FLAG_HAS_TEXT, 0, 2, 0, 0, 0];
        let mut bad_bytes = vec![0u8; 18];
        bad_bytes[16..18].copy_from_slice(b"hi");
        assert!(matches!(buf.try_push_raw(bad_ev, &bad_bytes), Err(EventValidationError::InvalidPaste { .. })));
        // Presence flag mismatch (text_len > 0 without HAS_TEXT, or HAS_FILES with file_count == 0) rejected.
        let mut missing_flag = bad_ev;
        missing_flag.payload = [0, 0, 2, 0, 0, 0];
        write_u32_le(&mut bad_bytes, 0, NV_PASTE_WIRE_MAGIC);
        write_u32_le(&mut bad_bytes, 4, 2);
        assert!(matches!(buf.try_push_raw(missing_flag, &bad_bytes), Err(EventValidationError::InvalidPaste { .. })));
        let mut phantom_file = bad_ev;
        phantom_file.payload = [NV_PASTE_FLAG_HAS_FILES, 0, 0, 0, 0, 0];
        assert!(matches!(buf.try_push_raw(phantom_file, &[]), Err(EventValidationError::InvalidPaste { .. })));
        // Empty string `Some("")` with HAS_TEXT is preserved cleanly with 0 arena bytes.
        buf.clear();
        buf.try_push_paste(PasteEventInput::text(SurfaceId::ROOT, NodeId::new(1, 1), TimestampUs::ZERO, ""))
            .expect("empty text paste");
        let empty_ev = buf.as_validated().get(0).expect("ev");
        assert!(empty_ev.bytes().is_empty());
        assert_eq!(empty_ev.paste_payload().expect("view").text(), Some(""));
    }
}
