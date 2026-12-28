//! Shared `rustc-codegen-js` compilation and zero-WASM fallback asset packing.
//!
//! Used by both `nativeview-cli` (`nv build -t web --web-engine dual|js`) and
//! `examples/nativeview-docs-site` to compile a `wasm32-unknown-unknown` `cdylib` into a
//! zero-WASM JavaScript fallback (`assets/shim.<hash>.js` + `assets/<stem>.fallback.<hash>.js`),
//! minify the runtime shim via `oxc` in release mode, compute `sha384-` SRI digests, and emit
//! `.br` + `.gz` precompressed sidecars.

mod split;
mod toolchain;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use nativeview_web_delivery::manifest::{AssetRecord, JsFallbackAssets};
use oxc::allocator::Allocator;
use oxc::minifier::{CompressOptions, MangleOptions, Minifier, MinifierOptions};
use oxc::parser::Parser;
use oxc::span::SourceType;
use oxc_codegen::{Codegen, CodegenOptions};

use crate::PackError;
use crate::cache::{BuildCache, CacheStats};
use crate::compress::{
    content_hash_12, hashed_filename, sri_sha384, write_asset_with_sidecars_cached,
};
use crate::pack::join_rel;

pub use self::split::{
    JsSplitManifest, assemble_esm_shim_js, find_split_manifest, minify_esm_module,
    pack_js_fallback_from_split_dir, render_js_chunk_loader_js,
};
pub use self::toolchain::{
    BUILD_STD_CRATES, BUILD_STD_OPTIMIZE_FOR_SIZE_FEATURE, BuildStdSupport, ENV_DYLIB,
    ENV_RUNTIME_DIR, ENV_SYSROOT, ENV_TOOLCHAIN, JsCodegenPaths, ensure_backend_dylib,
    ensure_cached_sysroot, probe_build_std_support, resolve_toolchain_paths,
    wasm_build_std_cargo_args,
};

/// Ordered runtime shim fragments concatenated into `shim.js` (single source matching `env.sh`).
pub const RUNTIME_SHIM_PARTS: &[&str] = &[
    "core",
    "pointer",
    "runs",
    "casts",
    "text",
    "heap",
    "host",
    "hmap",
    "linear",
    "linear_views",
    "wbg",
    "wbg_bind",
];

/// Build specification for [`pack_js_fallback`].
#[derive(Debug, Clone)]
pub struct JsCodegenBuildSpec {
    /// Path to the workspace or crate `Cargo.toml`.
    pub manifest_path: PathBuf,
    /// Optional Cargo package name (`-p <package>`).
    pub package: Option<String>,
    /// Pass `--lib` to Cargo (recommended when the package also defines native binaries).
    pub lib: bool,
    /// Optional `--crate-type` override (e.g. `Some("cdylib")`), using `cargo rustc` when set.
    pub crate_type_override: Option<String>,
    /// Pass `--locked` to Cargo.
    pub locked: bool,
    /// Output asset stem (underscored library name, e.g. `"nativeview_docs_site"`).
    pub lib_stem: String,
    /// Cargo profile (`"dev"`, `"release"`, `"wasm-release"`, etc.).
    pub profile: String,
    /// Features passed via `--features`.
    pub features: Vec<String>,
    /// Pass `--no-default-features` to Cargo.
    pub no_default_features: bool,
    /// Extra Cargo CLI flags appended to the build invocation.
    pub extra_cargo_args: Vec<String>,
    /// Base target directory under which `nv-codegen-js/` caches sysroots and `app-target/`.
    pub target_dir: PathBuf,
    /// Output root directory (where `assets_subdir/` lives).
    pub out_dir: PathBuf,
    /// Relative assets subdirectory inside `out_dir` (usually `"assets"`).
    pub assets_subdir: String,
    /// Enable release minification (`js-minify=on`, `js-comments=off`, oxc shim minification).
    pub release: bool,
    /// Rebuild `rustc-codegen-js` sysroot `std`/`core`/`alloc` with `--features optimize_for_size`.
    pub optimize_std: bool,
    /// Emit `.br` (q11) and `.gz` (level 9) precompressed sidecars.
    pub precompress: bool,
    /// Compute `sha384-` Subresource Integrity digests.
    pub emit_sri: bool,
    /// Optional step-level `xxh64` build cache directory.
    pub cache_dir: Option<PathBuf>,
    /// Optional dynamic ESM split symbol prefix (e.g. `Some("__nv_split_")`). When `Some`,
    /// passes `-Cllvm-args=js-modules=esm -Cllvm-args=js-split-prefix=<prefix>` to
    /// `rustc-codegen-js` and packs the primary module, ESM shim, optional shared chunk, and
    /// lazy `chunk_<id>.js` modules.
    pub split_prefix: Option<String>,
}

/// Compiles a `wasm32-unknown-unknown` `cdylib` with `rustc-codegen-js`, assembles (and in release
/// minifies) `shim.js`, content-hashes both assets into `<out_dir>/<assets_subdir>/`, computes
/// optional `sha384-` SRI digests, emits `.br`/`.gz` sidecars, and returns [`JsFallbackAssets`].
pub fn pack_js_fallback(spec: &JsCodegenBuildSpec) -> Result<JsFallbackAssets, PackError> {
    let search_from = spec
        .manifest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let paths = resolve_toolchain_paths(search_from)?;
    let dylib = ensure_backend_dylib(&paths)?;
    let sysroot = ensure_cached_sysroot(
        &paths,
        &dylib,
        &spec.target_dir,
        spec.release,
        spec.optimize_std,
    )?;
    let compiled_path = compile_cdylib_to_js_with_split(
        spec,
        &paths,
        &dylib,
        &sysroot,
        spec.split_prefix.as_deref(),
    )?;
    pack_js_fallback_from_split_dir(
        &compiled_path,
        &paths.runtime_dir,
        &spec.lib_stem,
        &spec.out_dir,
        &spec.assets_subdir,
        spec.release,
        spec.precompress,
        spec.emit_sri,
        spec.cache_dir.as_deref(),
    )
}

/// Compiles a `wasm32-unknown-unknown` `cdylib` with `rustc-codegen-js` dynamic ESM splitting
/// (`-Cllvm-args=js-modules=esm -Cllvm-args=js-split-prefix=<split_prefix>`) and packs the
/// primary ES module, ESM runtime shim, optional shared chunk, and all lazy `chunk_<id>.js`
/// modules into content-hashed assets with `.br`/`.gz` sidecars and `sha384-` SRI digests.
pub fn pack_js_fallback_split(
    spec: &JsCodegenBuildSpec,
    split_prefix: &str,
) -> Result<JsFallbackAssets, PackError> {
    let search_from = spec
        .manifest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let paths = resolve_toolchain_paths(search_from)?;
    let dylib = ensure_backend_dylib(&paths)?;
    let sysroot = ensure_cached_sysroot(
        &paths,
        &dylib,
        &spec.target_dir,
        spec.release,
        spec.optimize_std,
    )?;
    let compiled_path =
        compile_cdylib_to_js_with_split(spec, &paths, &dylib, &sysroot, Some(split_prefix))?;
    pack_js_fallback_from_split_dir(
        &compiled_path,
        &paths.runtime_dir,
        &spec.lib_stem,
        &spec.out_dir,
        &spec.assets_subdir,
        spec.release,
        spec.precompress,
        spec.emit_sri,
        spec.cache_dir.as_deref(),
    )
}

/// Packs already-compiled `rustc-codegen-js` output bytes alongside the assembled runtime shim
/// into content-hashed files under `<out_dir>/<assets_subdir>/`.
#[allow(clippy::too_many_arguments)]
pub fn pack_js_fallback_from_compiled(
    compiled_app_js: &[u8],
    runtime_dir: &Path,
    lib_stem: &str,
    out_dir: &Path,
    assets_subdir: &str,
    release: bool,
    precompress: bool,
    emit_sri: bool,
    cache_dir: Option<&Path>,
) -> Result<JsFallbackAssets, PackError> {
    let assets_subdir = assets_subdir.trim_matches('/');
    let shim_src = assemble_shim_js(runtime_dir, release)?;
    let cache = cache_dir.map(|d| BuildCache::new(d.to_path_buf()));
    let mut stats = CacheStats::default();

    let shim = write_hashed_js_asset(
        "shim",
        shim_src.as_bytes(),
        out_dir,
        assets_subdir,
        precompress,
        emit_sri,
        cache.as_ref(),
        &mut stats,
    )?;

    let app_stem = format!("{lib_stem}.fallback");
    let minified_app: Option<String> = if release {
        let src = std::str::from_utf8(compiled_app_js).map_err(|e| {
            PackError::Message(format!("compiled app JS is not valid UTF-8: {e}"))
        })?;
        Some(minify_app_script(src).map_err(PackError::Message)?)
    } else {
        None
    };
    let app_bytes = minified_app.as_deref().map_or(compiled_app_js, str::as_bytes);
    let app = write_hashed_js_asset(
        &app_stem,
        app_bytes,
        out_dir,
        assets_subdir,
        precompress,
        emit_sri,
        cache.as_ref(),
        &mut stats,
    )?;

    Ok(JsFallbackAssets { shim, app, shared: None, chunks: BTreeMap::new() })
}

/// Compiles the configured `cdylib` crate into `<target_dir>/nv-codegen-js/app-target` using
/// `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS` (leaving host build scripts/proc-macros on LLVM).
pub fn compile_cdylib_to_js(
    spec: &JsCodegenBuildSpec,
    paths: &JsCodegenPaths,
    dylib: &Path,
    sysroot: &Path,
) -> Result<PathBuf, PackError> {
    compile_cdylib_to_js_with_split(spec, paths, dylib, sysroot, None)
}

/// Like [`compile_cdylib_to_js`], optionally enabling ESM dynamic lazy-chunk splitting via
/// `-Cllvm-args=js-modules=esm -Cllvm-args=js-split-prefix=<prefix>`.
pub fn compile_cdylib_to_js_with_split(
    spec: &JsCodegenBuildSpec,
    paths: &JsCodegenPaths,
    dylib: &Path,
    sysroot: &Path,
    split_prefix: Option<&str>,
) -> Result<PathBuf, PackError> {
    let app_target = spec.target_dir.join("nv-codegen-js/app-target");
    fs::create_dir_all(&app_target).map_err(|e| {
        PackError::Message(format!("failed to create {}: {e}", app_target.display()))
    })?;

    let mut rustflags = format!(
        "-Zcodegen-backend={} --sysroot={} --cfg nv_js_codegen -Zinline-mir -Cpanic=abort -Ccodegen-units=1 \
         -Clto=off -Coverflow-checks=off -Cdebug-assertions=off -Cdebuginfo=0",
        dylib.display(),
        sysroot.display(),
    );
    if spec.release {
        rustflags.push_str(
            " -Cllvm-args=js-minify=on -Cllvm-args=js-comments=off -Cllvm-args=js-strip-locations=on",
        );
    }
    if let Some(prefix) = split_prefix
        && !prefix.is_empty()
    {
        rustflags.push_str(&format!(
            " -Cllvm-args=js-modules=esm -Cllvm-args=js-split-prefix={prefix}"
        ));
    }

    let profile_name = if spec.profile.is_empty() {
        if spec.release { "release" } else { "dev" }
    } else {
        spec.profile.as_str()
    };

    let mut cmd = toolchain::cargo_command(paths.toolchain_channel.as_deref());
    let subcmd = if spec.crate_type_override.is_some() {
        "rustc"
    } else {
        "build"
    };
    cmd.args([
        subcmd,
        "--target",
        "wasm32-unknown-unknown",
        "--message-format=json-render-diagnostics",
        "--manifest-path",
    ])
    .arg(&spec.manifest_path)
    .arg("--target-dir")
    .arg(&app_target)
    .arg("--config")
    .arg(format!("profile.{profile_name}.lto=false"));

    if spec.locked {
        cmd.arg("--locked");
    }
    match profile_name {
        "dev" => {}
        "release" => {
            cmd.arg("--release");
        }
        other => {
            cmd.args(["--profile", other]);
        }
    }
    if let Some(ref pkg) = spec.package {
        cmd.args(["-p", pkg]);
    }
    if spec.lib {
        cmd.arg("--lib");
    }
    if let Some(ref ct) = spec.crate_type_override {
        cmd.args(["--crate-type", ct]);
    }
    if spec.no_default_features {
        cmd.arg("--no-default-features");
    }
    if !spec.features.is_empty() {
        cmd.args(["--features", &spec.features.join(",")]);
    }
    for extra in &spec.extra_cargo_args {
        cmd.arg(extra);
    }

    cmd.env("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS", &rustflags)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());

    let output = cmd.output().map_err(|e| {
        PackError::Message(format!("failed to invoke cargo for rustc-codegen-js: {e}"))
    })?;
    if !output.status.success() {
        return Err(PackError::Message(format!(
            "rustc-codegen-js cdylib build failed with status {}",
            output.status
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Some(path) = extract_cdylib_artifact(&stdout, &spec.lib_stem) {
        return Ok(path);
    }

    let profile_dir = if profile_name == "dev" {
        "debug"
    } else {
        profile_name
    };
    let fallback = app_target
        .join("wasm32-unknown-unknown")
        .join(profile_dir)
        .join(format!("{}.wasm", spec.lib_stem));
    if fallback.is_file() {
        Ok(fallback)
    } else {
        Err(PackError::Message(format!(
            "rustc-codegen-js build succeeded but cdylib artifact {}.wasm was not found under {}",
            spec.lib_stem,
            app_target.display()
        )))
    }
}

/// Concatenates the ordered `runtime/*.js` fragments into `shim.js` and optionally minifies with `oxc`.
pub fn assemble_shim_js(runtime_dir: &Path, minify: bool) -> Result<String, PackError> {
    let mut combined = String::with_capacity(200_000);
    for part in RUNTIME_SHIM_PARTS {
        let path = runtime_dir.join(format!("{part}.js"));
        let src = fs::read_to_string(&path).map_err(|e| {
            PackError::Message(format!(
                "failed to read rustc-codegen-js runtime fragment {}: {e}",
                path.display()
            ))
        })?;
        combined.push_str(&src);
        if !combined.ends_with('\n') {
            combined.push('\n');
        }
    }
    if minify {
        minify_classic_script(&combined).map_err(PackError::Message)
    } else {
        Ok(combined)
    }
}

/// Parses and compresses a compiled classic app script via `oxc_minifier` (skipping whole-file
/// mangling since `rustc-codegen-js` already shortened locals, items, and struct properties,
/// keeping memory and runtime low on large bundles).
///
/// For `wasm-bindgen` classic scripts (`globalThis.__wbg_programs`), wraps the program in an IIFE
/// so top-level `const`/function bindings are lexical rather than global — preventing `oxc` from
/// duplicating single-use hoisted `const` blobs while keeping the top-level declaration alive.
pub fn minify_app_script(source: &str) -> Result<String, String> {
    let wrapped: String;
    let input = if source.contains("globalThis.__wbg_programs") {
        wrapped = format!("(()=>{{{source}\n}})();");
        wrapped.as_str()
    } else {
        source
    };
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, input, SourceType::script()).parse();
    if !parsed.diagnostics.is_empty() {
        let details = parsed
            .diagnostics
            .iter()
            .take(5)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!("oxc failed to parse compiled app JS: {details}"));
    }
    let mut program = parsed.program;
    let min_opts = MinifierOptions {
        mangle: None,
        compress: Some(CompressOptions::smallest()),
        ..MinifierOptions::default()
    };
    let min_ret = Minifier::new(min_opts).minify(&allocator, &mut program);
    Ok(Codegen::new()
        .with_options(CodegenOptions::minify())
        .with_scoping(min_ret.scoping)
        .build(&program)
        .code)
}

/// Parses and minifies a classic (non-module) JavaScript script via `oxc_minifier`.
pub fn minify_classic_script(source: &str) -> Result<String, String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::script()).parse();
    if !parsed.diagnostics.is_empty() {
        let details = parsed
            .diagnostics
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!("oxc failed to parse classic JS script: {details}"));
    }
    let mut program = parsed.program;
    let min_opts = MinifierOptions {
        mangle: Some(MangleOptions::default()),
        compress: Some(CompressOptions::smallest()),
        ..MinifierOptions::default()
    };
    let min_ret = Minifier::new(min_opts).minify(&allocator, &mut program);
    Ok(Codegen::new()
        .with_options(CodegenOptions::minify())
        .with_scoping(min_ret.scoping)
        .build(&program)
        .code)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_hashed_js_asset(
    stem: &str,
    bytes: &[u8],
    out_dir: &Path,
    assets_subdir: &str,
    precompress: bool,
    emit_sri: bool,
    cache: Option<&BuildCache>,
    stats: &mut CacheStats,
) -> Result<AssetRecord, PackError> {
    let hash = content_hash_12(bytes);
    let hashed_name = hashed_filename(stem, &hash, "js");
    let rel_path = join_rel(assets_subdir, &hashed_name);
    let out_path = out_dir.join(&rel_path);
    let sizes = write_asset_with_sidecars_cached(&out_path, bytes, precompress, cache, stats)
        .map_err(|e| PackError::Message(format!("failed to write {}: {e}", out_path.display())))?;
    let integrity = emit_sri.then(|| sri_sha384(bytes));
    Ok(AssetRecord {
        path: rel_path,
        hash,
        raw_bytes: sizes.raw_bytes,
        gz_bytes: sizes.gz_bytes,
        br_bytes: sizes.br_bytes,
        integrity,
    })
}

fn extract_cdylib_artifact(cargo_json: &str, lib_stem: &str) -> Option<PathBuf> {
    let expected_name = format!("{lib_stem}.wasm");
    let mut fallback_wasm = None;
    for line in cargo_json.lines() {
        if !line.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if val.get("reason").and_then(|v| v.as_str()) != Some("compiler-artifact") {
            continue;
        }
        if let Some(files) = val.get("filenames").and_then(|v| v.as_array()) {
            for f in files.iter().filter_map(|v| v.as_str()) {
                let path = PathBuf::from(f);
                if path.file_name().and_then(|n| n.to_str()) == Some(expected_name.as_str())
                    && path.is_file()
                {
                    return Some(path);
                }
                if path.extension().and_then(|e| e.to_str()) == Some("wasm") && path.is_file() {
                    fallback_wasm = Some(path);
                }
            }
        }
    }
    fallback_wasm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assemble_and_minify_real_runtime_shim() {
        let paths = resolve_toolchain_paths(Path::new(env!("CARGO_MANIFEST_DIR")))
            .expect("resolve workspace paths");
        let raw = assemble_shim_js(&paths.runtime_dir, false).expect("assemble raw shim");
        let min = assemble_shim_js(&paths.runtime_dir, true).expect("minify shim");
        assert!(raw.contains("initWbg"));
        assert!(min.contains("initWbg"));
        assert!(
            min.len() < raw.len(),
            "minified shim ({}) should be smaller than raw ({})",
            min.len(),
            raw.len()
        );
    }

    #[test]
    fn pack_js_fallback_from_compiled_hashes_sri_and_sidecars() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = resolve_toolchain_paths(Path::new(env!("CARGO_MANIFEST_DIR")))
            .expect("resolve paths");
        let compiled = b"function demo_entry(){return 42;}globalThis.__wbg_programs=[];";
        let fb = pack_js_fallback_from_compiled(
            compiled,
            &paths.runtime_dir,
            "my_app",
            dir.path(),
            "assets",
            true,
            true,
            true,
            None,
        )
        .expect("pack js fallback");

        assert!(fb.shim.path.starts_with("assets/shim."));
        assert!(fb.shim.path.ends_with(".js"));
        assert!(fb.app.path.starts_with("assets/my_app.fallback."));
        assert!(fb.app.path.ends_with(".js"));
        assert!(fb.shim.integrity.as_deref().unwrap_or("").starts_with("sha384-"));
        assert!(fb.app.integrity.as_deref().unwrap_or("").starts_with("sha384-"));
        assert!(fb.shim.br_bytes.is_some());
        assert!(fb.app.gz_bytes.is_some());
        assert!(dir.path().join(&fb.shim.path).is_file());
        assert!(dir.path().join(format!("{}.br", fb.shim.path)).is_file());
        assert!(dir.path().join(format!("{}.gz", fb.app.path)).is_file());
    }

    #[test]
    fn minify_app_script_wraps_wbg_in_iife_without_duplicating_hoisted_consts() {
        let blob = "X".repeat(2048);
        let src = format!(
            "const $blob=\"{blob}\";function entry(){{return $blob;}}\
             globalThis.__wbg_programs=[{{exports:[{{fn:entry}}]}}];"
        );
        let out = minify_app_script(&src).expect("minify wbg app script");
        assert_eq!(out.matches(&blob).count(), 1, "hoisted const must not be duplicated");
        assert!(out.contains("globalThis.__wbg_programs"), "{out}");
    }
}
