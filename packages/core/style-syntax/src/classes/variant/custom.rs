//! Tailwind CSS v4 `@custom-variant <name> <condition>;` condition parser.

use crate::span::ByteSpan;

use super::parse::{parse_data_attr_inner, strip_matching_quotes};
use super::{
    ColorSchemeVariant, EnvironmentVariant, InteractiveVariant, SemanticStateVariant, Variant,
};

/// Parses a Tailwind CSS v4 `@custom-variant <name> <condition>;` body into a typed [`Variant`].
///
/// Supports common selector and media conditions such as `(&:where([data-active]))`,
/// `(&[data-state="open"])`, `(&:hover)`, `(&:focus-visible)`, `(&:is(.dark *))`,
/// `(@media print)`, `(@media (prefers-contrast: more))`, and `(@media (orientation: landscape))`.
pub fn parse_custom_variant_condition(condition: &str) -> Option<Variant> {
    let s = strip_balanced_outer_parens(condition.trim());
    if let Some(media) = s.strip_prefix("@media").map(str::trim) {
        return match media {
            "print" => Some(Variant::Environment(EnvironmentVariant::Print)),
            "not print" => Some(Variant::Environment(EnvironmentVariant::NotPrint)),
            "(orientation: portrait)" | "(orientation:portrait)" => {
                Some(Variant::Environment(EnvironmentVariant::Portrait))
            }
            "(orientation: landscape)" | "(orientation:landscape)" => {
                Some(Variant::Environment(EnvironmentVariant::Landscape))
            }
            "(prefers-contrast: more)" | "(prefers-contrast:more)" => {
                Some(Variant::Environment(EnvironmentVariant::ContrastMore))
            }
            "(prefers-contrast: less)" | "(prefers-contrast:less)" => {
                Some(Variant::Environment(EnvironmentVariant::ContrastLess))
            }
            "(forced-colors: active)" | "(forced-colors:active)" => {
                Some(Variant::Environment(EnvironmentVariant::ForcedColors))
            }
            "(prefers-reduced-motion: reduce)" | "(prefers-reduced-motion:reduce)" => {
                Some(Variant::Environment(EnvironmentVariant::MotionReduce))
            }
            "(prefers-reduced-motion: no-preference)" | "(prefers-reduced-motion:no-preference)" => {
                Some(Variant::Environment(EnvironmentVariant::MotionSafe))
            }
            "(pointer: coarse)" | "(pointer:coarse)" => {
                Some(Variant::Environment(EnvironmentVariant::PointerCoarse))
            }
            "(pointer: fine)" | "(pointer:fine)" => {
                Some(Variant::Environment(EnvironmentVariant::PointerFine))
            }
            _ => None,
        };
    }

    let rest = s.strip_prefix('&').map(str::trim).unwrap_or(s);
    // Unwrap balanced `:where(...)` / `:is(...)` wrapper around the inner selector.
    let inner = strip_balanced_fn_wrapper(rest, ":where")
        .or_else(|| strip_balanced_fn_wrapper(rest, ":is"))
        .unwrap_or(rest);

    if inner == ".dark *" || inner == ".dark, .dark *" || inner == ".dark,.dark *" {
        return Some(Variant::ColorScheme(ColorSchemeVariant::Dark));
    }
    if inner == ".light *" || inner == ".light, .light *" || inner == ".light,.light *" {
        return Some(Variant::ColorScheme(ColorSchemeVariant::Light));
    }
    if let Some(bracketed) = inner.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
        let trimmed = bracketed.trim();
        if let Some(data_body) = trimmed.strip_prefix("data-") {
            return parse_data_attr_inner(data_body, condition, ByteSpan::new(0, condition.len()))
                .ok()
                .map(Variant::DataAttr);
        }
        if let Some(st) = classify_aria_attr_as_variant(trimmed) {
            return Some(st);
        }
    }
    if let Some(pseudo) = inner.strip_prefix(':') {
        return classify_css_pseudo_variant(pseudo);
    }
    None
}

/// Strips outer `(...)` pairs only when the leading `(` matches the trailing `)`.
fn strip_balanced_outer_parens(mut s: &str) -> &str {
    loop {
        if !(s.starts_with('(') && s.ends_with(')')) {
            return s;
        }
        let mut depth = 0usize;
        let mut wraps_all = true;
        for (i, b) in s.bytes().enumerate() {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && i + 1 < s.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            s = s[1..s.len() - 1].trim();
        } else {
            return s;
        }
    }
}

/// Unwraps `<prefix>(...)` only when the opening `(` matches the final `)`.
fn strip_balanced_fn_wrapper<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let after = s.strip_prefix(prefix)?;
    if !(after.starts_with('(') && after.ends_with(')')) {
        return None;
    }
    let unwrapped = strip_balanced_outer_parens(after);
    (unwrapped.len() < after.len()).then_some(unwrapped)
}

/// Maps genuine CSS pseudo-classes (never breakpoints, platforms, or media names like `&:md`).
fn classify_css_pseudo_variant(pseudo: &str) -> Option<Variant> {
    let v = match pseudo {
        "hover" => Variant::Interactive(InteractiveVariant::Hover),
        "focus" => Variant::Interactive(InteractiveVariant::Focus),
        "focus-visible" => Variant::Interactive(InteractiveVariant::FocusVisible),
        "focus-within" => Variant::Interactive(InteractiveVariant::FocusWithin),
        "active" => Variant::Interactive(InteractiveVariant::Active),
        "disabled" => Variant::Interactive(InteractiveVariant::Disabled),
        "open" => Variant::SemanticState(SemanticStateVariant::Open),
        "checked" => Variant::SemanticState(SemanticStateVariant::Checked),
        "indeterminate" => Variant::SemanticState(SemanticStateVariant::Indeterminate),
        "invalid" => Variant::SemanticState(SemanticStateVariant::Invalid),
        "read-only" => Variant::SemanticState(SemanticStateVariant::ReadOnly),
        "required" => Variant::SemanticState(SemanticStateVariant::Required),
        _ => return None,
    };
    Some(v)
}

fn classify_aria_attr_as_variant(trimmed: &str) -> Option<Variant> {
    let (key, val) = match trimmed.split_once('=') {
        Some((k, v)) => (k.trim(), Some(strip_matching_quotes(v.trim()))),
        None => (trimmed, None),
    };
    if let Some(v) = val
        && v != "true"
        && key != "aria-current"
        && key != "aria-haspopup"
    {
        return None;
    }
    match key {
        "aria-expanded" => Some(Variant::SemanticState(SemanticStateVariant::Open)),
        "aria-checked" => Some(Variant::SemanticState(SemanticStateVariant::Checked)),
        "aria-selected" => Some(Variant::SemanticState(SemanticStateVariant::Selected)),
        "aria-invalid" => Some(Variant::SemanticState(SemanticStateVariant::Invalid)),
        "aria-readonly" => Some(Variant::SemanticState(SemanticStateVariant::ReadOnly)),
        "aria-pressed" => Some(Variant::SemanticState(SemanticStateVariant::Pressed)),
        "aria-busy" => Some(Variant::SemanticState(SemanticStateVariant::Busy)),
        "aria-required" => Some(Variant::SemanticState(SemanticStateVariant::Required)),
        "aria-current" => Some(Variant::SemanticState(SemanticStateVariant::Current)),
        "aria-haspopup" => Some(Variant::SemanticState(SemanticStateVariant::HasPopup)),
        "aria-disabled" => Some(Variant::Interactive(InteractiveVariant::Disabled)),
        _ => None,
    }
}
