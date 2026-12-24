//! Standalone interactive shader effects showcase built on `nativeview-view` and
//! `nativeview-shader` (`NodeShaderExt`, `ShaderView`, `ShaderPreset`, `ShaderUniforms`, and
//! custom multi-target `ShaderSource`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

pub use app::ShowcaseApp;
pub use state::{
    ShaderMode, ShaderPalette, ShaderShowcaseParams, WeslPrismShader, build_custom_shader_source,
    build_shader_view, SHADER_HEIGHT, SHADER_WIDTH,
};
#[cfg(feature = "runtime-compiler")]
pub use state::compile_live_wgsl_source;
