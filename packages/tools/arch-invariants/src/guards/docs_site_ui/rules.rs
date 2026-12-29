//! User-facing copy and `tw!(...)` utility-class rules for `[INV:docs-site-visual-guidelines]`.

use std::sync::LazyLock;

use nativeview_mdx::validate::{
    EXTRA_HYPE_ADJECTIVES, FORBIDDEN_INTERNAL_TERMS, FORBIDDEN_INTERNAL_TYPES,
    FORBIDDEN_PROMO_WORDS, contains_internal_type, contains_layer_number, contains_word_phrase,
};
use regex::Regex;

use crate::Violation;
use crate::source_files::line_in_ranges;

/// Docs-site specific marketing-jargon / stale-brand phrases beyond the canonical `nativeview-mdx`
/// forbidden internal terms and types.
static BANNED_SITE_PHRASES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(\bNvCrdtDelta\b|\bNV_DRAW1\b|\bFenwick\b|\bPortal Bar\b|\bAether Workspace\b|\bNV Kitchen Sink\b|\bL0[–-]L4\b|\bTracked Packages\b|\bLive Embedded Playgrounds\b)",
    )
    .expect("banned site phrases regex")
});

fn is_fixed_tw_size(sz: &str) -> bool {
    !sz.is_empty() && !matches!(sz, "auto" | "full" | "screen" | "min" | "max" | "fit")
}

fn has_tw_square_circle(tokens: &[&str]) -> bool {
    let mut w: Option<&str> = None;
    let mut h: Option<&str> = None;
    for &tok in tokens {
        if tok.contains(':') {
            continue;
        }
        if let Some(sz) = tok.strip_prefix("size-")
            && is_fixed_tw_size(sz)
        {
            w = Some(sz);
            h = Some(sz);
        } else if let Some(sz) = tok.strip_prefix("w-") {
            w = is_fixed_tw_size(sz).then_some(sz);
        } else if let Some(sz) = tok.strip_prefix("h-") {
            h = is_fixed_tw_size(sz).then_some(sz);
        }
    }
    matches!((w, h), (Some(a), Some(b)) if a == b)
}

fn tw_oversized_radius_suffix(util: &str) -> Option<&str> {
    let rest = util.strip_prefix("rounded-")?;
    let suffix = match rest.split_once('-') {
        Some((
            "t" | "r" | "b" | "l" | "s" | "e" | "tl" | "tr" | "br" | "bl" | "ss" | "se" | "ee"
            | "es",
            sz,
        )) => sz,
        None => rest,
        _ => return None,
    };
    matches!(suffix, "xl" | "2xl" | "3xl" | "full").then_some(suffix)
}

pub(super) fn check_copy_text(
    rel: &str,
    raw: &str,
    tests: &[(usize, usize)],
    text: &str,
    line_no: usize,
    out: &mut Vec<Violation>,
) {
    if line_in_ranges(line_no, tests) {
        return;
    }
    let trimmed = text.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("nv://")
        || trimmed.starts_with("data-")
    {
        return;
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "cold repo-scan guard feeding nativeview_mdx::validate lowercase matchers"
    )]
    let lower = trimmed.to_ascii_lowercase();

    for &word in FORBIDDEN_PROMO_WORDS
        .iter()
        .chain(EXTRA_HYPE_ADJECTIVES.iter())
    {
        if contains_word_phrase(&lower, word) {
            out.push(Violation::at(
                rel,
                raw,
                line_no,
                format!(
                    "promotional adjective `{word}` in docs-site user-facing copy ([INV:docs-site-visual-guidelines])"
                ),
            ));
        }
    }

    for &term in FORBIDDEN_INTERNAL_TERMS {
        if contains_word_phrase(&lower, term) {
            out.push(Violation::at(
                rel,
                raw,
                line_no,
                format!(
                    "banned internal term `{term}` in docs-site user-facing copy ([INV:docs-site-visual-guidelines])"
                ),
            ));
        }
    }

    for &ty in FORBIDDEN_INTERNAL_TYPES {
        if contains_internal_type(&lower, ty) {
            out.push(Violation::at(
                rel,
                raw,
                line_no,
                format!(
                    "banned internal type `{ty}` in docs-site user-facing copy ([INV:docs-site-visual-guidelines])"
                ),
            ));
        }
    }

    if contains_layer_number(&lower) {
        out.push(Violation::at(
            rel,
            raw,
            line_no,
            "banned internal `layer N` reference in docs-site user-facing copy ([INV:docs-site-visual-guidelines])",
        ));
    }

    for m in BANNED_SITE_PHRASES.find_iter(trimmed) {
        out.push(Violation::at(
            rel,
            raw,
            line_no,
            format!(
                "banned internal-plumbing or marketing-jargon phrase `{}` in docs-site user-facing copy ([INV:docs-site-visual-guidelines])",
                m.as_str()
            ),
        ));
    }
}

pub(super) fn check_tw_classes(
    rel: &str,
    raw: &str,
    tests: &[(usize, usize)],
    classes: &str,
    line_no: usize,
    out: &mut Vec<Violation>,
) {
    if line_in_ranges(line_no, tests) {
        return;
    }
    let tokens: Vec<&str> = classes.split_whitespace().collect();
    let is_square_circle = has_tw_square_circle(&tokens);
    for tok in tokens {
        let util = tok.rsplit(':').next().unwrap_or(tok);
        let heavy_weight = matches!(util, "font-bold" | "font-extrabold" | "font-black")
            || util
                .strip_prefix("font-[")
                .and_then(|s| s.strip_suffix(']'))
                .and_then(|n| n.parse::<u32>().ok())
                .is_some_and(|w| w > 600);
        if heavy_weight {
            out.push(Violation::at(
                rel,
                raw,
                line_no,
                format!(
                    "tw! class `{tok}` exceeds font_weight 600 ([INV:docs-site-visual-guidelines]); use font-normal, font-medium, or font-semibold"
                ),
            ));
        } else if let Some(suffix) = tw_oversized_radius_suffix(util)
            && (suffix != "full" || !is_square_circle)
        {
            out.push(Violation::at(
                rel,
                raw,
                line_no,
                format!(
                    "tw! class `{tok}` exceeds 8px radius ([INV:docs-site-visual-guidelines]); use rounded-md / rounded-lg or a square circular primitive"
                ),
            ));
        }
    }
}
