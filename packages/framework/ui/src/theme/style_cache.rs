//! Per-`(Theme, preset_key)` `PackedStyle` preset cache and compile-time `.rodata`
//! [`ConstPackedStyle`] primitives for `nativeview-ui`.
//!
//! Eliminates per-render `TypedStyle` construction, `Box<StyleExtra>` / `Vec<StyleRule>` churn,
//! and repeated `Arc<PackedStyle>` baking inside `use_theme()` closures while preserving exact
//! reactivity across every `Skin`, `Polarity`, `TenantBrand`, `Accent`, `UiDensity`, `TextScale`,
//! `PlatformLook`, and `ChromeMaterial` change.

use std::cell::RefCell;
use std::sync::Arc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::{xxh64, ColorRgba, ColorScheme};
use nativeview_style::__macro_support::{ConstPackedStyle, ConstStyleBuilder};
use nativeview_style::{PackedStyle, StyleSpec, TypedStyle};
use nativeview_tables::tables::{ColorSchemeHint, CursorKind, Display};

use super::presets::Theme;
use super::scale::Tone;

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
fn push_u32(buf: &mut [u8], pos: &mut usize, v: u32) {
    let bytes = v.to_le_bytes();
    buf[*pos..*pos + 4].copy_from_slice(&bytes);
    *pos += 4;
}

#[inline]
fn push_color(buf: &mut [u8], pos: &mut usize, c: ColorRgba) {
    push_u32(buf, pos, u32::from_le_bytes([c.r, c.g, c.b, c.a]));
}

#[inline]
fn push_tone(buf: &mut [u8], pos: &mut usize, t: Tone) {
    push_color(buf, pos, t.solid);
    push_color(buf, pos, t.on_solid);
    push_color(buf, pos, t.subtle);
    push_color(buf, pos, t.border);
    push_color(buf, pos, t.text);
}

#[inline]
fn push_f32(buf: &mut [u8], pos: &mut usize, v: f32) {
    push_u32(buf, pos, v.to_bits());
}

impl Theme {
    /// Deterministic 64-bit `xxh64` visual fingerprint covering every token axis of this [`Theme`]
    /// (`polarity`, `skin`, `look`, `chrome_material`, `density`, `text_scale`, `accent`,
    /// `surface`, `state`, `text`, `border`, `status`, `scrim`, `spacing`, `radius`, `typography`).
    ///
    /// Strictly zero heap allocations. Any change to `Skin`, `Polarity`, `TenantBrand`, `Accent`,
    /// `UiDensity`, `TextScale`, `PlatformLook`, or `ChromeMaterial` produces a distinct key.
    pub fn style_cache_key(&self) -> u64 {
        let mut buf = [0u8; 320];
        let mut pos = 0usize;

        let header = (self.polarity as u32)
            | ((self.skin as u32) << 4)
            | ((self.look as u32) << 8)
            | ((self.chrome_material as u32) << 12)
            | ((self.density as u32) << 16);
        push_u32(&mut buf, &mut pos, header);
        push_f32(&mut buf, &mut pos, self.text_scale);
        push_f32(&mut buf, &mut pos, self.accent.hue);
        push_f32(&mut buf, &mut pos, self.accent.chroma);
        push_f32(&mut buf, &mut pos, self.accent.solid_l);

        push_color(&mut buf, &mut pos, self.surface.canvas);
        push_color(&mut buf, &mut pos, self.surface.base);
        push_color(&mut buf, &mut pos, self.surface.raised);
        push_color(&mut buf, &mut pos, self.surface.overlay);
        push_color(&mut buf, &mut pos, self.surface.sunken);
        push_color(&mut buf, &mut pos, self.surface.subtle);

        push_color(&mut buf, &mut pos, self.state.hover);
        push_color(&mut buf, &mut pos, self.state.active);
        push_color(&mut buf, &mut pos, self.state.selected);

        push_color(&mut buf, &mut pos, self.text.primary);
        push_color(&mut buf, &mut pos, self.text.secondary);
        push_color(&mut buf, &mut pos, self.text.tertiary);
        push_color(&mut buf, &mut pos, self.text.link);
        push_color(&mut buf, &mut pos, self.text.on_accent);

        push_color(&mut buf, &mut pos, self.border.subtle);
        push_color(&mut buf, &mut pos, self.border.default);
        push_color(&mut buf, &mut pos, self.border.strong);
        push_color(&mut buf, &mut pos, self.border.focus);

        push_tone(&mut buf, &mut pos, self.status.accent);
        push_tone(&mut buf, &mut pos, self.status.success);
        push_tone(&mut buf, &mut pos, self.status.warning);
        push_tone(&mut buf, &mut pos, self.status.danger);
        push_tone(&mut buf, &mut pos, self.status.info);

        push_color(&mut buf, &mut pos, self.scrim);

        push_f32(&mut buf, &mut pos, self.spacing.xs);
        push_f32(&mut buf, &mut pos, self.spacing.sm);
        push_f32(&mut buf, &mut pos, self.spacing.md);
        push_f32(&mut buf, &mut pos, self.spacing.lg);

        push_f32(&mut buf, &mut pos, self.radius.sm);
        push_f32(&mut buf, &mut pos, self.radius.md);
        push_f32(&mut buf, &mut pos, self.radius.lg);
        push_f32(&mut buf, &mut pos, self.radius.xl);

        push_f32(&mut buf, &mut pos, self.typography.ui.size);
        push_f32(&mut buf, &mut pos, self.typography.label.size);
        push_f32(&mut buf, &mut pos, self.typography.body.size);
        push_f32(&mut buf, &mut pos, self.typography.title.size);
        push_u32(&mut buf, &mut pos, self.typography.body.family as u32);
        push_u32(&mut buf, &mut pos, self.typography.title.family as u32);

        xxh64(&buf[..pos], CACHE_SEED)
    }
}

/// Bounded per-`(theme_key, preset_key)` cache of pre-baked `Arc<PackedStyle>` UI presets.
pub struct UiStyleCache {
    max_entries: usize,
    map: HashMap<(u64, u64), Arc<PackedStyle>>,
}

impl UiStyleCache {
    /// Default capacity bound for the thread-local UI preset cache.
    pub const DEFAULT_MAX_ENTRIES: usize = 512;

    /// Creates a bounded [`UiStyleCache`].
    #[inline]
    pub fn with_capacity(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            map: HashMap::default(),
        }
    }

    /// Returns a cached `Arc<PackedStyle>` for `(theme_key, preset_key)` with 0 heap allocations
    /// on hit, or builds and packs it once on miss.
    #[inline]
    pub fn get_or_build(
        &mut self,
        theme: &Theme,
        preset_key: u64,
        build: impl FnOnce(&Theme) -> TypedStyle,
    ) -> Arc<PackedStyle> {
        let key = (theme.style_cache_key(), preset_key);
        if let Some(hit) = self.map.get(&key) {
            return Arc::clone(hit);
        }
        let packed = PackedStyle::new_arc(build(theme));
        if self.map.len() >= self.max_entries {
            self.map.clear();
        }
        self.map.insert(key, Arc::clone(&packed));
        packed
    }

    /// Number of currently cached presets.
    #[inline]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Returns `true` when no presets are cached.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Clears all cached presets while retaining backing capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.map.clear();
    }
}

thread_local! {
    static UI_STYLE_CACHE: RefCell<UiStyleCache> =
        RefCell::new(UiStyleCache::with_capacity(UiStyleCache::DEFAULT_MAX_ENTRIES));
}

/// Resolves a `Theme`-cached [`StyleSpec::Packed`] preset for `(theme, preset_key)` with **0 heap
/// allocations on cache hit** and O(1) `Arc::ptr_eq` skip on re-render.
///
/// Any change to `Skin`, `Polarity`, `TenantBrand`, `Accent`, `UiDensity`, `TextScale`,
/// `PlatformLook`, or `ChromeMaterial` produces a distinct [`Theme::style_cache_key`] and
/// immediately resolves a fresh preset.
#[inline]
pub fn cached_theme_style(
    theme: &Theme,
    preset_key: u64,
    build: impl FnOnce(&Theme) -> TypedStyle,
) -> StyleSpec {
    let packed = UI_STYLE_CACHE.with(|cache| cache.borrow_mut().get_or_build(theme, preset_key, build));
    StyleSpec::Packed(packed)
}

/// Clears the thread-local [`UiStyleCache`] (useful in benchmarks and deterministic tests).
#[inline]
pub fn clear_ui_style_cache() {
    UI_STYLE_CACHE.with(|cache| cache.borrow_mut().map.clear());
}
