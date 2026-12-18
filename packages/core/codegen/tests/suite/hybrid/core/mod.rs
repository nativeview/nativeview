//! Deep unit, validation, determinism, and real-compiler verification tests for NV's
//! Rust-first Hybrid FFI code generator (5 foreign targets + Rust via `#[nativeview_hybrid_spec]`).

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_codegen::{
    CodegenError, HybridDefaultValue, HybridEnumSpec, HybridEnumVariant, HybridEventSpec,
    HybridFieldSpec, HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridParamSpec,
    HybridPropSpec, HybridStructSpec, HybridTarget, HybridType, HybridViewSpec,
    NV_HYBRID_INTERFACE_ID_BASE, generate_hybrid_all, generate_hybrid_target,
    parse_hybrid_rust_spec,
};

/// Realistic multi-item declarative Rust spec exercising every supported feature:
/// - `#[nv_hybrid_enum]` with explicit and auto-incremented discriminants
/// - `#[nv_hybrid_struct]` for both scalar-only POD structs (including nested POD) and owned/non-POD structs
/// - `#[nv_hybrid_module(name = "Crypto")]` covering primitives, strings, byte slices,
///   `Option<T>` (POD and non-POD), `Vec<T>`, `Result<T, String>`, `Result<(), String>`,
///   nested structs, enums, and `NvValue`
/// - `#[nv_hybrid_view(name = "VideoSurface")]` covering typed `#[prop]` with defaults,
///   typed `#[event]`, and imperative `#[method]`
const REALISTIC_HYBRID_SPEC: &str = include_str!("../../../fixtures/realistic_hybrid.rs");
/// A functional fake `<jni.h>` (`JNIEnv` records thrown exceptions), so JNI glue compiles and runs.
const FAKE_JNI_H: &str = include_str!("../../../fixtures/fake_jni.h");

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_hybrid_codegen_test_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}


mod compilers;
mod cpp_vtable_e2e;
mod escaping_and_fuzz;
mod spec_and_targets;
