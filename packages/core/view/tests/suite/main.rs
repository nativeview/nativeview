//! Consolidated integration test suite for `nativeview-view`.

nativeview_test_support::install_counting_allocator!();

mod api;
mod control_flow;
mod effect_batching;
mod events_and_surface;
mod for_lis_zero_alloc;
mod frame_loop;
mod lazy_split;
mod pointer_owner;
mod retain;
mod review_fixes_api;
mod review_fixes_reactive;
mod review_fixes_surface;
mod safe_area;
mod scroll_around;
mod semantic_tokens;
mod styling;
mod styling_regressions;
mod zero_alloc;
