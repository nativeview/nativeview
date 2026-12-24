//! Shared text-input geometry re-exports.

pub use nativeview_text_input::editing::field::FieldText;
pub use nativeview_text_input::editing::geometry::{
    compute_text_input_inner_rect, is_multiline_node, is_read_only_node, is_secure_node,
    is_text_input_node, max_length_of, raw_text_input_value, resolved_font_family,
    resolved_font_size, resolved_typography, sanitize_scale, snap_caret_rect, CARET_WIDTH,
    DEFAULT_TEXT_INPUT_FONT_SIZE,
};
