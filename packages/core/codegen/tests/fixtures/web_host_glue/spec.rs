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

    #[nv_hybrid_tagged_enum]
    pub enum ProbeInput {
        Clear,
        Value(u8),
        Range(i32, i32),
        Named { config_name: String, enabled: bool },
    }

    #[nv_hybrid_module(name = "Probe", binding = "direct", impl = "host", surface_scoped = true, web_config = "ProbeConfig", contract = "crate::ProbeRules")]
    pub trait ProbeSpec {
        fn submit(&self, input: ProbeInput) -> Result<(), NvModStatus>;
        fn keep_bytes(&self, data: &[u8]) -> Result<(), NvModStatus>;
        fn kept_sum(&self) -> Result<u32, NvModStatus>;
        fn volume(&self, v: f32) -> Result<f32, NvModStatus>;
        fn count(&self) -> Result<u8, NvModStatus>;
        fn label(&self) -> Result<String, NvModStatus>;
        fn maybe(&self) -> Result<Option<u32>, NvModStatus>;
        fn flag(&self) -> Result<bool, NvModStatus>;
        fn config_scale(&self) -> Result<u32, NvModStatus>;
        fn echo_mix(&self, cfg: ProbeConfig, list: Vec<u32>, opt: Option<u64>, big: u64) -> Result<String, NvModStatus>;
        fn reinstall_inside(&self) -> Result<i32, NvModStatus>;
        async fn slow(&self, settle: bool) -> Result<ProbeConfig, NvModStatus>;
        #[event]
        fn changed(&self, level: u32);
    }

    /// Its factory calls back into Rust to install again (must be refused, not recurse).
    #[nv_hybrid_module(name = "Nested", binding = "direct", impl = "host")]
    pub trait NestedSpec {
        fn ping(&self) -> Result<bool, NvModStatus>;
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

/// Transforming contract: clamps the volume before any backend sees it.
pub struct ProbeRules;
impl ProbeContract for ProbeRules {
    fn volume(_surface: nativeview_abi::SurfaceToken, v: f32, mut next: impl FnMut(f32) -> Result<f32, nativeview_abi::NvModStatus>) -> Result<f32, nativeview_abi::NvModStatus> {
        next(v.clamp(0.0, 1.0))
    }
}
