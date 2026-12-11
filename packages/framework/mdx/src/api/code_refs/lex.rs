//! Rust lexer for code references: identifiers and ASCII punctuation, with comments, strings,
//! char literals, lifetimes, and numbers skipped.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tok {
    Ident,
    Punct(u8),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Token {
    pub tok: Tok,
    pub start: usize,
    pub end: usize,
}

fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

pub(super) fn lex(src: &str) -> Vec<Token> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if matches!(c, b'r' | b'b')
            && let Some(end) = raw_or_byte_string(b, i)
        {
            i = end;
            continue;
        }
        match c {
            _ if c.is_ascii_whitespace() => i += 1,
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => i = skip_block_comment(b, i),
            b'"' => i = skip_string(b, i + 1),
            b'\'' => i = skip_char_or_lifetime(src, i),
            b'0'..=b'9' => {
                while i < b.len() && is_ident_byte(b[i]) {
                    i += 1;
                }
            }
            _ if c.is_ascii_alphabetic() || c == b'_' => {
                // Raw identifier `r#type`: only treat `r#` as a raw-ident prefix when an
                // identifier start follows; bare `r#` lexes `r` as an ident and `#` as punct.
                let start = if c == b'r'
                    && b.get(i + 1) == Some(&b'#')
                    && b.get(i + 2).is_some_and(|&n| n.is_ascii_alphabetic() || n == b'_')
                {
                    i + 2
                } else {
                    i
                };
                i = start;
                while i < b.len() && is_ident_byte(b[i]) {
                    i += 1;
                }
                out.push(Token {
                    tok: Tok::Ident,
                    start,
                    end: i,
                });
            }
            _ if c.is_ascii() => {
                out.push(Token {
                    tok: Tok::Punct(c),
                    start: i,
                    end: i + 1,
                });
                i += 1;
            }
            _ => i += src[i..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

/// End of the (nestable) block comment starting at `i`.
fn skip_block_comment(b: &[u8], mut i: usize) -> usize {
    let mut depth = 0usize;
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            depth += 1;
            i += 2;
        } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
            depth -= 1;
            i += 2;
            if depth == 0 {
                break;
            }
        } else {
            i += 1;
        }
    }
    i.min(b.len())
}

/// End of the char literal (`'a'`, `'é'`, `'\''`, `'\u{1F600}'`) or lifetime (`'static`)
/// starting at `i`.
fn skip_char_or_lifetime(src: &str, i: usize) -> usize {
    let b = src.as_bytes();
    if b.get(i + 1) == Some(&b'\\') {
        // Escape: skip the escaped character itself (it may be `'`), then up to the closing `'`.
        let mut j = i + 3;
        while j < b.len() && b[j] != b'\'' && b[j] != b'\n' {
            j += 1;
        }
        return (j + 1).min(b.len());
    }
    let ch_len = src
        .get(i + 1..)
        .and_then(|s| s.chars().next())
        .map_or(1, char::len_utf8);
    if b.get(i + 1 + ch_len) == Some(&b'\'') {
        return i + 2 + ch_len;
    }
    let mut j = i + 1;
    while j < b.len() && is_ident_byte(b[j]) {
        j += 1;
    }
    j
}

fn skip_string(b: &[u8], mut i: usize) -> usize {
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

/// End offset of a raw (`r"…"`, `r#"…"#`), byte (`b"…"`), or raw byte string starting at `i`.
fn raw_or_byte_string(b: &[u8], i: usize) -> Option<usize> {
    let mut j = i;
    if b[j] == b'b' {
        j += 1;
    }
    if b.get(j) == Some(&b'"') && j > i {
        return Some(skip_string(b, j + 1));
    }
    if b.get(j) != Some(&b'r') {
        return None;
    }
    j += 1;
    let hashes = b[j..].iter().take_while(|&&c| c == b'#').count();
    j += hashes;
    if b.get(j) != Some(&b'"') {
        return None;
    }
    j += 1;
    while j < b.len() {
        if b[j] == b'"'
            && b[j + 1..]
                .iter()
                .take(hashes)
                .filter(|&&c| c == b'#')
                .count()
                == hashes
        {
            return Some(j + 1 + hashes);
        }
        j += 1;
    }
    Some(b.len())
}

#[cfg(test)]
mod tests {
    use super::{Tok, lex};

    fn idents(src: &str) -> Vec<&str> {
        lex(src)
            .into_iter()
            .filter(|t| t.tok == Tok::Ident)
            .map(|t| &src[t.start..t.end])
            .collect()
    }

    #[test]
    fn escaped_quote_char_literals_end_at_their_closing_quote() {
        assert_eq!(idents(r"let q = '\''; Foo"), ["let", "q", "Foo"]);
        assert_eq!(idents(r"f('\\', Bar)"), ["f", "Bar"]);
        assert_eq!(idents(r"g('\u{1F600}', Baz)"), ["g", "Baz"]);
        assert_eq!(idents(r"h('\n'); Qux"), ["h", "Qux"]);
    }

    #[test]
    fn raw_byte_and_plain_strings_and_raw_idents() {
        assert_eq!(
            idents(r##"a(r#"X "y""#, b"Z", br"W", "V\"U") r#type"##),
            ["a", "type"]
        );
        assert_eq!(idents("fn f<'a>(x: &'a T) {}"), ["fn", "f", "x", "T"]);
        assert_eq!(idents("/* a /* b */ c */ d"), ["d"]);
        assert_eq!(idents("'"), Vec::<&str>::new());
        assert_eq!(idents(r"'\"), Vec::<&str>::new());
    }
}
