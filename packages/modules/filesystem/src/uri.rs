//! Display names for the paths and URIs hosts return.

/// Returns the file name to show for a path or URI from `standard_path`, a picker, or
/// `resolve_grant`, e.g. `"my notes.md"` for `nv-file://3/my%20notes.md`.
///
/// URI segments are percent-decoded, and for Android document URIs
/// (`content://…/document/primary%3ADownload%2Fnotes.md`) the name is the part after the last `/` or
/// `:` of the document id. Returns `None` when there is no final segment.
///
/// ```
/// use nativeview_filesystem::uri_file_name;
///
/// assert_eq!(uri_file_name("nv-file://3/my%20notes.md").as_deref(), Some("my notes.md"));
/// assert_eq!(uri_file_name("/srv/notes/100%25.md").as_deref(), Some("100%25.md"));
/// ```
pub fn uri_file_name(uri: &str) -> Option<String> {
    // RFC 3986 schemes only: `/tmp/http://x` is a path.
    let is_scheme = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_alphabetic())
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    };
    let Some((scheme, rest)) = uri.split_once("://").filter(|(s, _)| is_scheme(s)) else {
        return std::path::Path::new(uri)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
    };
    let (_, segment) = rest.trim_end_matches('/').rsplit_once('/')?;
    let decoded = nativeview_resources::percent_decode_path(segment)
        .unwrap_or_else(|_| segment.to_owned());
    let name = if scheme.eq_ignore_ascii_case("content") {
        decoded.rsplit(['/', ':']).next().unwrap_or_default()
    } else {
        &decoded
    };
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::uri_file_name;

    #[test]
    fn names_from_paths_and_uris() {
        let cases = [
            ("/a/b.md", Some("b.md")),
            ("b.md", Some("b.md")),
            ("/", None),
            ("", None),
            ("file:///a/b%20c.md", Some("b c.md")),
            ("nv-download://4/report.csv", Some("report.csv")),
            ("nv-file://2/proj/src/%C3%BC.rs", Some("ü.rs")),
            ("/tmp/http://foo.md", Some("foo.md")),
            ("opfs://data", None),
            ("opfs://data/x/", Some("x")),
            (
                "content://com.android.externalstorage.documents/document/primary%3ADownload%2Frfc.md",
                Some("rfc.md"),
            ),
            ("content://media/document/msf%3A42", Some("42")),
            // Malformed encodings stay readable instead of losing the name.
            ("nv-file://2/50%.md", Some("50%.md")),
        ];
        for (uri, want) in cases {
            assert_eq!(uri_file_name(uri).as_deref(), want, "{uri}");
        }
    }
}
