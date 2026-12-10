//! `nv shader` — Portable WGSL/WESL fragment shader validation and multi-target compilation.
//!
//! Backed by `nativeview-shader-compiler` (`wesl` + `naga`) for `build.rs`, CI validation, and
//! non-Rust host toolchains (Swift, Kotlin, Dart, C++, TypeScript).

mod format;
mod io;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use clap::{Args, Subcommand};
use nativeview_shader::{ShaderLanguage, ShaderSource};
use nativeview_shader_compiler::{
    CompileOptions, CompiledShaderWithDeps, ShaderReflection, TargetMask, UniformFieldKind,
    compile_wesl_file,
};
use nativeview_store::{FlatResource, ValidatedWords};
use serde::Serialize;

pub use self::format::{format_check_report, format_depfile};
use self::format::format_compile_report;
use self::io::{ensure_parent_dir, write_atomic};

/// Ordered list of all supported shader targets and their emitted artifact suffixes.
const ALL_TARGETS: &[(ShaderLanguage, TargetMask, &str)] = &[
    (ShaderLanguage::Sksl, TargetMask::SKSL, "sksl"),
    (ShaderLanguage::GlslEs300, TargetMask::GLSL_ES300, "frag.glsl"),
    (ShaderLanguage::Wgsl, TargetMask::WGSL, "wgsl"),
    (ShaderLanguage::Msl, TargetMask::MSL, "metal"),
    (ShaderLanguage::Hlsl, TargetMask::HLSL, "hlsl"),
    (ShaderLanguage::Spirv, TargetMask::SPIRV, "spv"),
];

/// Subcommands under `nv shader`.
#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
pub enum ShaderAction {
    /// Validate a WGSL or WESL fragment shader and print reflected uniforms, target sizes, and content hash.
    Check(ShaderCheckArgs),
    /// Compile a WGSL or WESL fragment shader into target artifacts, an optional `.nvshader` bundle, and an optional depfile.
    Compile(ShaderCompileArgs),
}

/// CLI arguments for `nv shader check`.
#[derive(Args, Debug, Clone, PartialEq, Eq)]
pub struct ShaderCheckArgs {
    /// Path to the entry `.wgsl` or `.wesl` fragment shader file.
    pub entry: PathBuf,
    /// Shader root directory for WESL import resolution (defaults to the entry file's parent directory).
    #[arg(long)]
    pub root: Option<PathBuf>,
    /// Target languages to validate (`all` or comma-separated subset of `sksl,glsl-es300,wgsl,msl,hlsl,spirv`).
    #[arg(long, default_value = "all")]
    pub targets: String,
    /// WESL `@if(...)` conditional compilation feature flag (`<name>=true|false`, repeatable).
    #[arg(long = "feature", value_name = "NAME=BOOL")]
    pub features: Vec<String>,
    /// Emit machine-readable JSON output.
    #[arg(long, default_value_t = false)]
    pub json: bool,
}

/// CLI arguments for `nv shader compile`.
#[derive(Args, Debug, Clone, PartialEq, Eq)]
pub struct ShaderCompileArgs {
    /// Path to the entry `.wgsl` or `.wesl` fragment shader file.
    pub entry: PathBuf,
    /// Output directory for individual target shader files (`<stem>.sksl`, `.frag.glsl`, `.wgsl`, `.metal`, `.hlsl`, `.spv`).
    #[arg(long)]
    pub out_dir: Option<PathBuf>,
    /// Shader root directory for WESL import resolution (defaults to the entry file's parent directory).
    #[arg(long)]
    pub root: Option<PathBuf>,
    /// Output filename stem override (defaults to the entry file stem).
    #[arg(long)]
    pub name: Option<String>,
    /// Target languages to emit (`all` or comma-separated subset of `sksl,glsl-es300,wgsl,msl,hlsl,spirv`).
    #[arg(long, default_value = "all")]
    pub targets: String,
    /// WESL `@if(...)` conditional compilation feature flag (`<name>=true|false`, repeatable).
    #[arg(long = "feature", value_name = "NAME=BOOL")]
    pub features: Vec<String>,
    /// Output path for a canonical little-endian `nv.res.shader_source` (`.nvshader`) flat resource bundle.
    #[arg(long)]
    pub bundle: Option<PathBuf>,
    /// Also emit `<out-dir>/<stem>.nvshader` canonical flat resource bundle alongside target artifacts.
    #[arg(long, default_value_t = false)]
    pub emit_bundle: bool,
    /// Optional Makefile-format dependency file (`.d`) listing all resolved WESL source files.
    #[arg(long)]
    pub depfile: Option<PathBuf>,
}

/// Reflected uniform field entry reported by `nv shader check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShaderUniformReport {
    /// Verbatim WGSL struct member identifier.
    pub name: String,
    /// Scalar or vector WGSL type name (`f32`, `vec2<f32>`, `vec3<f32>`, `vec4<f32>`, `i32`, `u32`).
    pub kind: String,
    /// Byte offset inside the std140 uniform buffer.
    pub offset: u32,
    /// Byte size of the field.
    pub size: u32,
    /// `true` for engine-supplied built-in uniforms (`iResolution`, `iTime`, `iScale`).
    pub builtin: bool,
}

/// Emitted target size summary reported by `nv shader check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShaderTargetReport {
    /// Stable lowercase target identifier (`sksl`, `glsl-es300`, `wgsl`, `msl`, `hlsl`, `spirv`).
    pub language: String,
    /// Encoded payload size in bytes.
    pub bytes: usize,
    /// Encoded 32-bit word count for binary SPIR-V targets (`None` for text targets).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<usize>,
}

/// Structured output returned by [`run_shader_check`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShaderCheckReport {
    /// Entry shader file path.
    pub entry: String,
    /// Validated `@fragment` entry point function name.
    pub entry_point: String,
    /// Number of resolved WESL/WGSL source files.
    pub dependencies_count: usize,
    /// Deterministic sorted list of resolved WESL/WGSL source file paths.
    pub dependencies: Vec<String>,
    /// Deterministic 64-bit `xxh64` content hash of the serialized `ShaderSource` bundle (`0x...`).
    pub content_hash: String,
    /// Raw 64-bit `xxh64` content hash value.
    #[serde(skip_serializing)]
    pub content_hash_raw: u64,
    /// Canonical `nv.res.shader_source` flat resource byte length.
    pub bundle_bytes: usize,
    /// Total std140 uniform buffer size in bytes.
    pub std140_size_bytes: u32,
    /// `true` when `iResolution` is declared.
    pub uses_resolution: bool,
    /// `true` when `iTime` is declared.
    pub uses_time: bool,
    /// `true` when `iScale` is declared.
    pub uses_scale: bool,
    /// Reflected uniform struct fields in declaration order.
    pub uniforms: Vec<ShaderUniformReport>,
    /// Emitted target sizes in canonical target order.
    pub targets: Vec<ShaderTargetReport>,
}

/// Structured output returned by [`run_shader_compile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderCompileReport {
    /// Check and reflection summary for the compiled shader.
    pub check: ShaderCheckReport,
    /// Individual target artifact file paths written to `--out-dir`.
    pub emitted_files: Vec<PathBuf>,
    /// Canonical `.nvshader` bundle path written, if requested.
    pub bundle_path: Option<PathBuf>,
    /// Makefile-format dependency file path written, if requested.
    pub depfile_path: Option<PathBuf>,
}

#[derive(Serialize)]
struct ShaderCheckJsonError<'a> {
    ok: bool,
    error: &'a str,
}

fn emit_json_check_error(err: &str) {
    let payload = ShaderCheckJsonError {
        ok: false,
        error: err,
    };
    match serde_json::to_string_pretty(&payload) {
        Ok(json) => println!("{json}"),
        Err(ser_err) => eprintln!("error: {err} (failed to serialize JSON error: {ser_err})"),
    }
}

/// CLI entrypoint for `nv shader`.
pub fn cmd_shader(action: ShaderAction) {
    match action {
        ShaderAction::Check(args) => match run_shader_check(&args) {
            Ok(report) => {
                if args.json {
                    match serde_json::to_string_pretty(&report) {
                        Ok(json) => println!("{json}"),
                        Err(err) => {
                            emit_json_check_error(&format!(
                                "failed to serialize JSON report: {err}"
                            ));
                            std::process::exit(1);
                        }
                    }
                } else {
                    print!("{}", format_check_report(&report));
                }
            }
            Err(err) => {
                if args.json {
                    emit_json_check_error(&err);
                } else {
                    eprintln!("error: {err}");
                }
                std::process::exit(1);
            }
        },
        ShaderAction::Compile(args) => match run_shader_compile(&args) {
            Ok(report) => {
                print!("{}", format_compile_report(&report));
            }
            Err(err) => {
                eprintln!("error: {err}");
                std::process::exit(1);
            }
        },
    }
}

/// Parses `--targets <csv|all>` into a [`TargetMask`].
pub fn parse_target_mask(raw: &str) -> Result<TargetMask, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(
            "empty --targets value; expected `all` or comma-separated subset of `sksl,glsl-es300,wgsl,msl,hlsl,spirv`"
                .to_owned(),
        );
    }

    let mut mask = TargetMask::empty();
    let mut saw_all = false;
    for token in trimmed.split(',') {
        let item = token.trim();
        if item.is_empty() {
            return Err(format!(
                "invalid --targets `{raw}`: empty target entry (expected `all` or subset of `sksl,glsl-es300,wgsl,msl,hlsl,spirv`)"
            ));
        }
        let bit = if item.eq_ignore_ascii_case("all") {
            if saw_all || !mask.is_empty() {
                return Err(format!("duplicate shader target `{item}`"));
            }
            saw_all = true;
            TargetMask::ALL
        } else if item.eq_ignore_ascii_case("sksl") {
            TargetMask::SKSL
        } else if item.eq_ignore_ascii_case("glsl-es300") || item.eq_ignore_ascii_case("glsl_es300")
        {
            TargetMask::GLSL_ES300
        } else if item.eq_ignore_ascii_case("wgsl") {
            TargetMask::WGSL
        } else if item.eq_ignore_ascii_case("msl") {
            TargetMask::MSL
        } else if item.eq_ignore_ascii_case("hlsl") {
            TargetMask::HLSL
        } else if item.eq_ignore_ascii_case("spirv") {
            TargetMask::SPIRV
        } else {
            return Err(format!(
                "unknown shader target `{item}`; expected `all` or comma-separated subset of `sksl,glsl-es300,wgsl,msl,hlsl,spirv`"
            ));
        };
        if bit != TargetMask::ALL && mask.contains(bit) {
            return Err(format!("duplicate shader target `{item}`"));
        }
        mask |= bit;
    }

    if mask.is_empty() {
        return Err("at least one shader target must be selected".to_owned());
    }
    Ok(mask)
}

fn is_valid_feature_ident(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Parses repeatable `--feature <name>=<true|false>` flags into a feature map.
pub fn parse_feature_flags(raw: &[String]) -> Result<BTreeMap<String, bool>, String> {
    let mut features = BTreeMap::new();
    for entry in raw {
        let Some((key, val)) = entry.split_once('=') else {
            return Err(format!(
                "invalid --feature `{entry}`: expected `<name>=true` or `<name>=false`"
            ));
        };
        let name = key.trim();
        if !is_valid_feature_ident(name) {
            return Err(format!(
                "invalid --feature `{entry}`: feature name `{name}` must match [A-Za-z_][A-Za-z0-9_]*"
            ));
        }
        let enabled = match val.trim() {
            "true" => true,
            "false" => false,
            other => {
                return Err(format!(
                    "invalid --feature `{entry}`: value `{other}` must be `true` or `false`"
                ));
            }
        };
        if features.insert(name.to_owned(), enabled).is_some() {
            return Err(format!("duplicate --feature flag `{name}`"));
        }
    }
    Ok(features)
}

/// Encodes `source` into canonical little-endian `nv.res.shader_source` flat resource bytes,
/// validates the word stream via [`ShaderSource::validate`], and returns `(bytes, content_hash)`.
pub fn encode_shader_bundle(source: &ShaderSource) -> Result<(Vec<u8>, u64), String> {
    let mut words = Vec::new();
    if !source.write_words(&mut words) {
        return Err(
            "failed to encode ShaderSource into canonical nv.res.shader_source words".to_owned(),
        );
    }
    let validated = ValidatedWords::<ShaderSource>::try_new(&words).ok_or_else(|| {
        "encoded ShaderSource failed FlatResource::validate integrity check".to_owned()
    })?;
    let hash = ShaderSource::view(validated).content_hash();

    let mut bytes = Vec::with_capacity(words.len() * 4);
    for word in &words {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    Ok((bytes, hash))
}

/// Decodes little-endian `.nvshader` bundle bytes into aligned `u32` words and validates them via
/// [`ShaderSource::validate`].
pub fn decode_shader_bundle_words(bytes: &[u8]) -> Result<Vec<u32>, String> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return Err(format!(
            "invalid .nvshader bundle byte length {} (expected non-empty multiple of 4)",
            bytes.len()
        ));
    }
    let (chunks, _) = bytes.as_chunks::<4>();
    let mut words = Vec::with_capacity(chunks.len());
    for &chunk in chunks {
        words.push(u32::from_le_bytes(chunk));
    }
    if !ShaderSource::validate(&words) {
        return Err(
            "invalid .nvshader bundle: ShaderSource::validate rejected payload".to_owned(),
        );
    }
    Ok(words)
}

/// Executes `nv shader check` without exiting the process.
pub fn run_shader_check(args: &ShaderCheckArgs) -> Result<ShaderCheckReport, String> {
    let compiled = compile_from_args(
        &args.entry,
        args.root.as_deref(),
        &args.targets,
        &args.features,
    )?;
    let (bundle_bytes, content_hash) = encode_shader_bundle(&compiled.compiled.source)?;
    Ok(build_check_report(
        &args.entry,
        &compiled,
        content_hash,
        bundle_bytes.len(),
    ))
}

/// Executes `nv shader compile` without exiting the process.
pub fn run_shader_compile(args: &ShaderCompileArgs) -> Result<ShaderCompileReport, String> {
    if args.bundle.is_some() && args.emit_bundle {
        return Err(
            "cannot specify both --bundle and --emit-bundle; pass one or the other".to_owned(),
        );
    }
    let stem = resolve_output_stem(&args.entry, args.name.as_deref())?;
    let bundle_path = match (&args.bundle, args.emit_bundle, &args.out_dir) {
        (Some(path), _, _) => Some(path.clone()),
        (None, true, Some(out_dir)) => Some(out_dir.join(format!("{stem}.nvshader"))),
        (None, true, None) => {
            return Err(
                "--emit-bundle requires --out-dir (or specify an explicit --bundle <path>)"
                    .to_owned(),
            );
        }
        (None, false, _) => None,
    };
    if args.out_dir.is_none() && bundle_path.is_none() {
        return Err("at least one of --out-dir or --bundle must be specified".to_owned());
    }

    let compiled = compile_from_args(
        &args.entry,
        args.root.as_deref(),
        &args.targets,
        &args.features,
    )?;
    let (bundle_bytes, content_hash) = encode_shader_bundle(&compiled.compiled.source)?;
    let check = build_check_report(&args.entry, &compiled, content_hash, bundle_bytes.len());

    let mut emitted_files = Vec::new();
    if let Some(ref out_dir) = args.out_dir {
        fs::create_dir_all(out_dir).map_err(|e| {
            format!("failed to create output directory `{}`: {e}", out_dir.display())
        })?;
        for &(lang, _, ext) in ALL_TARGETS {
            if !compiled.compiled.source.has_language(lang) {
                continue;
            }
            let out_path = out_dir.join(format!("{stem}.{ext}"));
            if lang == ShaderLanguage::Spirv {
                let words = compiled
                    .compiled
                    .source
                    .spirv_words()
                    .ok_or_else(|| "missing SPIR-V payload for selected target".to_owned())?;
                let mut spv_bytes = Vec::with_capacity(words.len() * 4);
                for word in words {
                    spv_bytes.extend_from_slice(&word.to_le_bytes());
                }
                write_atomic(&out_path, &spv_bytes)?;
            } else {
                let text = compiled
                    .compiled
                    .source
                    .for_language(lang)
                    .ok_or_else(|| {
                        format!("missing {} payload for selected target", lang.as_str())
                    })?;
                write_atomic(&out_path, text.as_bytes())?;
            }
            emitted_files.push(out_path);
        }
    }

    if let Some(ref path) = bundle_path {
        ensure_parent_dir(path)?;
        write_atomic(path, &bundle_bytes)?;
    }

    let depfile_path = if let Some(ref dep_path) = args.depfile {
        ensure_parent_dir(dep_path)?;
        let mut dep_targets = emitted_files.clone();
        if let Some(ref path) = bundle_path {
            dep_targets.push(path.clone());
        }
        let depfile_text = format_depfile(&dep_targets, &compiled.dependencies)?;
        write_atomic(dep_path, depfile_text.as_bytes())?;
        Some(dep_path.clone())
    } else {
        None
    };

    Ok(ShaderCompileReport {
        check,
        emitted_files,
        bundle_path,
        depfile_path,
    })
}

fn compile_from_args(
    entry: &Path,
    root: Option<&Path>,
    targets_raw: &str,
    features_raw: &[String],
) -> Result<CompiledShaderWithDeps, String> {
    let targets = parse_target_mask(targets_raw)?;
    let features = parse_feature_flags(features_raw)?;
    let root_dir = resolve_root_dir(entry, root);
    if !root_dir.is_dir() {
        return Err(format!(
            "shader root directory not found: {}",
            root_dir.display()
        ));
    }
    let candidate_entry = if entry.is_absolute() {
        entry.to_path_buf()
    } else {
        let joined = root_dir.join(entry);
        if joined.is_file() {
            joined
        } else if entry.is_file() {
            entry.to_path_buf()
        } else {
            return Err(format!(
                "shader entry file not found: checked `{}` and `{}`",
                joined.display(),
                entry.display()
            ));
        }
    };
    if !candidate_entry.is_file() {
        return Err(format!(
            "shader entry file not found: {}",
            candidate_entry.display()
        ));
    }

    let opts = CompileOptions { targets, features };
    compile_wesl_file(&candidate_entry, &root_dir, &opts).map_err(|err| err.to_string())
}

fn build_check_report(
    entry: &Path,
    compiled: &CompiledShaderWithDeps,
    content_hash: u64,
    bundle_bytes: usize,
) -> ShaderCheckReport {
    let refl: &ShaderReflection = &compiled.compiled.reflection;
    let uniforms = refl
        .fields
        .iter()
        .map(|f| ShaderUniformReport {
            name: f.name.clone(),
            kind: uniform_kind_str(f.kind).to_owned(),
            offset: f.offset_bytes,
            size: f.size_bytes,
            builtin: f.is_builtin,
        })
        .collect();

    let mut targets = Vec::new();
    for &(lang, _, _) in ALL_TARGETS {
        if !compiled.compiled.source.has_language(lang) {
            continue;
        }
        if lang == ShaderLanguage::Spirv {
            if let Some(words) = compiled.compiled.source.spirv_words() {
                targets.push(ShaderTargetReport {
                    language: lang.as_str().to_owned(),
                    bytes: words.len() * 4,
                    words: Some(words.len()),
                });
            }
        } else if let Some(text) = compiled.compiled.source.for_language(lang) {
            targets.push(ShaderTargetReport {
                language: lang.as_str().to_owned(),
                bytes: text.len(),
                words: None,
            });
        }
    }

    let dependencies: Vec<String> = compiled
        .dependencies
        .iter()
        .map(|p| p.display().to_string())
        .collect();

    ShaderCheckReport {
        entry: entry.display().to_string(),
        entry_point: refl.entry_point.clone(),
        dependencies_count: dependencies.len(),
        dependencies,
        content_hash: format!("0x{content_hash:016x}"),
        content_hash_raw: content_hash,
        bundle_bytes,
        std140_size_bytes: refl.std140_size_bytes,
        uses_resolution: refl.uses_resolution,
        uses_time: refl.uses_time,
        uses_scale: refl.uses_scale,
        uniforms,
        targets,
    }
}

fn uniform_kind_str(kind: UniformFieldKind) -> &'static str {
    match kind {
        UniformFieldKind::Float => "f32",
        UniformFieldKind::Vec2 => "vec2<f32>",
        UniformFieldKind::Vec3 => "vec3<f32>",
        UniformFieldKind::Vec4 => "vec4<f32>",
        UniformFieldKind::Int => "i32",
        UniformFieldKind::Uint => "u32",
    }
}

fn resolve_root_dir(entry: &Path, root: Option<&Path>) -> PathBuf {
    if let Some(r) = root {
        return r.to_path_buf();
    }
    match entry.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

fn resolve_output_stem(entry: &Path, name: Option<&str>) -> Result<String, String> {
    let stem = match name {
        Some(raw) => {
            if raw.bytes().any(|b| b < 0x20 || b == 0x7F) {
                return Err(format!("invalid output stem `{raw}`"));
            }
            raw.trim().to_owned()
        }
        None => entry
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_owned)
            .ok_or_else(|| format!("cannot derive UTF-8 output stem from `{}`", entry.display()))?,
    };
    if stem.is_empty()
        || stem == "."
        || stem == ".."
        || stem.contains('/')
        || stem.contains('\\')
        || stem.contains(':')
        || stem.bytes().any(|b| b < 0x20 || b == 0x7F)
    {
        return Err(format!("invalid output stem `{stem}`"));
    }
    let mut components = Path::new(&stem).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(stem),
        _ => Err(format!("invalid output stem `{stem}`")),
    }
}

#[cfg(test)]
mod tests;
