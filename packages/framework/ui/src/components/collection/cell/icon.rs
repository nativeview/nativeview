//! One icon for each kind of field.

use nativeview_collection_view::prelude::{Field, FieldType};

use crate::components::primitives::icon::IconSource;

/// The icon that says what a field holds.
pub(crate) fn icon(field: &Field) -> IconSource {
    let paths: &[&str] = match field.kind {
        FieldType::Text => &["M3 4.5h10M3 8h7M3 11.5h9"],
        FieldType::Number | FieldType::Integer => &["M6.4 3L5.2 13M10.8 3L9.6 13M3 6.2h10.4M2.6 9.8H13"],
        FieldType::Checkbox => &[
            "M5 2.8h6A2.2 2.2 0 0 1 13.2 5v6a2.2 2.2 0 0 1-2.2 2.2H5A2.2 2.2 0 0 1 2.8 11V5A2.2 2.2 0 0 1 5 2.8z",
            "M5.6 8.2l1.8 1.8 3-3.6",
        ],
        FieldType::Date => &[
            "M4.6 3.6h6.8a1.8 1.8 0 0 1 1.8 1.8v6a1.8 1.8 0 0 1-1.8 1.8H4.6a1.8 1.8 0 0 1-1.8-1.8v-6a1.8 1.8 0 0 1 1.8-1.8z",
            "M2.8 6.8h10.4M5.6 2.4v2.2M10.4 2.4v2.2",
        ],
        FieldType::DateTime => &["M8 2.5a5.5 5.5 0 1 1 0 11a5.5 5.5 0 1 1 0-11z", "M8 5v3l2 1.4"],
        FieldType::Choice { many: false, .. } => {
            &["M8 2.5a5.5 5.5 0 1 1 0 11a5.5 5.5 0 1 1 0-11z", "M6 7.2l2 2 2-2"]
        }
        FieldType::Choice { many: true, .. } => &["M8.6 2.8H13v4.4l-5.8 5.9-4.4-4.4z", "M10.6 5.2h.01"],
        // The two links of a chain.
        FieldType::Reference { .. } => &[
            "M7 5.2l1.5-1.5a2.7 2.7 0 0 1 3.8 3.8L10.8 9",
            "M9 10.8l-1.5 1.5a2.7 2.7 0 0 1-3.8-3.8L5.2 7",
            "M6.4 9.6l3.2-3.2",
        ],
        FieldType::Rank => &["M5 3.4v9.2M5 12.6l-2-2M5 12.6l2-2M11 12.6V3.4M11 3.4l-2 2M11 3.4l2 2"],
    };
    IconSource::from_stroked_paths(16.0, 16.0, 1.4, paths)
}
