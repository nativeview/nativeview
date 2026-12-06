//! Hybrid TypeScript/WASM call-cost benchmark spec: every crossing shape a generated binding
//! carries (scalar, fallible scalar, string / bytes in and out, `Option`, POD struct) from JS into
//! `impl = "rust"` wasm exports.

#[nativeview_hybrid_spec(namespace = "hybrid_bench")]
pub mod ffi {
    /// 12-byte POD crossing the struct paths.
    #[nv_hybrid_struct]
    #[repr(C)]
    pub struct BenchPod {
        pub a: u32,
        pub b: f32,
        pub c: u32,
    }

    /// Rust-implemented module called from JS through `BenchRustDirectWasmClient`.
    #[nv_hybrid_module(name = "BenchRust", binding = "direct", impl = "rust", stateless = true)]
    pub trait BenchRustSpec {
        fn is_ready() -> bool;
        fn has_text() -> Result<bool, NvModStatus>;
        fn add_i32(a: i32, b: i32) -> i32;
        fn str_in(s: &str) -> u32;
        fn set_str_out(s: &str);
        fn str_out() -> String;
        fn bytes_in(b: &[u8]) -> u32;
        fn set_bytes_out(b: &[u8]);
        fn bytes_out() -> Vec<u8>;
        fn opt_str_in(s: Option<String>) -> u32;
        fn opt_str_none() -> Option<String>;
        fn echo_pod(p: BenchPod) -> BenchPod;
    }
}
pub use ffi::*;
