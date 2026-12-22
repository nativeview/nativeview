//! Per-`(Theme, preset_key)` `PackedStyle` preset cache and compile-time `.rodata`
//! [`ConstPackedStyle`] primitives for `nativeview-ui`.
//!
//! Eliminates per-render `TypedStyle` construction, `Box<StyleExtra>` / `Vec<StyleRule>` churn,
//! and repeated `Arc<PackedStyle>` baking inside `use_theme()` closures while preserving exact
//! reactivity across every `Skin`, `Polarity`, `TenantBrand`, `Accent`, `UiDensity`, `TextScale`,
//! `PlatformLook`, and `ChromeMaterial` change.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::{xxh64, ColorRgba, ColorScheme, Xxh64Hasher};
#[cfg(feature = "charts")]
use nativeview_charts::ChartPalette;
use nativeview_physics::{CubicBezier, SpringSpec};
use nativeview_store::Rgba;
use nativeview_style::__macro_support::{ConstPackedStyle, ConstStyleBuilder};
use nativeview_style::{PackedStyle, StyleSpec, TypedStyle};
use nativeview_tables::tables::{BoxShadow, ColorSchemeHint, CursorKind, Display};

use super::presets::Theme;
use super::scale::{Accent, Tone};
use super::tokens::{
    Border, Elevation, Motion, Radius, Spacing, StateLayer, Status, Surface, Syntax, Text,
    TypeStyle, Typography,
};

const CACHE_SEED: u64 = 0x517c_c1b7_2722_0a95;
const PRESET_SEED: u64 = 0x9e37_79b9_7f4a_7c15;

macro_rules! define_const_packed {
    ($name:ident, $builder:expr) => {
        static $name: ConstPackedStyle = {
            const B: ConstStyleBuilder = $builder;
            const LEN: usize = B.word_len();
            static WORDS: [u32; LEN] = B.write_into::<LEN>();
            ConstPackedStyle::from_validated(
                &WORDS,
                B.layout_mask(),
                B.style_mask(),
                B.layout_ext_mask(),
                B.extra_mask(),
            )
        };
    };
}

define_const_packed!(
    CONTENTS_LIGHT,
    ConstStyleBuilder::new()
        .display(Display::Contents)
        .color_scheme(ColorSchemeHint::Light)
);
define_const_packed!(
    CONTENTS_DARK,
    ConstStyleBuilder::new()
        .display(Display::Contents)
        .color_scheme(ColorSchemeHint::Dark)
);
define_const_packed!(
    DISPLAY_NONE,
    ConstStyleBuilder::new().display(Display::None)
);
define_const_packed!(
    DISPLAY_CONTENTS,
    ConstStyleBuilder::new().display(Display::Contents)
);
define_const_packed!(
    CURSOR_POINTER,
    ConstStyleBuilder::new().cursor(CursorKind::Pointer)
);

/// Zero-alloc `.rodata` `display: contents; color-scheme: light|dark` [`StyleSpec`].
#[inline]
pub(crate) const fn color_scheme_contents_spec(scheme: ColorScheme) -> StyleSpec {
    match scheme {
        ColorScheme::Light => StyleSpec::ConstPacked(&CONTENTS_LIGHT),
        ColorScheme::Dark => StyleSpec::ConstPacked(&CONTENTS_DARK),
    }
}

/// Zero-alloc `.rodata` `display: none` [`StyleSpec`].
#[inline]
pub(crate) const fn display_none_spec() -> StyleSpec {
    StyleSpec::ConstPacked(&DISPLAY_NONE)
}

/// Zero-alloc `.rodata` `display: contents` [`StyleSpec`].
#[inline]
pub(crate) const fn display_contents_spec() -> StyleSpec {
    StyleSpec::ConstPacked(&DISPLAY_CONTENTS)
}

/// Zero-alloc `.rodata` `cursor: pointer` [`StyleSpec`].
#[inline]
pub(crate) const fn cursor_pointer_spec() -> StyleSpec {
    StyleSpec::ConstPacked(&CURSOR_POINTER)
}

/// Stable compile-time 64-bit preset key combining a domain tag and packed variant bits (`xxh64`).
#[inline]
pub const fn ui_preset_key(domain: &str, variant_bits: u64) -> u64 {
    let base = xxh64(domain.as_bytes(), PRESET_SEED);
    let mut buf = [0u8; 16];
    let b0 = base.to_le_bytes();
    let b1 = variant_bits.to_le_bytes();
    let mut i = 0;
    while i < 8 {
        buf[i] = b0[i];
        buf[i + 8] = b1[i];
        i += 1;
    }
    xxh64(&buf, CACHE_SEED)
}

#[inline]
const fn hash_color(h: &mut Xxh64Hasher, c: ColorRgba) {
    h.update_u32(u32::from_le_bytes([c.r, c.g, c.b, c.a]));
}

#[inline]
const fn hash_rgba(h: &mut Xxh64Hasher, c: Rgba) {
    h.update_u32(c.0);
}

#[inline]
const fn hash_tone(h: &mut Xxh64Hasher, t: Tone) {
    let Tone {
        solid,
        on_solid,
        subtle,
        border,
        text,
    } = t;
    hash_color(h, solid);
    hash_color(h, on_solid);
    hash_color(h, subtle);
    hash_color(h, border);
    hash_color(h, text);
}

#[inline]
const fn hash_type_style(h: &mut Xxh64Hasher, ts: TypeStyle) {
    let TypeStyle {
        size,
        line_height,
        weight,
        tracking,
        family,
    } = ts;
    h.update_f32(size);
    h.update_f32(line_height);
    h.update_u32((weight as u32) | ((family as u32) << 16));
    h.update_f32(tracking);
}

#[inline]
const fn hash_shadow(h: &mut Xxh64Hasher, shadow: Option<BoxShadow>) {
    match shadow {
        None => h.update_u32(0),
        Some(BoxShadow {
            offset_x,
            offset_y,
            blur_radius,
            spread_radius,
            color,
            inset,
        }) => {
            h.update_u32(1 | ((inset as u32) << 1));
            h.update_f32(offset_x);
            h.update_f32(offset_y);
            h.update_f32(blur_radius);
            h.update_f32(spread_radius);
            hash_rgba(h, color);
        }
    }
}

#[inline]
const fn hash_radius(h: &mut Xxh64Hasher, r: Radius) {
    let Radius {
        sm,
        md,
        lg,
        xl,
        full,
    } = r;
    h.update_f32(sm);
    h.update_f32(md);
    h.update_f32(lg);
    h.update_f32(xl);
    h.update_f32(full);
}

#[inline]
const fn hash_bezier(h: &mut Xxh64Hasher, b: CubicBezier) {
    let CubicBezier { x1, y1, x2, y2 } = b;
    h.update_f32(x1);
    h.update_f32(y1);
    h.update_f32(x2);
    h.update_f32(y2);
}

#[inline]
const fn hash_spring(h: &mut Xxh64Hasher, s: SpringSpec) {
    let SpringSpec {
        stiffness,
        damping,
        mass,
        rest_displacement,
        rest_velocity,
    } = s;
    h.update_f32(stiffness);
    h.update_f32(damping);
    h.update_f32(mass);
    h.update_f32(rest_displacement);
    h.update_f32(rest_velocity);
}

impl Theme {
    /// Deterministic 64-bit `xxh64` visual fingerprint exhaustively covering every field of this
    /// [`Theme`] (`polarity`, `skin`, `look`, `chrome_material`, `accent`, `surface`, `state`,
    /// `text`, `border`, `status`, `syntax`, `charts`, `scrim`, `elevation`, `typography`,
    /// `spacing`, `radius`, `motion`, `density`, `text_scale`, `explicit_text_scale`,
    /// `base_radius`).
    ///
    /// Strictly zero heap allocations (`const fn`, streaming [`Xxh64Hasher`]). Adding any new
    /// field to [`Theme`] or any nested token group fails compilation until included here.
    pub const fn style_cache_key(&self) -> u64 {
        let Self {
            polarity,
            skin,
            look,
            chrome_material,
            accent: Accent {
                hue,
                chroma,
                solid_l,
            },
            surface: Surface {
                canvas,
                base,
                raised,
                overlay,
                sunken,
                subtle,
            },
            state: StateLayer {
                hover,
                active,
                selected,
            },
            text: Text {
                primary,
                secondary,
                tertiary,
                link,
                on_accent,
            },
            border: Border {
                subtle: border_subtle,
                default: border_default,
                strong: border_strong,
                focus: border_focus,
            },
            status: Status {
                accent: status_accent,
                success,
                warning,
                danger,
                info,
            },
            syntax: Syntax {
                plain,
                keyword,
                type_name,
                string,
                comment,
                number,
                function,
                macro_name,
                attribute,
                punctuation,
                diff_add,
                diff_del,
            },
            #[cfg(feature = "charts")]
            charts:
                ChartPalette {
                    bg: chart_bg,
                    surface: chart_surface,
                    grid: chart_grid,
                    axis: chart_axis,
                    text: chart_text,
                    text_muted: chart_text_muted,
                    focus: chart_focus,
                    threshold: chart_threshold,
                    series: chart_series,
                },
            scrim,
            elevation: Elevation {
                raised: elev_raised,
                overlay: elev_overlay,
                modal: elev_modal,
            },
            typography: Typography {
                caption,
                label,
                ui,
                body,
                docs_body,
                serif_body,
                title,
                heading,
                display_sm,
                display_md,
                display_lg,
                code,
            },
            spacing: Spacing {
                xs,
                sm,
                md,
                lg,
                xl,
                xxl,
            },
            radius,
            motion: Motion {
                fast_ms,
                base_ms,
                slow_ms,
                ease_out,
                ease_in_out,
                drag,
            },
            density,
            text_scale,
            explicit_text_scale,
            base_radius,
        } = *self;

        let mut h = Xxh64Hasher::new(CACHE_SEED);
        let header = (polarity as u32)
            | ((skin as u32) << 4)
            | ((look as u32) << 8)
            | ((chrome_material as u32) << 12)
            | ((density as u32) << 16)
            | ((explicit_text_scale as u32) << 20);
        h.update_u32(header);
        h.update_f32(text_scale);
        h.update_f32(hue);
        h.update_f32(chroma);
        h.update_f32(solid_l);

        hash_color(&mut h, canvas);
        hash_color(&mut h, base);
        hash_color(&mut h, raised);
        hash_color(&mut h, overlay);
        hash_color(&mut h, sunken);
        hash_color(&mut h, subtle);

        hash_color(&mut h, hover);
        hash_color(&mut h, active);
        hash_color(&mut h, selected);

        hash_color(&mut h, primary);
        hash_color(&mut h, secondary);
        hash_color(&mut h, tertiary);
        hash_color(&mut h, link);
        hash_color(&mut h, on_accent);

        hash_color(&mut h, border_subtle);
        hash_color(&mut h, border_default);
        hash_color(&mut h, border_strong);
        hash_color(&mut h, border_focus);

        hash_tone(&mut h, status_accent);
        hash_tone(&mut h, success);
        hash_tone(&mut h, warning);
        hash_tone(&mut h, danger);
        hash_tone(&mut h, info);

        hash_color(&mut h, plain);
        hash_color(&mut h, keyword);
        hash_color(&mut h, type_name);
        hash_color(&mut h, string);
        hash_color(&mut h, comment);
        hash_color(&mut h, number);
        hash_color(&mut h, function);
        hash_color(&mut h, macro_name);
        hash_color(&mut h, attribute);
        hash_color(&mut h, punctuation);
        hash_color(&mut h, diff_add);
        hash_color(&mut h, diff_del);

        #[cfg(feature = "charts")]
        {
            hash_rgba(&mut h, chart_bg);
            hash_rgba(&mut h, chart_surface);
            hash_rgba(&mut h, chart_grid);
            hash_rgba(&mut h, chart_axis);
            hash_rgba(&mut h, chart_text);
            hash_rgba(&mut h, chart_text_muted);
            hash_rgba(&mut h, chart_focus);
            hash_rgba(&mut h, chart_threshold);
            let mut i = 0;
            while i < chart_series.len() {
                hash_rgba(&mut h, chart_series[i]);
                i += 1;
            }
        }

        hash_color(&mut h, scrim);
        hash_shadow(&mut h, elev_raised);
        hash_shadow(&mut h, elev_overlay);
        hash_shadow(&mut h, elev_modal);

        hash_type_style(&mut h, caption);
        hash_type_style(&mut h, label);
        hash_type_style(&mut h, ui);
        hash_type_style(&mut h, body);
        hash_type_style(&mut h, docs_body);
        hash_type_style(&mut h, serif_body);
        hash_type_style(&mut h, title);
        hash_type_style(&mut h, heading);
        hash_type_style(&mut h, display_sm);
        hash_type_style(&mut h, display_md);
        hash_type_style(&mut h, display_lg);
        hash_type_style(&mut h, code);

        h.update_f32(xs);
        h.update_f32(sm);
        h.update_f32(md);
        h.update_f32(lg);
        h.update_f32(xl);
        h.update_f32(xxl);

        hash_radius(&mut h, radius);
        hash_radius(&mut h, base_radius);

        h.update_u32((fast_ms as u32) | ((base_ms as u32) << 16));
        h.update_u32(slow_ms as u32);
        hash_bezier(&mut h, ease_out);
        hash_bezier(&mut h, ease_in_out);
        hash_spring(&mut h, drag);

        h.digest()
    }
}

#[derive(Default)]
struct UiCacheInner {
    map: HashMap<(u64, u64), (Arc<PackedStyle>, Cell<bool>)>,
    clock: Vec<(u64, u64)>,
    hand: usize,
}

/// Bounded per-`(theme_key, preset_key)` cache of pre-baked `Arc<PackedStyle>` UI presets using
/// O(1)-amortized Clock (second-chance) eviction and re-entrancy-safe `build` execution.
pub struct UiStyleCache {
    max_entries: usize,
    inner: RefCell<UiCacheInner>,
}

impl UiStyleCache {
    /// Default capacity bound for the thread-local UI preset cache.
    pub const DEFAULT_MAX_ENTRIES: usize = 512;

    /// Creates a bounded [`UiStyleCache`].
    #[inline]
    pub fn with_capacity(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            inner: RefCell::new(UiCacheInner::default()),
        }
    }

    /// Returns a cached `Arc<PackedStyle>` for `(theme_key, preset_key)` with 0 heap allocations
    /// on hit, or builds and packs it once on miss without holding any `RefCell` borrow across
    /// `build(theme)`.
    #[inline]
    pub fn get_or_build(
        &self,
        theme: &Theme,
        preset_key: u64,
        build: impl FnOnce(&Theme) -> TypedStyle,
    ) -> Arc<PackedStyle> {
        let key = (theme.style_cache_key(), preset_key);
        if let Some((hit, used)) = self.inner.borrow().map.get(&key) {
            used.set(true);
            return Arc::clone(hit);
        }
        let packed = PackedStyle::new_arc(build(theme));
        let mut inner = self.inner.borrow_mut();
        if let Some((existing, used)) = inner.map.get(&key) {
            used.set(true);
            return Arc::clone(existing);
        }
        if inner.map.len() >= self.max_entries {
            let len = inner.clock.len();
            if len == 0 {
                inner.map.clear();
                inner.hand = 0;
            } else {
                let mut hand = inner.hand % len;
                for _ in 0..(len * 2 + 1) {
                    let candidate = inner.clock[hand];
                    let evict = match inner.map.get(&candidate) {
                        Some((_, used)) if used.get() => {
                            used.set(false);
                            false
                        }
                        _ => true,
                    };
                    if evict {
                        inner.map.remove(&candidate);
                        inner.clock[hand] = key;
                        inner.hand = (hand + 1) % len;
                        inner.map.insert(key, (Arc::clone(&packed), Cell::new(false)));
                        return packed;
                    }
                    hand = (hand + 1) % len;
                }
                let victim = inner.clock[hand];
                inner.map.remove(&victim);
                inner.clock[hand] = key;
                inner.hand = (hand + 1) % len;
                inner.map.insert(key, (Arc::clone(&packed), Cell::new(false)));
                return packed;
            }
        }
        inner.clock.push(key);
        inner.map.insert(key, (Arc::clone(&packed), Cell::new(false)));
        packed
    }

    /// Number of currently cached presets.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.borrow().map.len()
    }

    /// Returns `true` when no presets are cached.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.borrow().map.is_empty()
    }

    /// Clears all cached presets while retaining backing capacity.
    #[inline]
    pub fn clear(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.map.clear();
        inner.clock.clear();
        inner.hand = 0;
    }
}

thread_local! {
    static UI_STYLE_CACHE: UiStyleCache =
        UiStyleCache::with_capacity(UiStyleCache::DEFAULT_MAX_ENTRIES);
}

/// Resolves a `Theme`-cached [`StyleSpec::Packed`] preset for `(theme, preset_key)` with **0 heap
/// allocations on cache hit**, O(1) `Arc::ptr_eq` skip on re-render, and re-entrancy-safe `build`.
///
/// Any change to any [`Theme`] token field produces a distinct [`Theme::style_cache_key`] and
/// immediately resolves a fresh preset.
#[inline]
pub fn cached_theme_style(
    theme: &Theme,
    preset_key: u64,
    build: impl FnOnce(&Theme) -> TypedStyle,
) -> StyleSpec {
    let packed = UI_STYLE_CACHE.with(|cache| cache.get_or_build(theme, preset_key, build));
    StyleSpec::Packed(packed)
}

/// Clears the thread-local [`UiStyleCache`] (useful in benchmarks and deterministic tests).
#[inline]
pub fn clear_ui_style_cache() {
    UI_STYLE_CACHE.with(|cache| cache.clear());
}
