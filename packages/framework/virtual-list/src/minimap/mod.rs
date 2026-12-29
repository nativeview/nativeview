//! Pure sans-IO scroll minimap rail geometry, marker coalescing, and variable-height monotonic
//! scrub math for virtualized documents, feeds, and threads.

mod geometry;
mod types;

pub use geometry::{
    ScrubDragState, ScrubStartOutcome, coalesce_markers, compute_thumb_geometry,
    keyboard_step_offset, local_pointer_pos, markers_from_find_matches,
    nearest_marker_at_or_before, sanitize_fraction,
};
pub use types::{
    DEFAULT_MAX_MINIMAP_MARKERS, DEFAULT_MIN_MARKER_PX, DEFAULT_MIN_THUMB_PX,
    DEFAULT_RAIL_THICKNESS_PX, MinimapAriaState, MinimapConfig, MinimapMarker, MinimapMarkerKind,
    MinimapPlacement, MinimapPosition, MinimapPreview, MinimapThumbGeometry,
    ResolvedMinimapMarker,
};
