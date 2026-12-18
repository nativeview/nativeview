//! Real `rustc` builds of `#[nativeview_hybrid_spec]` crates and drivers against this workspace's
//! `nativeview_abi` rlib and `nativeview_hybrid_macros` proc-macro dylib.

use std::ops::Deref;

use super::workspace_root;

// Anchor the proc-macro crate in this test binary so Cargo always compiles its dylib into the
// active profile before `Rustc::locate()` searches for it.
#[allow(unused_imports)]
use nativeview_hybrid_macros::nativeview_hybrid_spec as _;

/// Thin codegen-test facade over [`nativeview_test_support::rustc::Rustc`].
pub struct Rustc(nativeview_test_support::rustc::Rustc);

impl Rustc {
    /// Locates `libnativeview_abi-*.rlib`, dependency dirs, and `nativeview_hybrid_macros` for the
    /// running test profile.
    pub fn locate() -> Self {
        std::hint::black_box(nativeview_abi::NvValue::null());
        Self(nativeview_test_support::rustc::Rustc::locate())
    }

    /// Ensures `nativeview-abi` and `nativeview-test-support` are built for `wasm32-unknown-unknown`
    /// and returns a configured [`Rustc`] with the host `nativeview_hybrid_macros` dylib.
    #[allow(dead_code)]
    pub fn locate_wasm32() -> Option<Self> {
        nativeview_test_support::rustc::Rustc::locate_wasm32(&workspace_root()).map(Self)
    }

    /// [`Self::locate_wasm32`] with an optimized (`--release`) `nativeview-abi`, for benchmarks.
    #[allow(dead_code)]
    pub fn locate_wasm32_release() -> Option<Self> {
        nativeview_test_support::rustc::Rustc::locate_wasm32_release(&workspace_root()).map(Self)
    }
}

impl Deref for Rustc {
    type Target = nativeview_test_support::rustc::Rustc;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
