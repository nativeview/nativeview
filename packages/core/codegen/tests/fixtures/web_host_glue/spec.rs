//! Fixture spec for `hybrid_web_host_glue`: the shapes the review hardened (bytes the host keeps,
//! surface-scoped events, `f32`, strictly validated returns, a throwing factory, `#[batchable]`).

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "glue_fixture")]
pub mod spec {
    /// Rust-built configuration handed to the probe host (`web_config`).
    #[nv_hybrid_struct]
    pub struct ProbeConfig {
        pub name: String,
        pub scale: u32,
    }

    #[nv_hybrid_module(name = "Probe", binding = "direct", impl = "host", surface_scoped = true, web_config = "ProbeConfig")]
    pub trait ProbeSpec {
        fn keep_bytes(&self, data: &[u8]) -> Result<(), NvModStatus>;
        fn kept_sum(&self) -> Result<u32, NvModStatus>;
        fn volume(&self, v: f32) -> Result<f32, NvModStatus>;
        fn count(&self) -> Result<u8, NvModStatus>;
        fn label(&self) -> Result<String, NvModStatus>;
        fn maybe(&self) -> Result<Option<u32>, NvModStatus>;
        fn flag(&self) -> Result<bool, NvModStatus>;
        fn config_scale(&self) -> Result<u32, NvModStatus>;
        #[event]
        fn changed(&self, level: u32);
    }

    #[nv_hybrid_module(name = "Faulty", binding = "direct", impl = "host")]
    pub trait FaultySpec {
        fn ping(&self) -> Result<bool, NvModStatus>;
    }

    #[nv_hybrid_module(name = "Batcher", binding = "direct", impl = "host")]
    pub trait BatcherSpec {
        #[batchable]
        fn add(&self, v: u32) -> Result<(), NvModStatus>;
        fn total(&self) -> Result<u32, NvModStatus>;
    }
}
pub use spec::*;
