//! `filter` / `backdrop-filter` builders shared by [`TypedStyle`] and [`PendingStylePatch`]
//! (state, `@media` and `@container` rules).
//!
//! Per-function helpers (`blur`, `saturate`, …) [upsert](FilterList::upsert) into the list in
//! Tailwind's slot order, so call order does not matter and lists built from the same helpers
//! interpolate pairwise. On a rule they edit the base style's list (`hover` + `grayscale` on a
//! `blur` base gives `blur grayscale`, like Tailwind's composed `--tw-*` variables); `filter(…)`
//! on a rule replaces the list.

use crate::origins;
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_store::Rgba;
use nativeview_tables::filter::{Filter, FilterList};

use crate::material::BlurMaterial;
use crate::pending_patch::PendingStylePatch;
use crate::TypedStyle;

/// Which list a filter builder edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilterTarget {
    /// `filter`: the node and its subtree.
    Content,
    /// `backdrop-filter`: what is painted behind the node.
    Backdrop,
}

/// A rule's staged filter list: a whole list, or edits onto the base style's list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FilterRule {
    pub(crate) list: FilterList,
    /// `true` when `list` holds upserts applied onto the base list at lowering time.
    pub(crate) relative: bool,
}

impl FilterRule {
    /// The list this rule stages on a node whose base list is `base`.
    pub(crate) fn resolve(&self, base: Option<&FilterList>) -> FilterList {
        if !self.relative {
            return self.list;
        }
        let mut out = base.copied().unwrap_or_default();
        for f in self.list.as_slice() {
            out.upsert(*f);
        }
        out
    }
}

#[origins(writes)]
impl TypedStyle {
    fn filter_slot(&mut self, target: FilterTarget) -> &mut Option<Arc<FilterList>> {
        nativeview_tables::usage::FILTER.mark();
        let ex = self.extra_mut();
        match target {
            FilterTarget::Content => &mut ex.filter,
            FilterTarget::Backdrop => &mut ex.backdrop_filter,
        }
    }

    fn filter_upsert(mut self, target: FilterTarget, f: Filter) -> Self {
        Arc::make_mut(self.filter_slot(target).get_or_insert_default()).upsert(f);
        self
    }

    fn filter_set(mut self, target: FilterTarget, list: FilterList) -> Self {
        *self.filter_slot(target) = Some(Arc::new(list));
        self
    }
}

impl PendingStylePatch {
    fn filter_slot(&mut self, target: FilterTarget) -> &mut Option<Box<FilterRule>> {
        nativeview_tables::usage::FILTER.mark();
        match target {
            FilterTarget::Content => &mut self.filter,
            FilterTarget::Backdrop => &mut self.backdrop_filter,
        }
    }

    fn filter_upsert(mut self, target: FilterTarget, f: Filter) -> Self {
        self.filter_slot(target)
            .get_or_insert_with(|| Box::new(FilterRule { list: FilterList::NONE, relative: true }))
            .list
            .upsert(f);
        self
    }

    fn filter_set(mut self, target: FilterTarget, list: FilterList) -> Self {
        *self.filter_slot(target) = Some(Box::new(FilterRule { list, relative: false }));
        self
    }
}

/// One definition of the filter builders, as inherent methods on each style type.
macro_rules! filter_builders {
    ($ty:ty) => {
        #[origins(writes)]
        impl $ty {
            /// Sets the `filter` list (an empty list is `filter: none`).
            #[inline]
            pub fn filter(self, list: impl Into<FilterList>) -> Self {
                self.filter_set(FilterTarget::Content, list.into())
            }
            /// Sets the `backdrop-filter` list (an empty list is `backdrop-filter: none`).
            #[inline]
            pub fn backdrop_filter(self, list: impl Into<FilterList>) -> Self {
                self.filter_set(FilterTarget::Backdrop, list.into())
            }
            /// `filter: blur(px)`: Gaussian blur with standard deviation `px`.
            #[inline]
            pub fn blur(self, px: f32) -> Self {
                self.filter_upsert(FilterTarget::Content, Filter::Blur(px))
            }
            /// `filter: brightness(amount)` (`1` = unchanged).
            #[inline]
            pub fn brightness(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Content, Filter::Brightness(amount))
            }
            /// `filter: contrast(amount)` (`1` = unchanged).
            #[inline]
            pub fn contrast(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Content, Filter::Contrast(amount))
            }
            /// `filter: grayscale(amount)` (`0..=1`).
            #[inline]
            pub fn grayscale(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Content, Filter::Grayscale(amount))
            }
            /// `filter: hue-rotate(deg)`.
            #[inline]
            pub fn hue_rotate(self, deg: f32) -> Self {
                self.filter_upsert(FilterTarget::Content, Filter::HueRotate(deg))
            }
            /// `filter: invert(amount)` (`0..=1`).
            #[inline]
            pub fn invert(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Content, Filter::Invert(amount))
            }
            /// `filter: opacity(amount)` (`0..=1`), a filter step unlike the layer `opacity`.
            #[inline]
            pub fn filter_opacity(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Content, Filter::Opacity(amount))
            }
            /// `filter: saturate(amount)` (`1` = unchanged).
            #[inline]
            pub fn saturate(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Content, Filter::Saturate(amount))
            }
            /// `filter: sepia(amount)` (`0..=1`).
            #[inline]
            pub fn sepia(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Content, Filter::Sepia(amount))
            }
            /// `filter: drop-shadow(x y blur color)`: a shadow of the node's alpha silhouette
            /// (`blur` is a standard deviation).
            #[inline]
            pub fn drop_shadow(self, x: f32, y: f32, blur: f32, color: impl Into<ColorRgba>) -> Self {
                let color: ColorRgba = color.into();
                let color = Rgba::from(color);
                self.filter_upsert(FilterTarget::Content, Filter::DropShadow { x, y, blur, spread: 0.0, color })
            }
            /// `backdrop-filter: blur(px)`.
            #[inline]
            pub fn backdrop_blur(self, px: f32) -> Self {
                self.filter_upsert(FilterTarget::Backdrop, Filter::Blur(px))
            }
            /// `backdrop-filter: brightness(amount)`.
            #[inline]
            pub fn backdrop_brightness(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Backdrop, Filter::Brightness(amount))
            }
            /// `backdrop-filter: contrast(amount)`.
            #[inline]
            pub fn backdrop_contrast(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Backdrop, Filter::Contrast(amount))
            }
            /// `backdrop-filter: grayscale(amount)`.
            #[inline]
            pub fn backdrop_grayscale(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Backdrop, Filter::Grayscale(amount))
            }
            /// `backdrop-filter: hue-rotate(deg)`.
            #[inline]
            pub fn backdrop_hue_rotate(self, deg: f32) -> Self {
                self.filter_upsert(FilterTarget::Backdrop, Filter::HueRotate(deg))
            }
            /// `backdrop-filter: invert(amount)`.
            #[inline]
            pub fn backdrop_invert(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Backdrop, Filter::Invert(amount))
            }
            /// `backdrop-filter: opacity(amount)`.
            #[inline]
            pub fn backdrop_opacity(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Backdrop, Filter::Opacity(amount))
            }
            /// `backdrop-filter: saturate(amount)`.
            #[inline]
            pub fn backdrop_saturate(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Backdrop, Filter::Saturate(amount))
            }
            /// `backdrop-filter: sepia(amount)`.
            #[inline]
            pub fn backdrop_sepia(self, amount: f32) -> Self {
                self.filter_upsert(FilterTarget::Backdrop, Filter::Sepia(amount))
            }
            /// `backdrop-filter` preset for a platform [`BlurMaterial`] tier at full intensity
            /// (`blur` + `saturate` + native material hint).
            #[inline]
            pub fn backdrop_material(self, material: BlurMaterial) -> Self {
                self.filter_set(FilterTarget::Backdrop, material.backdrop_filter(1.0))
            }
            /// `backdrop-filter` preset for a platform [`BlurMaterial`] tier scaled by `intensity`
            /// (`0.0..=1.0`, non-finite defaults to `1.0`).
            #[inline]
            pub fn backdrop_material_intensity(self, material: BlurMaterial, intensity: f32) -> Self {
                self.filter_set(FilterTarget::Backdrop, material.backdrop_filter(intensity))
            }
        }
    };
}

filter_builders!(TypedStyle);
filter_builders!(PendingStylePatch);
