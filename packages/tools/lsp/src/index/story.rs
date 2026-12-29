//! #[story] arguments accepted by nativeview-view-macros.
use super::{Call, Index, Issue, argument_end, span};
use nativeview_style_syntax::closest_match;
use nativeview_view_syntax::{Lex, unescape_rust_string};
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
    pub(super) fn story_options(&mut self, lex: &Lex<'_>, open: usize, call: &mut Call) {
        let close = lex.close(open);
        call.args = Some(lex.span(open).end..lex.span(close).start);
        let keys = OPTIONS.iter().map(|o| o.0).collect::<Vec<_>>();
        let mut seen = HashSet::new();
        let first_issue = self.issues.len();
        let mut i = open + 1;
        while i < close {
            let key = i;
            let name = lex.text(key);
            call.fields.push(span(lex, key));
            i = argument_end(lex, i, close);
            let end = i;
            i += 1;
            let value = key + 2;
            let problem = if !keys.contains(&name) {
                let mut issue = Issue::at(
                    "unknown-story-option",
                    span(lex, key),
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
                    self.widths(lex, value);
                }
                None
            };
            if let Some((token, message)) = problem {
                self.issues.push(Issue::at(
                    "invalid-story",
                    span(lex, token),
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

    fn widths(&mut self, lex: &Lex<'_>, open: usize) {
        let mut i = open + 1;
        let close = lex.close(open);
        while i < close {
            let start = i;
            i = argument_end(lex, i, close);
            if i != start + 1 || !valid_width(lex.text(start)) {
                self.issues.push(Issue::at(
                    "invalid-story",
                    span(lex, start),
                    "Expected an integer width in 1..=16384".to_owned(),
                ));
            }
            i += 1;
        }
    }
}

fn valid_width(raw: &str) -> bool {
    let raw = raw.replace('_', "");
    let (radix, digits) = if let Some(n) = raw.strip_prefix("0x") {
        (16, n)
    } else if let Some(n) = raw.strip_prefix("0o") {
        (8, n)
    } else if let Some(n) = raw.strip_prefix("0b") {
        (2, n)
    } else {
        (10, raw.as_str())
    };
    let digits = digits.split(['u', 'i']).next().unwrap_or("");
    u32::from_str_radix(digits, radix).is_ok_and(|n| (1..=16384).contains(&n))
}
