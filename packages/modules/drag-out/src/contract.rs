//! Shared contract validation for [`DragOutSpec`](crate::DragOutSpec).
//!
//! Enforces strict payload bounds, portable filename hygiene, safe URI allowlisting, MIME syntax
//! checks, and RGBA preview dimension overflow guards across Rust and every native/Web host.

use nativeview_abi::NvModStatus;

use crate::spec::{
    DragItemKind, DragOutContract, DragOutItem, DragOutRequest, DragOutResult, DragPreview,
    DragPreviewKind,
};

/// Allowed-operation bit: Copy (`1 << 0`).
pub const ALLOW_COPY: u8 = 1 << 0;
/// Allowed-operation bit: Move (`1 << 1`).
pub const ALLOW_MOVE: u8 = 1 << 1;
/// Allowed-operation bit: Link (`1 << 2`).
pub const ALLOW_LINK: u8 = 1 << 2;
/// Allowed-operation mask permitting Copy, Move, and Link (`0x07`).
pub const ALLOW_ALL: u8 = ALLOW_COPY | ALLOW_MOVE | ALLOW_LINK;

/// Maximum number of items in a single cross-app drag-out session.
pub const MAX_DRAG_OUT_ITEMS: usize = 64;
/// Maximum UTF-8 byte length of a MIME type token (`type/subtype`).
pub const MAX_MIME_TYPE_BYTES: usize = 128;
/// Maximum UTF-8 byte length of a single text item (`1 MiB`).
pub const MAX_DRAG_OUT_TEXT_BYTES: usize = 1024 * 1024;
/// Maximum UTF-8 byte length of a URI item (`8 KiB`).
pub const MAX_DRAG_OUT_URI_BYTES: usize = 8 * 1024;
/// Maximum UTF-8 byte length of a local file path (`4 KiB`).
pub const MAX_DRAG_OUT_PATH_BYTES: usize = 4096;
/// Maximum UTF-8 byte length of a portable filename component.
pub const MAX_DRAG_OUT_FILENAME_BYTES: usize = 255;
/// Maximum binary payload size per item (`16 MiB`).
pub const MAX_DRAG_OUT_ITEM_BYTES: usize = 16 * 1024 * 1024;
/// Maximum custom preview bitmap/encoded byte size (`4 MiB`).
pub const MAX_DRAG_PREVIEW_BYTES: usize = 4 * 1024 * 1024;
/// Maximum custom preview width or height in pixels.
pub const MAX_DRAG_PREVIEW_DIM: u32 = 1024;
/// Maximum UTF-8 byte length of a `LabelBadge` preview label.
pub const MAX_DRAG_PREVIEW_LABEL_BYTES: usize = 256;

#[inline]
const fn is_ascii_control(b: u8) -> bool {
    b < 0x20 || b == 0x7F
}

#[inline]
const fn is_mime_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'!' | b'#' | b'$' | b'&' | b'-' | b'^' | b'_' | b'.' | b'+')
}

/// Validates a MIME type (`type/subtype`, ASCII token chars only, no parameters, `<= 128` bytes).
#[inline]
pub fn validate_mime_type(mime: &str) -> Result<(), NvModStatus> {
    let bytes = mime.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_MIME_TYPE_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    let Some(slash) = bytes.iter().position(|&b| b == b'/') else {
        return Err(NvModStatus::InvalidArg);
    };
    if slash == 0 || slash + 1 >= bytes.len() {
        return Err(NvModStatus::InvalidArg);
    }
    if !bytes[..slash].iter().copied().all(is_mime_token_char) {
        return Err(NvModStatus::InvalidArg);
    }
    if !bytes[slash + 1..].iter().copied().all(is_mime_token_char) {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates a single portable filename component (no `/`, `\`, `:`, `..`, NUL, or control chars).
#[inline]
pub fn validate_filename(name: &str) -> Result<(), NvModStatus> {
    if name.is_empty()
        || name.len() > MAX_DRAG_OUT_FILENAME_BYTES
        || name == "."
        || name == ".."
    {
        return Err(NvModStatus::InvalidArg);
    }
    if name
        .bytes()
        .any(|b| is_ascii_control(b) || b == b'/' || b == b'\\' || b == b':')
    {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates a URI for cross-app drag-out: allowlists only `https://`, `http://`, and `mailto:`
/// (rejecting `file:`, `javascript:`, `vbscript:`, `data:`, embedded whitespace, and controls).
#[inline]
pub fn validate_drag_uri(uri: &str) -> Result<(), NvModStatus> {
    if uri.is_empty() || uri.len() > MAX_DRAG_OUT_URI_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    if uri.bytes().any(|b| b <= 0x20 || b == 0x7F) {
        return Err(NvModStatus::InvalidArg);
    }
    let bytes = uri.as_bytes();
    let allowed = (bytes.len() > 8
        && bytes[..8].eq_ignore_ascii_case(b"https://")
        && !matches!(bytes[8], b'/' | b'?' | b'#'))
        || (bytes.len() > 7
            && bytes[..7].eq_ignore_ascii_case(b"http://")
            && !matches!(bytes[7], b'/' | b'?' | b'#'))
        || (bytes.len() > 7 && bytes[..7].eq_ignore_ascii_case(b"mailto:"));
    if !allowed {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

#[inline]
const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[inline]
fn is_windows_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

fn percent_decode_into<'a>(input: &str, scratch: &'a mut [u8]) -> Result<&'a str, NvModStatus> {
    let bytes = input.as_bytes();
    let mut n = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(NvModStatus::InvalidArg);
            }
            let hi = hex_nibble(bytes[i + 1]).ok_or(NvModStatus::InvalidArg)?;
            let lo = hex_nibble(bytes[i + 2]).ok_or(NvModStatus::InvalidArg)?;
            i += 3;
            (hi << 4) | lo
        } else {
            let b = bytes[i];
            i += 1;
            b
        };
        if b == 0 || is_ascii_control(b) || n >= scratch.len() {
            return Err(NvModStatus::InvalidArg);
        }
        scratch[n] = b;
        n += 1;
    }
    std::str::from_utf8(&scratch[..n]).map_err(|_| NvModStatus::InvalidArg)
}

fn file_url_to_local<'a>(
    path: &'a str,
    scratch: &'a mut [u8; MAX_DRAG_OUT_PATH_BYTES],
) -> Result<&'a str, NvModStatus> {
    let bytes = path.as_bytes();
    if bytes.len() < 5 || !bytes[..5].eq_ignore_ascii_case(b"file:") {
        return Ok(path);
    }
    if bytes.len() < 7 || !bytes[..7].eq_ignore_ascii_case(b"file://") {
        return Err(NvModStatus::InvalidArg);
    }
    let rest = &path[7..];
    let path_part = if rest.starts_with('/') {
        rest
    } else if rest.len() >= 10 && rest[..10].eq_ignore_ascii_case("localhost/") {
        &rest[9..]
    } else {
        return Err(NvModStatus::InvalidArg);
    };
    let decoded = percent_decode_into(path_part, scratch)?;
    if decoded.len() >= 3 && decoded.as_bytes()[0] == b'/' && is_windows_drive_path(&decoded[1..]) {
        Ok(&decoded[1..])
    } else {
        Ok(decoded)
    }
}

fn validate_local_absolute(path: &str) -> Result<(), NvModStatus> {
    if path.is_empty() || path.bytes().any(is_ascii_control) {
        return Err(NvModStatus::InvalidArg);
    }
    if !(path.starts_with('/') || is_windows_drive_path(path)) {
        return Err(NvModStatus::InvalidArg);
    }
    if path.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Validates an absolute local filesystem path (POSIX `/...`, Windows `C:\...`/`C:/...`, or a
/// `file:` URL with an empty or `localhost` host) with zero `..` traversal segments, zero control
/// characters, and safe percent-decoding.
#[inline]
pub fn validate_file_path(path: &str) -> Result<(), NvModStatus> {
    if path.is_empty()
        || path.len() > MAX_DRAG_OUT_PATH_BYTES
        || path.bytes().any(is_ascii_control)
    {
        return Err(NvModStatus::InvalidArg);
    }
    let mut scratch = [0u8; MAX_DRAG_OUT_PATH_BYTES];
    validate_local_absolute(file_url_to_local(path, &mut scratch)?)
}

/// Normalizes a validated local path or `file:` URL into a canonical filesystem path.
pub fn normalize_file_path(path: &str) -> Result<String, NvModStatus> {
    validate_file_path(path)?;
    let mut scratch = [0u8; MAX_DRAG_OUT_PATH_BYTES];
    Ok(file_url_to_local(path, &mut scratch)?.to_owned())
}

/// Validates `req` and rewrites every [`DragItemKind::File`] path to a canonical local path.
pub fn normalize_drag_out_request(req: &mut DragOutRequest) -> Result<(), NvModStatus> {
    validate_drag_out_request(req)?;
    for item in &mut req.items {
        if item.kind == DragItemKind::File
            && let Some(ref path) = item.text
        {
            item.text = Some(normalize_file_path(path)?);
        }
    }
    Ok(())
}

/// Validates a single [`DragOutItem`].
pub fn validate_drag_item(item: &DragOutItem) -> Result<(), NvModStatus> {
    if let Some(ref name) = item.filename {
        validate_filename(name)?;
    }
    if !item.mime_type.is_empty() {
        validate_mime_type(&item.mime_type)?;
    }

    match item.kind {
        DragItemKind::Text => {
            let Some(ref text) = item.text else {
                return Err(NvModStatus::InvalidArg);
            };
            if text.is_empty()
                || text.len() > MAX_DRAG_OUT_TEXT_BYTES
                || text.as_bytes().contains(&0)
            {
                return Err(NvModStatus::InvalidArg);
            }
        }
        DragItemKind::Uri => {
            let Some(ref uri) = item.text else {
                return Err(NvModStatus::InvalidArg);
            };
            validate_drag_uri(uri)?;
        }
        DragItemKind::File => {
            let Some(ref path) = item.text else {
                return Err(NvModStatus::InvalidArg);
            };
            validate_file_path(path)?;
        }
        DragItemKind::Image => {
            if item.bytes.is_empty() || item.bytes.len() > MAX_DRAG_OUT_ITEM_BYTES {
                return Err(NvModStatus::InvalidArg);
            }
            if !item
                .mime_type
                .get(..6)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("image/"))
            {
                return Err(NvModStatus::InvalidArg);
            }
        }
        DragItemKind::Bytes => {
            if item.bytes.is_empty()
                || item.bytes.len() > MAX_DRAG_OUT_ITEM_BYTES
                || item.mime_type.is_empty()
            {
                return Err(NvModStatus::InvalidArg);
            }
        }
    }
    Ok(())
}

/// Validates a custom [`DragPreview`].
pub fn validate_drag_preview(preview: &DragPreview) -> Result<(), NvModStatus> {
    if preview.width > MAX_DRAG_PREVIEW_DIM || preview.height > MAX_DRAG_PREVIEW_DIM {
        return Err(NvModStatus::InvalidArg);
    }
    if !preview.hotspot_x.is_finite()
        || !preview.hotspot_y.is_finite()
        || !preview.scale_factor.is_finite()
    {
        return Err(NvModStatus::InvalidArg);
    }
    if preview.scale_factor != 0.0 && !(0.25..=8.0).contains(&preview.scale_factor) {
        return Err(NvModStatus::InvalidArg);
    }
    if let Some(ref label) = preview.label
        && (label.len() > MAX_DRAG_PREVIEW_LABEL_BYTES || label.bytes().any(is_ascii_control))
    {
        return Err(NvModStatus::InvalidArg);
    }
    match preview.kind {
        DragPreviewKind::Default => {}
        DragPreviewKind::RgbaImage => {
            if preview.width == 0 || preview.height == 0 {
                return Err(NvModStatus::InvalidArg);
            }
            let expected = (preview.width as usize)
                .checked_mul(preview.height as usize)
                .and_then(|px| px.checked_mul(4))
                .ok_or(NvModStatus::InvalidArg)?;
            if expected > MAX_DRAG_PREVIEW_BYTES || preview.bytes.len() != expected {
                return Err(NvModStatus::InvalidArg);
            }
        }
        DragPreviewKind::EncodedImage => {
            if preview.bytes.is_empty() || preview.bytes.len() > MAX_DRAG_PREVIEW_BYTES {
                return Err(NvModStatus::InvalidArg);
            }
            let Some(ref mime) = preview.mime_type else {
                return Err(NvModStatus::InvalidArg);
            };
            validate_mime_type(mime)?;
            if !mime
                .get(..6)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("image/"))
            {
                return Err(NvModStatus::InvalidArg);
            }
        }
        DragPreviewKind::LabelBadge => {
            let Some(ref label) = preview.label else {
                return Err(NvModStatus::InvalidArg);
            };
            if label.trim().is_empty() {
                return Err(NvModStatus::InvalidArg);
            }
        }
    }
    Ok(())
}

/// Validates a complete [`DragOutRequest`].
pub fn validate_drag_out_request(req: &DragOutRequest) -> Result<(), NvModStatus> {
    if req.items.is_empty() || req.items.len() > MAX_DRAG_OUT_ITEMS {
        return Err(NvModStatus::InvalidArg);
    }
    if req.allowed_operations == 0 || (req.allowed_operations & !ALLOW_ALL) != 0 {
        return Err(NvModStatus::InvalidArg);
    }
    if !req.origin_x.is_finite() || !req.origin_y.is_finite() {
        return Err(NvModStatus::InvalidArg);
    }
    for item in &req.items {
        validate_drag_item(item)?;
    }
    if let Some(ref preview) = req.preview {
        validate_drag_preview(preview)?;
    }
    Ok(())
}

/// Contract implementation wired into [`DragOutSpec`](crate::DragOutSpec).
pub struct DragOutRules;

type DragDone = Box<dyn FnOnce(Result<DragOutResult, NvModStatus>) + Send>;

impl DragOutContract for DragOutRules {
    fn start_drag(
        request: DragOutRequest,
        on_done: DragDone,
        next: impl FnOnce(DragOutRequest, DragDone) -> Option<u64>,
    ) -> Option<u64> {
        let mut request = request;
        match normalize_drag_out_request(&mut request) {
            Ok(()) => next(request, on_done),
            Err(status) => {
                on_done(Err(status));
                None
            }
        }
    }
}
