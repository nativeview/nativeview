//! Deterministic code generator compiling single-source built-in WESL presets
//! (`packages/modules/shader/shaders/*.wesl`) into zero-dependency Rust and Swift lookup tables.

use std::fmt::Write as _;
use std::path::Path;

use nativeview_shader::{ShaderLanguage, ShaderPreset};

use crate::{CompileError, CompileOptions, CompiledShaderWithDeps, TargetMask, compile_wesl_file};

/// Canonical mapping from every built-in [`ShaderPreset`] to its single-source `.wesl` entry file.
pub const BUILTIN_PRESET_SHADERS: [(ShaderPreset, &str); 5] = [
    (ShaderPreset::MeshGradient, "mesh_gradient.wesl"),
    (ShaderPreset::AuroraGlow, "aurora_glow.wesl"),
    (ShaderPreset::RippleWave, "ripple_wave.wesl"),
    (ShaderPreset::NoiseGrain, "noise_grain.wesl"),
    (ShaderPreset::ChromaticGlass, "chromatic_glass.wesl"),
];

const REGEN_CMD: &str = "cargo run -p nativeview-shader-compiler --example gen_presets -- --write";

/// Deterministic generated Rust and Swift source files produced from
/// `packages/modules/shader/shaders/*.wesl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedPresetFiles {
    /// Compiled `SkSL` / AGSL built-in preset table (`src/lower/targets/sksl.rs`).
    pub sksl_rs: String,
    /// Compiled `GLSL ES 3.00` built-in preset table (`src/lower/targets/glsl.rs`).
    pub glsl_rs: String,
    /// Compiled canonical `WGSL` built-in preset table (`src/lower/targets/wgsl.rs`).
    pub wgsl_rs: String,
    /// Compiled `MSL 2.3` built-in preset table (`src/lower/targets/msl.rs`).
    pub msl_rs: String,
    /// Compiled `HLSL SM 5.0` built-in preset table (`src/lower/targets/hlsl.rs`).
    pub hlsl_rs: String,
    /// Compiled `SPIR-V 1.3` aligned `u32` built-in preset table (`src/lower/targets/spirv.rs`).
    pub spirv_rs: String,
    /// Compiled `MSL 2.3` built-in preset sources for Apple Metal (`apple/Sources/NativeViewShaderApple/MetalPresetSources.swift`).
    pub apple_msl_swift: String,
}

impl GeneratedPresetFiles {
    /// Returns `(relative_path_within_shader_crate, generated_contents)` for every emitted file.
    pub fn file_entries(&self) -> [(&'static str, &str); 7] {
        [
            ("src/lower/targets/sksl.rs", self.sksl_rs.as_str()),
            ("src/lower/targets/glsl.rs", self.glsl_rs.as_str()),
            ("src/lower/targets/wgsl.rs", self.wgsl_rs.as_str()),
            ("src/lower/targets/msl.rs", self.msl_rs.as_str()),
            ("src/lower/targets/hlsl.rs", self.hlsl_rs.as_str()),
            ("src/lower/targets/spirv.rs", self.spirv_rs.as_str()),
            (
                "apple/Sources/NativeViewShaderApple/MetalPresetSources.swift",
                self.apple_msl_swift.as_str(),
            ),
        ]
    }

    /// Writes all generated preset files under `shader_crate_dir` (`packages/modules/shader`).
    pub fn write_to_shader_crate(&self, shader_crate_dir: &Path) -> Result<(), CompileError> {
        for (rel, content) in self.file_entries() {
            let full = shader_crate_dir.join(rel);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).map_err(|err| {
                    CompileError::Io(format!("failed to create `{}`: {err}", parent.display()))
                })?;
            }
            std::fs::write(&full, content).map_err(|err| {
                CompileError::Io(format!("failed to write `{}`: {err}", full.display()))
            })?;
        }
        Ok(())
    }
}

/// Compiles all 5 built-in preset `.wesl` files under `shaders_dir` targeting [`TargetMask::ALL`].
pub fn compile_builtin_presets(
    shaders_dir: &Path,
) -> Result<Vec<(ShaderPreset, CompiledShaderWithDeps)>, CompileError> {
    let opts = CompileOptions::new().with_targets(TargetMask::ALL);
    let mut out = Vec::with_capacity(BUILTIN_PRESET_SHADERS.len());
    for (preset, file_name) in BUILTIN_PRESET_SHADERS {
        let compiled = compile_wesl_file(&shaders_dir.join(file_name), shaders_dir, &opts)?;
        out.push((preset, compiled));
    }
    Ok(out)
}

/// Compiles all 5 single-source built-in WESL presets in `shaders_dir` and renders deterministic
/// Rust and Swift source files ready for `packages/modules/shader`.
pub fn generate_builtin_presets_rs(
    shaders_dir: &Path,
) -> Result<GeneratedPresetFiles, CompileError> {
    let compiled = compile_builtin_presets(shaders_dir)?;

    let sksl_rs = render_text_target_rs(
        &compiled,
        ShaderLanguage::Sksl,
        "SkSL (`SkRuntimeEffect` / Android AGSL)",
        "SKSL",
    )?;
    let glsl_rs = render_text_target_rs(
        &compiled,
        ShaderLanguage::GlslEs300,
        "GLSL ES 3.00 (WebGL2 / GTK / Qt)",
        "GLSL",
    )?;
    let wgsl_rs = render_text_target_rs(
        &compiled,
        ShaderLanguage::Wgsl,
        "canonical WGSL (WebGPU / wgpu)",
        "WGSL",
    )?;
    let msl_rs = render_text_target_rs(
        &compiled,
        ShaderLanguage::Msl,
        "Apple Metal Shading Language (`MSL 2.3`)",
        "MSL",
    )?;
    let hlsl_rs = render_text_target_rs(
        &compiled,
        ShaderLanguage::Hlsl,
        "Direct3D HLSL (`SM 5.0`)",
        "HLSL",
    )?;
    let spirv_rs = render_spirv_target_rs(&compiled)?;
    let apple_msl_swift = render_apple_msl_swift(&compiled)?;

    Ok(GeneratedPresetFiles {
        sksl_rs,
        glsl_rs,
        wgsl_rs,
        msl_rs,
        hlsl_rs,
        spirv_rs,
        apple_msl_swift,
    })
}

fn preset_const_suffix(preset: ShaderPreset) -> &'static str {
    match preset {
        ShaderPreset::MeshGradient => "MESH_GRADIENT",
        ShaderPreset::AuroraGlow => "AURORA_GLOW",
        ShaderPreset::RippleWave => "RIPPLE_WAVE",
        ShaderPreset::NoiseGrain => "NOISE_GRAIN",
        ShaderPreset::ChromaticGlass => "CHROMATIC_GLASS",
        ShaderPreset::Custom => unreachable!("BUILTIN_PRESET_SHADERS excludes Custom"),
    }
}

fn preset_variant_name(preset: ShaderPreset) -> &'static str {
    match preset {
        ShaderPreset::MeshGradient => "MeshGradient",
        ShaderPreset::AuroraGlow => "AuroraGlow",
        ShaderPreset::RippleWave => "RippleWave",
        ShaderPreset::NoiseGrain => "NoiseGrain",
        ShaderPreset::ChromaticGlass => "ChromaticGlass",
        ShaderPreset::Custom => unreachable!("BUILTIN_PRESET_SHADERS excludes Custom"),
    }
}

fn preset_swift_ident(preset: ShaderPreset) -> &'static str {
    match preset {
        ShaderPreset::MeshGradient => "mslMeshGradient",
        ShaderPreset::AuroraGlow => "mslAuroraGlow",
        ShaderPreset::RippleWave => "mslRippleWave",
        ShaderPreset::NoiseGrain => "mslNoiseGrain",
        ShaderPreset::ChromaticGlass => "mslChromaticGlass",
        ShaderPreset::Custom => unreachable!("BUILTIN_PRESET_SHADERS excludes Custom"),
    }
}

fn rust_raw_str_hashes(s: &str) -> usize {
    let bytes = s.as_bytes();
    let mut max_run = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let mut run = 0usize;
            while i + 1 + run < bytes.len() && bytes[i + 1 + run] == b'#' {
                run += 1;
            }
            max_run = max_run.max(run);
            i += 1 + run;
        } else {
            i += 1;
        }
    }
    max_run + 1
}

fn swift_raw_str_hashes(s: &str) -> usize {
    let bytes = s.as_bytes();
    let mut max_run = 0usize;
    let mut i = 0usize;
    while i + 2 < bytes.len() {
        if &bytes[i..i + 3] == b"\"\"\"" {
            let mut run = 0usize;
            while i + 3 + run < bytes.len() && bytes[i + 3 + run] == b'#' {
                run += 1;
            }
            max_run = max_run.max(run);
            i += 3 + run;
        } else {
            i += 1;
        }
    }
    max_run + 1
}

fn render_text_target_rs(
    compiled: &[(ShaderPreset, CompiledShaderWithDeps)],
    lang: ShaderLanguage,
    label: &str,
    prefix: &str,
) -> Result<String, CompileError> {
    let mut out = String::with_capacity(8192);
    let _ = writeln!(
        out,
        "//! Compiled {label} built-in presets emitted from `packages/modules/shader/shaders/*.wesl`."
    );
    let _ = writeln!(out, "//!");
    let _ = writeln!(out, "//! Do not edit by hand; regenerate with:");
    let _ = writeln!(out, "//! `{REGEN_CMD}`");
    let _ = writeln!(out);
    let _ = writeln!(out, "use crate::presets::ShaderPreset;");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "pub(crate) const fn lower(preset: ShaderPreset) -> Option<&'static str> {{"
    );
    let _ = writeln!(out, "    match preset {{");
    let _ = writeln!(out, "        ShaderPreset::Custom => None,");
    for (preset, _) in compiled {
        let variant = preset_variant_name(*preset);
        let suffix = preset_const_suffix(*preset);
        let _ = writeln!(out, "        ShaderPreset::{variant} => Some({prefix}_{suffix}),");
    }
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");

    for (preset, entry) in compiled {
        let src = entry
            .compiled
            .source
            .for_language(lang)
            .ok_or_else(|| CompileError::Emit {
                language: lang,
                message: format!("missing compiled target for preset {preset:?}"),
            })?;
        let suffix = preset_const_suffix(*preset);
        let hashes = "#".repeat(rust_raw_str_hashes(src));
        let _ = writeln!(out);
        let _ = writeln!(out, "const {prefix}_{suffix}: &str = r{hashes}\"{src}\"{hashes};");
    }

    Ok(out)
}

fn render_spirv_target_rs(
    compiled: &[(ShaderPreset, CompiledShaderWithDeps)],
) -> Result<String, CompileError> {
    let mut out = String::with_capacity(16384);
    let _ = writeln!(
        out,
        "//! Compiled aligned `SPIR-V 1.3` built-in presets emitted from `packages/modules/shader/shaders/*.wesl`."
    );
    let _ = writeln!(out, "//!");
    let _ = writeln!(out, "//! Do not edit by hand; regenerate with:");
    let _ = writeln!(out, "//! `{REGEN_CMD}`");
    let _ = writeln!(out);
    let _ = writeln!(out, "use crate::presets::ShaderPreset;");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "pub(crate) const fn lower(preset: ShaderPreset) -> Option<&'static [u32]> {{"
    );
    let _ = writeln!(out, "    match preset {{");
    let _ = writeln!(out, "        ShaderPreset::Custom => None,");
    for (preset, _) in compiled {
        let variant = preset_variant_name(*preset);
        let suffix = preset_const_suffix(*preset);
        let _ = writeln!(out, "        ShaderPreset::{variant} => Some(SPIRV_{suffix}),");
    }
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");

    for (preset, entry) in compiled {
        let words = entry
            .compiled
            .source
            .spirv_words()
            .ok_or_else(|| CompileError::Emit {
                language: ShaderLanguage::Spirv,
                message: format!("missing compiled SPIR-V target for preset {preset:?}"),
            })?;
        let suffix = preset_const_suffix(*preset);
        let _ = writeln!(out);
        let _ = writeln!(out, "const SPIRV_{suffix}: &[u32] = &[");
        for chunk in words.chunks(8) {
            out.push_str("    ");
            for (idx, word) in chunk.iter().enumerate() {
                if idx > 0 {
                    out.push(' ');
                }
                let _ = write!(out, "0x{word:08X},");
            }
            out.push('\n');
        }
        let _ = writeln!(out, "];");
    }

    Ok(out)
}

fn render_apple_msl_swift(
    compiled: &[(ShaderPreset, CompiledShaderWithDeps)],
) -> Result<String, CompileError> {
    let mut out = String::with_capacity(8192);
    let _ = writeln!(
        out,
        "// Compiled Apple Metal Shading Language (MSL 2.3) built-in presets emitted from"
    );
    let _ = writeln!(out, "// `packages/modules/shader/shaders/*.wesl`.");
    let _ = writeln!(out, "//");
    let _ = writeln!(out, "// Do not edit by hand; regenerate with:");
    let _ = writeln!(out, "// `{REGEN_CMD}`");
    let _ = writeln!(out);
    let _ = writeln!(out, "extension NvShaderMetalPresets {{");

    for (idx, (preset, entry)) in compiled.iter().enumerate() {
        let src = entry
            .compiled
            .source
            .for_language(ShaderLanguage::Msl)
            .ok_or_else(|| CompileError::Emit {
                language: ShaderLanguage::Msl,
                message: format!("missing compiled MSL target for preset {preset:?}"),
            })?;
        let ident = preset_swift_ident(*preset);
        let hashes = "#".repeat(swift_raw_str_hashes(src));
        if idx > 0 {
            out.push('\n');
        }
        let _ = writeln!(out, "    internal static let {ident}: String = {hashes}\"\"\"");
        out.push_str(src);
        let _ = writeln!(out);
        let _ = writeln!(out, "\"\"\"{hashes}");
    }

    let _ = writeln!(out, "}}");
    Ok(out)
}
