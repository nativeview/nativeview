//! ASCII string helpers shared by URI/scheme parsers.

/// Strips an ASCII case-insensitive `prefix` (URI scheme, MIME type) from `s`.
#[inline]
pub fn strip_prefix_ascii_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}
