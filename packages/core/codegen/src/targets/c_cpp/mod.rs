//! C11 / C++20 / Objective-C++ target emitters: Hybrid FFI, the React Native TurboModule host
//! interface (`import_rn`), and the React Native iOS / Windows component exports.

/// React Native iOS Objective-C++ and Windows RNW component export emitters.
pub mod export;
pub mod hybrid;
pub mod import_rn;

pub use export::ios as export_rn_ios;
pub use export::windows as export_rn_windows;

pub use hybrid::{generate_hybrid_cpp, generate_hybrid_cpp_with_api};
