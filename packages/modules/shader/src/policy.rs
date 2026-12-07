//! Single-source cross-host shader validation limits, bitflags, and raster cap (`SHADER_POLICY`).
//!
//! `nv codegen abi` renders these constants into every host leaf (`C`, `Swift`, `Java`, `Dart`)
//! so all platforms enforce identical uniform counts, source limits, flag masks, and raster caps
//! (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

nativeview_abi::nv_policy! {
    /// Cross-host validation limits, flag bitmasks, and raster cap for `nv.shader`.
    pub policy SHADER_POLICY = "shader" in PolicyHome::Module("shader"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/shader/cxx/include/nv/shader/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/shader/apple/Sources/NativeViewShaderApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/shader/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/shader/dart/lib/",
        },
    ];
    /// Maximum number of typed uniform entries permitted in one `ShaderUniforms` buffer.
    pub const MAX_SHADER_UNIFORMS: usize = 32;
    /// Maximum UTF-8 byte length of one shader uniform identifier.
    pub const MAX_UNIFORM_NAME_BYTES: usize = 64;
    /// Maximum UTF-8 byte length permitted per shading language target in one `ShaderSource`.
    pub const MAX_SHADER_SOURCE_BYTES: usize = 64 * 1024;
    /// Flag bit requesting continuous animation (`iTime` advances each frame when not paused).
    pub const SHADER_FLAG_ANIMATE: u32 = 1 << 0;
    /// Flag bit clipping shader output to the node's bounds and `Visual::border_radius`.
    pub const SHADER_FLAG_CLIP_TO_BOUNDS: u32 = 1 << 1;
    /// Flag bit freezing `iTime` animation while preserving the last rendered timestamp.
    pub const SHADER_FLAG_PAUSED: u32 = 1 << 2;
    /// Maximum per-axis rasterization dimension in physical pixels across host renderers.
    pub const MAX_SHADER_RASTER_DIM: u32 = 2048;
}
