//! OS-native adaptive system colors and custom Light/Dark color pairs for **Native View Engine**.
//!
//! `nativeview-adaptive-paint` defines the sparse 4-word [`AdaptivePaint`] (`nv.adaptive_paint`)
//! table, semantic [`SystemColor`] OS roles, coarse [`SemanticTone`] hints, and the ergonomic
//! [`AdaptiveColor`] / [`AdaptivePaintSpec`] types. Nodes using plain fixed RGBA colors pay
//! **zero** `AdaptivePaint` row overhead.
//!
//! Most applications access adaptive styling via the [`nativeview`](https://crates.io/crates/nativeview)
//! umbrella crate (`features = ["ui"]`), or enable this crate's `style` / `view` features directly.
//!
//! ![nativeview-adaptive-paint System Colors and Light/Dark Pairs](https://nativeview.org/assets/docs/module-adaptive-paint.svg)
//!
//! ## Platform Color Precedence
//!
//! 1. `*_system != SystemColor::None` — resolved natively by the OS host (SwiftUI `Color.*`,
//!    Android Material You `@android:color/system_*`, Windows Adaptive Cards / WinUI).
//! 2. `dark_*` is `Some` — custom Light/Dark pair (Light in `Visual` / `Typography`, Dark in `AdaptivePaint`).
//! 3. Otherwise — fixed `Visual` / `Typography` RGBA.
//!
//! ## Quick Start
//!
//! Construct system roles, custom Light/Dark pairs, or fixed colors and attach them to `NodeStore`:
//!
//! ```rust
//! use nativeview_abi::ColorRgba;
//! use nativeview_adaptive_paint::{
//!     AdaptiveColor, AdaptivePaint, SemanticTone, SystemColor,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
//!
//! // System role with automatic Light/Dark fallbacks for downlevel renderers:
//! let surface = AdaptiveColor::system(SystemColor::SurfaceElevated);
//! let (light, adaptive) = surface.split();
//! assert_eq!(light, ColorRgba::rgb(255, 255, 255));
//! assert!(adaptive.is_some());
//!
//! // Custom Light/Dark pair stored in a 16-byte sparse `AdaptivePaint` row:
//! let mut store = NodeStore::new();
//! let mut tx = store.tx();
//! let node = tx.create();
//! tx.set_children(NodeId::ROOT, &[node]);
//! tx.edit::<AdaptivePaint>(node)
//!     .bg_system(SystemColor::SurfaceBase)
//!     .bg_tone(SemanticTone::Emphasis)
//!     .dark_bg(Some(Rgba::rgb(24, 24, 27)));
//! tx.commit_into(&mut ChangeSet::default());
//!
//! let row = store.try_row::<AdaptivePaint>(node).expect("adaptive row");
//! assert_eq!(row.bg_system(), SystemColor::SurfaceBase);
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Enables | Key Items |
//! | :--- | :--- | :--- |
//! | *(default)* | Pure `nv.adaptive_paint` table, [`SystemColor`], [`SemanticTone`], [`AdaptiveColor`], [`AdaptivePaintSpec`] | Crate root |
//! | `style` | `TypedStyle` extension trait for `.bg_adaptive(...)`, `.color_adaptive(...)`, `.border_adaptive(...)` | `typed_style_ext::TypedStyleAdaptiveExt` |
//! | `view` | Standalone `Modifier`s and `Node`/`LeafNode`/`TextView` builders (implies `style`) | `view_ext::{AdaptiveNodeExt, adaptive_bg, adaptive_color, adaptive_border_color}` |
//!
//! ## Key Types
//!
//! - [`AdaptivePaint`] / [`AdaptivePaintValue`] — Sparse 4-word (16 B) `nv.adaptive_paint` table.
//! - [`SystemColor`] — Cross-platform semantic OS color roles (`Surface*`, `Label*`, `Border*`, `Accent`, status tones).
//! - [`SemanticTone`] — Coarse tone hints for platforms like Windows Adaptive Cards.
//! - [`AdaptiveColor`] — Unified fixed RGBA, custom Light/Dark pair, or OS system color value.
//! - [`AdaptivePaintSpec`] — In-memory style specification attached to `TypedStyle` (with `feature = "style"`).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(feature = "style")]
pub mod typed_style_ext;
#[cfg(feature = "view")]
pub mod view_ext;

#[cfg(feature = "style")]
pub use typed_style_ext::TypedStyleAdaptiveExt;
#[cfg(feature = "view")]
pub use view_ext::{
    adaptive_bg, adaptive_border_color, adaptive_color, AdaptiveChannel, AdaptiveNodeExt,
    AdaptivePaintModifier, IntoAdaptiveColorProp,
};

use nativeview_abi::ColorRgba;
use nativeview_store::{NvTable, Rgba, WordEnum};

/// Semantic OS-adaptive color role resolved natively by each host/widget platform
/// (SwiftUI `Color.*`, Android Material You `@android:color/system_*`, Windows AC HostConfig).
///
/// # Examples
///
/// ```rust
/// use nativeview_adaptive_paint::{default_system_fallbacks, SystemColor};
///
/// let (light, dark) = default_system_fallbacks(SystemColor::SurfaceBase);
/// assert_ne!(light, dark);
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum SystemColor {
    /// No OS system color override; use custom Light/Dark pair or fixed RGBA.
    #[default]
    None = 0,
    /// Outer window or page canvas background.
    SurfaceCanvas = 1,
    /// Primary content surface background (cards, sheets, panels).
    SurfaceBase = 2,
    /// Elevated surface background (popovers, modals, raised cards).
    SurfaceElevated = 3,
    /// Recessed or secondary grouped surface background.
    SurfaceSubtle = 4,
    /// Primary high-contrast body and heading text.
    LabelPrimary = 5,
    /// Secondary muted label or metadata text.
    LabelSecondary = 6,
    /// Tertiary placeholder or disabled hint text.
    LabelTertiary = 7,
    /// Subtle hairline divider or input border.
    BorderSubtle = 8,
    /// High-contrast or focused border stroke.
    BorderStrong = 9,
    /// Platform accent / interactive highlight color.
    Accent = 10,
    /// Foreground text/icon color legible on top of [`SystemColor::Accent`].
    OnAccent = 11,
    /// Soft tinted accent surface background.
    AccentSubtle = 12,
    /// Positive / confirmation status color.
    Success = 13,
    /// Caution / warning status color.
    Warning = 14,
    /// Destructive / error status color.
    Danger = 15,
    /// Informational status color.
    Info = 16,
}

/// Semantic tone hint for platforms whose adaptive surface/text styling maps onto coarse tone
/// buckets (e.g. Windows Adaptive Cards HostConfig colors/styles).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum SemanticTone {
    /// Default neutral tone.
    #[default]
    Default = 0,
    /// Emphasized or subtly highlighted container/text tone.
    Emphasis = 1,
    /// Brand or system accent tone.
    Accent = 2,
    /// Positive / success semantic tone.
    Good = 3,
    /// Caution / warning semantic tone.
    Warning = 4,
    /// Urgent / destructive attention tone.
    Attention = 5,
}

/// Sparse adaptive paint metadata (`nv.adaptive_paint`, 4 words = 16 B).
///
/// Attached only when a node uses an OS [`SystemColor`] role or a custom Light/Dark pair; normal
/// fixed-RGBA nodes allocate zero `AdaptivePaint` rows.
#[derive(NvTable)]
#[nv_table(name = "nv.adaptive_paint", storage = "sparse", flags = "publish")]
pub struct AdaptivePaint {
    /// OS system background color role (`SystemColor::None` = unset).
    #[effect(paint)]
    pub bg_system: SystemColor,
    /// OS system foreground/text color role (`SystemColor::None` = unset).
    #[effect(paint)]
    pub fg_system: SystemColor,
    /// OS system border color role (`SystemColor::None` = unset).
    #[effect(paint)]
    pub border_system: SystemColor,
    /// Coarse semantic background tone hint.
    #[effect(paint)]
    pub bg_tone: SemanticTone,
    /// Coarse semantic foreground tone hint.
    #[effect(paint)]
    pub fg_tone: SemanticTone,
    /// Explicit Dark-mode background override (paired with Light `Visual::background`).
    #[effect(paint)]
    pub dark_bg: Option<Rgba>,
    /// Explicit Dark-mode text override (paired with Light `Typography::color`).
    #[effect(paint)]
    pub dark_fg: Option<Rgba>,
    /// Explicit Dark-mode border override (paired with Light `Visual::border_color`).
    #[effect(paint)]
    pub dark_border: Option<Rgba>,
}

const _: () = {
    assert!(<AdaptivePaint as NvTable>::DESC.words() == 4);
};

#[cfg(any(feature = "style", feature = "view"))]
#[inline]
pub(crate) fn detach_if_empty(
    tx: &mut nativeview_store::Transaction<'_>,
    node: nativeview_store::NodeId,
) {
    let is_empty = tx.store().try_row::<AdaptivePaint>(node).is_some_and(|row| {
        row.bg_system() == SystemColor::None
            && row.fg_system() == SystemColor::None
            && row.border_system() == SystemColor::None
            && row.bg_tone() == SemanticTone::Default
            && row.fg_tone() == SemanticTone::Default
            && row.dark_bg().is_none()
            && row.dark_fg().is_none()
            && row.dark_border().is_none()
    });
    if is_empty {
        tx.detach::<AdaptivePaint>(node);
    }
}

/// Color value supporting fixed RGBA, custom Light/Dark pairs, and OS [`SystemColor`] roles.
///
/// - [`AdaptiveColor::Fixed`] writes only the fixed Light RGBA into `Visual`/`Typography` with
///   **0 heap allocations** and **0 `AdaptivePaint` rows** in `NodeStore`.
/// - [`AdaptiveColor::Dynamic`] pairs an explicit Light RGBA with a Dark RGBA (and optional
///   [`SemanticTone`] hint).
/// - [`AdaptiveColor::System`] selects a native OS [`SystemColor`] role with explicit Light/Dark
///   fallbacks for non-adaptive or downlevel renderers.
///
/// # Examples
///
/// ```rust
/// use nativeview_abi::ColorRgba;
/// use nativeview_adaptive_paint::{AdaptiveColor, SystemColor};
///
/// let fixed = AdaptiveColor::fixed(ColorRgba::rgb(30, 64, 175));
/// assert!(fixed.split().1.is_none());
///
/// let pair = AdaptiveColor::pair(ColorRgba::rgb(255, 255, 255), ColorRgba::rgb(24, 24, 27));
/// assert!(pair.split().1.is_some());
///
/// let sys = AdaptiveColor::from(SystemColor::Accent);
/// assert_eq!(sys.split().1.unwrap().0, SystemColor::Accent);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdaptiveColor {
    /// Fixed RGBA color independent of appearance polarity.
    Fixed(ColorRgba),
    /// Explicit Light/Dark RGBA pair with an optional semantic tone hint.
    Dynamic {
        /// Color used in Light appearance (and as base RGBA).
        light: ColorRgba,
        /// Color used in Dark appearance.
        dark: ColorRgba,
        /// Optional coarse tone hint for tone-based platforms.
        tone: SemanticTone,
    },
    /// Native OS system color role with Light/Dark fallback colors for downlevel renderers.
    System {
        /// Semantic OS color role.
        role: SystemColor,
        /// Light-mode fallback RGBA.
        light_fallback: ColorRgba,
        /// Dark-mode fallback RGBA.
        dark_fallback: ColorRgba,
    },
}

impl AdaptiveColor {
    /// Creates a fixed (non-adaptive) color with zero `AdaptivePaint` overhead.
    #[inline]
    pub const fn fixed(color: ColorRgba) -> Self {
        Self::Fixed(color)
    }

    /// Creates a custom Light/Dark color pair with [`SemanticTone::Default`].
    #[inline]
    pub const fn pair(light: ColorRgba, dark: ColorRgba) -> Self {
        Self::Dynamic {
            light,
            dark,
            tone: SemanticTone::Default,
        }
    }

    /// Creates a custom Light/Dark color pair with an explicit [`SemanticTone`] hint.
    #[inline]
    pub const fn pair_with_tone(light: ColorRgba, dark: ColorRgba, tone: SemanticTone) -> Self {
        Self::Dynamic { light, dark, tone }
    }

    /// Creates a native OS [`SystemColor`] with default Light/Dark fallbacks.
    #[inline]
    pub const fn system(role: SystemColor) -> Self {
        let (light_fallback, dark_fallback) = default_system_fallbacks(role);
        Self::System {
            role,
            light_fallback,
            dark_fallback,
        }
    }

    /// Creates a native OS [`SystemColor`] with caller-supplied Light/Dark fallbacks.
    #[inline]
    pub const fn system_with_fallbacks(
        role: SystemColor,
        light_fallback: ColorRgba,
        dark_fallback: ColorRgba,
    ) -> Self {
        Self::System {
            role,
            light_fallback,
            dark_fallback,
        }
    }

    /// Returns the Light/base RGBA written into `Visual` / `Typography`.
    #[inline]
    pub const fn light_rgba(self) -> ColorRgba {
        match self {
            Self::Fixed(c) => c,
            Self::Dynamic { light, .. } => light,
            Self::System { light_fallback, .. } => light_fallback,
        }
    }

    /// Decomposes this color into `(light_rgba, optional adaptive channel fields)`.
    #[inline]
    pub const fn split(
        self,
    ) -> (ColorRgba, Option<(SystemColor, SemanticTone, Option<ColorRgba>)>) {
        match self {
            Self::Fixed(c) => (c, None),
            Self::Dynamic { light, dark, tone } => {
                (light, Some((SystemColor::None, tone, Some(dark))))
            }
            Self::System {
                role,
                light_fallback,
                dark_fallback,
            } => {
                if matches!(role, SystemColor::None)
                    && light_fallback.to_u32() == dark_fallback.to_u32()
                {
                    (light_fallback, None)
                } else {
                    (
                        light_fallback,
                        Some((role, SemanticTone::Default, Some(dark_fallback))),
                    )
                }
            }
        }
    }
}

impl From<ColorRgba> for AdaptiveColor {
    #[inline]
    fn from(color: ColorRgba) -> Self {
        Self::Fixed(color)
    }
}

impl From<SystemColor> for AdaptiveColor {
    #[inline]
    fn from(role: SystemColor) -> Self {
        Self::system(role)
    }
}

/// Default Light/Dark fallback RGBA pair for each [`SystemColor`] role.
#[inline]
pub const fn default_system_fallbacks(role: SystemColor) -> (ColorRgba, ColorRgba) {
    match role {
        SystemColor::None => (ColorRgba::TRANSPARENT, ColorRgba::TRANSPARENT),
        SystemColor::SurfaceCanvas => (ColorRgba::rgb(248, 250, 252), ColorRgba::rgb(15, 23, 42)),
        SystemColor::SurfaceBase => (ColorRgba::rgb(255, 255, 255), ColorRgba::rgb(24, 24, 27)),
        SystemColor::SurfaceElevated => (ColorRgba::rgb(255, 255, 255), ColorRgba::rgb(39, 39, 42)),
        SystemColor::SurfaceSubtle => (ColorRgba::rgb(241, 245, 249), ColorRgba::rgb(30, 41, 59)),
        SystemColor::LabelPrimary => (ColorRgba::rgb(15, 23, 42), ColorRgba::rgb(248, 250, 252)),
        SystemColor::LabelSecondary => (ColorRgba::rgb(71, 85, 105), ColorRgba::rgb(148, 163, 184)),
        SystemColor::LabelTertiary => (ColorRgba::rgb(100, 116, 139), ColorRgba::rgb(100, 116, 139)),
        SystemColor::BorderSubtle => (ColorRgba::rgb(226, 232, 240), ColorRgba::rgb(51, 65, 85)),
        SystemColor::BorderStrong => (ColorRgba::rgb(148, 163, 184), ColorRgba::rgb(100, 116, 139)),
        SystemColor::Accent => (ColorRgba::rgb(37, 99, 235), ColorRgba::rgb(96, 165, 250)),
        SystemColor::OnAccent => (ColorRgba::rgb(255, 255, 255), ColorRgba::rgb(15, 23, 42)),
        SystemColor::AccentSubtle => (ColorRgba::rgb(219, 234, 254), ColorRgba::rgb(30, 58, 138)),
        SystemColor::Success => (ColorRgba::rgb(22, 163, 74), ColorRgba::rgb(74, 222, 128)),
        SystemColor::Warning => (ColorRgba::rgb(217, 119, 6), ColorRgba::rgb(251, 191, 36)),
        SystemColor::Danger => (ColorRgba::rgb(220, 38, 38), ColorRgba::rgb(248, 113, 113)),
        SystemColor::Info => (ColorRgba::rgb(2, 132, 199), ColorRgba::rgb(56, 189, 248)),
    }
}

/// Sparse adaptive paint specification attached to styles when any color channel uses an OS
/// [`SystemColor`] role, non-default [`SemanticTone`], or explicit Dark color override.
///
/// # Examples
///
/// ```rust
/// use nativeview_adaptive_paint::{AdaptivePaintSpec, SystemColor};
///
/// let mut spec = AdaptivePaintSpec::default();
/// assert!(spec.is_empty());
///
/// spec.bg_system = SystemColor::SurfaceElevated;
/// assert!(spec.has_bg());
/// spec.clear_bg();
/// assert!(spec.is_empty());
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AdaptivePaintSpec {
    /// OS system background color role.
    pub bg_system: SystemColor,
    /// OS system foreground/text color role.
    pub fg_system: SystemColor,
    /// OS system border color role.
    pub border_system: SystemColor,
    /// Coarse semantic background tone hint.
    pub bg_tone: SemanticTone,
    /// Coarse semantic foreground tone hint.
    pub fg_tone: SemanticTone,
    /// Optional Dark-mode background override.
    pub dark_bg: Option<ColorRgba>,
    /// Optional Dark-mode foreground override.
    pub dark_fg: Option<ColorRgba>,
    /// Optional Dark-mode border override.
    pub dark_border: Option<ColorRgba>,
}

impl AdaptivePaintSpec {
    /// Returns `true` when all channels are unset/default (no `AdaptivePaint` row is needed).
    #[inline]
    pub const fn is_empty(&self) -> bool {
        matches!(self.bg_system, SystemColor::None)
            && matches!(self.fg_system, SystemColor::None)
            && matches!(self.border_system, SystemColor::None)
            && matches!(self.bg_tone, SemanticTone::Default)
            && matches!(self.fg_tone, SemanticTone::Default)
            && self.dark_bg.is_none()
            && self.dark_fg.is_none()
            && self.dark_border.is_none()
    }

    /// Resets background adaptive settings (`bg_system`, `bg_tone`, `dark_bg`) to defaults.
    #[inline]
    pub fn clear_bg(&mut self) {
        self.bg_system = SystemColor::None;
        self.bg_tone = SemanticTone::Default;
        self.dark_bg = None;
    }

    /// Resets foreground adaptive settings (`fg_system`, `fg_tone`, `dark_fg`) to defaults.
    #[inline]
    pub fn clear_fg(&mut self) {
        self.fg_system = SystemColor::None;
        self.fg_tone = SemanticTone::Default;
        self.dark_fg = None;
    }

    /// Resets border adaptive settings (`border_system`, `dark_border`) to defaults.
    #[inline]
    pub fn clear_border(&mut self) {
        self.border_system = SystemColor::None;
        self.dark_border = None;
    }

    /// Returns `true` when any adaptive background property is configured.
    #[inline]
    pub const fn has_bg(&self) -> bool {
        !matches!(self.bg_system, SystemColor::None)
            || !matches!(self.bg_tone, SemanticTone::Default)
            || self.dark_bg.is_some()
    }

    /// Returns `true` when any adaptive foreground property is configured.
    #[inline]
    pub const fn has_fg(&self) -> bool {
        !matches!(self.fg_system, SystemColor::None)
            || !matches!(self.fg_tone, SemanticTone::Default)
            || self.dark_fg.is_some()
    }

    /// Returns `true` when any adaptive border property is configured.
    #[inline]
    pub const fn has_border(&self) -> bool {
        !matches!(self.border_system, SystemColor::None) || self.dark_border.is_some()
    }
}

#[cfg(test)]
mod tests {
    use nativeview_store::wire::{WireDecoder, WireEncoder};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba};

    use super::{AdaptivePaint, SemanticTone, SystemColor};

    #[test]
    fn adaptive_paint_packs_into_four_words_and_all_paint_effects() {
        assert_eq!(AdaptivePaint::DESC.words(), 4);
        assert_eq!(AdaptivePaint::DESC.words() * core::mem::size_of::<u32>(), 16);
        assert_eq!(AdaptivePaint::DESC.name, "nv.adaptive_paint");
        assert_eq!(AdaptivePaint::DESC.storage, nativeview_abi::table::Storage::Sparse);
        const {
            assert!(AdaptivePaint::DESC.flags & nativeview_abi::table::table_flags::PUBLISH_TO_SCENE != 0);
        }
        for field in AdaptivePaint::DESC.fields {
            assert_eq!(
                field.effects,
                nativeview_abi::table::effect::PAINT,
                "field `{}` must be paint-only",
                field.name
            );
        }
        for &we in AdaptivePaint::DESC.word_effects {
            assert_eq!(we, nativeview_abi::table::effect::PAINT);
        }
    }

    #[test]
    fn adaptive_paint_roundtrips_through_nv02_wire() {
        let _ = AdaptivePaint::slot();
        let mut src = NodeStore::new();
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<AdaptivePaint>(n)
            .bg_system(SystemColor::SurfaceElevated)
            .fg_system(SystemColor::LabelPrimary)
            .border_system(SystemColor::BorderStrong)
            .bg_tone(SemanticTone::Emphasis)
            .fg_tone(SemanticTone::Accent)
            .dark_bg(Some(Rgba::rgb(24, 24, 27)))
            .dark_fg(Some(Rgba::rgb(248, 250, 252)))
            .dark_border(Some(Rgba::rgb(63, 63, 70)));
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&src, &changes, &mut wire);

        let mut dst = NodeStore::replica();
        let mut dec = WireDecoder::default();
        let mut dst_tx = dst.tx();
        dec.apply(&mut dst_tx, &wire).expect("NV02 decode");
        let mut dst_changes = ChangeSet::default();
        dst_tx.commit_into(&mut dst_changes);

        let ap = dst.try_row::<AdaptivePaint>(n).expect("AdaptivePaint row");
        assert_eq!(ap.bg_system(), SystemColor::SurfaceElevated);
        assert_eq!(ap.fg_system(), SystemColor::LabelPrimary);
        assert_eq!(ap.border_system(), SystemColor::BorderStrong);
        assert_eq!(ap.bg_tone(), SemanticTone::Emphasis);
        assert_eq!(ap.fg_tone(), SemanticTone::Accent);
        assert_eq!(ap.dark_bg(), Some(Rgba::rgb(24, 24, 27)));
        assert_eq!(ap.dark_fg(), Some(Rgba::rgb(248, 250, 252)));
        assert_eq!(ap.dark_border(), Some(Rgba::rgb(63, 63, 70)));
    }
}
