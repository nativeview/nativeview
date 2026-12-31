//! [`PendingRule`], `From<RowPatch>` conversions, and same-predicate coalescing for
//! [`PendingStylePatch`].

use std::sync::Arc;

use nativeview_store::RowPatch;
use nativeview_tables::rules::RulePredicate;
use nativeview_tables::shape::{BoxShape, DimCoord};
use nativeview_tables::tables::{Typography, Visual};
use nativeview_tables::StylePatchExt;

use crate::filter::FilterRule;

use super::PendingStylePatch;

impl From<RowPatch> for PendingStylePatch {
    #[inline]
    fn from(patch: RowPatch) -> Self {
        Self::from_patch(patch)
    }
}

impl StylePatchExt for PendingStylePatch {
    #[inline(always)]
    fn row_patch(&self) -> &RowPatch {
        &self.patch
    }

    #[inline(always)]
    fn row_patch_mut(&mut self) -> &mut RowPatch {
        &mut self.patch
    }
}

fn merge_filter_rule(dst: &mut Option<Box<FilterRule>>, src: &Option<Box<FilterRule>>) {
    let Some(s) = src else {
        return;
    };
    if !s.relative {
        *dst = Some(s.clone());
        return;
    }
    match dst {
        Some(d) => {
            for f in s.list.as_slice() {
                d.list.upsert(*f);
            }
        }
        None => *dst = Some(s.clone()),
    }
}

impl PendingStylePatch {
    /// Merges every property and staged resource from `other` on top of `self` (last-writer-wins
    /// per property while preserving non-overlapping properties from `self`).
    pub fn merge_from(&mut self, other: &Self, is_rtl: bool) {
        let other_sets_bg = other.patch.get_prop(Visual::BACKGROUND).is_some()
            || other.patch.get_semantic_color(Visual::BACKGROUND).is_some();
        let other_sets_border_color = other.patch.get_prop(Visual::BORDER_COLOR).is_some()
            || other.patch.get_semantic_color(Visual::BORDER_COLOR).is_some();
        let other_sets_border_width = other.patch.get_prop(Visual::BORDER_WIDTH).is_some();
        let other_sets_border_style = other.patch.get_prop(Visual::BORDER_STYLE).is_some();
        let other_sets_text_color = other.patch.get_prop(Typography::COLOR).is_some()
            || other.patch.get_semantic_color(Typography::COLOR).is_some();
        let other_radius = other.patch.get_prop(Visual::BORDER_RADIUS);
        let other_curve = other.patch.get_prop(Visual::CORNER_CURVE);
        let other_concentric = other.patch.get_prop(Visual::CORNER_RADIUS_MODE)
            == Some(nativeview_tables::tables::CornerRadiusMode::Concentric);

        self.patch.merge(&other.patch);

        if let Some(ref v) = other.background_fill {
            self.background_fill = Some(v.clone());
        } else if other_sets_bg {
            self.background_fill = None;
        }
        if let Some(ref v) = other.clip_path {
            self.clip_path = Some(v.clone());
        }
        if let Some(ref v) = other.border_shape {
            self.border_shape = Some(v.clone());
            self.shape_edits.clear();
        } else if other_concentric {
            self.border_shape = None;
            self.shape_edits.clear();
        } else {
            if let Some(BoxShape::Rect { ref mut corners }) = self.border_shape
                && (other_radius.is_some() || other_curve.is_some())
            {
                for c in corners.iter_mut() {
                    if let Some(r) = other_radius {
                        c.radius = DimCoord::px(r);
                    }
                    if let Some(cv) = other_curve {
                        c.kind = crate::paint::corner_kind_for_curve(cv);
                    }
                }
            }
            for &edit in &other.shape_edits {
                match self.border_shape.take() {
                    Some(s) if !s.is_none() => self.border_shape = Some(edit.apply(s)),
                    other_s => {
                        self.border_shape = other_s;
                        self.shape_edits.push(edit);
                    }
                }
            }
        }
        if let Some(ref mut bb) = self.box_borders {
            if other_sets_border_color {
                bb.clear_side_colors();
            }
            if other_sets_border_width {
                bb.clear_side_widths();
            }
            if other_sets_border_style {
                bb.clear_side_styles();
            }
        }
        if let Some(ob) = other.box_borders {
            self.box_borders = Some(match self.box_borders {
                Some(mut prev) => {
                    prev.merge_from(&ob, is_rtl);
                    prev
                }
                None => ob,
            });
        }
        if let Some(other_se) = other.stripe_edit {
            match &mut self.stripe_edit {
                Some(dst_se) => dst_se.merge_from(other_se),
                None => {
                    let mut merged = self.box_borders.and_then(|b| b.stripe).map_or(
                        crate::builders::stripe::StripeEdit {
                            side_width: None,
                            color: None,
                            clear: false,
                        },
                        crate::builders::stripe::StripeEdit::from_stripe,
                    );
                    merged.merge_from(other_se);
                    self.stripe_edit = Some(merged);
                }
            }
        } else if let Some(ob) = other.box_borders
            && let Some(s) = ob.stripe
        {
            self.stripe_edit = Some(crate::builders::stripe::StripeEdit::from_stripe(s));
        }
        if let Some(ref v) = other.font_variations {
            self.font_variations = Some(v.clone());
        }
        if let Some(ref v) = other.font_features {
            self.font_features = Some(v.clone());
        }
        if other.grid_cols_subgrid {
            self.grid_cols_subgrid = true;
            self.grid_template_columns = None;
        } else if let Some(ref v) = other.grid_template_columns {
            self.grid_cols_subgrid = false;
            self.grid_template_columns = Some(Arc::clone(v));
        }
        if other.grid_rows_subgrid {
            self.grid_rows_subgrid = true;
            self.grid_template_rows = None;
        } else if let Some(ref v) = other.grid_template_rows {
            self.grid_rows_subgrid = false;
            self.grid_template_rows = Some(Arc::clone(v));
        }
        if let Some(ref v) = other.grid_auto_columns {
            self.grid_auto_columns = Some(Arc::clone(v));
        }
        if let Some(ref v) = other.grid_auto_rows {
            self.grid_auto_rows = Some(Arc::clone(v));
        }
        if let Some(ref v) = other.calc_exprs {
            self.calc_exprs = Some(match self.calc_exprs.as_ref() {
                Some(existing) => existing.merged_with(v),
                None => v.clone(),
            });
        }
        if let Some(ref v) = other.box_shadows {
            self.box_shadows = Some(Arc::clone(v));
        }
        if let Some(ref v) = other.font_family {
            self.font_family = Some(v.clone());
        }
        if let Some(ref v) = other.list_marker {
            self.list_marker = Some(v.clone());
        }
        if let Some(ref v) = other.text_overflow_token {
            self.text_overflow_token = Some(v.clone());
        }
        merge_filter_rule(&mut self.filter, &other.filter);
        merge_filter_rule(&mut self.backdrop_filter, &other.backdrop_filter);
        if let Some(ref v) = other.mask_image {
            self.mask_image = Some(v.clone());
        }
        let mut channels = 0u8;
        if other_sets_bg {
            channels |= crate::ext::STYLE_COLOR_BG;
        }
        if other_sets_text_color {
            channels |= crate::ext::STYLE_COLOR_TEXT;
        }
        if other_sets_border_color {
            channels |= crate::ext::STYLE_COLOR_BORDER;
        }
        self.extensions.merge_from(&other.extensions, channels);
    }
}

/// Pushes `incoming` into `rules`, coalescing into any existing rule with the exact same
/// [`RulePredicate`] (last-writer-wins per property) and placing the coalesced rule at the end so
/// declaration-order ties with other predicates stay last-writer-wins.
pub(crate) fn push_coalesced_rule(
    rules: &mut Vec<PendingRule>,
    incoming: PendingRule,
    is_rtl: bool,
) {
    if let Some(pos) = rules.iter().position(|r| r.predicate == incoming.predicate) {
        if pos + 1 == rules.len() {
            rules[pos].patch.merge_from(&incoming.patch, is_rtl);
        } else {
            let mut existing = rules.remove(pos);
            existing.patch.merge_from(&incoming.patch, is_rtl);
            rules.push(existing);
        }
    } else {
        rules.push(incoming);
    }
}

/// Unified staged `(RulePredicate, PendingStylePatch)` rule attached to [`crate::TypedStyle`].
#[derive(Debug, Clone, PartialEq)]
pub struct PendingRule {
    /// Composable predicate (`@media`, `0..=4 @container`, pseudo-state, group, peer, `data-*`,
    /// `:has()`, structural).
    pub predicate: RulePredicate,
    /// Style patch applied while `predicate` matches.
    pub patch: PendingStylePatch,
}

impl PendingRule {
    /// Creates a new staged rule pairing `predicate` with `patch`.
    #[inline]
    pub const fn new(predicate: RulePredicate, patch: PendingStylePatch) -> Self {
        Self { predicate, patch }
    }
}
