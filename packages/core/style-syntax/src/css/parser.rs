//! Block-level CSS parser for `@theme`, `@theme inline`, `:root`, `.dark`,
//! `[data-theme="..."]`, `@layer theme`, and nested `@variant <name>` blocks.

use crate::css::scanner::CssScanner;
use crate::css::value::parse_value;
use crate::css::{
    CssThemeSheet, CustomVariantDecl, MAX_CSS_NESTING_DEPTH, ThemeDecl, ThemePropKind, ThemeRule,
    ThemeScope,
};
use crate::error::CssParseError;
use crate::span::ByteSpan;

/// Parses a Tailwind CSS v4 / shadcn / Uniwind CSS theme sheet into a [`CssThemeSheet`].
///
/// Supports `@theme`, `@theme inline`, `:root`, `.dark`, `[data-theme="name"]`, `@layer theme`,
/// nested `@variant <name>`, `@import`, `@custom-variant`, and `/* ... */` comments.
pub fn parse_css_theme(src: &str) -> Result<CssThemeSheet, CssParseError> {
    let mut scanner = CssScanner::new(src);
    let mut sheet = CssThemeSheet::default();

    loop {
        scanner.skip_ws_and_comments()?;
        if scanner.is_eof() {
            break;
        }
        if scanner.peek() == Some(b'@') {
            parse_top_at_rule(&mut scanner, &mut sheet)?;
        } else {
            let rule = parse_selector_rule(&mut scanner, 0)?;
            sheet.rules.push(rule);
        }
    }

    Ok(sheet)
}

fn parse_top_at_rule(
    sc: &mut CssScanner<'_>,
    sheet: &mut CssThemeSheet,
) -> Result<(), CssParseError> {
    let start = sc.pos();
    sc.bump(); // consume '@'
    let name = sc.read_ident();
    match name {
        "import" => {
            sc.skip_ws_and_comments()?;
            let path = if matches!(sc.peek(), Some(b'"' | b'\'')) {
                let p = sc.read_quoted_string()?;
                sc.skip_ws_and_comments()?;
                // Allow Tailwind CSS v4 import modifiers (e.g. `source("../src")`, `theme(static)`).
                if sc.peek() != Some(b';') {
                    let _ = read_until_semicolon(sc)?;
                }
                p
            } else {
                let raw = read_until_semicolon(sc)?;
                raw.trim().to_owned()
            };
            if sc.peek() != Some(b';') {
                return Err(sc.err_here("expected `;` after `@import`"));
            }
            sc.bump();
            sheet.imports.push(path);
            Ok(())
        }
        "custom-variant" => {
            sc.skip_ws_and_comments()?;
            let var_name = sc.read_ident().to_owned();
            if var_name.is_empty() {
                return Err(sc.err_here("expected variant name after `@custom-variant`"));
            }
            sc.skip_ws_and_comments()?;
            let condition = read_until_semicolon(sc)?.trim().to_owned();
            if condition.is_empty() {
                return Err(sc.err_at(start, sc.pos(), "expected condition in `@custom-variant`"));
            }
            if sc.peek() != Some(b';') {
                return Err(sc.err_here("expected `;` after `@custom-variant`"));
            }
            sc.bump();
            sheet.custom_variants.push(CustomVariantDecl {
                name: var_name,
                condition,
                span: ByteSpan::new(start, sc.pos()),
            });
            Ok(())
        }
        "theme" => {
            let rule = parse_theme_at_rule(sc, start, 0)?;
            sheet.rules.push(rule);
            Ok(())
        }
        "layer" => {
            let rule = parse_layer_at_rule(sc, start, 0)?;
            sheet.rules.push(rule);
            Ok(())
        }
        "variant" => {
            let rule = parse_variant_at_rule(sc, start, 0)?;
            sheet.rules.push(rule);
            Ok(())
        }
        "" => Err(sc.err_at(start, start + 1, "expected at-rule name after `@`")),
        other => Err(sc.err_at(
            start,
            sc.pos(),
            format!("unsupported CSS theme at-rule `@{other}`"),
        )),
    }
}

fn parse_theme_at_rule(
    sc: &mut CssScanner<'_>,
    start: usize,
    depth: usize,
) -> Result<ThemeRule, CssParseError> {
    sc.skip_ws_and_comments()?;
    let mut inline = false;
    if sc.peek() != Some(b'{') {
        let modifier_start = sc.pos();
        let modifier = sc.read_ident();
        if modifier == "inline" {
            inline = true;
            sc.skip_ws_and_comments()?;
        } else if modifier.is_empty() {
            return Err(sc.err_here("expected `{` or `inline` after `@theme`"));
        } else {
            return Err(sc.err_at(
                modifier_start,
                sc.pos(),
                format!("unsupported `@theme` modifier `{modifier}` (expected `inline` or `{{`)"),
            ));
        }
    }
    parse_rule_body(sc, ThemeScope::Theme { inline }, start, depth)
}

fn parse_layer_at_rule(
    sc: &mut CssScanner<'_>,
    start: usize,
    depth: usize,
) -> Result<ThemeRule, CssParseError> {
    sc.skip_ws_and_comments()?;
    let layer_start = sc.pos();
    let layer_name = sc.read_ident();
    if layer_name != "theme" {
        return Err(sc.err_at(
            layer_start,
            sc.pos(),
            format!("expected `@layer theme {{ ... }}`, got `@layer {layer_name}`"),
        ));
    }
    sc.skip_ws_and_comments()?;
    parse_rule_body(sc, ThemeScope::LayerTheme, start, depth)
}

fn parse_variant_at_rule(
    sc: &mut CssScanner<'_>,
    start: usize,
    depth: usize,
) -> Result<ThemeRule, CssParseError> {
    sc.skip_ws_and_comments()?;
    let name_start = sc.pos();
    let name = sc.read_ident().to_owned();
    if name.is_empty() {
        return Err(sc.err_at(name_start, sc.pos(), "expected variant name after `@variant`"));
    }
    sc.skip_ws_and_comments()?;
    parse_rule_body(sc, ThemeScope::Variant(name), start, depth)
}

fn parse_selector_rule(sc: &mut CssScanner<'_>, depth: usize) -> Result<ThemeRule, CssParseError> {
    let start = sc.pos();
    let segments = read_selector_segments(sc)?;
    let scope = parse_selector_list(sc, &segments, start)?;
    parse_rule_body(sc, scope, start, depth)
}

/// Reads comma-separated selector segments before `{`, tracking each segment's exact source start
/// offset, validating quoted strings and `[...]` brackets, and stripping inline `/* ... */` comments.
fn read_selector_segments(sc: &mut CssScanner<'_>) -> Result<Vec<(String, usize)>, CssParseError> {
    let start = sc.pos();
    let mut segments = Vec::new();
    let mut cur = String::new();
    let mut cur_start: Option<usize> = None;
    let mut bracket_depth = 0usize;

    while !sc.is_eof() {
        if sc.peek() == Some(b'/') && sc.peek_at(1) == Some(b'*') {
            sc.skip_ws_and_comments()?;
            continue;
        }
        let Some(b) = sc.peek() else {
            break;
        };
        if b == b'{' {
            if bracket_depth > 0 {
                return Err(sc.err_at(start, sc.pos(), "unclosed `[` in CSS selector"));
            }
            let seg_start = cur_start.unwrap_or(sc.pos());
            segments.push((cur.trim().to_owned(), seg_start));
            return Ok(segments);
        }
        if bracket_depth == 0 && (b == b';' || b == b'}') {
            return Err(sc.err_at(
                start,
                sc.pos() + 1,
                format!("unexpected `{}` while parsing CSS selector", b as char),
            ));
        }
        if bracket_depth == 0 && b == b',' {
            let seg_start = cur_start.unwrap_or(sc.pos());
            segments.push((cur.trim().to_owned(), seg_start));
            cur.clear();
            cur_start = None;
            sc.bump();
            continue;
        }
        match b {
            b'"' | b'\'' => {
                if cur_start.is_none() {
                    cur_start = Some(sc.pos());
                }
                let q_start = sc.pos();
                let _ = sc.read_quoted_string()?;
                cur.push_str(sc.src().get(q_start..sc.pos()).unwrap_or(""));
            }
            b'[' => {
                if cur_start.is_none() {
                    cur_start = Some(sc.pos());
                }
                bracket_depth += 1;
                sc.bump();
                cur.push('[');
            }
            b']' => {
                if bracket_depth == 0 {
                    return Err(sc.err_here("unmatched `]` in CSS selector"));
                }
                bracket_depth -= 1;
                sc.bump();
                cur.push(']');
            }
            _ => {
                if let Some(ch) = sc.rest().chars().next() {
                    if !ch.is_whitespace() && cur_start.is_none() {
                        cur_start = Some(sc.pos());
                    }
                    sc.advance(ch.len_utf8());
                    cur.push(ch);
                }
            }
        }
    }
    if bracket_depth > 0 {
        return Err(sc.err_at(start, sc.pos(), "unclosed `[` in CSS selector"));
    }
    Err(sc.err_at(start, sc.pos(), "expected `{` after CSS selector"))
}

fn parse_selector_list(
    sc: &CssScanner<'_>,
    segments: &[(String, usize)],
    start: usize,
) -> Result<ThemeScope, CssParseError> {
    if segments.is_empty() || (segments.len() == 1 && segments[0].0.is_empty()) {
        return Err(sc.err_at(start, sc.pos(), "empty CSS selector before `{`"));
    }
    if segments.len() == 1 {
        return parse_single_selector(sc, &segments[0].0, segments[0].1);
    }
    let mut scopes = Vec::with_capacity(segments.len());
    for (part, seg_start) in segments {
        if part.is_empty() {
            return Err(sc.err_at(
                *seg_start,
                (*seg_start).saturating_add(1),
                "empty selector in comma-separated CSS selector list",
            ));
        }
        scopes.push(parse_single_selector(sc, part, *seg_start)?);
    }
    Ok(ThemeScope::SelectorList(scopes))
}

fn parse_single_selector(
    sc: &CssScanner<'_>,
    sel: &str,
    start: usize,
) -> Result<ThemeScope, CssParseError> {
    if sel == ":root" {
        return Ok(ThemeScope::Root);
    }
    if sel == ".light" || sel == ":root.light" {
        return Ok(ThemeScope::LightClass);
    }
    if sel == ".dark" || sel == ":root.dark" {
        return Ok(ThemeScope::DarkClass);
    }
    let attr = sel.strip_prefix(":root").unwrap_or(sel);
    if let Some(inner) = attr.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let inner = inner.trim();
        if let Some(rhs) = inner.strip_prefix("data-theme") {
            let rhs = rhs.trim_start();
            if let Some(val_raw) = rhs.strip_prefix('=') {
                let val_raw = val_raw.trim();
                let theme_name = if (val_raw.starts_with('"')
                    && val_raw.ends_with('"')
                    && val_raw.len() >= 2)
                    || (val_raw.starts_with('\'') && val_raw.ends_with('\'') && val_raw.len() >= 2)
                {
                    &val_raw[1..val_raw.len() - 1]
                } else {
                    val_raw
                };
                if !theme_name.is_empty() {
                    return Ok(ThemeScope::DataTheme(theme_name.to_owned()));
                }
            }
        }
    }
    Err(sc.err_at(
        start,
        start.saturating_add(sel.len()),
        format!(
            "unsupported theme selector `{sel}` (expected `:root`, `.light`, `.dark`, or `[data-theme=\"...\"]`)"
        ),
    ))
}

fn parse_rule_body(
    sc: &mut CssScanner<'_>,
    scope: ThemeScope,
    rule_start: usize,
    depth: usize,
) -> Result<ThemeRule, CssParseError> {
    if depth >= MAX_CSS_NESTING_DEPTH {
        return Err(sc.err_at(
            rule_start,
            sc.pos(),
            format!("CSS rule nesting depth exceeds maximum ({MAX_CSS_NESTING_DEPTH})"),
        ));
    }
    if sc.peek() != Some(b'{') {
        return Err(sc.err_here("expected `{` to open CSS rule block"));
    }
    let open_brace = sc.pos();
    sc.bump(); // consume '{'

    let mut declarations = Vec::new();
    let mut nested = Vec::new();
    let next_depth = depth + 1;

    loop {
        sc.skip_ws_and_comments()?;
        if sc.is_eof() {
            return Err(sc.err_at(open_brace, sc.pos(), "unclosed `{` in CSS theme block"));
        }
        match sc.peek() {
            Some(b'}') => {
                sc.bump();
                return Ok(ThemeRule {
                    scope,
                    declarations,
                    nested,
                    span: ByteSpan::new(rule_start, sc.pos()),
                });
            }
            Some(b'@') => {
                let nested_start = sc.pos();
                sc.bump();
                let at_name = sc.read_ident();
                let child = match at_name {
                    "variant" => parse_variant_at_rule(sc, nested_start, next_depth)?,
                    "theme" => parse_theme_at_rule(sc, nested_start, next_depth)?,
                    "layer" => parse_layer_at_rule(sc, nested_start, next_depth)?,
                    "" => {
                        return Err(sc.err_at(
                            nested_start,
                            nested_start + 1,
                            "expected at-rule name after `@`",
                        ));
                    }
                    other => {
                        return Err(sc.err_at(
                            nested_start,
                            sc.pos(),
                            format!("unsupported nested CSS at-rule `@{other}`"),
                        ));
                    }
                };
                nested.push(child);
            }
            Some(b':' | b'.' | b'[') => {
                let child = parse_selector_rule(sc, next_depth)?;
                nested.push(child);
            }
            Some(b';') => {
                // Stray empty semicolon inside block.
                sc.bump();
            }
            Some(_) => {
                let decl = parse_declaration(sc)?;
                declarations.push(decl);
            }
            None => break,
        }
    }

    Err(sc.err_at(open_brace, sc.pos(), "unclosed `{` in CSS theme block"))
}

fn parse_declaration(sc: &mut CssScanner<'_>) -> Result<ThemeDecl, CssParseError> {
    let decl_start = sc.pos();
    let mut name = sc.read_ident().to_owned();
    // Tailwind CSS v4 supports `--color-*: initial;` namespace resets inside `@theme`.
    if name.starts_with("--") && name.ends_with('-') && sc.peek() == Some(b'*') {
        sc.bump();
        name.push('*');
    }
    if name.is_empty() {
        return Err(sc.err_here("expected CSS property name"));
    }
    if name == "--" {
        return Err(sc.err_at(decl_start, sc.pos(), "empty custom property name `--`"));
    }
    sc.skip_ws_and_comments()?;
    if sc.peek() != Some(b':') {
        return Err(sc.err_here(format!("expected `:` after property `{name}`")));
    }
    sc.bump(); // consume ':'

    let (raw_val, val_span) = sc.read_decl_value()?;
    if raw_val.is_empty() {
        return Err(sc.err_at(
            decl_start,
            sc.pos(),
            format!("missing value for property `{name}`"),
        ));
    }

    let kind = ThemePropKind::classify(&name);
    let value = parse_value(sc.src(), &raw_val, val_span, kind, 0)?;
    let decl_end = val_span.end;

    if sc.peek() == Some(b';') {
        sc.bump();
    } else if sc.peek() != Some(b'}') {
        return Err(sc.err_here(format!("expected `;` or `}}` after `{name}` declaration")));
    }

    Ok(ThemeDecl {
        name,
        kind,
        value,
        span: ByteSpan::new(decl_start, decl_end),
    })
}

fn read_until_semicolon(sc: &mut CssScanner<'_>) -> Result<String, CssParseError> {
    let start = sc.pos();
    let mut out = String::new();
    let mut stack = [0u8; MAX_CSS_NESTING_DEPTH];
    let mut depth = 0usize;
    while !sc.is_eof() {
        if sc.peek() == Some(b'/') && sc.peek_at(1) == Some(b'*') {
            sc.skip_ws_and_comments()?;
            continue;
        }
        let Some(b) = sc.peek() else {
            break;
        };
        if depth == 0 && b == b';' {
            return Ok(out);
        }
        if depth == 0 && (b == b'{' || b == b'}') {
            return Err(sc.err_here("unexpected brace before `;`"));
        }
        match b {
            b'"' | b'\'' => {
                let q_start = sc.pos();
                let _ = sc.read_quoted_string()?;
                out.push_str(sc.src().get(q_start..sc.pos()).unwrap_or(""));
            }
            b'(' | b'[' => {
                if depth >= MAX_CSS_NESTING_DEPTH {
                    return Err(sc.err_here(format!(
                        "CSS delimiter nesting depth exceeds maximum ({MAX_CSS_NESTING_DEPTH})"
                    )));
                }
                stack[depth] = b;
                depth += 1;
                sc.bump();
                out.push(b as char);
            }
            b')' | b']' => {
                let expected_open = if b == b')' { b'(' } else { b'[' };
                if depth == 0 {
                    return Err(sc.err_here(format!("unmatched `{}`", b as char)));
                }
                if stack[depth - 1] != expected_open {
                    let expected_close = if stack[depth - 1] == b'(' { ')' } else { ']' };
                    return Err(sc.err_here(format!(
                        "mismatched `{}` (expected `{expected_close}`)",
                        b as char
                    )));
                }
                depth -= 1;
                sc.bump();
                out.push(b as char);
            }
            _ => {
                if let Some(ch) = sc.rest().chars().next() {
                    sc.advance(ch.len_utf8());
                    out.push(ch);
                }
            }
        }
    }
    if depth > 0 {
        let opener = stack[depth - 1] as char;
        return Err(sc.err_at(start, sc.pos(), format!("unclosed `{opener}` before `;`")));
    }
    Err(sc.err_at(start, sc.pos(), "expected `;` before end of input"))
}
