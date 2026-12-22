//! Breakpoint-general, strictly typed responsive `@media` queries, sparse style patches,
//! and native viewport evaluation.
//!
//! Zero serialization and zero arbitrary strings: [`MediaQuery`] is a compact 8-byte `#[repr(C)]`
//! `Copy` struct directly shareable in memory across Rust, FFI, WASM, and native backends with
//! 0% CSS injection surface.

pub use nativeview_abi::{ColorScheme, DeviceTier};
pub use nativeview_store::RowPatch;

pub use crate::tables::{Display, FlexWrap, Overflow, TextAlign};

/// Bitflag in [`MediaQuery::flags`] indicating [`MediaQuery::min_width_px`] is active.
pub const MEDIA_FLAG_HAS_MIN_WIDTH: u8 = 1 << 0;

/// Bitflag in [`MediaQuery::flags`] indicating [`MediaQuery::max_width_px`] is active.
pub const MEDIA_FLAG_HAS_MAX_WIDTH: u8 = 1 << 1;

/// Bitflag in [`MediaQuery::flags`] indicating `reduced_motion` constraint is active.
pub const MEDIA_FLAG_HAS_REDUCED_MOTION: u8 = 1 << 2;

/// Bitflag in [`MediaQuery::flags`] carrying the boolean `reduced_motion` predicate value.
pub const MEDIA_FLAG_REDUCED_MOTION_VAL: u8 = 1 << 3;

/// Bitflag in [`MediaQuery::flags`] matching print media (`@media print`).
pub const MEDIA_FLAG_PRINT: u8 = 1 << 4;

/// Bitflag in [`MediaQuery::flags`] excluding print media (`@media not print`).
pub const MEDIA_FLAG_NOT_PRINT: u8 = 1 << 5;

/// Bitflag in [`MediaQuery::flags`] indicating `forced-colors` constraint is active.
pub const MEDIA_FLAG_HAS_FORCED_COLORS: u8 = 1 << 6;

/// Bitflag in [`MediaQuery::flags`] carrying the boolean `forced-colors: active` value.
pub const MEDIA_FLAG_FORCED_COLORS_VAL: u8 = 1 << 7;

const MEDIA_EXTRA_ORIENTATION_MASK: u8 = 0b0000_0011;
const MEDIA_EXTRA_CONTRAST_SHIFT: u8 = 2;
const MEDIA_EXTRA_CONTRAST_MASK: u8 = 0b0000_1100;
const MEDIA_EXTRA_RESERVED_MASK: u8 = 0b1111_0000;

/// Viewport orientation predicate (`@media (orientation: portrait | landscape)`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum MediaOrientation {
    /// Viewport height >= width (`orientation: portrait`).
    Portrait = 1,
    /// Viewport width > height (`orientation: landscape`).
    Landscape = 2,
}

/// Contrast preference predicate (`@media (prefers-contrast: more | less | custom)`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum MediaContrast {
    /// Higher contrast requested (`prefers-contrast: more`).
    More = 1,
    /// Lower contrast requested (`prefers-contrast: less`).
    Less = 2,
    /// Custom contrast palette (`prefers-contrast: custom`).
    Custom = 3,
}

/// Live OS/user contrast preference stored in [`MediaEnv`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum MediaContrastPref {
    /// Default contrast (`prefers-contrast: no-preference`).
    #[default]
    NoPreference = 0,
    /// Higher contrast (`prefers-contrast: more`).
    More = 1,
    /// Lower contrast (`prefers-contrast: less`).
    Less = 2,
    /// Custom contrast (`prefers-contrast: custom`).
    Custom = 3,
}

/// Primary pointer precision predicate.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum MediaPointer {
    /// Accurate primary pointer such as a mouse or trackpad (`pointer: fine`).
    Fine = 1,
    /// Limited-accuracy primary pointer such as touch (`pointer: coarse`).
    Coarse = 2,
}

/// Live viewport & user-preference snapshot evaluated natively by [`MediaQuery::matches`] and
/// viewport/calc length evaluation.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaEnv {
    /// Active viewport width in logical CSS points (`100vw`).
    pub width_pt: f32,
    /// Active viewport height in logical CSS points (`100vh`).
    pub height_pt: f32,
    /// Dynamic viewport height in logical CSS pixels (`100dvh`; `0.0` falls back to `height_pt`).
    pub dvh_px: f32,
    /// Small viewport height in logical CSS pixels (`100svh`; `0.0` falls back to `height_pt`).
    pub svh_px: f32,
    /// Large viewport height in logical CSS pixels (`100lvh`; `0.0` falls back to `height_pt`).
    pub lvh_px: f32,
    /// Safe-area top inset in logical CSS pixels (`env(safe-area-inset-top)`).
    pub safe_top_px: f32,
    /// Safe-area right inset in logical CSS pixels (`env(safe-area-inset-right)`).
    pub safe_right_px: f32,
    /// Safe-area bottom inset in logical CSS pixels (`env(safe-area-inset-bottom)`).
    pub safe_bottom_px: f32,
    /// Safe-area left inset in logical CSS pixels (`env(safe-area-inset-left)`).
    pub safe_left_px: f32,
    /// Soft keyboard bottom inset in logical CSS pixels.
    pub kb_bottom_px: f32,
    /// `true` when the user/OS prefers dark mode (`prefers-color-scheme: dark`).
    pub dark_mode: bool,
    /// `true` when the user/OS requests reduced motion (`prefers-reduced-motion: reduce`).
    pub reduced_motion: bool,
    /// `true` when the primary pointer is coarse/touch (`pointer: coarse`).
    pub coarse_pointer: bool,
    /// Coarse client device/network capability tier (`Constrained`, `Standard`, or `High`).
    pub device_tier: DeviceTier,
    /// `true` when rendering for print/PDF output (`@media print`).
    pub is_print: bool,
    /// User/OS contrast preference (`prefers-contrast`).
    pub contrast: MediaContrastPref,
    /// `true` when OS forced-colors / Windows High Contrast mode is active (`forced-colors: active`).
    pub forced_colors: bool,
}

impl MediaEnv {
    /// Active viewport height in logical pixels (non-finite / negative clamped to `0.0`).
    #[inline]
    pub const fn viewport_height_px(&self) -> f32 {
        if self.height_pt.is_finite() && self.height_pt > 0.0 {
            self.height_pt
        } else {
            0.0
        }
    }

    /// Effective dynamic viewport height (`100dvh`), falling back to [`Self::viewport_height_px`].
    #[inline]
    pub const fn resolved_dvh_px(&self) -> f32 {
        if self.dvh_px.is_finite() && self.dvh_px > 0.0 {
            self.dvh_px
        } else {
            self.viewport_height_px()
        }
    }

    /// Effective small viewport height (`100svh`), falling back to [`Self::viewport_height_px`].
    #[inline]
    pub const fn resolved_svh_px(&self) -> f32 {
        if self.svh_px.is_finite() && self.svh_px > 0.0 {
            self.svh_px
        } else {
            self.viewport_height_px()
        }
    }

    /// Effective large viewport height (`100lvh`), falling back to [`Self::viewport_height_px`].
    #[inline]
    pub const fn resolved_lvh_px(&self) -> f32 {
        if self.lvh_px.is_finite() && self.lvh_px > 0.0 {
            self.lvh_px
        } else {
            self.viewport_height_px()
        }
    }
}

impl Default for MediaEnv {
    fn default() -> Self {
        Self {
            width_pt: 1280.0,
            height_pt: 800.0,
            dvh_px: 0.0,
            svh_px: 0.0,
            lvh_px: 0.0,
            safe_top_px: 0.0,
            safe_right_px: 0.0,
            safe_bottom_px: 0.0,
            safe_left_px: 0.0,
            kb_bottom_px: 0.0,
            dark_mode: false,
            reduced_motion: false,
            coarse_pointer: false,
            device_tier: DeviceTier::Standard,
            is_print: false,
            contrast: MediaContrastPref::NoPreference,
            forced_colors: false,
        }
    }
}

/// Compact 8-byte `#[repr(C)]` `Copy` responsive media query predicate directly shareable in
/// memory across Rust, FFI, WASM, and native slabs with zero serialization or parsing.
///
/// Width bounds use inclusive integer CSS-pixel endpoints (`min_width_px..=max_width_px`) mapped
/// to half-open `< (max_width_px + 1.0)` native evaluation and CSS range syntax `(width < {max + 1}px)`
/// emission so adjacent breakpoints (`max_width(959)` / `min_width(960)`) never overlap or gap.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct MediaQuery {
    /// Inclusive lower viewport width bound in CSS pixels (active when [`MEDIA_FLAG_HAS_MIN_WIDTH`] is set).
    pub min_width_px: u16,
    /// Inclusive upper viewport width bound in CSS pixels (active when [`MEDIA_FLAG_HAS_MAX_WIDTH`] is set).
    pub max_width_px: u16,
    /// Bitmask of `MEDIA_FLAG_*` bits selecting active width, reduced-motion, print, and forced-colors predicates.
    pub flags: u8,
    /// `0` = unconstrained, `1` = [`ColorScheme::Light`], `2` = [`ColorScheme::Dark`].
    pub color_scheme: u8,
    /// `0` = unconstrained, `1` = [`MediaPointer::Fine`], `2` = [`MediaPointer::Coarse`].
    pub pointer: u8,
    /// Packed orientation (`bits 0..=1`) and `prefers-contrast` (`bits 2..=3`); `bits 4..=7` reserved `0`.
    pub extra_flags: u8,
}

const _: () = {
    assert!(std::mem::size_of::<MediaQuery>() == 8);
    assert!(std::mem::align_of::<MediaQuery>() == 2);
};

impl MediaQuery {
    /// Empty media query matching every [`MediaEnv`].
    pub const EMPTY: Self = Self {
        min_width_px: 0,
        max_width_px: 0,
        flags: 0,
        color_scheme: 0,
        pointer: 0,
        extra_flags: 0,
    };

    /// Creates a `(min-width: px)` media query.
    #[inline]
    pub const fn min_width(px: u16) -> Self {
        Self {
            min_width_px: px,
            flags: MEDIA_FLAG_HAS_MIN_WIDTH,
            ..Self::EMPTY
        }
    }

    /// Creates a `(max-width: px)` media query.
    #[inline]
    pub const fn max_width(px: u16) -> Self {
        Self {
            max_width_px: px,
            flags: MEDIA_FLAG_HAS_MAX_WIDTH,
            ..Self::EMPTY
        }
    }

    /// Creates a `(min_px <= width <= max_px)` media query.
    #[inline]
    pub const fn width_range(min_px: u16, max_px: u16) -> Self {
        Self {
            min_width_px: min_px,
            max_width_px: max_px,
            flags: MEDIA_FLAG_HAS_MIN_WIDTH | MEDIA_FLAG_HAS_MAX_WIDTH,
            ..Self::EMPTY
        }
    }

    /// Compact width class (`< 600pt`, aligned with `nativeview_interop::traits::SizeClass::Compact`).
    #[inline] pub const fn compact() -> Self { Self::max_width(599) }
    /// Medium width class (`600..1024pt`, aligned with `SizeClass::Medium`).
    #[inline] pub const fn medium() -> Self { Self::width_range(600, 1023) }
    /// Expanded width class (`>= 1024pt`, aligned with `SizeClass::Expanded`).
    #[inline] pub const fn expanded() -> Self { Self::min_width(1024) }
    /// Non-compact width class (`>= 600pt`: Medium or Expanded).
    #[inline] pub const fn not_compact() -> Self { Self::min_width(600) }

    /// Creates a `(prefers-color-scheme: dark)` media query.
    #[inline]
    pub const fn dark() -> Self {
        Self {
            color_scheme: ColorScheme::Dark as u8,
            ..Self::EMPTY
        }
    }

    /// Creates a `(prefers-color-scheme: light)` media query.
    #[inline]
    pub const fn light() -> Self {
        Self {
            color_scheme: ColorScheme::Light as u8,
            ..Self::EMPTY
        }
    }

    /// Creates a `(prefers-reduced-motion: reduce)` media query.
    #[inline]
    pub const fn reduced_motion() -> Self {
        Self {
            flags: MEDIA_FLAG_HAS_REDUCED_MOTION | MEDIA_FLAG_REDUCED_MOTION_VAL,
            ..Self::EMPTY
        }
    }

    /// Creates a `(pointer: coarse)` media query.
    #[inline]
    pub const fn coarse_pointer() -> Self {
        Self {
            pointer: MediaPointer::Coarse as u8,
            ..Self::EMPTY
        }
    }

    /// Creates a `@media print` query.
    #[inline]
    pub const fn print() -> Self {
        Self {
            flags: MEDIA_FLAG_PRINT,
            ..Self::EMPTY
        }
    }

    /// Creates a `@media not print` query.
    #[inline]
    pub const fn not_print() -> Self {
        Self {
            flags: MEDIA_FLAG_NOT_PRINT,
            ..Self::EMPTY
        }
    }

    /// Creates an `(orientation: portrait)` media query.
    #[inline]
    pub const fn portrait() -> Self {
        Self::EMPTY.and_orientation(MediaOrientation::Portrait)
    }

    /// Creates an `(orientation: landscape)` media query.
    #[inline]
    pub const fn landscape() -> Self {
        Self::EMPTY.and_orientation(MediaOrientation::Landscape)
    }

    /// Creates a `(prefers-contrast: ...)` media query.
    #[inline]
    pub const fn contrast(contrast: MediaContrast) -> Self {
        Self::EMPTY.and_contrast(contrast)
    }

    /// Creates a `(forced-colors: active | none)` media query.
    #[inline]
    pub const fn forced_colors(active: bool) -> Self {
        Self::EMPTY.and_forced_colors(active)
    }

    /// Adds or replaces the `min-width` bound on `self`.
    #[inline]
    pub const fn and_min_width(mut self, px: u16) -> Self {
        self.min_width_px = px;
        self.flags |= MEDIA_FLAG_HAS_MIN_WIDTH;
        self
    }

    /// Adds or replaces the `max-width` bound on `self`.
    #[inline]
    pub const fn and_max_width(mut self, px: u16) -> Self {
        self.max_width_px = px;
        self.flags |= MEDIA_FLAG_HAS_MAX_WIDTH;
        self
    }

    /// Adds or replaces the `prefers-color-scheme` predicate on `self`.
    #[inline]
    pub const fn and_color_scheme(mut self, scheme: ColorScheme) -> Self {
        self.color_scheme = scheme as u8;
        self
    }

    /// Adds or replaces the `prefers-reduced-motion` predicate on `self`.
    #[inline]
    pub const fn and_reduced_motion(mut self, reduced: bool) -> Self {
        self.flags |= MEDIA_FLAG_HAS_REDUCED_MOTION;
        if reduced {
            self.flags |= MEDIA_FLAG_REDUCED_MOTION_VAL;
        } else {
            self.flags &= !MEDIA_FLAG_REDUCED_MOTION_VAL;
        }
        self
    }

    /// Adds or replaces the `pointer` precision predicate on `self`.
    #[inline]
    pub const fn and_pointer(mut self, pointer: MediaPointer) -> Self {
        self.pointer = pointer as u8;
        self
    }

    /// Adds `@media print` to `self`.
    #[inline]
    pub const fn and_print(mut self) -> Self {
        self.flags |= MEDIA_FLAG_PRINT;
        self
    }

    /// Adds `@media not print` to `self`.
    #[inline]
    pub const fn and_not_print(mut self) -> Self {
        self.flags |= MEDIA_FLAG_NOT_PRINT;
        self
    }

    /// Adds or replaces the `orientation` predicate on `self`.
    #[inline]
    pub const fn and_orientation(mut self, orientation: MediaOrientation) -> Self {
        self.extra_flags = (self.extra_flags & !MEDIA_EXTRA_ORIENTATION_MASK) | (orientation as u8);
        self
    }

    /// Adds or replaces the `prefers-contrast` predicate on `self`.
    #[inline]
    pub const fn and_contrast(mut self, contrast: MediaContrast) -> Self {
        self.extra_flags = (self.extra_flags & !MEDIA_EXTRA_CONTRAST_MASK)
            | ((contrast as u8) << MEDIA_EXTRA_CONTRAST_SHIFT);
        self
    }

    /// Adds or replaces the `forced-colors` predicate on `self`.
    #[inline]
    pub const fn and_forced_colors(mut self, active: bool) -> Self {
        self.flags |= MEDIA_FLAG_HAS_FORCED_COLORS;
        if active {
            self.flags |= MEDIA_FLAG_FORCED_COLORS_VAL;
        } else {
            self.flags &= !MEDIA_FLAG_FORCED_COLORS_VAL;
        }
        self
    }

    /// Returns the active `min-width` bound in CSS pixels, if set.
    #[inline]
    pub const fn min_width_opt(&self) -> Option<u16> {
        if (self.flags & MEDIA_FLAG_HAS_MIN_WIDTH) != 0 {
            Some(self.min_width_px)
        } else {
            None
        }
    }

    /// Returns the active `max-width` bound in CSS pixels, if set.
    #[inline]
    pub const fn max_width_opt(&self) -> Option<u16> {
        if (self.flags & MEDIA_FLAG_HAS_MAX_WIDTH) != 0 {
            Some(self.max_width_px)
        } else {
            None
        }
    }

    /// Returns the active `prefers-color-scheme` constraint, if set.
    #[inline]
    pub const fn color_scheme_opt(&self) -> Option<ColorScheme> {
        ColorScheme::try_from_u8(self.color_scheme)
    }

    /// Returns the active `prefers-reduced-motion` constraint, if set.
    #[inline]
    pub const fn reduced_motion_opt(&self) -> Option<bool> {
        if (self.flags & MEDIA_FLAG_HAS_REDUCED_MOTION) != 0 {
            Some((self.flags & MEDIA_FLAG_REDUCED_MOTION_VAL) != 0)
        } else {
            None
        }
    }

    /// Returns the active `pointer` precision constraint, if set.
    #[inline]
    pub const fn pointer_opt(&self) -> Option<MediaPointer> {
        MediaPointer::try_from_u8(self.pointer)
    }

    /// Returns `true` when `@media print` is active.
    #[inline]
    pub const fn is_print(&self) -> bool {
        (self.flags & MEDIA_FLAG_PRINT) != 0
    }

    /// Returns `true` when `@media not print` is active.
    #[inline]
    pub const fn is_not_print(&self) -> bool {
        (self.flags & MEDIA_FLAG_NOT_PRINT) != 0
    }

    /// Returns the active `orientation` constraint, if set.
    #[inline]
    pub const fn orientation_opt(&self) -> Option<MediaOrientation> {
        MediaOrientation::try_from_u8(self.extra_flags & MEDIA_EXTRA_ORIENTATION_MASK)
    }

    /// Returns the active `prefers-contrast` constraint, if set.
    #[inline]
    pub const fn contrast_opt(&self) -> Option<MediaContrast> {
        MediaContrast::try_from_u8(
            (self.extra_flags & MEDIA_EXTRA_CONTRAST_MASK) >> MEDIA_EXTRA_CONTRAST_SHIFT,
        )
    }

    /// Returns the active `forced-colors` constraint (`Some(true)` = `active`, `Some(false)` = `none`).
    #[inline]
    pub const fn forced_colors_opt(&self) -> Option<bool> {
        if (self.flags & MEDIA_FLAG_HAS_FORCED_COLORS) != 0 {
            Some((self.flags & MEDIA_FLAG_FORCED_COLORS_VAL) != 0)
        } else {
            None
        }
    }

    /// Returns `true` if no media predicate is active.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        (self.flags
            & (MEDIA_FLAG_HAS_MIN_WIDTH
                | MEDIA_FLAG_HAS_MAX_WIDTH
                | MEDIA_FLAG_HAS_REDUCED_MOTION
                | MEDIA_FLAG_PRINT
                | MEDIA_FLAG_NOT_PRINT
                | MEDIA_FLAG_HAS_FORCED_COLORS))
            == 0
            && self.color_scheme == 0
            && self.pointer == 0
            && (self.extra_flags & (MEDIA_EXTRA_ORIENTATION_MASK | MEDIA_EXTRA_CONTRAST_MASK)) == 0
    }

    /// Returns `false` for impossible width ranges (`min_width_px > max_width_px`), contradictory
    /// `print` + `not print`, invalid orientation/discriminant bytes, or non-zero reserved bits.
    #[inline]
    pub const fn is_valid(&self) -> bool {
        let valid_scheme = self.color_scheme <= 2;
        let valid_ptr = self.pointer <= 2;
        let orient_bits = self.extra_flags & MEDIA_EXTRA_ORIENTATION_MASK;
        let valid_orient = orient_bits <= 2;
        let valid_reserved = (self.extra_flags & MEDIA_EXTRA_RESERVED_MASK) == 0;
        let valid_print = (self.flags & (MEDIA_FLAG_PRINT | MEDIA_FLAG_NOT_PRINT))
            != (MEDIA_FLAG_PRINT | MEDIA_FLAG_NOT_PRINT);
        let valid_range = match (self.min_width_opt(), self.max_width_opt()) {
            (Some(min), Some(max)) => min <= max,
            _ => true,
        };
        valid_scheme && valid_ptr && valid_orient && valid_reserved && valid_print && valid_range
    }

    /// Evaluates this query natively against `env` using `< (max_width_px as f32 + 1.0)`
    /// half-open semantics matching CSS range syntax `(width < {max + 1}px)`.
    pub fn matches(&self, env: &MediaEnv) -> bool {
        if !self.is_valid() {
            return false;
        }
        if !px_range_matches(env.width_pt, self.min_width_opt(), self.max_width_opt()) {
            return false;
        }
        if self.is_print() && !env.is_print {
            return false;
        }
        if self.is_not_print() && env.is_print {
            return false;
        }
        if let Some(scheme) = self.color_scheme_opt()
            && env.dark_mode != scheme.is_dark()
        {
            return false;
        }
        if let Some(want_reduced) = self.reduced_motion_opt()
            && env.reduced_motion != want_reduced
        {
            return false;
        }
        if let Some(ptr) = self.pointer_opt()
            && env.coarse_pointer != matches!(ptr, MediaPointer::Coarse)
        {
            return false;
        }
        if let Some(orient) = self.orientation_opt() {
            let is_landscape = env.width_pt > env.height_pt;
            let want_landscape = matches!(orient, MediaOrientation::Landscape);
            if is_landscape != want_landscape {
                return false;
            }
        }
        if let Some(contrast) = self.contrast_opt() {
            let matches_contrast = matches!(
                (contrast, env.contrast),
                (MediaContrast::More, MediaContrastPref::More)
                    | (MediaContrast::Less, MediaContrastPref::Less)
                    | (MediaContrast::Custom, MediaContrastPref::Custom)
            );
            if !matches_contrast {
                return false;
            }
        }
        if let Some(want_fc) = self.forced_colors_opt()
            && env.forced_colors != want_fc
        {
            return false;
        }
        true
    }
}

/// The conditional rule tier a responsive patch comes from, in cascade order: `@container`
/// rules apply after (and beat) `@media` rules on the same node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConditionalTier {
    /// Viewport / user-preference `@media` rule tier.
    Media,
    /// Enclosing container-size `@container` rule tier (wins over `@media`).
    Container,
}

/// Whether an `@container` rule may set `display` on `id`: never on a node that is, or through an
/// `@media` rule may become, `display: contents`. Box children are built before the container
/// sizes a query depends on exist, so such a switch could not be honored natively; Web drops the
/// same declarations (one static rule, identical on every backend).
pub fn container_display_allowed(store: &nativeview_store::NodeStore, id: nativeview_store::NodeId) -> bool {
    use crate::tables::{Display, Layout, Responsive, ResponsiveRules};
    if store
        .try_row::<Layout>(id)
        .is_some_and(|l| l.display() == Display::Contents)
    {
        return false;
    }
    !store
        .try_row::<Responsive>(id)
        .and_then(|r| store.resource::<ResponsiveRules>(r.rules()))
        .is_some_and(|rules| {
            rules
                .iter()
                .any(|(_, pv)| pv.get_prop(Layout::DISPLAY) == Some(Display::Contents))
        })
}

/// Folds one cascaded `display` patch of `id` into `current` (`tier == None` for state rules),
/// ignoring `@container` patches where [`container_display_allowed`] forbids them.
#[inline]
pub fn cascade_display(
    store: &nativeview_store::NodeStore,
    id: nativeview_store::NodeId,
    current: crate::tables::Display,
    tier: Option<ConditionalTier>,
    patched: crate::tables::Display,
) -> crate::tables::Display {
    if tier == Some(ConditionalTier::Container) && !container_display_allowed(store, id) {
        current
    } else {
        patched
    }
}

/// Half-open integer-px range test shared by `@media` and `@container`: `min <= v < max + 1`
/// (so adjacent `max(479)` / `min(480)` breakpoints neither overlap nor gap). Unbounded sides
/// always pass; a bounded test fails for non-finite `v`.
#[inline]
pub fn px_range_matches(v: f32, min: Option<u16>, max: Option<u16>) -> bool {
    if min.is_none() && max.is_none() {
        return true;
    }
    v.is_finite()
        && min.is_none_or(|m| v >= f32::from(m))
        && max.is_none_or(|m| v < f32::from(m) + 1.0)
}

/// One conditional responsive style rule pairing a [`MediaQuery`] with a table-generic [`RowPatch`].
#[derive(Debug, Clone, PartialEq)]
pub struct ResponsiveRule {
    /// Predicate evaluated against the active [`MediaEnv`].
    pub query: MediaQuery,
    /// Table-generic style patch applied when [`Self::query`] matches.
    pub patch: RowPatch,
}

impl ResponsiveRule {
    /// Creates a new `@media` rule pairing `query` and `patch`.
    #[inline]
    pub const fn new(query: MediaQuery, patch: RowPatch) -> Self {
        Self { query, patch }
    }
}
