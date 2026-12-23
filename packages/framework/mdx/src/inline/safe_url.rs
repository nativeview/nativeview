//! Runtime URL scheme safety validation (`is_safe_url`).

/// Returns `true` if `url` uses a safe scheme (or is a relative path / fragment).
///
/// Strips leading and embedded ASCII whitespace and ASCII control characters (`<= 0x20`, `0x7F`)
/// before inspecting any URI scheme (`:` before `/`, `?`, or `#`).
///
/// Rejects `javascript:`, `vbscript:`, and all `data:` URLs except safe base64 raster image
/// payloads (`data:image/{png,jpeg,gif,webp};base64,`).
pub fn is_safe_url(url: &str) -> bool {
    let mut scheme_buf = [0u8; 16];
    let mut scheme_len = 0usize;
    let mut colon_idx = None;

    for (idx, b) in url.bytes().enumerate() {
        if b <= 0x20 || b == 0x7F {
            continue;
        }
        if b == b':' {
            colon_idx = Some(idx);
            break;
        }
        if matches!(b, b'/' | b'?' | b'#') {
            return true;
        }
        if scheme_len < scheme_buf.len() {
            scheme_buf[scheme_len] = b.to_ascii_lowercase();
            scheme_len += 1;
        } else {
            // Scheme longer than 16 bytes is not `javascript`/`vbscript`/`data`.
            return true;
        }
    }

    let Some(colon) = colon_idx else {
        return true;
    };
    let scheme = core::str::from_utf8(&scheme_buf[..scheme_len]).unwrap_or("");
    match scheme {
        "javascript" | "vbscript" => false,
        "data" => is_safe_raster_data_url(&url[colon + 1..]),
        _ => true,
    }
}

fn is_safe_raster_data_url(after_colon: &str) -> bool {
    let mut buf = [0u8; 24];
    let mut len = 0usize;
    for b in after_colon.bytes() {
        if b <= 0x20 || b == 0x7F {
            continue;
        }
        if len < buf.len() {
            buf[len] = b.to_ascii_lowercase();
            len += 1;
            if b == b',' {
                break;
            }
        } else {
            break;
        }
    }
    let prefix = core::str::from_utf8(&buf[..len]).unwrap_or("");
    matches!(
        prefix,
        "image/png;base64,"
            | "image/jpeg;base64,"
            | "image/gif;base64,"
            | "image/webp;base64,"
    )
}
