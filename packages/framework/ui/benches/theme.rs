//! Criterion benchmarks for the unified OKLCH `Theme`.
//!
//! - `theme/preset_lookup`: compile-time preset table index (Light/Dark/HC × brand).
//! - `theme/resolve_system`: `ThemeConfig::resolve` following the OS appearance.
//! - `theme/with_accent_runtime`: runtime OKLCH accent re-derivation (Studio per-workspace accent).
//! - `theme/build_full_runtime`: every token generated at runtime (what the `const` presets avoid).
//! - `theme/hex_bridge_write`: `Hex` formatting into a reused buffer (Phase-0 `style:` bridge).
//! - `theme/with_text_scale`: Dynamic Type 150%–300% zero-alloc token derivation.
//! - `theme/scaled_control_px`: Dynamic Type control-target sizing helper.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::fmt::Write as _;
    use std::hint::black_box;

    use criterion::Criterion;
    use nativeview_style::{StyleEnv, ThemeStyleCache};
    use nativeview_ui::recipes::{InputRecipe, InputRecipeProps};
    use nativeview_ui::{
        Accent, Appearance, ColorHex, Polarity, Skin, TenantBrand, Theme, ThemeConfig,
    };

    pub fn bench(c: &mut Criterion) {
        let mut g = c.benchmark_group("theme");
        g.bench_function("preset_lookup", |b| {
            b.iter(|| Theme::preset(black_box(Polarity::HighContrastDark), black_box(Skin::Precision)))
        });
        g.bench_function("resolve_system", |b| {
            let cfg = ThemeConfig::new(Skin::Precision).with_tenant(TenantBrand::STUDIO);
            b.iter(|| black_box(cfg).resolve(black_box(Appearance::DARK)))
        });
        g.bench_function("with_accent_runtime", |b| {
            let base = Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::STUDIO);
            b.iter(|| black_box(base).with_accent(black_box(Accent::VIOLET)))
        });
        g.bench_function("build_full_runtime", |b| {
            b.iter(|| Theme::build(black_box(Polarity::Light), black_box(Skin::Shadcn)))
        });
        g.bench_function("hex_bridge_write", |b| {
            let theme = Theme::DARK;
            let mut buf = String::with_capacity(64);
            b.iter(|| {
                buf.clear();
                let _ = write!(buf, "{}", black_box(theme.border.subtle).hex());
                buf.len()
            })
        });
        g.bench_function("with_text_scale", |b| {
            let base = Theme::preset(Polarity::Dark, Skin::Precision);
            b.iter(|| black_box(base).with_text_scale(black_box(2.0)))
        });
        g.bench_function("apply_trait_text_scale", |b| {
            let base = Theme::preset(Polarity::Light, Skin::Precision);
            b.iter(|| black_box(base).apply_trait_text_scale(black_box(1.5)))
        });
        g.bench_function("scaled_control_px", |b| {
            let scaled = Theme::DARK.with_text_scale(2.0);
            b.iter(|| black_box(&scaled).scaled_control_px(black_box(38.0)))
        });
        let values = Theme::HIGH_CONTRAST_DARK.to_theme_values();
        let env = StyleEnv::default();
        let cache = ThemeStyleCache::new();
        let props = InputRecipeProps {
            invalid: true,
            skin: Skin::Editorial,
            ..Default::default()
        };
        let field = InputRecipe.field(props);
        g.bench_function("recipe_field_uncached", |b| {
            b.iter(|| black_box(&field).resolve(&values, &env))
        });
        g.bench_function("recipe_field_cached", |b| {
            b.iter(|| InputRecipe.field(black_box(props)).resolve_cached(&cache, &values, &env))
        });
        g.finish();
    }
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_group!(benches, native::bench);
#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(benches);
