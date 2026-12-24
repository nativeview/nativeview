//! Consolidated integration test binary for `nativeview-sync-server`.

nativeview_test_support::install_counting_allocator!();

mod join_refusal;
mod people;
mod broker;
mod broker_e2e;
mod dsd_stream_boundary_registration;
mod review_regressions;
mod three_tier_e2e;
mod view_host;
mod view_http_live;
mod zero_alloc;
