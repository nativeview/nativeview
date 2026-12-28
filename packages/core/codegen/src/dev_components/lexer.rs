//! Minimal zero-dependency Rust tokenizer & balanced-delimiter helpers for Tier-3 dev component
//! manifest discovery (`dev_components`).

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TokKind<'a> {
    Ident(&'a str),
    Str(String),
    Punct(u8),
}

#[derive(Clone, Debug)]
pub(super) struct Tok<'a> {
    pub(super) kind: TokKind<'a>,
    pub(super) start: usize,
    pub(super) end: usize,
}

pub(super) fn lex_rust(src: &str) -> Vec<Tok<'_>> {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    let mut out = Vec::new();
    while i < n {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i + 1 < n && depth > 0 {
                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if depth > 0 {
                i = n;
            }
            continue;
        }
        if let Some(end) = try_skip_raw_string(bytes, i) {
            out.push(Tok {
                kind: TokKind::Str(src[i..end].to_owned()),
                start: i,
                end,
            });
            i = end;
            continue;
        }
        if (b == b'b' || b == b'c') && i + 1 < n && bytes[i + 1] == b'"' {
            i = skip_quoted(bytes, i + 1, b'"');
            continue;
        }
        if b == b'"' {
            let end = skip_quoted(bytes, i, b'"');
            let inner = &src[i + 1..end.saturating_sub(1)];
            out.push(Tok {
                kind: TokKind::Str(inner.to_owned()),
                start: i,
                end,
            });
            i = end;
            continue;
        }
        if b == b'b' && i + 1 < n && bytes[i + 1] == b'\'' {
            i = skip_quoted(bytes, i + 1, b'\'');
            continue;
        }
        if b == b'\'' {
            if let Some(end) = try_skip_char_lit(bytes, i) {
                i = end;
                continue;
            }
            i += 1;
            while i < n && is_ident_continue(bytes[i]) {
                i += 1;
            }
            continue;
        }
        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < n && is_ident_continue(bytes[i]) {
                i += 1;
            }
            out.push(Tok {
                kind: TokKind::Ident(&src[start..i]),
                start,
                end: i,
            });
            continue;
        }
        out.push(Tok {
            kind: TokKind::Punct(b),
            start: i,
            end: i + 1,
        });
        i += 1;
    }
    out
}

pub(super) fn find_matching(
    toks: &[Tok<'_>],
    open_idx: usize,
    end: usize,
    open: u8,
    close: u8,
) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, tok) in toks.iter().enumerate().take(end).skip(open_idx) {
        if tok.kind == TokKind::Punct(open) {
            depth += 1;
        } else if tok.kind == TokKind::Punct(close) {
            depth -= 1;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn skip_quoted(bytes: &[u8], quote_pos: usize, quote: u8) -> usize {
    let mut i = quote_pos + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == quote {
            return i + 1;
        } else {
            i += 1;
        }
    }
    bytes.len()
}

fn try_skip_char_lit(bytes: &[u8], i: usize) -> Option<usize> {
    if i + 2 >= bytes.len() {
        return None;
    }
    if bytes[i + 1] == b'\\' {
        let mut j = i + 2;
        while j < bytes.len() && j < i + 12 {
            if bytes[j] == b'\'' {
                return Some(j + 1);
            }
            j += 1;
        }
        return None;
    }
    let rest = std::str::from_utf8(&bytes[i + 1..]).ok()?;
    let ch = rest.chars().next()?;
    let end = i + 1 + ch.len_utf8();
    (end < bytes.len() && bytes[end] == b'\'').then_some(end + 1)
}

fn try_skip_raw_string(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start;
    if matches!(bytes[i], b'b' | b'c') && i + 1 < bytes.len() && bytes[i + 1] == b'r' {
        i += 1;
    }
    if bytes[i] != b'r' {
        return None;
    }
    i += 1;
    let mut hashes = 0usize;
    while i < bytes.len() && bytes[i] == b'#' {
        hashes += 1;
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'"' {
        return None;
    }
    i += 1;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let mut matched = 0usize;
            while matched < hashes
                && i + 1 + matched < bytes.len()
                && bytes[i + 1 + matched] == b'#'
            {
                matched += 1;
            }
            if matched == hashes {
                return Some(i + 1 + hashes);
            }
        }
        i += 1;
    }
    Some(bytes.len())
}
