//! Media types (MIME) inferred from file extensions, for OS file drops, `<link type>` hints, and
//! static file serving.
//!
//! ```rust
//! use nativeview_codec::media_type;
//!
//! assert_eq!(media_type::for_extension("SVG"), Some("image/svg+xml"));
//! assert_eq!(media_type::for_url("/assets/icon.png?v=3#x"), Some("image/png"));
//! assert_eq!(media_type::for_url("data:image/png;base64,AAAA"), None);
//! ```

const TABLE: &[(&str, &str)] = &[
    ("txt", "text/plain"),
    ("log", "text/plain"),
    ("md", "text/markdown"),
    ("markdown", "text/markdown"),
    ("csv", "text/csv"),
    ("html", "text/html"),
    ("htm", "text/html"),
    ("css", "text/css"),
    ("js", "text/javascript"),
    ("mjs", "text/javascript"),
    ("ts", "text/typescript"),
    ("tsx", "text/typescript"),
    ("json", "application/json"),
    ("webmanifest", "application/manifest+json"),
    ("xml", "application/xml"),
    ("wasm", "application/wasm"),
    ("rs", "text/x-rust"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("avif", "image/avif"),
    ("svg", "image/svg+xml"),
    ("ico", "image/x-icon"),
    ("pdf", "application/pdf"),
    ("zip", "application/zip"),
    ("mp3", "audio/mpeg"),
    ("wav", "audio/wav"),
    ("mp4", "video/mp4"),
];

/// The media type of a file extension (without the dot, ASCII case-insensitive).
pub fn for_extension(ext: &str) -> Option<&'static str> {
    TABLE.iter().find_map(|&(e, mime)| e.eq_ignore_ascii_case(ext).then_some(mime))
}

/// The media type of the file a URL or path names, by its extension; `None` for `data:` URLs
/// (which carry their own type) and extensionless or unknown names. Query and fragment are ignored.
pub fn for_url(url: &str) -> Option<&'static str> {
    if url.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:")) {
        return None;
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let name = path.rsplit('/').next().unwrap_or(path);
    for_extension(name.rsplit_once('.')?.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_resolve_by_their_last_path_segment() {
        assert_eq!(for_url("favicon.ICO"), Some("image/x-icon"));
        assert_eq!(for_url("https://cdn.example/a.b/logo"), None);
        assert_eq!(for_url("/v1.2/app.wasm#frag"), Some("application/wasm"));
        assert_eq!(for_url("Data:text/plain,hi.txt"), None);
        assert_eq!(for_url("archive.tar.gz"), None);
        assert_eq!(for_url(""), None);
        assert_eq!(for_extension(""), None);
    }
}
