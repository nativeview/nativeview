//! Declarative Hybrid FFI specification for headless `nativeview-gestures`.
//!
//! Stateful pointer arbiter and gesture recognizer arena with EXT-4 RAII arena handles and
//! EXT-5 tagged unions for composable gesture trees (`GestureSpecNode`), typed recognition
//! outcomes (`GestureOutcome`), and frame-clock deadlines (`FrameDemand`), shared across Rust,
//! C++20, Swift 6, Kotlin, Dart, and TypeScript via a single Rust implementation.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "gestures")]
pub mod ffi {
    include!("schema/types.rs");
    include!("schema/service.rs");
}

pub use ffi::*;
