//! Synthetic unified `staticlib` leaf generator for Phase 2 static release linking.
//!
//! Generates a deterministic standalone wrapper crate under
//! `<target_dir>/nv-static-app/<app>-<hash>/` that depends on both `nativeview-runtime` (with
//! resolved `wire` feature gating) and the user's app crate (as an `rlib`, with resolved Cargo
//! features). Anchoring both `nv_runtime_get_interface` and `nv_get_interface` in one `staticlib`
//! eliminates duplicate Rust `std`/engine symbols and enables cross-crate LTO across the runtime
//! and app.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_abi::xxh64;

use super::host_cache::staticlib_suffix_for_windows_msvc;
use super::options::AppFeatureSelection;
use crate::cargo_env::{build_artifact, AppContext, ArtifactKind, BuildArtifactSpec, BuildProfile};

const STATIC_LEAF_HASH_SEED: u64 = 0x4E56_5354_4154_4943;

/// Inputs describing a synthetic unified `staticlib` wrapper crate.
#[derive(Debug, Clone)]
pub(crate) struct StaticLeafSpec<'a> {
    pub sdk_root: &'a Path,
    pub target_dir: &'a Path,
    pub workspace_root: &'a Path,
    pub app_package_name: &'a str,
    pub app_manifest_dir: &'a Path,
    pub wire_enabled: bool,
    pub features: AppFeatureSelection<'a>,
    pub profile: BuildProfile,
    pub custom_profile: Option<&'a str>,
    pub target_triple: Option<&'a str>,
    pub env: BTreeMap<String, String>,
    pub is_windows_msvc: bool,
}

/// Materialized synthetic wrapper crate paths and crate identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StaticLeafCrate {
    pub crate_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub lib_rs_path: PathBuf,
    pub package_name: String,
    pub lib_name: String,
    /// Short deterministic per-app cache key (`<slug>-<hash8>`) used to isolate CMake host caches.
    pub cache_key: String,
}

/// Compiled unified static runtime+app archive paired with its per-app CMake cache key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuiltStaticAppLib {
    pub archive_path: PathBuf,
    pub cache_key: String,
}

impl BuiltStaticAppLib {
    pub(crate) fn as_cache_input(&self) -> (&Path, &str) {
        (&self.archive_path, &self.cache_key)
    }
}

impl StaticLeafSpec<'_> {
    /// Builds a [`StaticLeafSpec`] for the primary app crate described by `app`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn for_app<'a>(
        app: &'a AppContext,
        sdk_root: &'a Path,
        wire_enabled: bool,
        features: AppFeatureSelection<'a>,
        profile: BuildProfile,
        target_triple: Option<&'a str>,
        env: BTreeMap<String, String>,
        is_windows_msvc: bool,
    ) -> StaticLeafSpec<'a> {
        StaticLeafSpec {
            sdk_root,
            target_dir: &app.target_directory,
            workspace_root: &app.workspace_root,
            app_package_name: &app.package_name,
            app_manifest_dir: &app.manifest_dir,
            wire_enabled,
            features,
            profile,
            custom_profile: None,
            target_triple,
            env,
            is_windows_msvc,
        }
    }
}

fn sanitize_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "app".to_owned()
    } else if trimmed.len() > 28 {
        trimmed[..28].trim_matches('-').to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn toml_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Computes the deterministic 16-hex hash identifying a synthetic static leaf's inputs.
pub(crate) fn static_leaf_hash(spec: &StaticLeafSpec<'_>) -> String {
    let mut buf = Vec::with_capacity(256);
    for field in [
        spec.app_package_name,
        &spec.app_manifest_dir.display().to_string(),
        &spec.sdk_root.display().to_string(),
        if spec.wire_enabled { "wire=1" } else { "wire=0" },
        if spec.features.no_default_features { "ndf=1" } else { "ndf=0" },
    ] {
        buf.extend_from_slice(&(field.len() as u64).to_le_bytes());
        buf.extend_from_slice(field.as_bytes());
    }
    for feat in spec.features.features {
        buf.extend_from_slice(&(feat.len() as u64).to_le_bytes());
        buf.extend_from_slice(feat.as_bytes());
    }
    if let Some(cp) = spec.custom_profile {
        buf.extend_from_slice(b"profile=");
        buf.extend_from_slice(&(cp.len() as u64).to_le_bytes());
        buf.extend_from_slice(cp.as_bytes());
    }
    format!("{:016x}", xxh64(&buf, STATIC_LEAF_HASH_SEED))
}

/// Computes the deterministic wrapper crate directory and package/lib names without touching disk.
pub(crate) fn static_leaf_layout(spec: &StaticLeafSpec<'_>) -> StaticLeafCrate {
    let slug = sanitize_slug(spec.app_package_name);
    let hash = static_leaf_hash(spec);
    let short_hash = &hash[..8];
    let cache_key = format!("{slug}-{short_hash}");
    let dir_name = format!("{slug}-{hash}");
    let crate_dir = spec.target_dir.join("nv-static-app").join(dir_name);
    let package_name = format!("nv-static-{cache_key}");
    let lib_name = package_name.replace('-', "_");
    StaticLeafCrate {
        manifest_path: crate_dir.join("Cargo.toml"),
        lib_rs_path: crate_dir.join("src").join("lib.rs"),
        crate_dir,
        package_name,
        lib_name,
        cache_key,
    }
}

fn is_builtin_cargo_profile(name: &str) -> bool {
    matches!(name, "dev" | "release" | "test" | "bench")
}

/// Copies a named Cargo profile (and any custom `inherits` ancestors) from the app's workspace
/// `Cargo.toml` into the synthetic leaf manifest, falling back to sensible defaults if absent.
fn render_extra_leaf_profiles(spec: &StaticLeafSpec<'_>) -> String {
    let mut requested: Vec<&str> = Vec::new();
    if spec.profile == BuildProfile::NvSize {
        requested.push("nv-size");
    }
    if let Some(cp) = spec.custom_profile
        && !is_builtin_cargo_profile(cp)
        && !requested.contains(&cp)
    {
        requested.push(cp);
    }
    if requested.is_empty() {
        return String::new();
    }

    let workspace_profiles: Option<toml::map::Map<String, toml::Value>> = [
        spec.workspace_root.join("Cargo.toml"),
        spec.app_manifest_dir.join("Cargo.toml"),
    ]
    .into_iter()
    .find_map(|p| fs::read_to_string(p).ok())
    .and_then(|raw| toml::from_str::<toml::Value>(&raw).ok())
    .and_then(|doc| doc.get("profile").and_then(toml::Value::as_table).cloned());

    let mut emitted = Vec::<String>::new();
    let mut out = String::new();
    let mut stack: Vec<String> = requested.into_iter().map(str::to_owned).collect();

    while let Some(name) = stack.pop() {
        if is_builtin_cargo_profile(&name) || emitted.contains(&name) {
            continue;
        }
        emitted.push(name.clone());
        if let Some(table) = workspace_profiles
            .as_ref()
            .and_then(|m| m.get(&name))
            .and_then(toml::Value::as_table)
        {
            if let Some(parent) = table.get("inherits").and_then(toml::Value::as_str)
                && !is_builtin_cargo_profile(parent)
                && !emitted.iter().any(|e| e == parent)
            {
                stack.push(parent.to_owned());
            }
            if let Ok(serialized) = toml::to_string(table) {
                out.push_str(&format!("\n[profile.{name}]\n{serialized}"));
                continue;
            }
        }
        if name == "nv-size" {
            out.push_str(
                "\n[profile.nv-size]\n\
                 inherits = \"release\"\n\
                 opt-level = \"z\"\n\
                 lto = \"fat\"\n\
                 codegen-units = 1\n\
                 panic = \"abort\"\n\
                 strip = \"symbols\"\n",
            );
        } else {
            out.push_str(&format!("\n[profile.{name}]\ninherits = \"release\"\n"));
        }
    }
    out
}

/// Extracts and forwards any `[patch.*]` tables from the app workspace `Cargo.toml`, resolving
/// relative `path` entries against `workspace_root` so patched crates resolve identically from
/// the standalone synthetic wrapper directory.
fn render_workspace_patch_block(workspace_root: &Path) -> String {
    let Ok(raw) = fs::read_to_string(workspace_root.join("Cargo.toml")) else {
        return String::new();
    };
    let Ok(doc) = raw.parse::<toml::Table>() else {
        return String::new();
    };
    let Some(toml::Value::Table(patch_table)) = doc.get("patch") else {
        return String::new();
    };
    if patch_table.is_empty() {
        return String::new();
    }
    let mut resolved = patch_table.clone();
    for (_, source_val) in resolved.iter_mut() {
        if let toml::Value::Table(crates) = source_val {
            for (_, dep_val) in crates.iter_mut() {
                if let toml::Value::Table(dep_tbl) = dep_val
                    && let Some(toml::Value::String(rel)) = dep_tbl.get("path")
                {
                    let p = Path::new(rel);
                    if p.is_relative() {
                        dep_tbl.insert(
                            "path".to_owned(),
                            toml::Value::String(workspace_root.join(p).display().to_string()),
                        );
                    }
                }
            }
        }
    }
    let mut wrapper = toml::Table::new();
    wrapper.insert("patch".to_owned(), toml::Value::Table(resolved));
    match toml::to_string_pretty(&wrapper) {
        Ok(s) if !s.trim().is_empty() => format!("\n{s}"),
        _ => String::new(),
    }
}

/// Renders the synthetic wrapper crate's `Cargo.toml`.
///
/// Panic policy:
/// - Standard `--release` (`BuildProfile::Release`) uses `[profile.release]` with `panic = "unwind"`
///   so `catch_unwind` FFI guards remain active.
/// - Size-first `--size-opt` / `--app-clip` (`BuildProfile::NvSize`) intentionally overrides via
///   Cargo `--config profile.nv-size.panic="abort"` (plus `opt-level = "z"`, `lto = "fat"`,
///   `strip = "symbols"`) to drop unwind tables and minimize binary size.
pub(crate) fn render_static_leaf_cargo_toml(
    spec: &StaticLeafSpec<'_>,
    layout: &StaticLeafCrate,
) -> String {
    let runtime_dir = spec.sdk_root.join("packages").join("core").join("runtime");
    let runtime_path = toml_string(&runtime_dir.display().to_string());
    let app_path = toml_string(&spec.app_manifest_dir.display().to_string());
    let app_pkg = toml_string(spec.app_package_name);

    let rt_default = if spec.wire_enabled { "true" } else { "false" };
    let app_default = if spec.features.no_default_features { "false" } else { "true" };
    let app_features_clause = if spec.features.features.is_empty() {
        String::new()
    } else {
        let list: Vec<String> = spec.features.features.iter().map(|f| toml_string(f)).collect();
        format!(", features = [{}]", list.join(", "))
    };
    let extra_profiles = render_extra_leaf_profiles(spec);
    let patch_block = render_workspace_patch_block(spec.workspace_root);

    format!(
        "# Auto-generated by `nativeview-cli` for unified static release linking.\n\
         [package]\n\
         name = {pkg}\n\
         version = \"0.1.0\"\n\
         edition = \"2021\"\n\
         publish = false\n\
         \n\
         [workspace]\n\
         \n\
         [lib]\n\
         name = {lib}\n\
         crate-type = [\"staticlib\"]\n\
         \n\
         [dependencies]\n\
         nv_runtime = {{ package = \"nativeview-runtime\", path = {runtime_path}, default-features = {rt_default} }}\n\
         nv_user_app = {{ package = {app_pkg}, path = {app_path}, default-features = {app_default}{app_features_clause} }}\n\
         \n\
         # Standard release keeps `panic = \"unwind\"`; size-first `nv-size` builds intentionally\n\
         # override to `panic = \"abort\"` via `--config profile.nv-size.panic=\"abort\"`.\n\
         [profile.release]\n\
         lto = \"thin\"\n\
         codegen-units = 1\n\
         panic = \"unwind\"\n\
         {extra_profiles}{patch_block}",
        pkg = toml_string(&layout.package_name),
        lib = toml_string(&layout.lib_name),
    )
}

/// Renders the synthetic wrapper crate's `src/lib.rs`, anchoring both `nv_runtime_get_interface`
/// and `nv_get_interface` in a single `staticlib` archive.
pub(crate) fn render_static_leaf_lib_rs() -> &'static str {
    "//! Auto-generated unified staticlib leaf anchoring `nv_runtime_get_interface` and\n\
     //! `nv_get_interface` in one archive so native hosts avoid duplicate Rust `std` symbols\n\
     //! and enable cross-crate LTO.\n\
     \n\
     extern crate nv_user_app as _;\n\
     \n\
     pub use nv_runtime::nv_runtime_get_interface;\n\
     \n\
     extern \"C\" {\n\
         fn nv_get_interface(interface_id: u32) -> *const core::ffi::c_void;\n\
     }\n\
     \n\
     #[repr(transparent)]\n\
     struct SyncFnPtr(*const ());\n\
     \n\
     // SAFETY: Immutable function pointers stored purely to anchor exported C ABI symbols in the\n\
     // `staticlib` archive even under aggressive dead-code stripping / LTO.\n\
     unsafe impl Sync for SyncFnPtr {}\n\
     \n\
     #[used]\n\
     static EXPORT_ANCHOR: [SyncFnPtr; 2] = [\n\
         SyncFnPtr(nv_runtime_get_interface as *const ()),\n\
         SyncFnPtr(nv_get_interface as *const ()),\n\
     ];\n"
}

/// Builds the Cargo [`BuildArtifactSpec`] for the synthetic unified `staticlib`.
pub(crate) fn static_leaf_artifact_spec(
    spec: &StaticLeafSpec<'_>,
    layout: &StaticLeafCrate,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(layout.manifest_path.clone()),
        working_dir: layout.crate_dir.clone(),
        package: layout.package_name.clone(),
        package_id: String::new(),
        artifact_name: layout.lib_name.clone(),
        kind: ArtifactKind::Staticlib,
        crate_type_override: Some("staticlib"),
        target_triple: spec.target_triple.map(str::to_owned),
        no_default_features: false,
        features: Vec::new(),
        profile: spec.profile,
        custom_profile: spec.custom_profile.map(str::to_owned),
        locked: false,
        target_dir: Some(spec.target_dir.to_path_buf()),
        env: spec.env.clone(),
        expected_suffix: staticlib_suffix_for_windows_msvc(spec.is_windows_msvc).to_owned(),
    }
}

/// Computes the expected archive path for `--dry-run` plan formatting.
pub(crate) fn static_leaf_expected_archive_path(
    spec: &StaticLeafSpec<'_>,
    layout: &StaticLeafCrate,
) -> PathBuf {
    let prefix = if spec.is_windows_msvc { "" } else { "lib" };
    let suffix = staticlib_suffix_for_windows_msvc(spec.is_windows_msvc);
    let profile_dir = if spec.profile.is_release() {
        spec.custom_profile
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| spec.profile.dir_name())
    } else {
        spec.profile.dir_name()
    };
    let mut base = spec.target_dir.to_path_buf();
    if let Some(triple) = spec.target_triple {
        base = base.join(triple);
    }
    base.join(profile_dir).join(format!("{prefix}{}{suffix}", layout.lib_name))
}

fn write_bytes_if_changed(path: &Path, contents: &[u8]) -> Result<(), String> {
    if fs::read(path).ok().as_deref() == Some(contents) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(path, contents).map_err(|e| format!("failed to write '{}': {e}", path.display()))
}

fn write_if_changed(path: &Path, contents: &str) -> Result<(), String> {
    write_bytes_if_changed(path, contents.as_bytes())
}

/// Materializes the synthetic wrapper crate on disk (preserving mtimes when unchanged) and syncs
/// its `Cargo.lock` from the app workspace whenever its bytes differ so shared dependencies
/// resolve identically.
pub(crate) fn materialize_static_leaf(spec: &StaticLeafSpec<'_>) -> Result<StaticLeafCrate, String> {
    let layout = static_leaf_layout(spec);
    let cargo_toml = render_static_leaf_cargo_toml(spec, &layout);
    write_if_changed(&layout.manifest_path, &cargo_toml)?;
    write_if_changed(&layout.lib_rs_path, render_static_leaf_lib_rs())?;

    let src_lock = spec.workspace_root.join("Cargo.lock");
    if src_lock.is_file() {
        let lock_bytes = fs::read(&src_lock)
            .map_err(|e| format!("failed to read '{}': {e}", src_lock.display()))?;
        write_bytes_if_changed(&layout.crate_dir.join("Cargo.lock"), &lock_bytes)?;
    }
    Ok(layout)
}

/// Materializes and compiles the unified `nativeview-runtime` + app `staticlib` archive.
pub(crate) fn build_static_app_lib(spec: &StaticLeafSpec<'_>) -> Result<BuiltStaticAppLib, String> {
    let layout = materialize_static_leaf(spec)?;
    let artifact_spec = static_leaf_artifact_spec(spec, &layout);
    let archive_path = build_artifact(&artifact_spec)?;
    Ok(BuiltStaticAppLib { archive_path, cache_key: layout.cache_key })
}
