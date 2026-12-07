//! Staged style patches and pending conditional rules (`@media`, `@container`, pseudo-state)
//! attached to [`crate::TypedStyle`].

use std::sync::Arc;

use nativeview_store::RowPatch;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::layout_ext::GridTrack;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};
use nativeview_tables::StylePatchExt;

/// Staged style patch for [`crate::TypedStyle`] responsive, container, and interaction-state rules.
///
/// Wraps a table-generic [`RowPatch`] (forwarding every [`StylePatchExt`] fluent builder directly)
/// plus optional uninterned child resources (`BackgroundFill`, `GridTrack` lists) that are interned
/// via [`nativeview_store::TempResources`] during [`crate::TypedStyle::apply_to_tx`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PendingStylePatch {
    pub patch: RowPatch,
    pub background_fill: Option<BackgroundFill>,
    pub grid_template_columns: Option<Arc<[GridTrack]>>,
    pub grid_template_rows: Option<Arc<[GridTrack]>>,
}

impl PendingStylePatch {
    #[inline]
    pub const fn new() -> Self {
        Self {
            patch: RowPatch::new(),
            background_fill: None,
            grid_template_columns: None,
            grid_template_rows: None,
        }
    }

    #[inline]
    pub fn has_pending_resources(&self) -> bool {
        self.background_fill.is_some()
            || self.grid_template_columns.is_some()
            || self.grid_template_rows.is_some()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.patch.is_empty() && !self.has_pending_resources()
    }

    #[inline]
    pub fn background_fill(mut self, fill: BackgroundFill) -> Self {
        self.background_fill = Some(fill);
        self
    }

    #[inline]
    pub fn linear_gradient(
        mut self,
        angle_deg: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        self.background_fill = Some(BackgroundFill::Linear(LinearGradient::new(
            angle_deg, stops,
        )));
        self
    }

    #[inline]
    pub fn radial_gradient(
        mut self,
        center_x: f32,
        center_y: f32,
        radius: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        self.background_fill = Some(BackgroundFill::Radial(RadialGradient::new(
            center_x, center_y, radius, stops,
        )));
        self
    }

    #[inline]
    pub fn grid_cols(mut self, tracks: impl Into<Vec<GridTrack>>) -> Self {
        self.grid_template_columns = Some(Arc::from(tracks.into()));
        self
    }

    #[inline]
    pub fn grid_rows(mut self, tracks: impl Into<Vec<GridTrack>>) -> Self {
        self.grid_template_rows = Some(Arc::from(tracks.into()));
        self
    }
}

impl From<RowPatch> for PendingStylePatch {
    #[inline]
    fn from(patch: RowPatch) -> Self {
        Self {
            patch,
            background_fill: None,
            grid_template_columns: None,
            grid_template_rows: None,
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

/// Staged `(MediaQuery, PendingStylePatch)` rule attached to [`crate::TypedStyle`].
#[derive(Debug, Clone, PartialEq)]
pub struct PendingResponsiveRule {
    pub query: MediaQuery,
    pub patch: PendingStylePatch,
}

/// Staged `(optional name, ContainerQuery, PendingStylePatch)` `@container` rule attached to
/// [`crate::TypedStyle`].
#[derive(Debug, Clone, PartialEq)]
pub struct PendingContainerRule {
    pub name: Option<std::sync::Arc<str>>,
    pub query: ContainerQuery,
    pub patch: PendingStylePatch,
}

/// Staged `(InteractionState, PendingStylePatch)` rule attached to [`crate::TypedStyle`].
#[derive(Debug, Clone, PartialEq)]
pub struct PendingStateRule {
    pub state: InteractionState,
    pub patch: PendingStylePatch,
}
