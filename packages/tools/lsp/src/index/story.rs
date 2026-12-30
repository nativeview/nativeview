//! #[story] arguments accepted by nativeview-view-macros.
use super::{Call, Field, Index, Issue, argument_end, clamp, span};
use nativeview_style_syntax::closest_match;
use nativeview_view_syntax::{Lex, Tok, unescape_rust_string};
use std::collections::HashSet;

pub(super) const OPTIONS: &[(&str, &str)] = &[
    ("name", "Display name. Defaults to the function name."),
    ("group", "Nonempty group label for the story catalog."),
    ("widths", "Preview widths in pixels, each in 1..=16384."),
    (
        "contexts",
        "Array of StoryContext presets for previews and checks.",
    ),
];

impl Index {
    pub(super) fn story_options(
        &mut self,
        lex: &Lex<'_>,
        open: usize,
        call: &mut Call,
        limit: usize,
    ) {
        let close = lex.close(open);
        call.args = Some(clamp(lex.span(open).end..lex.span(close).start, limit));
        let keys = OPTIONS.iter().map(|o| o.0).collect::<Vec<_>>();
        let mut seen = HashSet::new();
        let first_issue = self.issues.len();
        let mut i = open + 1;
        while i < close {
            let key = i;
            let name = lex.text(key);
            call.fields.push(Field {
                span: span(lex, key, limit),
                cfg_gated: false,
            });
            i = argument_end(lex, i, close);
            let end = i;
            i += 1;
            let value = key + 2;
            let problem = if !keys.contains(&name) {
                let mut issue = Issue::at(
                    "unknown-story-option",
                    span(lex, key, limit),
                    format!("Unknown story option {name}"),
                );
                issue.error.replacement = closest_match(name, &keys).map(str::to_owned);
                self.issues.push(issue);
                continue;
            } else if !seen.insert(name) {
                Some((key, "Duplicate story option"))
            } else if !lex.is_punct(key + 1, b'=') || value >= end || lex.step_over(value) != end {
                Some((key, "Expected an option followed by = and a value"))
            } else if matches!(name, "name" | "group") {
                let raw = lex.text(value);
                (!lex.is_string_lit(value)
                    || unescape_rust_string(raw, raw.starts_with('r'))
                        .map_or(true, |s| s.trim().is_empty()))
                .then_some((value, "Expected a nonempty string"))
            } else if !lex.is_punct(value, b'[') {
                Some((value, "Expected an array"))
            } else {
                if name == "widths" {
                    self.widths(lex, value, limit);
                }
                None
            };
            if let Some((token, message)) = problem {
                self.issues.push(Issue::at(
                    "invalid-story",
                    span(lex, token, limit),
                    message.to_owned(),
                ));
            }
        }
        // A correction must not create another diagnostic, including a duplicate later in the list.
        for issue in &mut self.issues[first_issue..] {
            if issue
                .error
                .replacement
                .as_deref()
                .is_some_and(|s| seen.contains(s))
            {
                issue.error.replacement = None;
            }
        }
    }

    fn widths(&mut self, lex: &Lex<'_>, open: usize, limit: usize) {
        let mut i = open + 1;
        let close = lex.close(open);
        while i < close {
            let start = i;
            i = argument_end(lex, i, close);
            if i != start + 1
                || lex.kind(start) != Tok::Number
                || !valid_width(lex.text(start))
            {
                self.issues.push(Issue::at(
                    "invalid-story",
                    span(lex, start, limit),
                    "Expected an integer width in 1..=16384".to_owned(),
                ));
            }
            i += 1;
        }
    }
}

fn valid_width(raw: &str) -> bool {
    let (radix, rest) = if let Some(n) = raw.strip_prefix("0x") {
        (16u32, n)
    } else if let Some(n) = raw.strip_prefix("0o") {
        (8u32, n)
    } else if let Some(n) = raw.strip_prefix("0b") {
        (2u32, n)
    } else if raw.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        (10u32, raw)
    } else {
        return false;
    };
    let mut value = 0u32;
    let mut has_digit = false;
    let mut suffix_start = rest.len();
    for (i, b) in rest.bytes().enumerate() {
        if b == b'_' {
            continue;
        }
        let digit = match b {
            b'0'..=b'9' => u32::from(b - b'0'),
            b'a'..=b'f' if radix == 16 => u32::from(b - b'a' + 10),
            b'A'..=b'F' if radix == 16 => u32::from(b - b'A' + 10),
            _ => {
                suffix_start = i;
                break;
            }
        };
        if digit >= radix {
            return false;
        }
        has_digit = true;
        let Some(next) = value.checked_mul(radix).and_then(|v| v.checked_add(digit)) else {
            return false;
        };
        value = next;
    }
    let suffix = &rest[suffix_start..];
    has_digit && matches!(suffix, "" | "u32") && (1..=16384).contains(&value)
}
