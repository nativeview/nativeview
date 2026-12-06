//! Hybrid TypeScript/WASM call-cost benchmark spec: every crossing shape a generated binding
//! carries (scalar, fallible scalar, string / bytes in and out, `Option`, POD struct) in both
//! directions (`impl = "rust"`: JS calls Rust wasm exports; `impl = "host"`: JS implements the
//! host behind the wire dispatcher).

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

    /// Host-implemented module: `BenchSvcWireClient` -> transport -> `createBenchSvcHostWireDispatcher`.
    #[nv_hybrid_module(name = "BenchSvc", binding = "direct", impl = "host")]
    pub trait BenchSvcSpec {
        fn has_text(&self) -> Result<bool, NvModStatus>;
        fn add_i32(&self, a: i32, b: i32) -> Result<i32, NvModStatus>;
        fn str_in(&self, s: &str) -> Result<u32, NvModStatus>;
        fn str_out(&self) -> Result<String, NvModStatus>;
        fn bytes_in(&self, b: &[u8]) -> Result<u32, NvModStatus>;
        fn bytes_out(&self) -> Result<Vec<u8>, NvModStatus>;
        fn opt_str_none(&self) -> Result<Option<String>, NvModStatus>;
        fn echo_pod(&self, p: BenchPod) -> Result<BenchPod, NvModStatus>;
    }
}
pub use ffi::*;
