//! String literals: what is in them, and how to write a text into one.

use std::ops::Range;

/// The text between the quotes of the literal `token`, as it is written.
pub(crate) fn content(token: &str) -> Range<usize> {
    let hashes = hashes(token);
    let start = token.find('"').map_or(token.len(), |i| i + 1);
    start..(token.len() - hashes).saturating_sub(1).max(start)
}

/// `#` around a raw string. A normal one has none.
fn hashes(token: &str) -> usize {
    token
        .strip_prefix('r')
        .map_or(0, |rest| rest.bytes().take_while(|&b| b == b'#').count())
}

/// `text` as a literal of the same kind as `token`: a raw string stays one.
pub(crate) fn literal_like(token: &str, text: &str) -> String {
    if !token.starts_with('r') {
        return format!("\"{}\"", escaped(text));
    }
    // A raw string has no carriage returns, and nothing on a screen needs them.
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut quote = "#".repeat(hashes(token));
    while text.contains(&format!("\"{quote}")) {
        quote.push('#');
    }
    format!("r{quote}\"{text}\"{quote}")
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => out.push_str(&c.escape_unicode().to_string()),
            c => out.push(c),
        }
    }
    out
}

/// A word in a literal, as the program reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Word {
    pub(crate) text: String,
    /// The bytes of the literal that it is written with.
    pub(crate) range: Range<usize>,
}

/// The words of the literal `token` between spaces. `None` when it is not a valid literal.
pub(crate) fn words(token: &str) -> Option<Vec<Word>> {
    let mut words: Vec<Word> = Vec::new();
    let mut inside = false;
    for (range, c) in chars(token)? {
        let is_space = c.is_whitespace();
        match words.last_mut().filter(|_| inside && !is_space) {
            Some(word) => {
                word.text.push(c);
                word.range.end = range.end;
            }
            None if !is_space => words.push(Word {
                text: c.into(),
                range,
            }),
            None => {}
        }
        inside = !is_space;
    }
    Some(words)
}

/// The characters of the literal `token`, and the bytes each one is written with. A line break behind
/// a backslash is none, nor is the space behind it.
pub(crate) fn chars(token: &str) -> Option<Vec<(Range<usize>, char)>> {
    let inside = content(token);
    let text = &token[inside.clone()];
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.char_indices().peekable();
    while let Some((start, c)) = rest.next() {
        let c = if c != '\\' || token.starts_with('r') {
            c
        } else {
            match rest.next()?.1 {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '0' => '\0',
                c @ ('\\' | '"' | '\'') => c,
                'x' => {
                    let digits = [rest.next()?.1, rest.next()?.1];
                    char::from(u8::from_str_radix(&String::from_iter(digits), 16).ok()?)
                }
                'u' => {
                    let digits = rest.by_ref().map(|(_, c)| c).take_while(|&c| c != '}');
                    let digits: String = digits.filter(|c| !matches!(c, '{' | '_')).collect();
                    char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?
                }
                '\n' | '\r' => {
                    while rest.next_if(|(_, c)| c.is_ascii_whitespace()).is_some() {}
                    continue;
                }
                _ => return None,
            }
        };
        let end = rest.peek().map_or(text.len(), |&(i, _)| i);
        out.push((inside.start + start..inside.start + end, c));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use nativeview_view_syntax::unescape_rust_string;

    use super::*;

    #[test]
    fn the_content_is_between_the_quotes() {
        for (token, expected) in [
            (r#""a b""#, "a b"),
            (r#""""#, ""),
            (r#""say \"hi\"""#, r#"say \"hi\""#),
            (r##"r"raw""##, "raw"),
            (r###"r#"a "quoted" word"#"###, r#"a "quoted" word"#),
            (r####"r##""##"####, ""),
        ] {
            assert_eq!(&token[content(token)], expected, "{token}");
        }
    }

    #[test]
    fn a_text_reads_back_the_way_it_was() {
        for text in [
            "",
            "plain",
            "say \"hi\"",
            "a\\b",
            "line\nline\r\n\tend",
            "Größe 😀",
            "\u{1b}[0m\0",
            "{x}",
        ] {
            let token = literal_like("\"\"", text);
            assert_eq!(
                unescape_rust_string(&token, false).as_deref(),
                Ok(text),
                "{token}"
            );
            let read: String = chars(&token).unwrap().into_iter().map(|(_, c)| c).collect();
            assert_eq!(read, text, "{token}");
        }
    }

    #[test]
    fn a_raw_string_stays_one() {
        for (token, text, expected) in [
            (r##"r"x""##, r"a\b", r##"r"a\b""##),
            (r##"r"x""##, r#"a"b"#, r###"r#"a"b"#"###),
            (r###"r#"x"#"###, r#"a"b"#, r###"r#"a"b"#"###),
            (r###"r#"x"#"###, "a\"#b\"##", "r###\"a\"#b\"##\"###"),
            (r###"r#"x"#"###, "ends\"", "r#\"ends\"\"#"),
            (r##"r"x""##, "a\r\nb\rc", "r\"a\nb\nc\""),
        ] {
            assert_eq!(literal_like(token, text), expected);
        }
    }

    #[test]
    fn words_are_what_the_program_reads() {
        let words = |token: &str| {
            let words = words(token).unwrap().into_iter();
            words
                .map(|w| (w.text, token[w.range].to_owned()))
                .collect::<Vec<_>>()
        };
        let same = |text: &str| (text.to_owned(), text.to_owned());
        assert_eq!(words(r#""  p-4 gap-2 ""#), [same("p-4"), same("gap-2")]);
        assert_eq!(
            words(r#""p-4\ngap-2\tm-1""#),
            [same("p-4"), same("gap-2"), same("m-1")]
        );
        assert_eq!(words("\"p-4 \\\n    gap-2\""), [same("p-4"), same("gap-2")]);
        assert_eq!(
            words("\"p-4 \\\r\n    gap-2\""),
            [same("p-4"), same("gap-2")]
        );
        // Without a space in front of the backslash it is one word, also for the compiler.
        assert_eq!(words("\"p-\\\n  4\""), [("p-4".into(), "p-\\\n  4".into())]);
        assert_eq!(
            words(r#""\x70-\u{34}""#),
            [("p-4".into(), r"\x70-\u{34}".into())]
        );
        assert_eq!(words(r##"r"a\n b""##), [same(r"a\n"), same("b")]);
        assert_eq!(super::words(r#""\q""#), None);
    }
}
