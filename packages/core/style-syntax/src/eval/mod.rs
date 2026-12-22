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
