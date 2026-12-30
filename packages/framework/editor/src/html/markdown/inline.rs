//! An iterative delimiter stack. An opener stays literal until a closer actually matches.
//! Code spans are opaque. The only recognized HTML is the fixed set of formatting tags
//! used by the writer, plus line breaks.

use std::collections::BTreeMap;

use super::super::{HtmlMark, HtmlRules, MAX_LEVEL, is_safe, nest, yes};
use super::address;
use crate::RichText;
use nativeview_crdt::CrdtValue;

#[derive(Clone, Copy, PartialEq)]
enum Delimiter<'a> {
    Sign(&'a str),
    Tag(HtmlMark),
    Link,
}

enum Piece<'a> {
    Literal(&'a str),
    Letter(char),
    Open(HtmlMark, CrdtValue),
    Close,
    Code(&'a str),
}

#[derive(Default)]
struct Scanner<'a> {
    pieces: Vec<Piece<'a>>,
    open: Vec<(Delimiter<'a>, usize)>,
    excess_links: usize,
}

impl<'a> Scanner<'a> {
    fn begin(&mut self, mark: Delimiter<'a>, token: &'a str) {
        if self.open.len() < MAX_LEVEL {
            self.open.push((mark, self.pieces.len()));
        } else if mark == Delimiter::Link {
            self.excess_links += 1;
        }
        self.pieces.push(Piece::Literal(token));
    }

    fn end(&mut self, delim: Delimiter<'a>, mark: HtmlMark, value: CrdtValue) -> bool {
        let Some(i) = self.open.iter().rposition(|(key, _)| *key == delim) else {
            return false;
        };
        let start = self.open[i].1;
        if self.pieces.len() == start + 1 && mark != HtmlMark::Link {
            return false;
        }
        self.open.truncate(i);
        self.excess_links = 0;
        if delim == Delimiter::Link {
            self.open.retain(|(key, _)| *key != Delimiter::Link);
        }
        self.pieces[start] = Piece::Open(mark, value);
        self.pieces.push(Piece::Close);
        true
    }

    fn signs(&mut self, run: &'a str, prev: Option<char>, next: Option<char>) {
        let marker = run.as_bytes()[0];
        let intraword = marker == b'_'
            && prev.is_some_and(char::is_alphanumeric)
            && next.is_some_and(char::is_alphanumeric);
        let mut rest = run;
        while !rest.is_empty() {
            if !intraword && prev.is_some_and(|c| !c.is_whitespace()) {
                let found = self.open.iter().rev().find_map(|&(delim, _)| match delim {
                    Delimiter::Sign(s) if rest.starts_with(s) => Some(s),
                    _ => None,
                });
                if let Some(s) = found {
                    let mark = match s {
                        "~~" => HtmlMark::Strikethrough,
                        "*" | "_" => HtmlMark::Italic,
                        _ => HtmlMark::Bold,
                    };
                    if self.end(Delimiter::Sign(s), mark, yes()) {
                        rest = &rest[s.len()..];
                        continue;
                    }
                }
            }
            if intraword
                || next.is_none_or(char::is_whitespace)
                || (marker == b'~' && rest.len() == 1)
                || self.open.len() >= MAX_LEVEL
            {
                self.pieces.push(Piece::Literal(rest));
                break;
            }
            let (sign, tail) = rest.split_at(2.min(rest.len()));
            self.begin(Delimiter::Sign(sign), sign);
            rest = tail;
        }
    }

    fn finish(self, rules: &HtmlRules) -> RichText {
        let mut out = RichText::default();
        let mut active = Vec::new();
        for piece in self.pieces {
            match piece {
                Piece::Literal(part) => out.text.push_str(part),
                Piece::Letter(c) => out.text.push(c),
                Piece::Open(mark, value) => active.push((out.text.len(), mark, value)),
                Piece::Close => {
                    if let Some((start, mark, value)) = active.pop()
                        && let Some(kind) = rules.mark(mark)
                        && (mark != HtmlMark::Link || matches!(value, CrdtValue::Utf8(_)))
                        && start < out.text.len()
                    {
                        out.marks.push((start..out.text.len(), kind, value));
                    }
                }
                Piece::Code(raw) => {
                    let code = raw.replace('\n', " ");
                    let code = if code.starts_with(' ')
                        && code.ends_with(' ')
                        && !code.trim_matches(' ').is_empty()
                    {
                        &code[1..code.len() - 1]
                    } else {
                        &code
                    };
                    let start = out.text.len();
                    out.text.push_str(code);
                    if let Some(kind) = rules.mark(HtmlMark::Code)
                        && start < out.text.len()
                    {
                        out.marks.push((start..out.text.len(), kind, yes()));
                    }
                }
            }
        }
        canonicalize(&mut out);
        out
    }
}

// Nesting splits crossing marks at their boundaries. Merge the adjacent pieces again,
// so equality does not depend on how the writer happened to nest them.
pub(super) fn canonicalize(text: &mut RichText) {
    text.marks
        .sort_by_key(|(range, kind, _)| (kind.id, range.start));
    for (range, kind, value) in std::mem::take(&mut text.marks) {
        if let Some((prev, k, v)) = text.marks.last_mut()
            && *k == kind
            && *v == value
            && prev.end >= range.start
        {
            prev.end = prev.end.max(range.end);
        } else {
            text.marks.push((range, kind, value));
        }
    }
    text.marks
        .sort_by_key(|(range, kind, _)| (range.start, kind.id));
}

pub(super) fn read(rules: &HtmlRules, source: &str) -> RichText {
    let mut scanner = Scanner::default();
    let mut rest = source;
    // Index every maximal backtick run by width. Backslashes never escape inside a code
    // span (CommonMark §6.1), while escaped openers outside code are already consumed by
    // the `b'\\'` arm below before reaching `b'`'`.
    let mut tick_runs: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let bytes = source.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            tick_runs.entry(i - start).or_default().push(start);
        } else {
            i += 1;
        }
    }
    while !rest.is_empty() {
        let at = source.len() - rest.len();
        let len = match rest.as_bytes()[0] {
            b'\\'
                if rest
                    .as_bytes()
                    .get(1)
                    .is_some_and(|c| c.is_ascii_punctuation() || *c == b'\n') =>
            {
                scanner
                    .pieces
                    .push(Piece::Letter(rest.as_bytes()[1] as char));
                2
            }
            b'&' if let Some((c, n)) = nativeview_codec::html_entity::decode(rest) => {
                scanner.pieces.push(Piece::Letter(match c {
                    '\r' | crate::SEPARATOR => '\n',
                    _ => c,
                }));
                n
            }
            b'`' => {
                let width = rest.bytes().take_while(|&b| b == b'`').count();
                let end = tick_runs.get(&width).and_then(|runs| {
                    let pos = runs.partition_point(|&start| start < at + width);
                    runs.get(pos).copied()
                });
                if let Some(end) = end {
                    scanner.pieces.push(Piece::Code(&source[at + width..end]));
                    end + width - at
                } else {
                    scanner.pieces.push(Piece::Literal(&rest[..width]));
                    width
                }
            }
            c @ (b'*' | b'_' | b'~') => {
                let width = rest.bytes().take_while(|&b| b == c).count();
                scanner.signs(
                    &rest[..width],
                    source[..at].chars().next_back(),
                    rest[width..].chars().next(),
                );
                width
            }
            b'[' => {
                scanner.begin(Delimiter::Link, "[");
                1
            }
            b']' => {
                if scanner.excess_links > 0 {
                    scanner.excess_links -= 1;
                    scanner.pieces.push(Piece::Literal("]"));
                    1
                } else if let Some(i) = scanner
                    .open
                    .iter()
                    .rposition(|(d, _)| *d == Delimiter::Link)
                {
                    if let Some((n, to)) = destination(rest) {
                        let value = if is_safe(&to) {
                            CrdtValue::Utf8(address(&to))
                        } else {
                            CrdtValue::Bool(false)
                        };
                        scanner.end(Delimiter::Link, HtmlMark::Link, value);
                        n
                    } else {
                        scanner.open.remove(i);
                        scanner.pieces.push(Piece::Literal("]"));
                        1
                    }
                } else {
                    scanner.pieces.push(Piece::Literal("]"));
                    1
                }
            }
            b'<' if rest.starts_with("<br>") => {
                scanner.pieces.push(Piece::Letter('\n'));
                4
            }
            b'<' if let Some((mark, n, close)) = tag(rest) => {
                let delim = Delimiter::Tag(mark);
                if !close {
                    scanner.begin(delim, &rest[..n]);
                } else if !scanner.end(delim, mark, yes()) {
                    scanner.pieces.push(Piece::Literal(&rest[..n]));
                }
                n
            }
            _ => {
                let n = rest
                    .as_bytes()
                    .iter()
                    .enumerate()
                    .skip(1)
                    .find(|&(_, b)| {
                        matches!(
                            b,
                            b'\\' | b'&' | b'`' | b'*' | b'_' | b'~' | b'[' | b']' | b'<'
                        )
                    })
                    .map_or(rest.len(), |(i, _)| i);
                scanner.pieces.push(Piece::Literal(&rest[..n]));
                n
            }
        };
        rest = &rest[len..];
    }
    scanner.finish(rules)
}

fn tag(text: &str) -> Option<(HtmlMark, usize, bool)> {
    let close = text.starts_with("</");
    let start = if close { 2 } else { 1 };
    let n = text.bytes().take(8).position(|b| b == b'>')?;
    let name = text.get(start..n)?;
    let mark = nest::ORDER
        .iter()
        .copied()
        .find(|&m| m != HtmlMark::Link && nest::tag(m) == name)?;
    Some((mark, n + 1, close))
}

// Return the whole suffix length, including "](". Parentheses inside a URL balance.
// A failed match leaves all punctuation in the document.
fn destination(text: &str) -> Option<(usize, String)> {
    let rest = text.strip_prefix("](")?;
    let body = rest.trim_start_matches([' ', '\t']);
    let angled = body.starts_with('<');
    let body = body.strip_prefix('<').unwrap_or(body);
    let mut depth = 0;
    let mut url = String::new();
    let mut tail = body;
    while let Some(c) = tail.chars().next() {
        if c == '\\' && tail.as_bytes().get(1).is_some_and(u8::is_ascii_punctuation) {
            url.push(tail.as_bytes()[1] as char);
            tail = &tail[2..];
            continue;
        }
        if c == '&'
            && let Some((decoded, n)) = nativeview_codec::html_entity::decode(tail)
        {
            url.push(decoded);
            tail = &tail[n..];
            continue;
        }
        if angled {
            if c == '>' {
                break;
            }
            if matches!(c, '<' | '\n' | '\r') {
                return None;
            }
        } else {
            match c {
                '(' if depth < MAX_LEVEL => depth += 1,
                '(' => return None,
                ')' if depth == 0 => break,
                ')' => depth -= 1,
                '[' | ']' => return None,
                _ if c.is_whitespace() => break,
                _ => {}
            }
        }
        url.push(c);
        tail = &tail[c.len_utf8()..];
    }
    if angled {
        tail = tail.strip_prefix('>')?;
    }
    tail = tail.trim_start_matches(char::is_whitespace);
    if tail.starts_with(['"', '\'']) {
        let quote = tail.chars().next()?;
        let (_, after) = tail[1..].split_once(quote)?;
        tail = after.trim_start_matches(char::is_whitespace);
    }
    let tail = tail.strip_prefix(')')?;
    Some((text.len() - tail.len(), url))
}
