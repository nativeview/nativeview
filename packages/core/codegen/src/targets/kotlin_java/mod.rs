//! Kotlin & Java target emitters (Jetpack Compose export, Android RN Fabric ViewManager export,
//! and Kotlin/JNI Hybrid FFI).

pub mod compose;
pub mod export_rn_android;
pub(crate) mod bin_codec;
pub mod kotlin_hybrid;
mod rn_bridge;

pub use compose::generate_export_compose;
pub use kotlin_hybrid::{generate_hybrid_kotlin, generate_hybrid_kotlin_with_api};
