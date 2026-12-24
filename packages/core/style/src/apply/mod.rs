//! Direct [`TypedStyle`] application onto `NodeStore` word tables with O(1) [`StyleOverrideMask`]
//! masking, zero-clone `Option<&R>` resource setters, and separate initial vs diff paths so
//! static-only bundles never link diff comparisons or unused rule/grid lowering.

pub(crate) mod extras;
pub(crate) use extras::read_node_selectors;
mod hooks;

use nativeview_store::{NodeId, Transaction};
use nativeview_tables::font_settings::FontVariations;
use nativeview_tables::tables::{Layout, Typography, Visual};

use crate::mask::overrides::{
    StyleOverrideMask, OVERRIDE_FONT_FAMILY, OVERRIDE_FONT_VARIATIONS,
};
use crate::payload::{scalars, TxTableSink};
use crate::TypedStyle;

pub(crate) use hooks::{
    apply_layout_ext_hook, apply_staged_rules, ApplyLayoutExtFn, ApplyRulesFn, EXT_PHASE_GRID,
    EXT_PHASE_LAYOUT,
};

impl TypedStyle {
    #[inline(always)]
    fn debug_assert_lazy_hooks(&self) {
        if let Some(ref extra) = self.extra {
            debug_assert!(extra.layout_ext.is_none() || extra.layout_ext_hook.0.is_some());
            debug_assert!(extra.style_rules.is_none() || extra.rules_hook.0.is_some());
        }
    }

    /// Writes only the `{Layout, Visual, Typography}` tables selected by `layers` into `node`
    /// without touching unselected style tables, overridden fields, or unrelated tables.
    pub fn apply_style_layers_to_tx(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        layers: u8,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.debug_assert_lazy_hooks();
        self.apply_style_layers_initial(tx, node, layers, overrides);
    }

    fn apply_style_layers_initial(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        layers: u8,
        overrides: Option<&StyleOverrideMask>,
    ) {
        if layers & nativeview_tables::STYLE_LAYER_LAYOUT != 0 {
            self.apply_layout_layer(tx, node, overrides);
        }
        if layers & nativeview_tables::STYLE_LAYER_VISUAL != 0 {
            self.apply_visual_layer_initial(tx, node, overrides);
        }
        if layers & nativeview_tables::STYLE_LAYER_TYPOGRAPHY != 0 {
            self.apply_typography_layer_initial(tx, node, overrides);
        }
        if layers & (nativeview_tables::STYLE_LAYER_VISUAL | nativeview_tables::STYLE_LAYER_TYPOGRAPHY)
            != 0
        {
            self.apply_semantic_colors_layer(tx, node, overrides);
        }
    }

    fn apply_style_layers_with_prev(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        layers: u8,
        overrides: Option<&StyleOverrideMask>,
    ) {
        if layers & nativeview_tables::STYLE_LAYER_LAYOUT != 0 {
            self.apply_layout_layer(tx, node, overrides);
        }
        if layers & nativeview_tables::STYLE_LAYER_VISUAL != 0 {
            self.apply_visual_layer_diff(prev, prev_overrides, tx, node, overrides);
        }
        if layers & nativeview_tables::STYLE_LAYER_TYPOGRAPHY != 0 {
            self.apply_typography_layer_diff(prev, prev_overrides, tx, node, overrides);
        }
        if layers & (nativeview_tables::STYLE_LAYER_VISUAL | nativeview_tables::STYLE_LAYER_TYPOGRAPHY)
            != 0
        {
            self.apply_semantic_colors_layer(tx, node, overrides);
        }
    }

    fn apply_layout_layer(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        if scalars::has_layout_core_writes(self, overrides) {
            if nativeview_tables::usage::calc_exprs_used()
                && let Some(ct) = self.extra.as_deref().and_then(|e| e.calc_exprs.as_ref())
            {
                tx.edit_row_writer::<Layout>(node)
                    .put_resource(Layout::CALC_EXPRS.word() as usize, Some(ct));
            }
            let mut sink = TxTableSink::<Layout>::new(tx.edit_row_writer::<Layout>(node));
            scalars::lower_layout_core_scalars(self, overrides, &mut sink);
        }

        if let Some(hook) = self.extra.as_deref().and_then(|e| e.layout_ext_hook.0) {
            hook(self, None, None, tx, node, overrides, EXT_PHASE_LAYOUT);
        }
    }

    fn apply_visual_scalars(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        if scalars::has_visual_scalar_writes(self, overrides) {
            let mut sink = TxTableSink::<Visual>::new(tx.edit_row_writer::<Visual>(node));
            scalars::lower_visual_scalars(self, overrides, &mut sink);
        }
    }

    #[inline]
    fn has_visual_extras(&self) -> bool {
        self.extra.as_deref().is_some_and(|e| {
            e.box_shadows.is_some()
                || e.background_fill.is_some()
                || e.clip_path.is_some()
                || e.border_shape.is_some()
                || e.box_borders.is_some()
                || e.filter.is_some()
                || e.backdrop_filter.is_some()
                || e.mask_image.is_some()
        })
    }

    fn apply_visual_layer_initial(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.apply_visual_scalars(tx, node, overrides);
        if self.has_visual_extras() {
            self.apply_visual_extras_initial(tx, node, overrides);
        }
    }

    fn apply_visual_layer_diff(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.apply_visual_scalars(tx, node, overrides);
        if self.has_visual_extras() {
            self.apply_visual_extras_diff(prev, prev_overrides, tx, node, overrides);
        }
    }

    fn apply_typography_fields(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
        write_ff: Option<&str>,
        write_fv: Option<&FontVariations>,
    ) {
        if scalars::has_typography_core_scalar_writes(self, overrides) {
            let mut sink = TxTableSink::<Typography>::new(tx.edit_row_writer::<Typography>(node));
            scalars::lower_typography_core_scalars(self, overrides, &mut sink);
        }
        let write_fv = if nativeview_tables::usage::font_settings_used() {
            write_fv
        } else {
            None
        };
        if write_ff.is_none() && write_fv.is_none() {
            return;
        }
        if let Some(ff) = write_ff {
            let mut typo = tx.edit::<Typography>(node);
            typo = if ff.is_empty() {
                typo.font_family(None)
            } else {
                typo.font_family_with(|out| nativeview_store::TextRes::write_str(out, ff))
            };
            let _ = typo;
        }
        if nativeview_tables::usage::font_settings_used()
            && let Some(fv) = write_fv
        {
            tx.set_resource(
                node,
                Typography::FONT_VARIATIONS,
                (!fv.is_empty()).then_some(fv),
            );
        }
    }

    fn apply_typography_layer_initial(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let write_ff = (ov_extra & OVERRIDE_FONT_FAMILY == 0)
            .then_some(self.extra.as_deref().and_then(|e| e.font_family.as_deref()))
            .flatten();
        let write_fv = (ov_extra & OVERRIDE_FONT_VARIATIONS == 0)
            .then_some(self.extra.as_deref().and_then(|e| e.font_variations.as_ref()))
            .flatten();
        self.apply_typography_fields(tx, node, overrides, write_ff, write_fv);
    }

    fn apply_typography_layer_diff(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let prev_ov_extra = prev_overrides.map_or(0, |o| o.extra);
        let write_ff = (ov_extra & OVERRIDE_FONT_FAMILY == 0)
            .then_some(self.extra.as_deref().and_then(|e| e.font_family.as_ref()))
            .flatten()
            .filter(|ff| {
                (prev_ov_extra & OVERRIDE_FONT_FAMILY != 0)
                    || !prev.is_some_and(|p| {
                        p.extra.as_deref().and_then(|e| e.font_family.as_ref()) == Some(*ff)
                    })
            })
            .map(|ff| ff.as_ref());
        let write_fv = (ov_extra & OVERRIDE_FONT_VARIATIONS == 0)
            .then_some(self.extra.as_deref().and_then(|e| e.font_variations.as_ref()))
            .flatten()
            .filter(|fv| {
                (prev_ov_extra & OVERRIDE_FONT_VARIATIONS != 0)
                    || !prev.is_some_and(|p| {
                        p.extra.as_deref().and_then(|e| e.font_variations.as_ref()) == Some(*fv)
                    })
            });
        self.apply_typography_fields(tx, node, overrides, write_ff, write_fv);
    }

    /// Writes this [`TypedStyle`] directly into `node`'s `NodeStore` word tables with zero CSS
    /// string parsing.
    #[inline]
    pub fn apply_to_tx(&self, tx: &mut Transaction<'_>, node: NodeId) {
        self.apply_initial_to_tx(tx, node, None);
    }

    /// Writes this [`TypedStyle`] onto a freshly styled `node` (no prior style diffing), masking
    /// out every standalone fast-lane override in `overrides`.
    ///
    /// Static-only callers use this path so `prev` comparison and diff-clearing code stays
    /// unlinked when no reactive style exists in the binary.
    pub fn apply_initial_to_tx(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        #[cfg(feature = "origins")]
        let _style = self.shown_on(tx, node);
        self.debug_assert_lazy_hooks();
        self.apply_style_layers_initial(
            tx,
            node,
            nativeview_tables::STYLE_LAYER_ALL,
            overrides,
        );
        self.apply_tail_scalars(tx, node, overrides);
        if !self.extension.is_empty() {
            self.apply_extensions_initial(tx, node, overrides);
        }
        let Some(ref extra) = self.extra else {
            return;
        };
        if let Some(hook) = extra.layout_ext_hook.0 {
            hook(self, None, None, tx, node, overrides, EXT_PHASE_GRID);
        }
        if let Some(ref cname) = extra.container_name {
            tx.edit::<nativeview_tables::tables::Responsive>(node)
                .container_name(cname.as_ref());
        }
        if extra.anchor.is_some() {
            self.apply_anchor_initial(tx, node, overrides);
        }
        if extra.text_ext.is_some() {
            self.apply_text_ext(None, tx, node);
        }
        if let Some(hook) = extra.rules_hook.0 {
            hook(self, None, None, tx, node, overrides);
        }
    }

    /// Writes this [`TypedStyle`] into `node`, skipping heap-backed resource reallocations
    /// (`GridTracks`, `BackgroundFill`, `StateRules`, `ResponsiveRules`, `ContainerRules`) that are
    /// unchanged from `prev`, and masking out every standalone fast-lane override in `overrides`.
    ///
    /// If any override bit was cleared since `prev` was applied, call
    /// [`Self::apply_to_tx_with_prev_and_overrides`] with the previous override mask so newly
    /// unmasked resources and extensions are rewritten even when `self == prev`.
    #[inline]
    pub fn apply_to_tx_with_prev(
        &self,
        prev: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.apply_to_tx_with_prev_and_overrides(prev, None, tx, node, overrides);
    }

    /// Full diff-apply contract accepting both `prev` and `prev_overrides` so newly unmasked
    /// `GridLayout`, `StyleExtension`, and resource fields are rewritten even when `self == prev`.
    pub fn apply_to_tx_with_prev_and_overrides(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        #[cfg(feature = "origins")]
        let _style = {
            if let Some(prev) = prev {
                drop(prev.gone_from(tx, node));
            }
            self.shown_on(tx, node)
        };
        self.debug_assert_lazy_hooks();
        self.apply_style_layers_with_prev(
            prev,
            prev_overrides,
            tx,
            node,
            nativeview_tables::STYLE_LAYER_ALL,
            overrides,
        );
        self.apply_tail_scalars(tx, node, overrides);
        if !self.extension.is_empty() {
            self.apply_extensions_diff(prev, prev_overrides, tx, node, overrides);
        }
        let Some(ref extra) = self.extra else {
            return;
        };
        if let Some(hook) = extra.layout_ext_hook.0 {
            hook(
                self,
                prev,
                prev_overrides,
                tx,
                node,
                overrides,
                EXT_PHASE_GRID,
            );
        }
        if let Some(ref cname) = extra.container_name
            && !prev.is_some_and(|p| p.container_name_value() == Some(cname.as_ref()))
        {
            tx.edit::<nativeview_tables::tables::Responsive>(node)
                .container_name(cname.as_ref());
        }
        if extra.anchor.is_some() {
            self.apply_anchor_diff(prev, prev_overrides, tx, node, overrides);
        }
        if extra.text_ext.is_some() {
            self.apply_text_ext(prev, tx, node);
        }
        if let Some(hook) = extra.rules_hook.0 {
            hook(self, prev, prev_overrides, tx, node, overrides);
        }
    }
}
