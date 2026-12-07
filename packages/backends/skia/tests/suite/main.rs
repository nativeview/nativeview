//! Consolidated integration test suite for `nativeview-backend-skia`.
//!
//! `paragraph_hover_zero_alloc.rs` (process-wide `measure_process_allocs`) and
//! `emoji_mmap_rss.rs` (process-wide `ps -o rss=` measurement) remain standalone
//! so parallel test threads in the same process cannot perturb their readings.

nativeview_test_support::install_counting_allocator!();

mod golden_support;

mod border_pixels;
mod cache_zero_alloc;
mod clip_squircle_fading_pixels;
mod compositor_zero_alloc;
mod drag_drop_alloc_guard;
mod e2e;
mod editorial_typography;
mod extensibility_3p_e2e;
mod focus_recovery;
mod golden_files;
mod golden_gpu_parity;
mod gpu_context_loss;
mod interaction_overlay_scroll;
mod multi_run_paragraph;
mod outline_pixels;
mod scroll_chain_zero_alloc;
mod scrollbar_thumbs;
mod slot_dispatch_zero_alloc;
mod stacking_parity;
mod top_layer_focus_rehoist;
mod unicode_shaping_emoji;
