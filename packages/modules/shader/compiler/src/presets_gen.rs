//! Deterministic code generator compiling single-source built-in WESL presets
//! (`packages/modules/shader/shaders/*.wesl`) into zero-dependency Rust, Swift, and Java lookup tables.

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

/// Deterministic generated Rust, Swift, and Java source files produced from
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
    /// Compiled Android AGSL (SkSL-compatible) built-in preset sources (`android/src/main/java/io/github/nativeview/modules/shader/ShaderPresetAgslSources.java`).
    pub android_agsl_java: String,
}

impl GeneratedPresetFiles {
    /// Returns `(relative_path_within_shader_crate, generated_contents)` for every emitted file.
    pub fn file_entries(&self) -> [(&'static str, &str); 8] {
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
            (
                "android/src/main/java/io/github/nativeview/modules/shader/ShaderPresetAgslSources.java",
                self.android_agsl_java.as_str(),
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

    /// Checks every generated preset file under `shader_crate_dir` byte-for-byte.
    ///
    /// Returns a list of mismatch descriptions (empty when all files match exactly).
    pub fn check_shader_crate(&self, shader_crate_dir: &Path) -> Vec<String> {
        let mut mismatches = Vec::new();
        for (rel, expected) in self.file_entries() {
            let full = shader_crate_dir.join(rel);
            match std::fs::read(&full) {
                Ok(actual) if actual == expected.as_bytes() => {}
                Ok(actual) if actual.contains(&b'\r') => {
                    mismatches.push(format!("{rel} (contains CR/CRLF line endings)"));
                }
                Ok(_) => mismatches.push(format!("{rel} (out of date)")),
                Err(err) => mismatches.push(format!("{rel} (missing/unreadable: {err})")),
            }
        }
        mismatches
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
/// Rust, Swift, and Java source files ready for `packages/modules/shader`.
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
    let android_agsl_java = render_android_agsl_java(&compiled)?;

    Ok(GeneratedPresetFiles {
        sksl_rs,
        glsl_rs,
        wgsl_rs,
        msl_rs,
        hlsl_rs,
        spirv_rs,
        apple_msl_swift,
        android_agsl_java,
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
    while i < bytes.len() {
        if i + 3 <= bytes.len() && &bytes[i..i + 3] == b"\"\"\"" {
            let mut run = 0usize;
            while i + 3 + run < bytes.len() && bytes[i + 3 + run] == b'#' {
                run += 1;
            }
            max_run = max_run.max(run);
            i += 1;
        } else if bytes[i] == b'\\' {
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

fn reject_cr(lang: ShaderLanguage, preset: ShaderPreset, src: &str) -> Result<(), CompileError> {
    if src.contains('\r') {
        return Err(CompileError::Emit {
            language: lang,
            message: format!("emitted preset {preset:?} contains CR (`\\r`); expected LF-only text"),
        });
    }
    Ok(())
}

fn write_java_escaped_segment(out: &mut String, segment: &str) {
    out.push('"');
    for ch in segment.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || c == '\u{7F}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_java_multiline_string(out: &mut String, src: &str) {
    if src.is_empty() {
        out.push_str("            \"\";\n");
        return;
    }
    let mut first = true;
    for line in src.split_inclusive('\n') {
        if first {
            out.push_str("            ");
            first = false;
        } else {
            out.push_str("\n            + ");
        }
        write_java_escaped_segment(out, line);
    }
    out.push_str(";\n");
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
        reject_cr(lang, *preset, src)?;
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
        reject_cr(ShaderLanguage::Msl, *preset, src)?;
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

fn render_android_agsl_java(
    compiled: &[(ShaderPreset, CompiledShaderWithDeps)],
) -> Result<String, CompileError> {
    let mut out = String::with_capacity(8192);
    let _ = writeln!(
        out,
        "// Compiled Android AGSL (SkSL-compatible) built-in presets emitted from"
    );
    let _ = writeln!(out, "// `packages/modules/shader/shaders/*.wesl`.");
    let _ = writeln!(out, "//");
    let _ = writeln!(out, "// Do not edit by hand; regenerate with:");
    let _ = writeln!(out, "// `{REGEN_CMD}`");
    let _ = writeln!(out);
    let _ = writeln!(out, "package io.github.nativeview.modules.shader;");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset;"
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "final class ShaderPresetAgslSources {{");
    let _ = writeln!(out, "    private ShaderPresetAgslSources() {{}}");
    let _ = writeln!(out);
    let _ = writeln!(out, "    static String forPreset(int preset) {{");
    let _ = writeln!(out, "        switch (preset) {{");
    for (preset, _) in compiled {
        let suffix = preset_const_suffix(*preset);
        let _ = writeln!(out, "            case ShaderPreset.{suffix}: return {suffix};");
    }
    let _ = writeln!(out, "            default: return null;");
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "    }}");

    for (preset, entry) in compiled {
        let src = entry
            .compiled
            .source
            .for_language(ShaderLanguage::Sksl)
            .ok_or_else(|| CompileError::Emit {
                language: ShaderLanguage::Sksl,
                message: format!("missing compiled SkSL/AGSL target for preset {preset:?}"),
            })?;
        reject_cr(ShaderLanguage::Sksl, *preset, src)?;
        let suffix = preset_const_suffix(*preset);
        let _ = writeln!(out);
        let _ = writeln!(out, "    static final String {suffix} =");
        write_java_multiline_string(&mut out, src);
    }

    let _ = writeln!(out, "}}");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CompiledShader, ShaderReflection};
    use nativeview_shader::ShaderSource;

    fn dummy_compiled(src: ShaderSource) -> Vec<(ShaderPreset, CompiledShaderWithDeps)> {
        vec![(
            ShaderPreset::MeshGradient,
            CompiledShaderWithDeps {
                compiled: CompiledShader {
                    source: src,
                    reflection: ShaderReflection {
                        entry_point: "fs_main".into(),
                        uniform_struct_name: None,
                        uniform_binding_name: None,
                        uses_resolution: true,
                        uses_time: false,
                        uses_scale: false,
                        std140_size_bytes: 16,
                        fields: Vec::new(),
                    },
                    wgsl_resolved: String::new(),
                },
                dependencies: Vec::new(),
            },
        )]
    }

    #[test]
    fn raw_string_hash_delimiters_avoid_collisions() {
        assert_eq!(rust_raw_str_hashes("plain"), 1);
        assert_eq!(rust_raw_str_hashes("quote \" only"), 1);
        assert_eq!(rust_raw_str_hashes("has \"# inside"), 2);
        assert_eq!(rust_raw_str_hashes("has \"\"# inside"), 2);
        assert_eq!(rust_raw_str_hashes("has \"### inside"), 4);

        assert_eq!(swift_raw_str_hashes("plain"), 1);
        assert_eq!(swift_raw_str_hashes("single \"# ok"), 1);
        assert_eq!(swift_raw_str_hashes("triple \"\"\" no hash"), 1);
        assert_eq!(swift_raw_str_hashes("triple \"\"\"# close"), 2);
        assert_eq!(swift_raw_str_hashes("quad \"\"\"\"# close"), 2);
        assert_eq!(swift_raw_str_hashes("interp \\#(x)"), 2);
        assert_eq!(swift_raw_str_hashes("escape \\#n"), 2);
        assert_eq!(swift_raw_str_hashes("double \\##(x)"), 3);
        assert_eq!(swift_raw_str_hashes("plain \\n backslash"), 1);
    }

    #[test]
    fn java_string_escaping_handles_specials_and_multiline() {
        let mut out = String::new();
        write_java_multiline_string(&mut out, "a \"quoted\" \\u0041\tline\nnext\x07");
        assert_eq!(
            out,
            "            \"a \\\"quoted\\\" \\\\u0041\\tline\\n\"\n            + \"next\\u0007\";\n"
        );

        let mut empty = String::new();
        write_java_multiline_string(&mut empty, "");
        assert_eq!(empty, "            \"\";\n");
    }

    #[test]
    fn reject_cr_blocks_crlf_in_all_text_renderers() {
        let with_cr = dummy_compiled(
            ShaderSource::sksl("half4 main(float2 c) {\r\n    return half4(1.0);\r\n}\r\n")
                .with_msl("fragment float4 fs_main() {\r\n    return float4(1.0);\r\n}\r\n"),
        );

        for res in [
            render_text_target_rs(&with_cr, ShaderLanguage::Sksl, "SkSL", "SKSL"),
            render_apple_msl_swift(&with_cr),
            render_android_agsl_java(&with_cr),
        ] {
            let err = res.expect_err("CR in text target must be rejected");
            assert!(err.to_string().contains("CR"), "unexpected error: {err}");
        }
    }

    #[test]
    fn check_shader_crate_detects_drift_missing_newline_and_crlf() {
        let tmp = std::env::temp_dir().join(format!(
            "nv_shader_presets_gen_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);

        let files = GeneratedPresetFiles {
            sksl_rs: "sksl\n".into(),
            glsl_rs: "glsl\n".into(),
            wgsl_rs: "wgsl\n".into(),
            msl_rs: "msl\n".into(),
            hlsl_rs: "hlsl\n".into(),
            spirv_rs: "spirv\n".into(),
            apple_msl_swift: "swift\n".into(),
            android_agsl_java: "java\n".into(),
        };

        files.write_to_shader_crate(&tmp).expect("write");
        assert!(files.check_shader_crate(&tmp).is_empty());

        // 1. Edited file
        let sksl_path = tmp.join("src/lower/targets/sksl.rs");
        std::fs::write(&sksl_path, "sksl edited\n").expect("edit");
        let m1 = files.check_shader_crate(&tmp);
        assert_eq!(m1.len(), 1);
        assert!(m1[0].contains("sksl.rs") && m1[0].contains("out of date"));
        std::fs::write(&sksl_path, "sksl\n").expect("restore");

        // 2. Missing trailing newline
        let java_rel = "android/src/main/java/io/github/nativeview/modules/shader/ShaderPresetAgslSources.java";
        let java_path = tmp.join(java_rel);
        std::fs::write(&java_path, "java").expect("strip newline");
        let m2 = files.check_shader_crate(&tmp);
        assert_eq!(m2.len(), 1);
        assert!(m2[0].contains("ShaderPresetAgslSources.java") && m2[0].contains("out of date"));

        // 3. CRLF injection
        std::fs::write(&java_path, "java\r\n").expect("crlf");
        let m3 = files.check_shader_crate(&tmp);
        assert_eq!(m3.len(), 1);
        assert!(m3[0].contains("ShaderPresetAgslSources.java") && m3[0].contains("CRLF"));

        // 4. Missing file
        std::fs::remove_file(&java_path).expect("remove");
        let m4 = files.check_shader_crate(&tmp);
        assert_eq!(m4.len(), 1);
        assert!(m4[0].contains("missing/unreadable"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
