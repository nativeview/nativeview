//! Re-exports of renderer-neutral UAX #29 editing and key classification helpers from
//! [`nativeview_text_input::editing`].

pub use nativeview_text_input::editing::ops::{
    clamp_to_max_length, classify_edit_key, delete_backward, delete_forward, insert_text_at,
    is_printable_text, sanitize_pasted_multiline, sanitize_pasted_single_line, CaretStep, DeleteStep,
    FocusedKeyAction,
};
