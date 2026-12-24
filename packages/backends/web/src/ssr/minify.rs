//! Spec-safe CSS minifier used by SSR/SSG stylesheet emission.

/// Spec-safe CSS minifier: strips comments outside strings, collapses whitespace, and trims
/// redundant spaces around structural punctuation while preserving UTF-8, descendant
/// pseudo-selectors (`div :hover`), and `calc(...)` arithmetic spacing.
pub fn minify_css(css: &str) -> String {
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len());
    let mut i = 0;
    let mut quote: Option<u8> = None;
    let mut pending_space = false;

    while i < bytes.len() {
        let b = bytes[i];
        if !b.is_ascii() {
            if pending_space && !out.is_empty() {
                let prev = out.as_bytes()[out.len() - 1];
                if !matches!(prev, b'{' | b'}' | b';' | b':' | b',' | b'>' | b'~' | b'(') {
                    out.push(' ');
                }
            }
            pending_space = false;
            let Some(ch) = css[i..].chars().next() else { break };
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if let Some(q) = quote {
            out.push(b as char);
            if b == b'\\' && i + 1 < bytes.len() {
                i += 1;
                let Some(ch) = css[i..].chars().next() else { break };
                out.push(ch);
                i += ch.len_utf8();
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if b.is_ascii_whitespace() {
            pending_space = true;
            i += 1;
            continue;
        }
        let no_space_before = matches!(b, b'{' | b'}' | b';' | b',' | b'>' | b'~' | b')');
        if b == b'}' && out.ends_with(';') {
            out.pop();
        }
        if pending_space && !out.is_empty() && !no_space_before {
            let prev = out.as_bytes()[out.len() - 1];
            let no_space_after_prev =
                matches!(prev, b'{' | b'}' | b';' | b':' | b',' | b'>' | b'~' | b'(');
            if !no_space_after_prev {
                out.push(' ');
            }
        }
        pending_space = false;
        if b == b'\'' || b == b'"' {
            quote = Some(b);
        }
        out.push(b as char);
        i += 1;
    }
    out
}
