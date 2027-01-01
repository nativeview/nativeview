//! Consolidated integration test suite for `nativeview-backend-skia`.
//!
//! `paragraph_hover_zero_alloc.rs` (process-wide `measure_process_allocs`) and
//! `emoji_mmap_rss.rs` (process-wide `ps -o rss=` measurement) remain standalone
//! so parallel test threads in the same process cannot perturb their readings.

nativeview_test_support::install_counting_allocator!();

mod golden_support;

mod e2e;
mod editorial_typography;
mod extensibility_3p_e2e;
mod focus_recovery;
mod gpu_context_loss;
mod ime_preedit_growth;
mod interaction_overlay_scroll;
mod multi_run_paragraph;
mod pixels;
mod s7_borders_corners;
mod top_layer_focus_rehoist;
mod unicode_shaping_emoji;
mod words_in_place;
mod zero_alloc;
