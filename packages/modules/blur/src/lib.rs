//! Declarative backdrop blur surface table (`nv.blur_surface`) and [`BlurMaterial`] tiers for
//! frosted glass cards, toolbars, and overlays across Web, Desktop Skia, Apple, Android, Windows,
//! Linux, Qt, and Flutter.
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_blur::{BlurMaterial, BlurSurface};
//! use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
//!
//! fn main() {
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let card = tx.create();
//!     tx.set_children(NodeId::ROOT, &[card]);
//!     tx.edit::<BlurSurface>(card)
//!         .material(BlurMaterial::Regular)
//!         .intensity(0.75)
//!         .tint(Some(Rgba::new(241, 245, 249, 46)));
//!     let mut changes = ChangeSet::default();
//!     tx.commit_into(&mut changes);
//!
//!     let row = store.try_row::<BlurSurface>(card).expect("BlurSurface row attached");
//!     assert_eq!(row.material().blur_radius_px(row.intensity()), 12.0);
//! }
//! ```
//!
//! ## Platform Support
//!
//! Platform leaf adapters live in sibling directories (`web/`, `skia/`, `apple/`, `swiftui/`,
//! `android/`, `compose/`, `windows/`, `gtk/`, `qt/`, `cxx/`, `dart/`, `flutter/`) and map
//! [`BlurSurface`] to CSS `backdrop-filter`, Skia `SaveLayerRec::backdrop`, AppKit
//! `NSVisualEffectView`, UIKit `UIVisualEffectView`, Android `RenderEffect`, Direct2D
//! `CLSID_D2D1GaussianBlur`, GSK `gtk_snapshot_push_blur`, Qt 6, and Flutter
//! `BackdropFilterLayer`.
//!
//! See the [Backdrop Blur guide](https://nativeview.org/docs/modules/blur) for recipes, platform
//! fallback details, and headless testing patterns.

use nativeview_store::{NvTable, Rgba, WordEnum};

/// Platform-native backdrop blur material style (AppKit `NSVisualEffectView`,
/// UIKit `UIBlurEffect`, WinUI Acrylic/Mica, Flutter `BackdropFilter`, CSS `backdrop-filter`).
///
/// Wire discriminants `0..=5` match `nv::blur::apple::BlurMaterial` and Dart `NvBlurMaterial`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum BlurMaterial {
    #[default]
    UltraThin = 0,
    Thin = 1,
    Regular = 2,
    Thick = 3,
    Chrome = 4,
    SystemMaterial = 5,
}

impl BlurMaterial {
    /// Approximate CSS blur radius in logical px for web fallback and Skia/Flutter Gaussian sigma.
    #[inline]
    pub const fn css_blur_px(self) -> f32 {
        match self {
            Self::UltraThin => 6.0,
            Self::Thin => 10.0,
            Self::Regular => 16.0,
            Self::Thick => 24.0,
            Self::Chrome => 20.0,
            Self::SystemMaterial => 18.0,
        }
    }

    /// Resolves the effective logical blur radius in px for `intensity` (`[0.0, 1.0]`, non-finite
    /// values default to `1.0`).
    #[inline]
    pub fn blur_radius_px(self, intensity: f32) -> f32 {
        (self.css_blur_px() * sanitize_blur_intensity(intensity)).max(0.0)
    }
}

/// Clamps `intensity` into `[0.0, 1.0]`, defaulting non-finite values to `1.0`.
#[inline]
pub fn sanitize_blur_intensity(intensity: f32) -> f32 {
    if intensity.is_finite() {
        intensity.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// Backdrop blur surface table (`nv.blur_surface`).
#[derive(NvTable)]
#[nv_table(
    name = "nv.blur_surface",
    storage = "sparse",
    flags = "publish | stacking_context"
)]
pub struct BlurSurface {
    #[effect(realize, paint)]
    #[default(BlurMaterial::Regular)]
    pub material: BlurMaterial,
    #[effect(paint)]
    #[default(1.0)]
    pub intensity: f32,
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn blur_material_wire_discriminants_match_cross_platform_adapters() {
        assert_eq!(BlurMaterial::UltraThin as u32, 0);
        assert_eq!(BlurMaterial::Thin as u32, 1);
        assert_eq!(BlurMaterial::Regular as u32, 2);
        assert_eq!(BlurMaterial::Thick as u32, 3);
        assert_eq!(BlurMaterial::Chrome as u32, 4);
        assert_eq!(BlurMaterial::SystemMaterial as u32, 5);
    }

    #[test]
    fn blur_surface_defaults_and_writes() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<BlurSurface>(def_n);
        tx.edit::<BlurSurface>(n)
            .material(BlurMaterial::UltraThin)
            .intensity(0.8)
            .tint(Some(Rgba::new(255, 255, 255, 48)));
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let def_row = store.try_row::<BlurSurface>(def_n).unwrap();
        assert_eq!(def_row.material(), BlurMaterial::Regular);
        assert_eq!(def_row.intensity(), 1.0);
        assert_eq!(def_row.tint(), None);

        let row = store.try_row::<BlurSurface>(n).unwrap();
        assert_eq!(row.material(), BlurMaterial::UltraThin);
        assert_eq!(row.intensity(), 0.8);
        assert_eq!(row.tint(), Some(Rgba::new(255, 255, 255, 48)));
        assert_ne!(
            BlurSurface::DESC.flags & nativeview_abi::table::table_flags::STACKING_CONTEXT,
            0,
            "BlurSurface must declare table_flags::STACKING_CONTEXT"
        );
        assert!(
            store.stacking_context_tables().contains(BlurSurface::slot()),
            "installing BlurSurface must mark its slot in NodeStore::stacking_context_tables"
        );
    }
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub mod index {}
}
