//! Unified single-source [`StylePayload`] lowering, zero-alloc [`StyleWordSink`] abstraction,
//! compile-time [`ConstStyleBuilder`], and AOT [`ConstPackedStyle`].
//!
//! Replaces duplicate scalar/resource field lowerings across `TypedStyle::apply_*`,
//! `PendingStylePatch::lower_into`, and `PackedStyle::bake_row_patch` with one canonical lowering
//! core so every property (including `SemanticColor`, `TextRes`, `CalcTable`, `BoxBorders`,
//! `corner_shape`, `Transform::{skew_x, skew_y}`, and `TextDecorationStyle`) behaves identically
//! across base styles, conditional patches, `PackedStyle`, and AOT `ConstPackedStyle`.

pub(crate) mod const_builder;
mod const_packed;
mod decode;
pub(crate) mod resources;
pub(crate) mod scalars;

pub use const_builder::ConstStyleBuilder;
pub use const_packed::ConstPackedStyle;

use nativeview_store::{
    NvTable, Prop, Rgba, RowPatch, RowWriter, ScalarField, SemanticColorSlot,
};

use crate::TypedStyle;

/// Monomorphized zero-cost sink for table-generic scalar and semantic-color writes.
///
/// Implemented by [`RowPatchSink`] (for baking [`StylePayload`] / [`crate::PackedStyle`]) and
/// [`TxTableSink`] (for zero-allocation direct [`TypedStyle`] writes into a `NodeStore` row).
pub(crate) trait StyleWordSink<T: NvTable> {
    /// Emits a concrete scalar or wide-optional property value for table `T`.
    fn set<V: ScalarField>(&mut self, prop: Prop<T, V>, value: V);

    /// Emits a semantic-color property for table `T`.
    ///
    /// - [`RowPatchSink`] encodes [`nativeview_store::WordOpKind::SemanticColor`] (`slot`).
    /// - [`TxTableSink`] writes `fallback` into the table word (while `apply_semantic_colors_layer`
    ///   registers `slot` in `TokenTable`).
    fn set_semantic_color(&mut self, prop: Prop<T, Rgba>, fallback: Rgba, slot: SemanticColorSlot);
}

/// [`StyleWordSink`] lowering directly into an owned [`RowPatch`].
pub(crate) struct RowPatchSink<'a>(pub(crate) &'a mut RowPatch);

impl<T: NvTable> StyleWordSink<T> for RowPatchSink<'_> {
    #[inline(always)]
    fn set<V: ScalarField>(&mut self, prop: Prop<T, V>, value: V) {
        self.0.set(prop, value);
    }

    #[inline(always)]
    fn set_semantic_color(&mut self, prop: Prop<T, Rgba>, _fallback: Rgba, slot: SemanticColorSlot) {
        self.0.set_semantic_color(prop, slot);
    }
}

/// [`StyleWordSink`] writing directly into a single acquired `NodeStore` [`RowWriter`] with zero
/// heap allocations and zero repeated table-slot lookups.
pub(crate) struct TxTableSink<'a, T: NvTable> {
    writer: RowWriter<'a>,
    _marker: core::marker::PhantomData<T>,
}

impl<'a, T: NvTable> TxTableSink<'a, T> {
    #[inline(always)]
    pub(crate) fn new(writer: RowWriter<'a>) -> Self {
        Self {
            writer,
            _marker: core::marker::PhantomData,
        }
    }
}

impl<T: NvTable> StyleWordSink<T> for TxTableSink<'_, T> {
    #[inline(always)]
    fn set<V: ScalarField>(&mut self, prop: Prop<T, V>, value: V) {
        prop.write(&mut self.writer, value);
    }

    #[inline(always)]
    fn set_semantic_color(
        &mut self,
        prop: Prop<T, Rgba>,
        fallback: Rgba,
        _slot: SemanticColorSlot,
    ) {
        prop.write(&mut self.writer, fallback);
    }
}

/// Unified lowered representation of a [`TypedStyle`]'s scalar + semantic-color word operations,
/// together with purity metadata indicating whether `tx.apply_row_patch` captures 100% of the style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StylePayload {
    /// Canonical table-generic word patch covering every scalar and semantic-color field.
    pub patch: RowPatch,
    /// `true` when the style has no heap resources, scroll sync, string fields, rules, or extensions.
    pub is_pure_patch: bool,
    /// `true` when `patch` contains at least one [`nativeview_store::WordOpKind::SemanticColor`] op.
    pub has_semantic_colors: bool,
}

impl StylePayload {
    /// Lowers `style` through the single shared scalar lowering core into a [`StylePayload`].
    pub fn from_typed_style(style: &TypedStyle) -> Self {
        let mut patch = RowPatch::new();
        {
            let mut sink = RowPatchSink(&mut patch);
            scalars::lower_layout_core_scalars(style, None, &mut sink);
            if style.layout_ext().is_some() {
                scalars::lower_layout_ext_scalars(style, None, &mut sink);
            }
        }
        if style.layout_ext().is_some() {
            let mut sink = RowPatchSink(&mut patch);
            scalars::lower_grid_item_scalars(style, None, &mut sink);
            scalars::lower_grid_auto_flow_scalar(style, None, &mut sink);
        }
        {
            let mut sink = RowPatchSink(&mut patch);
            scalars::lower_visual_scalars(style, None, &mut sink);
        }
        {
            let mut sink = RowPatchSink(&mut patch);
            scalars::lower_typography_core_scalars(style, None, &mut sink);
            if let Some(te) = style.text_ext_value() {
                crate::text_ext::lower_text_ext_scalars(te, None, &mut sink);
            }
        }
        {
            let mut sink = RowPatchSink(&mut patch);
            scalars::lower_interaction_scalars(style, None, &mut sink);
        }
        if let Some(tf) = style.transform_value() {
            let mut sink = RowPatchSink(&mut patch);
            scalars::lower_transform_scalars(tf, &mut sink);
        }
        if let Some(q) = style.extra.as_deref().and_then(|e| e.show_on) {
            let mut sink = RowPatchSink(&mut patch);
            scalars::lower_responsive_show_on(q, &mut sink);
        }

        let is_pure_patch = !resources::typed_style_has_non_patch_fields(style);
        let has_semantic_colors = !style.semantic_colors.is_empty();
        Self {
            patch,
            is_pure_patch,
            has_semantic_colors,
        }
    }
}
