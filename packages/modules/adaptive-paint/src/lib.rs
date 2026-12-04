#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Standalone adaptive paint capability module (`nv.adaptive_paint`) for OS system colors and
//! custom Light/Dark pairs.
//!
//! Platform color precedence:
//! 1. `*_system != SystemColor::None` -> native OS adaptive system color.
//! 2. `dark_*` is `Some` -> custom Light/Dark pair (Light from `Visual`/`Typography`, Dark here).
//! 3. Otherwise -> fixed `Visual`/`Typography` RGBA.

#[cfg(feature = "dioxus")]
pub mod style_ext;
#[cfg(feature = "style")]
pub mod typed_style_ext;
#[cfg(feature = "view")]
pub mod view_ext;

#[cfg(feature = "dioxus")]
pub use style_ext::AdaptiveStyleExt;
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
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum SystemColor {
    #[default]
    None = 0,
    SurfaceCanvas = 1,
    SurfaceBase = 2,
    SurfaceElevated = 3,
    SurfaceSubtle = 4,
    LabelPrimary = 5,
    LabelSecondary = 6,
    LabelTertiary = 7,
    BorderSubtle = 8,
    BorderStrong = 9,
    Accent = 10,
    OnAccent = 11,
    AccentSubtle = 12,
    Success = 13,
    Warning = 14,
    Danger = 15,
    Info = 16,
}

/// Semantic tone hint for platforms whose adaptive surface/text styling maps onto coarse tone
/// buckets (e.g. Windows Adaptive Cards HostConfig colors/styles).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum SemanticTone {
    #[default]
    Default = 0,
    Emphasis = 1,
    Accent = 2,
    Good = 3,
    Warning = 4,
    Attention = 5,
}

/// Sparse adaptive paint metadata (`nv.adaptive_paint`, 4 words = 16 B).
///
/// Attached only when a node uses an OS [`SystemColor`] role or a custom Light/Dark pair; normal
/// fixed-RGBA nodes allocate zero `AdaptivePaint` rows.
#[derive(NvTable)]
#[nv_table(name = "nv.adaptive_paint", storage = "sparse", flags = "publish")]
pub struct AdaptivePaint {
    #[effect(paint)]
    pub bg_system: SystemColor,
    #[effect(paint)]
    pub fg_system: SystemColor,
    #[effect(paint)]
    pub border_system: SystemColor,
    #[effect(paint)]
    pub bg_tone: SemanticTone,
    #[effect(paint)]
    pub fg_tone: SemanticTone,
    #[effect(paint)]
    pub dark_bg: Option<Rgba>,
    #[effect(paint)]
    pub dark_fg: Option<Rgba>,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdaptiveColor {
    Fixed(ColorRgba),
    Dynamic {
        light: ColorRgba,
        dark: ColorRgba,
        tone: SemanticTone,
    },
    System {
        role: SystemColor,
        light_fallback: ColorRgba,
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AdaptivePaintSpec {
    pub bg_system: SystemColor,
    pub fg_system: SystemColor,
    pub border_system: SystemColor,
    pub bg_tone: SemanticTone,
    pub fg_tone: SemanticTone,
    pub dark_bg: Option<ColorRgba>,
    pub dark_fg: Option<ColorRgba>,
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

    #[inline]
    pub fn clear_bg(&mut self) {
        self.bg_system = SystemColor::None;
        self.bg_tone = SemanticTone::Default;
        self.dark_bg = None;
    }

    #[inline]
    pub fn clear_fg(&mut self) {
        self.fg_system = SystemColor::None;
        self.fg_tone = SemanticTone::Default;
        self.dark_fg = None;
    }

    #[inline]
    pub fn clear_border(&mut self) {
        self.border_system = SystemColor::None;
        self.dark_border = None;
    }

    #[inline]
    pub const fn has_bg(&self) -> bool {
        !matches!(self.bg_system, SystemColor::None)
            || !matches!(self.bg_tone, SemanticTone::Default)
            || self.dark_bg.is_some()
    }

    #[inline]
    pub const fn has_fg(&self) -> bool {
        !matches!(self.fg_system, SystemColor::None)
            || !matches!(self.fg_tone, SemanticTone::Default)
            || self.dark_fg.is_some()
    }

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
