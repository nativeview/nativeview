//! Consolidated integration test binary for `nativeview-query-view`.

#![cfg(not(target_arch = "wasm32"))]

nativeview_test_support::install_counting_allocator!();

mod common;

mod action;
mod clear_and_dependent;
mod dependent_edge;
mod entities;
mod form_and_lifecycle;
mod hardening;
mod infinite;
mod optimistic;
mod optimistic_order;
mod outbox_and_realtime;
mod poll_and_off_frame;
mod prefetch;
mod remote_clear;
mod suspense;
mod zero_alloc;
