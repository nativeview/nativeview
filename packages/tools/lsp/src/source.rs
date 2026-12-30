use nativeview_style_syntax::{
    ParsedClass, StyleSyntaxError, iter_whitespace_tokens, parse_class_token,
};
use nativeview_view_syntax::{Lex, LexTables, SyntaxError, is_macro_rules_at};
use std::ops::Range;

/// Source offsets are UTF-8 bytes throughout analysis. Only the protocol converts them.
#[derive(Debug)]
pub struct Class {
    pub range: Range<usize>,
    pub decoded: Option<String>,
    pub parsed: Result<ParsedClass, StyleSyntaxError>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub range: Range<usize>,
    pub message: String,
    pub replacement: Option<String>,
}

impl Class {
    /// Translate a decoded subrange back to absolute source bytes, including Rust escapes.
    pub(crate) fn spelling(&self, raw: &str, relative: Range<usize>) -> Option<Range<usize>> {
        let mapped = if self.decoded.is_some() {
            nativeview_edit::literal_word_range(raw, relative)?
        } else {
            relative
        };
        raw.get(mapped.clone())?;
        Some(self.range.start + mapped.start..self.range.start + mapped.end)
    }

    /// Only offer a repair if the entire resulting class parses, including its variants.
    pub fn diagnostic(&self, source: &str) -> Option<Diagnostic> {
        let error = self.parsed.as_ref().err()?;
        let span = error.span;
        let raw = source.get(self.range.clone())?;
        let relative =
            span.start.checked_sub(self.range.start)?..span.end.checked_sub(self.range.start)?;
        let word = self.decoded.as_deref().unwrap_or(raw);
        word.get(relative.clone())?;
        let range = self.spelling(raw, relative.clone())?;
        let replacement = error
            .replacement()
            .filter(|s| !s.chars().any(|c| c.is_control() || matches!(c, '"' | '\\')))
            .filter(|candidate| {
                let mut fixed = word.to_owned();
                fixed.replace_range(relative.clone(), candidate);
                parse_class_token(&fixed, 0).is_ok()
            })
            .map(str::to_owned);
        Some(Diagnostic {
            range,
            message: error.to_string(),
            replacement,
        })
    }
}

#[derive(Default, Debug)]
pub struct Analysis {
    pub classes: Vec<Class>,
    pub literals: Vec<Range<usize>>,
    pub error: Option<SyntaxError>,
}

/// Calls the same scanner for editors and command-line clients. The visitor can inspect host
/// imports and view attributes without a second lex or a dependency on a compiler.
pub fn analyze(source: &str, mut visit: impl FnMut(&Lex<'_>, usize)) -> Analysis {
    let tables = match LexTables::tokenize(source) {
        Ok(t) => t,
        Err(e) => {
            return Analysis {
                error: Some(e.into()),
                ..Analysis::default()
            };
        }
    };
    scan(&tables.lex(source), source.len(), &mut visit)
}

pub(crate) fn scan(lex: &Lex<'_>, limit: usize, mut visit: impl FnMut(&Lex<'_>, usize)) -> Analysis {
    let source = lex.src;
    let mut view_end = 0;
    let mut groups = Vec::new();
    let mut recipe_end = 0;
    let mut style_end = 0;
    let mut result = Analysis::default();
    let mut i = 0;
    while i < lex.len() {
        if let Some(after) = is_macro_rules_at(lex, i, lex.len()) {
            i = after;
            continue;
        }
        visit(lex, i);
        if lex.is_punct(i + 1, b'!') && matches!(lex.punct_byte(i + 2), Some(b'{' | b'(' | b'[')) {
            let close = lex.close(i + 2);
            match lex.ident(i) {
                Some("view") => view_end = view_end.max(close),
                Some("recipe") => recipe_end = recipe_end.max(close),
                _ => {}
            }
        }
        if i < view_end {
            while groups.last().is_some_and(|&open| lex.close(open) <= i) {
                groups.pop();
            }
            if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
                groups.push(i);
            }
        }
        if i < recipe_end
            && matches!(
                lex.ident(i),
                Some("base" | "variants" | "compound_variants" | "compound_slots")
            )
            && lex.is_punct(i + 1, b':')
            && matches!(lex.punct_byte(i + 2), Some(b'{' | b'['))
        {
            style_end = style_end.max(lex.close(i + 2));
        }
        if lex.is_string_lit(i)
            && (i >= 2
                && lex.is_punct(i - 1, b':')
                && ((i < view_end
                    && lex.is_ident(i - 2, "class")
                    && groups.last().is_some_and(|&open| lex.is_punct(open, b'(')))
                    || i < style_end)
                || i >= 3
                    && lex.is_ident(i - 3, "tw")
                    && lex.is_punct(i - 2, b'!')
                    && matches!(lex.punct_byte(i - 1), Some(b'(' | b'{' | b'['))
                || i >= 3
                    && lex.is_punct(i - 3, b'.')
                    && lex.is_ident(i - 2, "class")
                    && lex.is_punct(i - 1, b'('))
        {
            let raw = lex.text(i);
            if let (Some(first), Some(last)) = (raw.find('"'), raw.rfind('"'))
                && first < last
            {
                let start = (lex.span(i).start + first + 1).min(limit);
                let end = (lex.span(i).start + last).min(limit);
                result.literals.push(start..end);
                if raw.starts_with('"') && raw.contains('\\') {
                    if let Err(error) = nativeview_view_syntax::unescape_rust_string(raw, false) {
                        result.classes.push(Class {
                            range: start..end,
                            decoded: None,
                            parsed: Err(StyleSyntaxError::new(
                                nativeview_style_syntax::ByteSpan::new(start, end),
                                error.message,
                            )),
                        });
                    } else if let Some(words) = nativeview_edit::literal_words(raw) {
                        for (range, word) in words {
                            let base = lex.span(i).start;
                            let word_start = (base + range.start).min(limit);
                            let word_end = (base + range.end).min(limit);
                            if word_start >= word_end {
                                continue;
                            }
                            let range = word_start..word_end;
                            let Some(spelling) = source.get(range.clone()) else {
                                continue;
                            };
                            let parsed = parse_class_token(&word, range.start);
                            let decoded = (spelling != word).then_some(word);
                            result.classes.push(Class {
                                range,
                                parsed,
                                decoded,
                            });
                        }
                    }
                } else {
                    for (word, offset) in iter_whitespace_tokens(&source[start..end]) {
                        let base = start + offset;
                        result.classes.push(Class {
                            range: base..base + word.len(),
                            decoded: None,
                            parsed: parse_class_token(word, base),
                        });
                    }
                }
            }
        }
        i += 1;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn styles_ignore_prose_comments_and_macro_definitions() {
        let src = r##"// tw!("not-a-class")
          macro_rules! def { () => { tw!("nothing") } }
          view!{ Text("item-center", class: r#"dark:item-center"#) }
          recipe!{ struct R {base:{root:"bg-primry/80"}} }
          tw!("flex-col hovre:bg-primary")
          x.class("items-center")"##;
        let a = analyze(src, |_, _| {});
        assert_eq!(a.classes.len(), 5);
        let mut fixed = src.to_owned();
        for d in a.classes.iter().rev().filter_map(|c| c.diagnostic(src)) {
            fixed.replace_range(d.range, &d.replacement.unwrap());
        }
        assert!(fixed.contains("dark:items-center"));
        assert!(fixed.contains("bg-primary/80"));
        assert!(fixed.contains("hover:bg-primary"));
        assert!(fixed.contains("Text(\"item-center\""));
    }
    #[test]
    fn escaped_whitespace_and_unicode_keep_original_ranges() {
        let src = r#"tw!("flex\nhovre:flex\t\u{69}tem-center")"#;
        let analysis = analyze(src, |_, _| {});
        let mut text = src.to_owned();
        for d in analysis
            .classes
            .iter()
            .rev()
            .filter_map(|c| c.diagnostic(src))
        {
            text.replace_range(d.range, &d.replacement.expect("suggestion"));
        }
        assert_eq!(text, r#"tw!("flex\nhover:flex\titems-center")"#);
    }
    #[test]
    fn zero_width_escaped_class_errors_preserve_diagnostics() {
        for (src, needle) in [
            (r#"tw!("\u{3a}flex")"#, r"\u{3a}"),
            (r#"tw!("hover:\u{3a}flex")"#, r"\u{3a}"),
            (r#"tw!("dark\u{3a}:flex")"#, ":flex"),
        ] {
            let analysis = analyze(src, |_, _| {});
            assert_eq!(analysis.classes.len(), 1, "{src}");
            let diag = analysis.classes[0]
                .diagnostic(src)
                .expect("zero-width error in escaped literal must not be dropped");
            let expected = src.find(needle).expect("needle");
            assert_eq!(diag.range, expected..expected, "{src}");
        }
    }

    #[test]
    fn malformed_sources_do_not_panic_or_rewrite_non_classes() {
        for src in [
            "",
            "tw!(",
            "class: \"",
            "recipe!{",
            "view!{x(}",
            "tw!(\"💙 : / [ \")",
            "// class: \"bad\"",
        ] {
            for c in analyze(src, |_, _| {}).classes {
                let _ = c.diagnostic(src);
            }
        }
    }
}
