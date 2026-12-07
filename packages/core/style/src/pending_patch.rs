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
    /// Underlying binary [`RowPatch`] targeting scalar word-table fields.
    pub patch: RowPatch,
    /// Optional uninterned background fill (linear/radial gradient) interned on apply.
    pub background_fill: Option<BackgroundFill>,
    /// Optional uninterned CSS Grid column tracks interned on apply.
    pub grid_template_columns: Option<Arc<[GridTrack]>>,
    /// Optional uninterned CSS Grid row tracks interned on apply.
    pub grid_template_rows: Option<Arc<[GridTrack]>>,
}

impl PendingStylePatch {
    /// Creates an empty [`PendingStylePatch`].
    #[inline]
    pub const fn new() -> Self {
        Self {
            patch: RowPatch::new(),
            background_fill: None,
            grid_template_columns: None,
            grid_template_rows: None,
        }
    }

    /// Returns `true` if any uninterned fill or grid track resources are staged.
    #[inline]
    pub fn has_pending_resources(&self) -> bool {
        self.background_fill.is_some()
            || self.grid_template_columns.is_some()
            || self.grid_template_rows.is_some()
    }

    /// Returns `true` if neither the row patch nor staged resources have any changes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.patch.is_empty() && !self.has_pending_resources()
    }

    /// Stages a [`BackgroundFill`] override on this patch.
    #[inline]
    pub fn background_fill(mut self, fill: BackgroundFill) -> Self {
        self.background_fill = Some(fill);
        self
    }

    /// Stages a linear gradient [`BackgroundFill`] override at `angle_deg`.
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

    /// Stages a radial gradient [`BackgroundFill`] override.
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

    /// Stages CSS Grid column track definitions.
    #[inline]
    pub fn grid_cols(mut self, tracks: impl Into<Vec<GridTrack>>) -> Self {
        self.grid_template_columns = Some(Arc::from(tracks.into()));
        self
    }

    /// Stages CSS Grid row track definitions.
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
    /// Viewport/environment media query triggering this rule.
    pub query: MediaQuery,
    /// Style patch applied while `query` matches.
    pub patch: PendingStylePatch,
}

/// Staged `(optional name, ContainerQuery, PendingStylePatch)` `@container` rule attached to
/// [`crate::TypedStyle`].
#[derive(Debug, Clone, PartialEq)]
pub struct PendingContainerRule {
    /// Optional ancestor `container-name` filter (`None` matches the nearest container).
    pub name: Option<std::sync::Arc<str>>,
    /// Size query evaluated against the matching ancestor query container.
    pub query: ContainerQuery,
    /// Style patch applied while `query` matches.
    pub patch: PendingStylePatch,
}

/// Staged `(InteractionState, PendingStylePatch)` rule attached to [`crate::TypedStyle`].
#[derive(Debug, Clone, PartialEq)]
pub struct PendingStateRule {
    /// Interaction pseudo-state bitmask (e.g. `HOVER`, `ACTIVE`, `FOCUS_VISIBLE`).
    pub state: InteractionState,
    /// Style patch applied while `state` is active.
    pub patch: PendingStylePatch,
}
