//! Shared compile-time and CLI CSS theme evaluation (`color-mix`, OKLCH/OKLab/HSL/RGB conversion,
//! `calc(...)` evaluation, and `@theme`/`@variant` scope resolution).
//!
//! Used by both `nativeview-style-macros` and `nativeview-cli` (`nv theme import`) so both
//! pipelines produce bit-identical resolved colors, lengths, and diagnostics.

pub mod calc;
pub mod color;
pub mod relative_color;
pub mod theme;

pub use calc::eval_calc_expr;
pub use color::{
    color_expr_is_dynamic, color_expr_uses_light_dark, eval_color_expr, hsl_to_srgb,
    lookup_named_color, mix_colors, normalize_mix_weights, oklab_to_srgb, oklch_to_srgb,
    rgb_to_srgb, scale_alpha, value_uses_light_dark,
};
pub use relative_color::{eval_relative_channel_calc, validate_relative_channel_calc};
pub use theme::{
    collect_scope_buckets, css_length_to_px, explicit_color_scheme_dark, is_variant_dark,
    merge_decl_maps, resolve_value, DeclMap, EvalError, ResolvedVal, ScopeBuckets,
};

/// Advances `pos` past any leading ASCII whitespace bytes in `src`.
#[inline]
pub(crate) fn skip_ascii_ws(src: &str, pos: &mut usize) {
    let bytes = src.as_bytes();
    while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
        *pos += 1;
    }
}

/// Consumes any chained unary `+` / `-` signs (interspersed with ASCII whitespace) from `src` at
/// `pos`, returning `true` when the net sign is negative.
#[inline]
pub(crate) fn consume_unary_neg(src: &str, pos: &mut usize) -> bool {
    let mut neg = false;
    loop {
        skip_ascii_ws(src, pos);
        match src.as_bytes().get(*pos) {
            Some(b'+') => *pos += 1,
            Some(b'-') => {
                *pos += 1;
                neg = !neg;
            }
            _ => return neg,
        }
    }
}

/// Shared unary `+`/`-` prefix parser over a primary-atom parser (`calc()` and relative colors).
pub(crate) trait UnaryCalcParser {
    type Num: core::ops::Neg<Output = Self::Num>;
    type Err;
    fn consume_unary_signs(&mut self) -> bool;
    fn parse_atom(&mut self) -> Result<Self::Num, Self::Err>;
}

/// Parses optional chained unary `+`/`-` signs followed by one primary atom.
#[inline]
pub(crate) fn parse_unary_expr<P: UnaryCalcParser>(parser: &mut P) -> Result<P::Num, P::Err> {
    let neg = parser.consume_unary_signs();
    let val = parser.parse_atom()?;
    Ok(if neg { -val } else { val })
}
