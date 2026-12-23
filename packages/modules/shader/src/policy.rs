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
        PolicyConsumer {
            lang: PolicyLang::TypeScript,
            path: "packages/modules/shader/js/",
        },
    ];
    /// Maximum number of typed uniform entries permitted in one `ShaderUniforms` buffer.
    pub const MAX_SHADER_UNIFORMS: usize = 32;
    /// Maximum UTF-8 byte length of one shader uniform identifier.
    pub const MAX_UNIFORM_NAME_BYTES: usize = 64;
    /// Maximum UTF-8 byte length permitted per shading language target in one `ShaderSource`.
    pub const MAX_SHADER_SOURCE_BYTES: usize = 64 * 1024;
    /// Maximum binary byte length permitted for an aligned SPIR-V payload in one `ShaderSource`.
    pub const MAX_SHADER_SPIRV_BYTES: usize = 256 * 1024;
    /// Little-endian SPIR-V binary magic word (`0x0723_0203`).
    pub const SHADER_SPIRV_MAGIC: u32 = 0x0723_0203;
    /// Minimum SPIR-V module header length in 32-bit words (magic, version, generator, bound, schema).
    pub const SHADER_SPIRV_MIN_WORDS: usize = 5;
    /// Fixed `ShaderSource` header length in 32-bit words (content hash lo/hi, language mask,
    /// SPIR-V word count) preceding the SPIR-V words.
    pub const SHADER_SOURCE_HEADER_WORDS: usize = 4;
    /// Text shading-language slots in a `ShaderSource` string pack (SkSL, GLSL ES 3.00, WGSL, MSL,
    /// HLSL), one length word each.
    pub const SHADER_SOURCE_TEXT_TARGETS: usize = 5;
    /// Flag bit requesting continuous animation (`iTime` advances each frame when not paused).
    pub const SHADER_FLAG_ANIMATE: u32 = 1 << 0;
    /// Flag bit clipping shader output to the node's bounds and `Visual::border_radius`.
    pub const SHADER_FLAG_CLIP_TO_BOUNDS: u32 = 1 << 1;
    /// Flag bit freezing `iTime` animation while preserving the last rendered timestamp.
    pub const SHADER_FLAG_PAUSED: u32 = 1 << 2;
    /// Maximum per-axis rasterization dimension in physical pixels across host renderers.
    pub const MAX_SHADER_RASTER_DIM: u32 = 2048;
}
