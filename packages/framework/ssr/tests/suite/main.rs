//! Consolidated integration test binary for `nativeview-ssr`.

nativeview_test_support::install_counting_allocator!();

#[cfg(feature = "hyper")]
mod support;

mod alloc_guard;
#[cfg(feature = "hyper")]
mod assets;
mod serialization;
#[cfg(feature = "hyper")]
mod pool;
#[cfg(feature = "hyper")]
mod query_stream_race;
#[cfg(feature = "hyper")]
mod reactive;
#[cfg(feature = "hyper")]
mod reactive_ssr_regression;
#[cfg(feature = "wasip2")]
mod wasip2;
mod host_environment;
