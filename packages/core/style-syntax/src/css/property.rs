//! CSS `@property` rule parser/validator and 2D multi-axis (`Skin × Polarity`) selector parser.

use nativeview_abi::Polarity;

use crate::css::color_expr::parse_angle_deg;
use crate::css::scanner::CssScanner;
use crate::css::value::parse_value;
use crate::css::{
    CssLength, CssPropertyRule, CssPropertySyntax, CssValue, LengthUnit, ThemePropKind, ThemeScope,
};
use crate::error::CssParseError;
use crate::span::ByteSpan;

/// Parses `@property --name { syntax: "..."; inherits: true|false; initial-value: ...; }`.
pub(crate) fn parse_property_at_rule(
    sc: &mut CssScanner<'_>,
    start: usize,
) -> Result<CssPropertyRule, CssParseError> {
    sc.skip_ws_and_comments()?;
    let name_start = sc.pos();
    let name = sc.read_ident().to_owned();
    if !name.starts_with("--") || name.len() <= 2 {
        return Err(sc.err_at(
            name_start,
            sc.pos().max(name_start + 1),
            format!("`@property` requires a custom property name starting with `--`, got `{name}`"),
        ));
    }
    sc.skip_ws_and_comments()?;
    if sc.peek() != Some(b'{') {
        return Err(sc.err_here(format!("expected `{{` after `@property {name}`")));
    }
    let open_brace = sc.pos();
    sc.bump();

    let mut syntax: Option<CssPropertySyntax> = None;
    let mut inherits: Option<bool> = None;
    let mut initial_raw: Option<(String, ByteSpan)> = None;

    loop {
        sc.skip_ws_and_comments()?;
        if sc.is_eof() {
            return Err(sc.err_at(open_brace, sc.pos(), "unclosed `{` in `@property` rule"));
        }
        match sc.peek() {
            Some(b'}') => {
                sc.bump();
                break;
            }
            Some(b';') => {
                sc.bump();
            }
            Some(_) => {
                let d_start = sc.pos();
                let desc = sc.read_ident().to_owned();
                if desc.is_empty() {
                    return Err(sc.err_here("expected descriptor name inside `@property` rule"));
                }
                sc.skip_ws_and_comments()?;
                if sc.peek() != Some(b':') {
                    return Err(sc.err_here(format!(
                        "expected `:` after `@property` descriptor `{desc}`"
                    )));
                }
                sc.bump();
                let (raw_val, val_span) = sc.read_decl_value()?;
                if raw_val.is_empty() {
                    return Err(sc.err_at(
                        d_start,
                        sc.pos(),
                        format!("missing value for `@property` descriptor `{desc}`"),
                    ));
                }
                if sc.peek() == Some(b';') {
                    sc.bump();
                } else if sc.peek() != Some(b'}') {
                    return Err(sc.err_here(format!(
                        "expected `;` or `}}` after `@property` descriptor `{desc}`"
                    )));
                }

                if desc.eq_ignore_ascii_case("syntax") {
                    if syntax.is_some() {
                        return Err(sc.err_at(
                            d_start,
                            val_span.end,
                            format!("duplicate `syntax` descriptor in `@property {name}`"),
                        ));
                    }
                    let unquoted = strip_quotes(&raw_val).ok_or_else(|| {
                        sc.err_at(
                            val_span.start,
                            val_span.end,
                            format!(
                                "`@property {name}` `syntax` must be a quoted string (e.g. `\"<color>\"`), got `{raw_val}`"
                            ),
                        )
                    })?;
                    let parsed = CssPropertySyntax::parse(unquoted).ok_or_else(|| {
                        sc.err_at(
                            val_span.start,
                            val_span.end,
                            format!(
                                "unsupported `@property {name}` syntax `\"{unquoted}\"` \
                                 (expected `\"*\"`, `\"<color>\"`, `\"<length>\"`, `\"<number>\"`, \
                                 `\"<integer>\"`, `\"<percentage>\"`, `\"<length-percentage>\"`, \
                                 `\"<angle>\"`, `\"<time>\"`, or `\"<custom-ident>\"`)"
                            ),
                        )
                    })?;
                    syntax = Some(parsed);
                } else if desc.eq_ignore_ascii_case("inherits") {
                    if inherits.is_some() {
                        return Err(sc.err_at(
                            d_start,
                            val_span.end,
                            format!("duplicate `inherits` descriptor in `@property {name}`"),
                        ));
                    }
                    let b = if raw_val.eq_ignore_ascii_case("true") {
                        true
                    } else if raw_val.eq_ignore_ascii_case("false") {
                        false
                    } else {
                        return Err(sc.err_at(
                            val_span.start,
                            val_span.end,
                            format!(
                                "`@property {name}` `inherits` must be `true` or `false`, got `{raw_val}`"
                            ),
                        ));
                    };
                    inherits = Some(b);
                } else if desc.eq_ignore_ascii_case("initial-value") {
                    if initial_raw.is_some() {
                        return Err(sc.err_at(
                            d_start,
                            val_span.end,
                            format!("duplicate `initial-value` descriptor in `@property {name}`"),
                        ));
                    }
                    initial_raw = Some((raw_val, val_span));
                } else {
                    return Err(sc.err_at(
                        d_start,
                        val_span.end,
                        format!(
                            "unknown `@property` descriptor `{desc}` (expected `syntax`, `inherits`, or `initial-value`)"
                        ),
                    ));
                }
            }
            None => return Err(sc.err_at(open_brace, sc.pos(), "unclosed `{` in `@property` rule")),
        }
    }

    let end = sc.pos();
    let syntax = syntax.ok_or_else(|| {
        sc.err_at(
            start,
            end,
            format!("`@property {name}` is missing required `syntax` descriptor"),
        )
    })?;
    let inherits = inherits.ok_or_else(|| {
        sc.err_at(
            start,
            end,
            format!("`@property {name}` is missing required `inherits` descriptor"),
        )
    })?;

    let (initial_value, initial_str) = match initial_raw {
        Some((raw, val_span)) => {
            let parsed = validate_property_initial_value(sc, &name, syntax, &raw, val_span)?;
            (Some(parsed), Some(raw))
        }
        None if syntax == CssPropertySyntax::Universal => (None, None),
        None => {
            return Err(sc.err_at(
                start,
                end,
                format!(
                    "`@property {name}` with syntax `\"{}\"` requires an `initial-value` descriptor",
                    syntax.as_str()
                ),
            ));
        }
    };

    Ok(CssPropertyRule {
        name,
        syntax,
        inherits,
        initial_value,
        initial_raw: initial_str,
        span: ByteSpan::new(start, end),
    })
}

fn validate_property_initial_value(
    sc: &CssScanner<'_>,
    prop_name: &str,
    syntax: CssPropertySyntax,
    raw: &str,
    span: ByteSpan,
) -> Result<CssValue, CssParseError> {
    if raw.to_ascii_lowercase().contains("var(") {
        return Err(sc.err_at(
            span.start,
            span.end,
            format!("`@property {prop_name}` `initial-value` cannot reference `var(...)`"),
        ));
    }
    match syntax {
        CssPropertySyntax::Universal => parse_value(sc.src(), raw, span, ThemePropKind::Custom, 0),
        CssPropertySyntax::Color => {
            let val = parse_value(sc.src(), raw, span, ThemePropKind::Color, 0)?;
            if matches!(val, CssValue::Color(_)) {
                Ok(val)
            } else {
                Err(sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<color>\"`"
                    ),
                ))
            }
        }
        CssPropertySyntax::Length => {
            let val = parse_value(sc.src(), raw, span, ThemePropKind::Custom, 0)?;
            match val {
                CssValue::Length(l) if l.unit != LengthUnit::Percent => Ok(CssValue::Length(l)),
                _ => Err(sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<length>\"`"
                    ),
                )),
            }
        }
        CssPropertySyntax::Percentage => {
            let val = parse_value(sc.src(), raw, span, ThemePropKind::Custom, 0)?;
            match val {
                CssValue::Length(l) if l.unit == LengthUnit::Percent => Ok(CssValue::Length(l)),
                _ => Err(sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<percentage>\"`"
                    ),
                )),
            }
        }
        CssPropertySyntax::LengthPercentage => {
            let val = parse_value(sc.src(), raw, span, ThemePropKind::Custom, 0)?;
            if matches!(val, CssValue::Length(_)) {
                Ok(val)
            } else {
                Err(sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<length-percentage>\"`"
                    ),
                ))
            }
        }
        CssPropertySyntax::Number => {
            let n: f32 = raw.trim().parse().map_err(|_| {
                sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<number>\"`"
                    ),
                )
            })?;
            if !n.is_finite() {
                return Err(sc.err_at(
                    span.start,
                    span.end,
                    format!("`@property {prop_name}` `initial-value` `{raw}` must be finite"),
                ));
            }
            Ok(CssValue::Length(CssLength::new(n, LengthUnit::Unitless)))
        }
        CssPropertySyntax::Integer => {
            let n: i64 = raw.trim().parse().map_err(|_| {
                sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<integer>\"`"
                    ),
                )
            })?;
            Ok(CssValue::Length(CssLength::new(n as f32, LengthUnit::Unitless)))
        }
        CssPropertySyntax::Angle => {
            let deg = parse_angle_deg(raw.trim()).ok_or_else(|| {
                sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<angle>\"`"
                    ),
                )
            })?;
            if raw.trim() != "0"
                && !raw.trim().ends_with("deg")
                && !raw.trim().ends_with("rad")
                && !raw.trim().ends_with("grad")
                && !raw.trim().ends_with("turn")
            {
                return Err(sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` requires an angle unit (`deg`, `rad`, `grad`, `turn`)"
                    ),
                ));
            }
            Ok(CssValue::Length(CssLength::new(deg, LengthUnit::Unitless)))
        }
        CssPropertySyntax::Time => {
            let t = raw.trim();
            let ms = if t == "0" {
                Some(0.0f32)
            } else if let Some(v) = t.strip_suffix("ms") {
                v.parse::<f32>().ok().filter(|x| x.is_finite())
            } else if let Some(v) = t.strip_suffix('s') {
                v.parse::<f32>().ok().filter(|x| x.is_finite()).map(|s| s * 1000.0)
            } else {
                None
            };
            let ms = ms.ok_or_else(|| {
                sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<time>\"`"
                    ),
                )
            })?;
            Ok(CssValue::Length(CssLength::new(ms, LengthUnit::Unitless)))
        }
        CssPropertySyntax::CustomIdent => {
            let t = raw.trim();
            if t.is_empty()
                || !t
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err(sc.err_at(
                    span.start,
                    span.end,
                    format!(
                        "`@property {prop_name}` `initial-value` `{raw}` does not match syntax `\"<custom-ident>\"`"
                    ),
                ));
            }
            Ok(CssValue::Raw(t.to_owned()))
        }
    }
}

/// Parses a 1D or 2D compound theme selector (`:root`, `.light`, `.dark`, `[data-theme="..."]`,
/// `[data-skin="editorial"]`, `[data-skin="editorial"].dark`,
/// `[data-skin="editorial"][data-polarity="high-contrast-dark"]`, etc.).
pub(crate) fn parse_compound_selector(
    sc: &CssScanner<'_>,
    sel: &str,
    start: usize,
) -> Result<ThemeScope, CssParseError> {
    if sel == ":root" {
        return Ok(ThemeScope::Root);
    }
    let mut rest = sel.strip_prefix(":root").unwrap_or(sel);
    if rest.is_empty() {
        return Ok(ThemeScope::Root);
    }

    let mut skin: Option<String> = None;
    let mut data_theme: Option<String> = None;
    let mut polarity: Option<Polarity> = None;
    let mut saw_any = false;

    while !rest.is_empty() {
        if let Some(after_dot) = rest.strip_prefix('.') {
            let len = after_dot
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
                .count();
            if len == 0 {
                return Err(unsupported_selector(sc, sel, start));
            }
            let cls = &after_dot[..len];
            let Some(p) = Polarity::parse(cls) else {
                return Err(unsupported_selector(sc, sel, start));
            };
            if polarity.is_some() {
                return Err(sc.err_at(
                    start,
                    start.saturating_add(sel.len()),
                    format!("duplicate polarity selector in `{sel}`"),
                ));
            }
            polarity = Some(p);
            saw_any = true;
            rest = &after_dot[len..];
        } else if let Some(after_lbr) = rest.strip_prefix('[') {
            let Some(close_idx) = find_attr_close(after_lbr) else {
                return Err(unsupported_selector(sc, sel, start));
            };
            let attr_inner = after_lbr[..close_idx].trim();
            let Some((attr_name, val_raw)) = attr_inner.split_once('=') else {
                return Err(unsupported_selector(sc, sel, start));
            };
            let attr_name = attr_name.trim();
            let val = strip_quotes_or_raw(val_raw.trim());
            if val.is_empty() {
                return Err(sc.err_at(
                    start,
                    start.saturating_add(sel.len()),
                    format!("empty attribute value for `[{attr_name}=...]` in `{sel}`"),
                ));
            }
            match attr_name {
                "data-skin" => {
                    if skin.is_some() || data_theme.is_some() {
                        return Err(sc.err_at(
                            start,
                            start.saturating_add(sel.len()),
                            format!("duplicate skin/theme attribute in `{sel}`"),
                        ));
                    }
                    skin = Some(val.to_owned());
                }
                "data-polarity" => {
                    if polarity.is_some() {
                        return Err(sc.err_at(
                            start,
                            start.saturating_add(sel.len()),
                            format!("duplicate polarity attribute in `{sel}`"),
                        ));
                    }
                    let Some(p) = Polarity::parse(val) else {
                        return Err(sc.err_at(
                            start,
                            start.saturating_add(sel.len()),
                            format!(
                                "invalid `[data-polarity=\"{val}\"]` in `{sel}` \
                                 (expected `light`, `dark`, `high-contrast-light`, or `high-contrast-dark`)"
                            ),
                        ));
                    };
                    polarity = Some(p);
                }
                "data-theme" => {
                    if data_theme.is_some() || skin.is_some() {
                        return Err(sc.err_at(
                            start,
                            start.saturating_add(sel.len()),
                            format!("duplicate skin/theme attribute in `{sel}`"),
                        ));
                    }
                    data_theme = Some(val.to_owned());
                }
                _ => return Err(unsupported_selector(sc, sel, start)),
            }
            saw_any = true;
            rest = &after_lbr[close_idx + 1..];
        } else {
            return Err(unsupported_selector(sc, sel, start));
        }
    }

    if !saw_any {
        return Err(unsupported_selector(sc, sel, start));
    }

    // Preserve exact 1D AST variants for existing selectors.
    if skin.is_none() {
        if let Some(theme_name) = data_theme {
            if let Some(p) = polarity {
                return Ok(ThemeScope::Axis {
                    skin: Some(theme_name),
                    polarity: Some(p),
                });
            }
            return Ok(ThemeScope::DataTheme(theme_name));
        }
        if let Some(p) = polarity {
            // Standalone `.light` / `:root.light` and `.dark` / `:root.dark` stay LightClass / DarkClass.
            let stripped = sel.strip_prefix(":root").unwrap_or(sel);
            if stripped == ".light" {
                return Ok(ThemeScope::LightClass);
            }
            if stripped == ".dark" {
                return Ok(ThemeScope::DarkClass);
            }
            return Ok(ThemeScope::Axis {
                skin: None,
                polarity: Some(p),
            });
        }
    }

    Ok(ThemeScope::Axis { skin, polarity })
}

fn unsupported_selector(sc: &CssScanner<'_>, sel: &str, start: usize) -> CssParseError {
    sc.err_at(
        start,
        start.saturating_add(sel.len()),
        format!(
            "unsupported theme selector `{sel}` (expected `:root`, `.light`, `.dark`, \
             `[data-theme=\"...\"]`, `[data-skin=\"...\"]`, or `[data-polarity=\"...\"]`)"
        ),
    )
}

fn find_attr_close(s: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b']' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn strip_quotes(s: &str) -> Option<&str> {
    let s = s.trim();
    if (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
        || (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
    {
        Some(&s[1..s.len() - 1])
    } else {
        None
    }
}

fn strip_quotes_or_raw(s: &str) -> &str {
    strip_quotes(s).unwrap_or(s)
}
