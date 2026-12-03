//! `AppContext` & `NveSdkRoot` resolution for `nve build` / `nve run`.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::env;
use std::path::{Path, PathBuf};

use super::{
    absolutize_path, find_package, load_full_cargo_metadata, select_cdylib_package, CargoMetadata,
    CargoPackageInfo,
};

const DEFAULT_ROOT_WORKSPACE_APP: &str = "nve-studio-workspace";

/// Selector identifying which NVE app crate to build or run.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct AppSelector {
    pub app_path: Option<PathBuf>,
    pub package: Option<String>,
}

/// Resolved NVE SDK checkout root (containing `hosts/` and `packages/core/abi`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NveSdkRoot(pub PathBuf);

impl NveSdkRoot {
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

/// Resolved NVE app crate metadata including transitive `[package.metadata.nve] host_module` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppContext {
    pub manifest_path: PathBuf,
    pub manifest_dir: PathBuf,
    pub workspace_root: PathBuf,
    pub target_directory: PathBuf,
    pub package_id: String,
    pub package_name: String,
    pub package_version: String,
    pub lib_name: String,
    pub has_web_feature: bool,
    pub has_lockfile: bool,
    pub host_modules: Vec<String>,
}

impl AppContext {
    pub(crate) fn manifest_app_info(&self) -> nve_cli::manifest::ManifestAppInfo {
        nve_cli::manifest::ManifestAppInfo {
            package_name: self.package_name.clone(),
            package_version: self.package_version.clone(),
            lib_name: self.lib_name.clone(),
        }
    }
}

/// Returns `true` when `dir` looks like a valid NVE SDK checkout root.
pub(crate) fn is_nve_sdk_root(dir: &Path) -> bool {
    dir.join("hosts").is_dir() && dir.join("packages").join("core").join("abi").is_dir()
}

fn find_sdk_ancestor(start: &Path) -> Option<PathBuf> {
    start.ancestors().find(|d| is_nve_sdk_root(d)).map(Path::to_path_buf)
}

/// Walks the resolved Cargo dependency graph from `root_pkg_id` and collects all unique sorted
/// `[package.metadata.nve] host_module` tokens across reachable packages.
pub(crate) fn collect_host_modules(meta: &CargoMetadata, root_pkg_id: &str) -> Vec<String> {
    let by_id: HashMap<&str, &CargoPackageInfo> =
        meta.packages.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    let mut modules = BTreeSet::new();

    if visited.insert(root_pkg_id) {
        queue.push_back(root_pkg_id);
    }
    while let Some(id) = queue.pop_front() {
        if let Some(pkg) = by_id.get(id)
            && let Some(m) = pkg.host_module.as_deref()
        {
            let normalized: String = m.chars().map(|c| c.to_ascii_lowercase()).collect();
            modules.insert(normalized);
        }
        if let Some(deps) = meta.resolve_deps.get(id) {
            for dep in deps {
                if visited.insert(dep.as_str()) {
                    queue.push_back(dep.as_str());
                }
            }
        }
    }
    modules.into_iter().collect()
}

/// Resolves `NveSdkRoot` via the 5-step precedence:
/// 1. Explicit `--sdk-root` or `$NVE_SDK_ROOT`
/// 2. Ancestor of resolved `nve-abi` dependency's `manifest_path`
/// 3. Ancestor walk from `app_manifest_dir`
/// 4. Compile-time `CARGO_MANIFEST_DIR/../../..` if valid on disk
/// 5. Actionable error
pub(crate) fn resolve_sdk_root(
    sdk_override: Option<&Path>,
    env_sdk_root: Option<&str>,
    meta: &CargoMetadata,
    app_manifest_dir: &Path,
) -> Result<NveSdkRoot, String> {
    if let Some(explicit) = sdk_override {
        let abs = absolutize_path(explicit)?;
        return if is_nve_sdk_root(&abs) {
            Ok(NveSdkRoot(abs))
        } else {
            Err(format!(
                "--sdk-root '{}' is not a valid NVE SDK root (expected hosts/ and packages/core/abi)",
                abs.display()
            ))
        };
    }
    if let Some(env_val) = env_sdk_root.map(str::trim).filter(|s| !s.is_empty()) {
        let abs = absolutize_path(Path::new(env_val))?;
        return if is_nve_sdk_root(&abs) {
            Ok(NveSdkRoot(abs))
        } else {
            Err(format!(
                "NVE_SDK_ROOT '{}' is not a valid NVE SDK root (expected hosts/ and packages/core/abi)",
                abs.display()
            ))
        };
    }
    if let Some(abi_pkg) = meta.packages.iter().find(|p| p.name == "nve-abi")
        && let Some(root) = find_sdk_ancestor(&abi_pkg.manifest_path)
    {
        return Ok(NveSdkRoot(root));
    }
    if let Some(root) = find_sdk_ancestor(app_manifest_dir) {
        return Ok(NveSdkRoot(root));
    }
    let compile_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..");
    if let Ok(canon) = std::fs::canonicalize(&compile_root)
        && is_nve_sdk_root(&canon)
    {
        return Ok(NveSdkRoot(canon));
    }
    Err(
        "could not locate NVE SDK root (hosts/ + packages/core/abi); pass --sdk-root <DIR> or set NVE_SDK_ROOT"
            .to_owned(),
    )
}

fn resolve_manifest_path_from_app_path(app_path: &Path) -> Result<PathBuf, String> {
    let abs = absolutize_path(app_path)?;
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

/// Resolves both [`AppContext`] and [`NveSdkRoot`] from CLI selector, optional `--sdk-root`, and `cwd`.
pub(crate) fn resolve_app_and_sdk(
    selector: &AppSelector,
    sdk_override: Option<&Path>,
    cwd: &Path,
) -> Result<(AppContext, NveSdkRoot), String> {
    let explicit_manifest = match selector.app_path.as_deref() {
        Some(p) => Some(resolve_manifest_path_from_app_path(p)?),
        None => None,
    };

    let cwd_manifest = cwd.join("Cargo.toml");
    let query_manifest = explicit_manifest.as_deref().or_else(|| {
        cwd_manifest.is_file().then_some(cwd_manifest.as_path())
    });

    let meta = load_full_cargo_metadata(query_manifest)?;
    let pkg = select_app_package(&meta, selector.package.as_deref(), explicit_manifest.as_deref(), cwd)?;
    let manifest_dir = pkg
        .manifest_dir()
        .ok_or_else(|| format!("invalid manifest path '{}'", pkg.manifest_path.display()))?
        .to_path_buf();
    let lib_name = pkg
        .cdylib_name
        .clone()
        .ok_or_else(|| format!("package '{}' has no `cdylib` library target", pkg.name))?;

    let env_sdk = env::var("NVE_SDK_ROOT").ok();
    let sdk_root = resolve_sdk_root(sdk_override, env_sdk.as_deref(), &meta, &manifest_dir)?;

    // Share `<sdk_root>/target` when `CARGO_TARGET_DIR` is unset so standalone `[workspace]`
    // examples reuse already-compiled NVE dependencies.
    let target_directory = match env::var_os("CARGO_TARGET_DIR").filter(|v| !v.is_empty()) {
        Some(_) => meta.target_directory.clone(),
        None => sdk_root.path().join("target"),
    };
    let host_modules = collect_host_modules(&meta, &pkg.id);
    let has_lockfile = meta.workspace_root.join("Cargo.lock").is_file();

    let ctx = AppContext {
        manifest_path: pkg.manifest_path.clone(),
        manifest_dir,
        workspace_root: meta.workspace_root.clone(),
        target_directory,
        package_id: pkg.id.clone(),
        package_name: pkg.name.clone(),
        package_version: pkg.version.clone(),
        lib_name,
        has_web_feature: pkg.has_feature("web"),
        has_lockfile,
        host_modules,
    };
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
