//! `AppContext` & `NvSdkRoot` resolution for `nv build` / `nv run` / `nv dev`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::sdk::{default_sdk_cache_dir, SdkManifest, CLI_VERSION, SDK_MANIFEST_FILENAME};
use super::{
    absolutize_path_from, find_package, load_cargo_metadata_in, load_full_cargo_metadata_in,
    load_full_cargo_metadata_with_features_in, select_cdylib_package, CargoMetadata,
    CargoMetadataFeatures, CargoPackageInfo,
};

const DEFAULT_ROOT_WORKSPACE_APP: &str = "nativeview-studio-workspace";

/// Selector identifying which NV app crate to build, run, or watch.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AppSelector {
    /// Optional explicit directory or `Cargo.toml` path of the app crate.
    pub app_path: Option<PathBuf>,
    /// Optional Cargo package name inside the workspace.
    pub package: Option<String>,
}

/// Resolved NV SDK root (either a packaged read-only SDK containing `sdk-manifest.json` or a
/// local monorepo checkout containing `hosts/` and `packages/core/abi`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvSdkRoot(pub PathBuf);

impl NvSdkRoot {
    /// Returns the underlying SDK root filesystem path.
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Returns `true` when this root is a packaged read-only SDK tarball (`sdk-manifest.json`).
    pub fn is_packaged_sdk(&self) -> bool {
        self.0.join(SDK_MANIFEST_FILENAME).is_file()
    }

    /// Loads `sdk-manifest.json` when present (packaged SDK), returning `Ok(None)` for checkouts.
    pub fn manifest(&self) -> Result<Option<SdkManifest>, String> {
        SdkManifest::load_from_dir(&self.0)
    }

    /// Returns `true` when `sdk-manifest.json` exists and declares `prebuilt_codegen: true`.
    pub fn has_prebuilt_codegen(&self) -> bool {
        self.manifest()
            .ok()
            .flatten()
            .is_some_and(|m| m.prebuilt_codegen)
    }
}

/// Resolved NV app crate metadata including transitive `[package.metadata.nativeview] host_module` names
/// and transitive non-dev path-dependency package directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppContext {
    /// Absolute path to the app crate's `Cargo.toml`.
    pub manifest_path: PathBuf,
    /// Directory containing the app crate's `Cargo.toml`.
    pub manifest_dir: PathBuf,
    /// Absolute root directory of the owning Cargo workspace.
    pub workspace_root: PathBuf,
    /// Resolved Cargo `target` directory for builds.
    pub target_directory: PathBuf,
    /// Opaque Cargo package identifier.
    pub package_id: String,
    /// Cargo package name of the selected app.
    pub package_name: String,
    /// SemVer version of the selected app package.
    pub package_version: String,
    /// Rust library identifier (hyphens normalized to underscores).
    pub lib_name: String,
    /// Whether the app's library target exposes an `rlib` (or `lib`) crate type for static linking.
    pub has_rlib: bool,
    /// Whether the app package declares a `web` Cargo feature.
    pub has_web_feature: bool,
    /// Whether the app package declares a `wasm-guest` Cargo feature.
    pub has_wasm_guest_feature: bool,
    /// Features `nv dev` builds the app with, besides its own ([`CargoMetadata::resolve_dev_origins`]).
    pub dev_features: Vec<String>,
    /// Optional additional workspace package(s) selected alongside the app during `nv dev`
    /// when `origins` must be activated on a transitive workspace dependency.
    pub dev_feature_packages: Vec<String>,
    /// Whether the workspace root contains a `Cargo.lock`.
    pub has_lockfile: bool,
    /// Transitive `[package.metadata.nativeview].host_module` names required by this app.
    pub host_modules: Vec<String>,
    /// Transitive `[package.metadata.nativeview.permissions]` of the modules this app links,
    /// one entry per key with the union of the declared platforms.
    pub module_permissions: Vec<crate::manifest::ModulePermission>,
    /// Transitive non-dev path-dependency crate directories watched during `nv dev`.
    pub path_deps: Vec<PathBuf>,
    /// Read-only `nativeview-ui` dependency source root(s) resolved from `cargo metadata` so
    /// DevTools can read library `SourcePlace`s and trigger Level-2/3 copy-on-first-edit even
    /// when `nativeview-ui` is not watched.
    pub library_roots: Vec<PathBuf>,
}

impl AppContext {
    /// Loads the app's `nativeview.toml` (or defaults) with the permissions its linked modules
    /// declare, so an app linking e.g. `nativeview-camera` always ships `NSCameraUsageDescription`.
    pub fn load_manifest(&self) -> Result<crate::manifest::NvManifest, String> {
        crate::manifest::NvManifest::load_for_app(&self.manifest_dir, &self.module_permissions)
            .map_err(|e| e.to_string())
    }

    /// Ensures declarative manifest capabilities (such as `[app.splash]`) are included in
    /// `self.host_modules` (deduplicated and sorted), even when the app crate does not depend
    /// directly on the corresponding Rust capability crate.
    pub fn apply_manifest_host_modules(&mut self, manifest: &crate::manifest::NvManifest) {
        if manifest.app.splash.is_some() && !self.host_modules.iter().any(|m| m == "splash") {
            self.host_modules.push("splash".to_owned());
            self.host_modules.sort();
            self.host_modules.dedup();
        }
    }

    /// Builds [`crate::manifest::ManifestAppInfo`] from this resolved app context.
    pub fn manifest_app_info(&self) -> crate::manifest::ManifestAppInfo {
        crate::manifest::ManifestAppInfo {
            package_name: self.package_name.clone(),
            package_version: self.package_version.clone(),
            lib_name: self.lib_name.clone(),
        }
    }

    /// Root directory used for worktree-scoped `nv dev` session discovery (`session.json`):
    /// shares `sdk_root` for in-SDK apps (including standalone `[workspace]` examples) so
    /// `nv dev wait` / `nv dev status` find the session from either the repo root or example dir,
    /// while external user projects stay scoped to their own `workspace_root`.
    pub fn dev_session_root(&self, sdk_root: Option<&NvSdkRoot>) -> PathBuf {
        if let Some(sdk) = sdk_root
            && !sdk.is_packaged_sdk()
            && path_starts_with_or_canonical(&self.manifest_dir, sdk.path())
        {
            sdk.path().to_path_buf()
        } else {
            self.workspace_root.clone()
        }
    }
}

/// Walks non-dev `path_deps` transitively from `root_manifest_dir` across `meta.packages` and
/// returns canonicalized dependency package directories (excluding `root_manifest_dir` itself).
pub fn collect_transitive_path_deps(
    meta: &CargoMetadata,
    root_manifest_dir: &Path,
) -> Vec<PathBuf> {
    let mut by_manifest_dir: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for pkg in &meta.packages {
        let Some(dir) = pkg.manifest_dir() else {
            continue;
        };
        let canon_dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let dep_dirs: Vec<PathBuf> = pkg
            .path_deps
            .iter()
            .map(|dp| std::fs::canonicalize(dp).unwrap_or_else(|_| dp.clone()))
            .collect();
        by_manifest_dir.insert(canon_dir, dep_dirs);
    }

    let start = std::fs::canonicalize(root_manifest_dir)
        .unwrap_or_else(|_| root_manifest_dir.to_path_buf());
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    visited.insert(start.clone());
    queue.push_back(start.clone());

    let mut deps = Vec::new();
    while let Some(dir) = queue.pop_front() {
        if dir != start {
            deps.push(dir.clone());
        }
        if let Some(children) = by_manifest_dir.get(&dir) {
            for child in children {
                if visited.insert(child.clone()) {
                    queue.push_back(child.clone());
                }
            }
        }
    }
    deps
}

/// Collects resolved `nativeview-ui` package root(s) from `meta.packages` for read-only DevTools
/// library-source inspection and Studio Level-2/3 copy-on-first-edit.
pub fn collect_ui_library_roots(meta: &CargoMetadata) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for pkg in &meta.packages {
        if pkg.name == "nativeview-ui"
            && let Some(dir) = pkg.manifest_dir()
        {
            let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
            if !roots.contains(&canon) {
                roots.push(canon);
            }
        }
    }
    roots
}

/// Returns `true` when `dir` looks like a valid NV SDK root (either a packaged SDK containing
/// `sdk-manifest.json` or a local monorepo checkout containing `hosts/` and `packages/core/abi`).
pub fn is_nv_sdk_root(dir: &Path) -> bool {
    dir.join(SDK_MANIFEST_FILENAME).is_file()
        || (dir.join("hosts").is_dir() && dir.join("packages").join("core").join("abi").is_dir())
}

fn find_sdk_ancestor(start: &Path) -> Option<PathBuf> {
    start.ancestors().find(|d| is_nv_sdk_root(d)).map(Path::to_path_buf)
}

/// Packages reachable from `root_pkg_id` (inclusive) through the resolved normal-dependency graph.
fn reachable_packages<'a>(meta: &'a CargoMetadata, root_pkg_id: &'a str) -> Vec<&'a CargoPackageInfo> {
    let by_id: HashMap<&str, &CargoPackageInfo> =
        meta.packages.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut visited = HashSet::from([root_pkg_id]);
    let mut queue = VecDeque::from([root_pkg_id]);
    let mut reached = Vec::new();
    while let Some(id) = queue.pop_front() {
        reached.extend(by_id.get(id).copied());
        for dep in meta.resolve_deps.get(id).into_iter().flatten() {
            if visited.insert(dep.as_str()) {
                queue.push_back(dep.as_str());
            }
        }
    }
    reached
}

/// Unique sorted `[package.metadata.nativeview] host_module` tokens (lowercased) across packages
/// reachable from `root_pkg_id`.
pub fn collect_host_modules(meta: &CargoMetadata, root_pkg_id: &str) -> Vec<String> {
    let modules: BTreeSet<String> = reachable_packages(meta, root_pkg_id)
        .into_iter()
        .filter_map(|pkg| pkg.host_module.as_deref())
        .map(|s| {
            let mut out = s.to_owned();
            out.make_ascii_lowercase();
            out
        })
        .collect();
    modules.into_iter().collect()
}

/// `[package.metadata.nativeview.permissions]` across packages reachable from `root_pkg_id`:
/// one entry per key (sorted) with the union of the platforms every module declared for it.
pub fn collect_module_permissions(
    meta: &CargoMetadata,
    root_pkg_id: &str,
) -> Vec<crate::manifest::ModulePermission> {
    let mut by_key: BTreeMap<&str, crate::manifest::PermissionPlatforms> = BTreeMap::new();
    for perm in reachable_packages(meta, root_pkg_id).into_iter().flat_map(|pkg| &pkg.permissions) {
        by_key
            .entry(&perm.key)
            .and_modify(|p| *p = p.union(perm.platforms))
            .or_insert(perm.platforms);
    }
    by_key
        .into_iter()
        .map(|(key, platforms)| crate::manifest::ModulePermission { key: key.to_owned(), platforms })
        .collect()
}

/// Resolves `NvSdkRoot` via precedence:
/// 1. Explicit `--sdk-root`
/// 2. `$NV_SDK_ROOT`
/// 3. Ancestor of resolved `nativeview-abi` dependency's `manifest_path`
/// 4. Ancestor walk from `app_manifest_dir` (monorepo checkout)
/// 5. Version-pinned read-only SDK cache (`$XDG_CACHE_HOME/nativeview/sdk/vX.Y.Z/`)
/// 6. Compile-time `CARGO_MANIFEST_DIR/../../..` if valid on disk
/// 7. Actionable error pointing to `nv sdk install`
pub fn resolve_sdk_root(
    sdk_override: Option<&Path>,
    env_sdk_root: Option<&str>,
    meta: &CargoMetadata,
    app_manifest_dir: &Path,
    cwd: &Path,
) -> Result<NvSdkRoot, String> {
    if let Some(explicit) = sdk_override {
        let abs = absolutize_path_from(explicit, cwd);
        return if is_nv_sdk_root(&abs) {
            Ok(NvSdkRoot(abs))
        } else {
            Err(format!(
                "--sdk-root '{}' is not a valid NV SDK root (expected sdk-manifest.json or hosts/ + packages/core/abi)",
                abs.display()
            ))
        };
    }
    if let Some(env_val) = env_sdk_root.map(str::trim).filter(|s| !s.is_empty()) {
        let abs = absolutize_path_from(Path::new(env_val), cwd);
        return if is_nv_sdk_root(&abs) {
            Ok(NvSdkRoot(abs))
        } else {
            Err(format!(
                "NV_SDK_ROOT '{}' is not a valid NV SDK root (expected sdk-manifest.json or hosts/ + packages/core/abi)",
                abs.display()
            ))
        };
    }
    if let Some(abi_pkg) = meta.packages.iter().find(|p| p.name == "nativeview-abi")
        && let Some(root) = find_sdk_ancestor(&abi_pkg.manifest_path)
    {
        return Ok(NvSdkRoot(root));
    }
    if let Some(root) = find_sdk_ancestor(app_manifest_dir) {
        return Ok(NvSdkRoot(root));
    }
    let cached = default_sdk_cache_dir(CLI_VERSION);
    if is_nv_sdk_root(&cached) {
        return Ok(NvSdkRoot(cached));
    }
    let compile_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..");
    if let Ok(canon) = std::fs::canonicalize(&compile_root)
        && is_nv_sdk_root(&canon)
    {
        return Ok(NvSdkRoot(canon));
    }
    Err(
        "could not locate NV SDK root; run `nv sdk install`, pass --sdk-root <DIR>, or set NV_SDK_ROOT"
            .to_owned(),
    )
}

fn paths_equal_or_canonical(a: &Path, b: &Path) -> bool {
    a == b
        || match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(ca), Ok(cb)) => ca == cb,
            _ => false,
        }
}

fn path_starts_with_or_canonical(child: &Path, parent: &Path) -> bool {
    child.starts_with(parent)
        || match (std::fs::canonicalize(child), std::fs::canonicalize(parent)) {
            (Ok(cc), Ok(cp)) => cc.starts_with(cp),
            _ => false,
        }
}

/// Resolves the effective Cargo `target_directory` for an app:
/// - Honors explicit non-blank `CARGO_TARGET_DIR` (already resolved into `meta_target_dir` by Cargo).
/// - NEVER writes `target/` inside a packaged read-only SDK (`sdk-manifest.json`).
/// - Shares `<sdk_root>/target` ONLY for in-SDK standalone workspaces (`manifest_dir` inside
///   a monorepo checkout `sdk_root`) whose `meta_target_dir` is still the default `<workspace_root>/target`.
pub fn resolve_app_target_directory(
    meta_target_dir: &Path,
    meta_workspace_root: &Path,
    manifest_dir: &Path,
    sdk_root: &Path,
    env_cargo_target_dir: Option<&OsStr>,
) -> PathBuf {
    let has_env = env_cargo_target_dir.is_some_and(|v| {
        v.to_str().map(|s| !s.trim().is_empty()).unwrap_or(!v.is_empty())
    });
    let is_packaged = sdk_root.join(SDK_MANIFEST_FILENAME).is_file();
    if !has_env
        && !is_packaged
        && path_starts_with_or_canonical(manifest_dir, sdk_root)
        && paths_equal_or_canonical(meta_target_dir, &meta_workspace_root.join("target"))
    {
        return sdk_root.join("target");
    }
    meta_target_dir.to_path_buf()
}

/// Resolves a CLI app path (directory containing `Cargo.toml` or explicit manifest file) to an
/// absolute `Cargo.toml` path.
pub fn resolve_manifest_path_from_app_path(
    app_path: &Path,
    cwd: &Path,
) -> Result<PathBuf, String> {
    let abs = absolutize_path_from(app_path, cwd);
    if abs.is_dir() {
        let manifest = abs.join("Cargo.toml");
        if manifest.is_file() {
            return Ok(manifest);
        }
        return Err(format!("no Cargo.toml found in '{}'", abs.display()));
    }
    if abs.is_file() {
        return Ok(abs);
    }
    Err(format!("app path does not exist: '{}'", app_path.display()))
}

/// Feature selection policy when resolving an [`AppContext`]'s dependency graph via `cargo metadata`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum AppMetadataFeatures<'a> {
    /// Resolve with Cargo's default features (standard desktop/mobile/web builds).
    #[default]
    Default,
    /// Resolve with `--no-default-features`, plus `--features <feature>` only when the selected
    /// package declares that feature under `[features]` (used by `--target wasm-guest`).
    NoDefaultWithOptional(&'a str),
    /// Resolve with explicit `--no-default-features` and `--features <...>` flags targeting the
    /// selected member's `manifest_path` so feature-gated host modules are pruned accurately.
    Explicit {
        /// Whether to pass `--no-default-features` to `cargo metadata`.
        no_default_features: bool,
        /// Explicit Cargo feature names passed via `--features`.
        features: Vec<String>,
    },
}

fn resolve_member_metadata_with_features(
    query_manifest: Option<&Path>,
    explicit_manifest: Option<&Path>,
    package: Option<&str>,
    cwd: &Path,
    filter_platform: Option<&str>,
    select_features: impl FnOnce(&CargoPackageInfo) -> (bool, Vec<String>),
) -> Result<(CargoMetadata, CargoPackageInfo, bool), String> {
    let discovery = load_cargo_metadata_in(query_manifest, cwd)?;
    let pre_lockfile = discovery.workspace_root.join("Cargo.lock").is_file();
    let selected = select_app_package(&discovery, package, explicit_manifest, cwd)?;
    let (no_default_features, owned_features) = select_features(selected);
    let feature_refs: Vec<&str> = owned_features.iter().map(String::as_str).collect();
    let meta = load_full_cargo_metadata_with_features_in(
        Some(&selected.manifest_path),
        cwd,
        filter_platform,
        CargoMetadataFeatures { no_default_features, features: &feature_refs },
    )?;
    if !pre_lockfile {
        let _ = std::fs::remove_file(meta.workspace_root.join("Cargo.lock"));
    }
    let pkg = select_app_package(&meta, None, Some(&selected.manifest_path), cwd)?.clone();
    Ok((meta, pkg, pre_lockfile))
}

/// Resolves [`AppContext`] and an optional [`NvSdkRoot`] using explicit Cargo metadata feature flags
/// (never failing when no SDK is installed, so standalone `web` / `wasm-guest` apps work with zero
/// `NV_SDK_ROOT`).
pub fn resolve_app_and_optional_sdk_with_features(
    selector: &AppSelector,
    sdk_override: Option<&Path>,
    cwd: &Path,
    filter_platform: Option<&str>,
    metadata_features: AppMetadataFeatures<'_>,
) -> Result<(AppContext, Option<NvSdkRoot>), String> {
    let explicit_manifest = match selector.app_path.as_deref() {
        Some(p) => Some(resolve_manifest_path_from_app_path(p, cwd)?),
        None => None,
    };

    let cwd_manifest = cwd.join("Cargo.toml");
    let query_manifest = explicit_manifest.as_deref().or_else(|| {
        cwd_manifest.is_file().then_some(cwd_manifest.as_path())
    });

    let (meta, pkg, had_lockfile) = match metadata_features {
        AppMetadataFeatures::Default => {
            let meta = load_full_cargo_metadata_in(query_manifest, cwd, filter_platform)?;
            let pkg = select_app_package(
                &meta,
                selector.package.as_deref(),
                explicit_manifest.as_deref(),
                cwd,
            )?
            .clone();
            let has_lock = meta.workspace_root.join("Cargo.lock").is_file();
            (meta, pkg, has_lock)
        }
        AppMetadataFeatures::NoDefaultWithOptional(opt_feature) => {
            resolve_member_metadata_with_features(
                query_manifest,
                explicit_manifest.as_deref(),
                selector.package.as_deref(),
                cwd,
                filter_platform,
                |selected| {
                    let features = if selected.has_feature(opt_feature) {
                        vec![opt_feature.to_owned()]
                    } else {
                        Vec::new()
                    };
                    (true, features)
                },
            )?
        }
        AppMetadataFeatures::Explicit { no_default_features, features } => {
            resolve_member_metadata_with_features(
                query_manifest,
                explicit_manifest.as_deref(),
                selector.package.as_deref(),
                cwd,
                filter_platform,
                |_| (no_default_features, features),
            )?
        }
    };
    let manifest_dir = pkg
        .manifest_dir()
        .ok_or_else(|| format!("invalid manifest path '{}'", pkg.manifest_path.display()))?
        .to_path_buf();
    let lib_name = pkg
        .cdylib_name
        .clone()
        .ok_or_else(|| format!("package '{}' has no `cdylib` library target", pkg.name))?;

    let env_sdk = env::var("NV_SDK_ROOT").ok();
    let sdk_root = if sdk_override.is_some()
        || env_sdk.as_deref().is_some_and(|s| !s.trim().is_empty())
    {
        Some(resolve_sdk_root(sdk_override, env_sdk.as_deref(), &meta, &manifest_dir, cwd)?)
    } else {
        resolve_sdk_root(None, None, &meta, &manifest_dir, cwd).ok()
    };

    let env_target = env::var_os("CARGO_TARGET_DIR");
    let target_directory = match sdk_root.as_ref() {
        Some(sdk) => resolve_app_target_directory(
            &meta.target_directory,
            &meta.workspace_root,
            &manifest_dir,
            sdk.path(),
            env_target.as_deref(),
        ),
        None => meta.target_directory.clone(),
    };
    let host_modules = collect_host_modules(&meta, &pkg.id);
    let module_permissions = collect_module_permissions(&meta, &pkg.id);
    let path_deps = collect_transitive_path_deps(&meta, &manifest_dir);
    let library_roots = collect_ui_library_roots(&meta);
    let dev_origins = meta.resolve_dev_origins(&pkg);
    let has_lockfile = had_lockfile;

    let ctx = AppContext {
        manifest_path: pkg.manifest_path.clone(),
        manifest_dir,
        workspace_root: meta.workspace_root.clone(),
        target_directory,
        package_id: pkg.id.clone(),
        package_name: pkg.name.clone(),
        package_version: pkg.version.clone(),
        lib_name,
        has_rlib: pkg.has_rlib,
        has_web_feature: pkg.has_feature("web"),
        has_wasm_guest_feature: pkg.has_feature("wasm-guest"),
        dev_features: dev_origins.features,
        dev_feature_packages: dev_origins.extra_packages,
        has_lockfile,
        host_modules,
        module_permissions,
        path_deps,
        library_roots,
    };
    Ok((ctx, sdk_root))
}

/// Resolves [`AppContext`] and an optional [`NvSdkRoot`] (never failing when no SDK is installed,
/// so standalone `[features] web` apps work with zero `NV_SDK_ROOT`).
pub fn resolve_app_and_optional_sdk(
    selector: &AppSelector,
    sdk_override: Option<&Path>,
    cwd: &Path,
    filter_platform: Option<&str>,
) -> Result<(AppContext, Option<NvSdkRoot>), String> {
    resolve_app_and_optional_sdk_with_features(
        selector,
        sdk_override,
        cwd,
        filter_platform,
        AppMetadataFeatures::Default,
    )
}

/// Resolves both [`AppContext`] and [`NvSdkRoot`] from CLI selector, optional `--sdk-root`, `cwd`,
/// and optional `--filter-platform` triple.
pub fn resolve_app_and_sdk(
    selector: &AppSelector,
    sdk_override: Option<&Path>,
    cwd: &Path,
    filter_platform: Option<&str>,
) -> Result<(AppContext, NvSdkRoot), String> {
    let (ctx, sdk_opt) = resolve_app_and_optional_sdk(selector, sdk_override, cwd, filter_platform)?;
    let sdk_root = sdk_opt.ok_or_else(|| {
        "could not locate NV SDK root; run `nv sdk install`, pass --sdk-root <DIR>, or set NV_SDK_ROOT"
            .to_owned()
    })?;
    Ok((ctx, sdk_root))
}

fn select_app_package<'a>(
    meta: &'a CargoMetadata,
    package: Option<&str>,
    explicit_manifest: Option<&Path>,
    cwd: &Path,
) -> Result<&'a CargoPackageInfo, String> {
    if package.is_some() || explicit_manifest.is_some() {
        return select_cdylib_package(meta, package, explicit_manifest);
    }
    let cwd_manifest = cwd.join("Cargo.toml");
    if cwd_manifest.is_file()
        && let Ok(pkg) = select_cdylib_package(meta, None, Some(&cwd_manifest))
    {
        return Ok(pkg);
    }
    if let Some(default_pkg) = find_package(meta, DEFAULT_ROOT_WORKSPACE_APP)
        && default_pkg.cdylib_name.is_some()
    {
        return Ok(default_pkg);
    }
    select_cdylib_package(meta, None, Some(&meta.workspace_root.join("Cargo.toml")))
}
