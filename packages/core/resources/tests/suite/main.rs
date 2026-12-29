//! Consolidated integration test suite for `nativeview-resources`.

nativeview_test_support::install_counting_allocator!();

mod asset_source;
mod cpu_decode;
mod external_frame;
mod external_frame_source;
mod file_source;
mod font_source;
mod memory_pressure;
mod pipeline;
mod word_pack;
