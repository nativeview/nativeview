//! [`PendingRule`] and `From<RowPatch>` conversions for [`PendingStylePatch`].

use nativeview_store::RowPatch;
use nativeview_tables::rules::RulePredicate;
use nativeview_tables::StylePatchExt;

use super::PendingStylePatch;

impl From<RowPatch> for PendingStylePatch {
    #[inline]
    fn from(patch: RowPatch) -> Self {
        Self {
            patch,
            background_fill: None,
            clip_path: None,
            border_shape: None,
            box_borders: None,
            shape_edits: Vec::new(),
            font_variations: None,
            font_features: None,
            grid_template_columns: None,
            grid_template_rows: None,
            grid_cols_subgrid: false,
            grid_rows_subgrid: false,
            grid_auto_columns: None,
            grid_auto_rows: None,
            calc_exprs: None,
            box_shadows: None,
            font_family: None,
            list_marker: None,
            text_overflow_token: None,
            filter: None,
            backdrop_filter: None,
            mask_image: None,
            extensions: crate::ext::StyleExtensions::Empty,
        }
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
