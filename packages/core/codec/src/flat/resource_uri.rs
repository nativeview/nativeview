//! The [`crate::FlatStrPolicy::ResourceUri`] rule. Every language runtime implements it once
//! (`resource_uri` next to its UTF-8 validation); the vectors `nativeview-codegen` renders prove
//! them equal.

/// Whether `uri` (valid UTF-8) is a URI or asset path a host may load:
///
/// - not empty and not only spaces;
/// - no ASCII control character (`< 0x20`, `0x7F`) and none of `)`, `"`, `'`, `\`, `</`, which end
///   a CSS `url()`, a string or a style element;
/// - no U+FEFF or Unicode white space at the start or after the leading spaces, which other
///   parsers strip before they look at the scheme;
/// - no `javascript:`, `vbscript:`, `data:text/html` or `data:application/xhtml` (any case,
///   spaces allowed before the scheme and the media type).
pub fn resource_uri_allowed(uri: &[u8]) -> bool {
    // Without early exits the compiler checks many bytes at once.
    let breaks_out = uri.iter().fold(false, |bad, b| {
        bad | (*b < 0x20) | (*b == 0x7F) | (*b == b')') | (*b == b'"') | (*b == b'\'') | (*b == b'\\')
    });
    let closes_tag = uri.iter().zip(uri.iter().skip(1)).fold(false, |bad, (a, b)| bad | ((*a == b'<') & (*b == b'/')));
    if breaks_out || closes_tag {
        return false;
    }
    let uri = skip_spaces(uri);
    if matches!(
        uri,
        [] | [0xEF, 0xBB, 0xBF, ..]
            | [0xC2, 0x85 | 0xA0, ..]
            | [0xE1, 0x9A, 0x80, ..]
            | [0xE2, 0x80, 0x80..=0x8A | 0xA8 | 0xA9 | 0xAF, ..]
            | [0xE2, 0x81, 0x9F, ..]
            | [0xE3, 0x80, 0x80, ..]
    ) || starts_with(uri, b"javascript:")
        || starts_with(uri, b"vbscript:")
    {
        return false;
    }
    if !starts_with(uri, b"data:") {
        return true;
    }
    let mime = skip_spaces(&uri[5..]);
    !starts_with(mime, b"text/html") && !starts_with(mime, b"application/xhtml")
}

fn skip_spaces(mut s: &[u8]) -> &[u8] {
    while let [b' ', rest @ ..] = s {
        s = rest;
    }
    s
}

fn starts_with(s: &[u8], prefix: &[u8]) -> bool {
    s.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

#[cfg(test)]
mod tests {
    use super::resource_uri_allowed;

    fn allowed(uri: &str) -> bool {
        resource_uri_allowed(uri.as_bytes())
    }

    #[test]
    fn plain_uris_and_paths_are_allowed() {
        for uri in [
            "a",
            "/masks/fade.png",
            "https://example.com/a.png?x=1&y=2#f",
            "data:image/svg+xml;base64,PHN2Zz4=",
            "  leading spaces.png",
            "a<b",
            "a<",
            "ümläut-🦀.png",
            "javascript",
            "x/javascript:1",
            "a\u{FEFF}\u{A0}b",
        ] {
            assert!(allowed(uri), "{uri:?}");
        }
    }

    #[test]
    fn script_html_breakouts_and_disguises_are_not() {
        for uri in [
            "",
            "   ",
            "a\0b",
            "a\nb",
            "a\u{7F}b",
            "a)b",
            "a\"b",
            "a'b",
            "a\\b",
            "</style><script>",
            "  JaVaScRiPt:alert(1",
            "vbscript:x",
            "data:text/html,x",
            "  DATA: text/HTML;base64,AA==",
            "data:application/xhtml+xml,x",
            "\u{FEFF}/a.png",
            "  \u{FEFF}/a.png",
            "\u{A0}javascript:1",
            "\u{2028}a",
            "\u{3000}a",
        ] {
            assert!(!allowed(uri), "{uri:?}");
        }
    }
}
