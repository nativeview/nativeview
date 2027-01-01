//! Consolidated integration test binary for `nativeview-http-hyper`.
#![cfg(test)]

nativeview_test_support::install_counting_allocator!();

#[cfg(all(feature = "server", feature = "client"))]
mod axum_adapter;
#[cfg(feature = "server")]
mod early_answer;
#[cfg(all(feature = "server", feature = "client"))]
mod get_query;
#[cfg(all(feature = "server", feature = "client"))]
mod h2c_multiplex;
#[cfg(all(feature = "server", feature = "client"))]
mod panic_and_tls;
#[cfg(feature = "server")]
mod peer_address;
#[cfg(feature = "server")]
mod streaming_body;
