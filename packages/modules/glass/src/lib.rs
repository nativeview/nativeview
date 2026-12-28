//! Declarative Liquid Glass material table (`nv.glass`) and merging group container for
//! [Native View Engine](https://nativeview.org).
//!
//! `nv.glass` maps to platform-native Liquid Glass on Apple OS 26+ (`UIGlassEffect` /
//! `UIGlassContainerEffect` on UIKit, `NSGlassEffectView` / `NSGlassEffectContainerView` on AppKit,
//! `.glassEffect(...)` / `GlassEffectContainer` on SwiftUI) and shader-backed lens refraction +
//! blur + saturation + specular rim + smooth-union shape merging on Skia (SkSL), Android 13+ Views
//! & Compose (AGSL), Flutter (`FragmentProgram`), Web (Chromium SVG `feDisplacementMap` + CSS
//! `backdrop-filter` fallback), Windows Direct2D, GTK4, Qt 6, and TUI.

#![warn(missing_docs)]

pub mod optics;
pub mod policy;
pub mod sdf;
#[cfg(test)]
mod optics_tests;
#[cfg(feature = "view")]
mod view_ext;

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, NvTable, Rgba, Transaction};
pub use optics::{
    resolve_glass_corner_radius, sanitize_glass_unit, sanitize_merge_spacing, GlassFlags,
    GlassOptics, GlassVariant, GLASS_DEFAULT_MERGE_SPACING, GLASS_FILL_LIGHT_ANGLE_RAD,
    GLASS_FLAG_CONTINUOUS_CORNERS, GLASS_FLAG_INTERACTIVE, GLASS_KEY_LIGHT_ANGLE_RAD,
    GLASS_LENS_BEVEL_HEIGHT, GLASS_LENS_CURVATURE, GLASS_MAX_MERGED_SIBLINGS,
};
#[cfg(feature = "view")]
pub use view_ext::{glass_modifier, GlassEffectContainer, GlassModifier, NodeGlassExt};

/// Declarative Liquid Glass surface / container table (`nv.glass`).
///
/// Use [`GlassVariant::Regular`], [`GlassVariant::Clear`], or [`GlassVariant::Tinted`] for glass
/// elements, and [`GlassVariant::Container`] to establish a liquid merging group container whose
/// descendant glass shapes merge smoothly within `merge_spacing` logical pixels.
#[derive(NvTable)]
#[nv_table(
    name = "nv.glass",
    storage = "sparse",
    flags = "publish | stacking_context"
)]
pub struct Glass {
    /// Material variant (`Regular`, `Clear`, `Tinted`, or `Container` merge group).
    #[effect(realize, paint)]
    #[default(GlassVariant::Regular)]
    pub variant: GlassVariant,
    /// Bitflags (`GLASS_FLAG_INTERACTIVE`, `GLASS_FLAG_CONTINUOUS_CORNERS`).
    #[effect(paint)]
    pub glass_flags: GlassFlags,
    /// Optional tint color blended into the glass body.
    #[effect(paint)]
    pub tint: Option<Rgba>,
    /// Lens refraction strength in `0.0..=1.0` (`< 0.0` uses the variant default).
    #[effect(paint)]
    #[default(-1.0)]
    pub refraction: f32,
    /// Specular rim highlight intensity in `0.0..=1.0` (`< 0.0` uses the variant default).
    #[effect(paint)]
    #[default(-1.0)]
    pub specular: f32,
    /// Explicit corner radius override in logical px (`< 0.0` inherits `Visual::border_radius`).
    #[effect(paint)]
    #[default(-1.0)]
    pub corner_radius: f32,
    /// Optional explicit merge group ID (`0` = standalone or inherited from an enclosing
    /// `GlassVariant::Container`).
    #[effect(paint)]
    pub merge_group: u32,
    /// Proximity spacing in logical px at which grouped glass shapes smoothly merge (`24.0`
    /// default).
    #[effect(paint)]
    #[default(24.0)]
    pub merge_spacing: f32,
}

/// Fluent builder describing one [`Glass`] element or [`GlassVariant::Container`] merge group.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassSpec {
    /// Material variant (`Regular`, `Clear`, `Tinted`, or `Container`).
    pub variant: GlassVariant,
    /// Bitflags (`GLASS_FLAG_INTERACTIVE`, `GLASS_FLAG_CONTINUOUS_CORNERS`).
    pub flags: u8,
    /// Optional glass tint color.
    pub tint: Option<Rgba>,
    /// Optional refraction override (`< 0.0` uses variant default).
    pub refraction: f32,
    /// Optional specular rim override (`< 0.0` uses variant default).
    pub specular: f32,
    /// Optional corner radius override (`< 0.0` inherits `Visual::border_radius`).
    pub corner_radius: f32,
    /// Optional explicit merge group ID (`0` = standalone or container-inherited).
    pub merge_group: u32,
    /// Merge proximity spacing in logical px.
    pub merge_spacing: f32,
}

impl Default for GlassSpec {
    #[inline]
    fn default() -> Self {
        Self::regular()
    }
}

impl GlassSpec {
    /// Standard Liquid Glass (`GlassVariant::Regular`).
    #[inline]
    pub const fn regular() -> Self {
        Self {
            variant: GlassVariant::Regular,
            flags: 0,
            tint: None,
            refraction: -1.0,
            specular: -1.0,
            corner_radius: -1.0,
            merge_group: 0,
            merge_spacing: GLASS_DEFAULT_MERGE_SPACING,
        }
    }

    /// High-clarity transparent Liquid Glass (`GlassVariant::Clear`).
    #[inline]
    pub const fn clear() -> Self {
        Self {
            variant: GlassVariant::Clear,
            ..Self::regular()
        }
    }

    /// Tinted Liquid Glass (`GlassVariant::Tinted`) with `color`.
    #[inline]
    pub fn tinted(color: impl Into<ColorRgba>) -> Self {
        Self {
            variant: GlassVariant::Tinted,
            tint: Some(Rgba::from(color.into())),
            ..Self::regular()
        }
    }

    /// Merging container group (`GlassVariant::Container`) with merge proximity `spacing` (px).
    #[inline]
    pub const fn container(spacing: f32) -> Self {
        Self {
            variant: GlassVariant::Container,
            merge_spacing: sanitize_merge_spacing(spacing),
            ..Self::regular()
        }
    }

    /// Enables or disables interactive optical response (`GLASS_FLAG_INTERACTIVE`).
    #[inline]
    #[must_use]
    pub const fn interactive(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= GLASS_FLAG_INTERACTIVE;
        } else {
            self.flags &= !GLASS_FLAG_INTERACTIVE;
        }
        self
    }

    /// Forces G2 continuous superellipse corner curvature (`GLASS_FLAG_CONTINUOUS_CORNERS`).
    #[inline]
    #[must_use]
    pub const fn continuous_corners(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= GLASS_FLAG_CONTINUOUS_CORNERS;
        } else {
            self.flags &= !GLASS_FLAG_CONTINUOUS_CORNERS;
        }
        self
    }

    /// Sets an optional tint color.
    #[inline]
    #[must_use]
    pub fn tint(mut self, color: impl Into<ColorRgba>) -> Self {
        self.tint = Some(Rgba::from(color.into()));
        self
    }

    /// Sets explicit lens refraction strength in `0.0..=1.0`.
    #[inline]
    #[must_use]
    pub const fn refraction(mut self, strength: f32) -> Self {
        self.refraction = strength;
        self
    }

    /// Sets explicit specular rim intensity in `0.0..=1.0`.
    #[inline]
    #[must_use]
    pub const fn specular(mut self, intensity: f32) -> Self {
        self.specular = intensity;
        self
    }

    /// Overrides the corner radius in logical px (negative inherits `Visual::border_radius`).
    #[inline]
    #[must_use]
    pub const fn corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius;
        self
    }

    /// Assigns an explicit merge group ID for smooth-union merging across nearby siblings.
    #[inline]
    #[must_use]
    pub const fn merge_group(mut self, group_id: u32) -> Self {
        self.merge_group = group_id;
        self
    }

    /// Sets the proximity spacing in logical px at which grouped glass shapes begin merging.
    #[inline]
    #[must_use]
    pub const fn merge_spacing(mut self, spacing: f32) -> Self {
        self.merge_spacing = sanitize_merge_spacing(spacing);
        self
    }

    /// Returns `true` when `GLASS_FLAG_INTERACTIVE` is set.
    #[inline]
    pub const fn is_interactive(self) -> bool {
        (self.flags & GLASS_FLAG_INTERACTIVE) != 0
    }

    /// Resolves optical parameters for this spec.
    #[inline]
    pub const fn resolve_optics(self) -> GlassOptics {
        self.variant
            .resolve_optics(self.refraction, self.specular, self.is_interactive())
    }

    /// Writes this spec onto `node` inside `tx`.
    #[inline]
    pub fn apply_to(self, tx: &mut Transaction<'_>, node: NodeId) {
        tx.edit::<Glass>(node)
            .variant(self.variant)
            .glass_flags(GlassFlags(self.flags))
            .tint(self.tint)
            .refraction(self.refraction)
            .specular(self.specular)
            .corner_radius(self.corner_radius)
            .merge_group(self.merge_group)
            .merge_spacing(self.merge_spacing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeStore};

    #[test]
    fn glass_table_defaults_and_spec_roundtrip() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def = tx.create();
        let pill = tx.create();
        let group = tx.create();
        tx.set_children(NodeId::ROOT, &[def, group]);
        tx.set_children(group, &[pill]);
        let _ = tx.edit::<Glass>(def);
        GlassSpec::container(28.0).merge_group(7).apply_to(&mut tx, group);
        GlassSpec::tinted(ColorRgba::rgba(56, 189, 248, 72))
            .interactive(true)
            .continuous_corners(true)
            .refraction(0.8)
            .specular(0.9)
            .corner_radius(22.0)
            .merge_group(7)
            .merge_spacing(28.0)
            .apply_to(&mut tx, pill);
        tx.commit_into(&mut ChangeSet::default());

        let def_row = store.try_row::<Glass>(def).unwrap();
        assert_eq!(def_row.variant(), GlassVariant::Regular);
        assert_eq!(def_row.glass_flags(), GlassFlags::EMPTY);
        assert_eq!(def_row.tint(), None);
        assert_eq!(def_row.refraction(), -1.0);
        assert_eq!(def_row.specular(), -1.0);
        assert_eq!(def_row.corner_radius(), -1.0);
        assert_eq!(def_row.merge_group(), 0);
        assert_eq!(def_row.merge_spacing(), 24.0);

        let group_row = store.try_row::<Glass>(group).unwrap();
        assert_eq!(group_row.variant(), GlassVariant::Container);
        assert_eq!(group_row.merge_group(), 7);
        assert_eq!(group_row.merge_spacing(), 28.0);

        let pill_row = store.try_row::<Glass>(pill).unwrap();
        assert_eq!(pill_row.variant(), GlassVariant::Tinted);
        assert_eq!(
            pill_row.glass_flags(),
            GlassFlags(GLASS_FLAG_INTERACTIVE | GLASS_FLAG_CONTINUOUS_CORNERS)
        );
        assert_eq!(pill_row.tint(), Some(Rgba::new(56, 189, 248, 72)));
        assert_eq!(pill_row.refraction(), 0.8);
        assert_eq!(pill_row.specular(), 0.9);
        assert_eq!(pill_row.corner_radius(), 22.0);
        assert_ne!(
            Glass::DESC.flags & nativeview_abi::table::table_flags::STACKING_CONTEXT,
            0
        );
    }
}
