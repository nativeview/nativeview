//! Consolidated integration test binary for `nativeview-accessibility`.
//!
//! `tests/a11y_zero_alloc.rs` stays standalone because it calls `measure_process_allocs`.

mod inline_a11y;
mod label_a11y;
mod overlay_a11y;
mod top_layer_consumers;
mod truncation_a11y;
