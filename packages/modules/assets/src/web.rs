//! Web mapping of `asset://<rel>`: the browser fetches bundled assets itself, so the URI becomes a
//! document-base-relative URL under [`WEB_ASSET_BASE`] after the same strict decoding and
//! traversal validation as every native resolver.

use std::fmt::Write;

use nativeview_resources::{decode_relative_asset_path, AssetError};

use crate::strip_asset_scheme;

/// Directory, relative to the document base URL, the web host serves bundled assets from.
pub const WEB_ASSET_BASE: &str = "assets/";

/// Maps `asset://<rel>` to `assets/<rel>` (relative to the document base URL) with `rel`
/// strictly decoded, validated, and re-encoded (only RFC 3986 unreserved bytes and `/` stay
/// literal, so `?`, `#`, `%`, and `:` can never change the URL's meaning). `None` for any other
/// URI.
pub fn asset_web_url(uri: &str) -> Option<Result<String, AssetError>> {
    let rel = strip_asset_scheme(uri)?;
    Some(decode_relative_asset_path(rel).map(|decoded| {
        let mut url = String::with_capacity(WEB_ASSET_BASE.len() + decoded.len());
        url.push_str(WEB_ASSET_BASE);
        for byte in decoded.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
                url.push(char::from(byte));
            } else {
                let _ = write!(url, "%{byte:02X}");
            }
        }
        url
    }))
}
