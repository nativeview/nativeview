//! Turnkey embeddable package builders (`nv build --target web-pkg | rn-pkg | nitro-ui-pkg`).

pub(crate) mod kit_runtime;
pub(crate) mod manifests;
pub(crate) mod native_libs;
pub(crate) mod native_pkg;
pub(crate) mod web_pkg;
#[cfg(test)]
mod tests;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::NvManifest;
use nativeview_codegen::{export_lib_stem, HybridFileSpec};

use super::pipeline::{BuildTarget, ResolvedBuildPlan};
use crate::cargo_env::{AppContext, NvSdkRoot};

/// Optional native host modules bundled out of the box by shared mobile kits (`@nativeview/react-native`,
/// `@nativeview/nitro-ui`) and accepted by component export targets (`rn-pkg`, `nitro-ui-pkg`).
pub(super) const SUPPORTED_EXPORT_HOST_MODULES: &[&str] = &["canvas", "svg"];

/// Supported Android NDK ABIs for `rn-pkg` and `nitro-ui-pkg` native `.so` packaging.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum AndroidAbi {
    Arm64V8a,
    X86_64,
    ArmeabiV7a,
    X86,
}

impl AndroidAbi {
    pub(crate) const fn jni_dir(self) -> &'static str {
        match self {
            Self::Arm64V8a => "arm64-v8a",
            Self::X86_64 => "x86_64",
            Self::ArmeabiV7a => "armeabi-v7a",
            Self::X86 => "x86",
        }
    }

    pub(crate) const fn rust_triple(self) -> &'static str {
        match self {
            Self::Arm64V8a => "aarch64-linux-android",
            Self::X86_64 => "x86_64-linux-android",
            Self::ArmeabiV7a => "armv7-linux-androideabi",
            Self::X86 => "i686-linux-android",
        }
    }

    pub(crate) const fn cargo_env_triple(self) -> &'static str {
        match self {
            Self::Arm64V8a => "AARCH64_LINUX_ANDROID",
            Self::X86_64 => "X86_64_LINUX_ANDROID",
            Self::ArmeabiV7a => "ARMV7_LINUX_ANDROIDEABI",
            Self::X86 => "I686_LINUX_ANDROID",
        }
    }

    pub(crate) const fn ndk_clang_prefix(self) -> &'static str {
        match self {
            Self::Arm64V8a => "aarch64-linux-android",
            Self::X86_64 => "x86_64-linux-android",
            Self::ArmeabiV7a => "armv7a-linux-androideabi",
            Self::X86 => "i686-linux-android",
        }
    }
}

/// Selected mobile native library slices for `rn-pkg` and `nitro-ui-pkg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExportPlatformSelection {
    pub ios_sim: bool,
    pub ios_device: bool,
    pub android_abis: Vec<AndroidAbi>,
    pub explicit: bool,
}

impl ExportPlatformSelection {
    /// Host-OS + release-aware defaults when `--platforms` is omitted.
    pub(crate) fn defaults_for(host_os: &str, release: bool) -> Self {
        let is_mac = host_os == "macos";
        let android_abis = if release {
            vec![AndroidAbi::Arm64V8a, AndroidAbi::X86_64]
        } else {
            vec![AndroidAbi::Arm64V8a]
        };
        Self {
            ios_sim: is_mac,
            ios_device: is_mac && release,
            android_abis,
            explicit: false,
        }
    }

    /// Parses a comma-separated `--platforms` list (`ios-sim`, `ios`, `ios-device`, `android`,
    /// `android-arm64`, `android-x86_64`, `android-armv7`, `android-x86`, `all`, `none`).
    pub(crate) fn parse(raw: Option<&str>, host_os: &str, release: bool) -> Result<Self, String> {
        let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(Self::defaults_for(host_os, release));
        };
        let mut ios_sim = false;
        let mut ios_device = false;
        let mut android_abis = Vec::new();
        for token in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if token.eq_ignore_ascii_case("none")
                || token.eq_ignore_ascii_case("js-only")
                || token.eq_ignore_ascii_case("skip-native")
            {
                ios_sim = false;
                ios_device = false;
                android_abis.clear();
            } else if token.eq_ignore_ascii_case("ios-sim") {
                ios_sim = true;
            } else if token.eq_ignore_ascii_case("ios-device") {
                ios_device = true;
            } else if token.eq_ignore_ascii_case("ios") {
                ios_sim = true;
                ios_device = true;
            } else if token.eq_ignore_ascii_case("android") {
                push_unique_abi(&mut android_abis, AndroidAbi::Arm64V8a);
                if release {
                    push_unique_abi(&mut android_abis, AndroidAbi::X86_64);
                }
            } else if token.eq_ignore_ascii_case("android-arm64")
                || token.eq_ignore_ascii_case("arm64-v8a")
            {
                push_unique_abi(&mut android_abis, AndroidAbi::Arm64V8a);
            } else if token.eq_ignore_ascii_case("android-x86_64")
                || token.eq_ignore_ascii_case("x86_64")
            {
                push_unique_abi(&mut android_abis, AndroidAbi::X86_64);
            } else if token.eq_ignore_ascii_case("android-armv7")
                || token.eq_ignore_ascii_case("armeabi-v7a")
            {
                push_unique_abi(&mut android_abis, AndroidAbi::ArmeabiV7a);
            } else if token.eq_ignore_ascii_case("android-x86")
                || token.eq_ignore_ascii_case("x86")
            {
                push_unique_abi(&mut android_abis, AndroidAbi::X86);
            } else if token.eq_ignore_ascii_case("all") {
                ios_sim = true;
                ios_device = true;
                push_unique_abi(&mut android_abis, AndroidAbi::Arm64V8a);
                push_unique_abi(&mut android_abis, AndroidAbi::X86_64);
                push_unique_abi(&mut android_abis, AndroidAbi::ArmeabiV7a);
                push_unique_abi(&mut android_abis, AndroidAbi::X86);
            } else {
                return Err(format!(
                    "unknown --platforms token '{token}' (expected: ios-sim, ios-device, ios, android, android-arm64, android-x86_64, android-armv7, android-x86, all, none)"
                ));
            }
        }
        Ok(Self { ios_sim, ios_device, android_abis, explicit: true })
    }

    pub(crate) fn has_ios(&self) -> bool {
        self.ios_sim || self.ios_device
    }
}

fn push_unique_abi(list: &mut Vec<AndroidAbi>, abi: AndroidAbi) {
    if !list.contains(&abi) {
        list.push(abi);
    }
}

impl ExportPlatformSelection {

    pub(crate) fn summary_label(&self) -> String {
        let mut parts = Vec::new();
        if self.ios_sim {
            parts.push("ios-sim".to_owned());
        }
        if self.ios_device {
            parts.push("ios-device".to_owned());
        }
        for abi in &self.android_abis {
            parts.push(format!("android:{}", abi.jni_dir()));
        }
        if parts.is_empty() { "none (source/manifests only)".to_owned() } else { parts.join(", ") }
    }
}

/// Resolved export metadata derived from `Cargo.toml`, `nativeview.toml [export]`, and the parsed
/// `#[nativeview_hybrid_spec]` file.
#[derive(Debug, Clone)]
pub(crate) struct ExportContext {
    pub spec_path: PathBuf,
    pub spec: HybridFileSpec,
    pub npm_package_name: String,
    pub version: String,
    pub android_package: String,
    pub ios_module_name: String,
    pub primary_view_name: String,
    pub crate_lib_stem: String,
}

impl ExportContext {
    /// Parses `[export].spec` and resolves all export metadata, applying `[export].android_package`
    /// onto `spec.namespace` so every downstream generator emits matching Android package names.
    pub(crate) fn resolve(app: &AppContext, manifest: &NvManifest) -> Result<Self, String> {
        let rel_spec = manifest.resolved_export_spec();
        let spec_path = app.manifest_dir.join(rel_spec);
        if !spec_path.is_file() {
            return Err(format!(
                "export spec file not found at '{}' (configure `[export] spec = \"...\"` in nativeview.toml)",
                spec_path.display()
            ));
        }
        let mut spec = nativeview_codegen::parse_hybrid_rust_spec_file(&spec_path)
            .map_err(|e| format!("failed to parse export spec '{}': {e}", spec_path.display()))?;
        if spec.views.is_empty() {
            return Err(format!(
                "export spec '{}' declares no #[nv_hybrid_view] traits",
                spec_path.display()
            ));
        }
        let default_android_pkg = spec.android_package();
        let android_package = manifest.resolved_export_android_package(&default_android_pkg);
        if spec.namespace.as_deref() != Some(android_package.as_str()) {
            spec.namespace = Some(android_package.clone());
        }
        let info = app.manifest_app_info();
        let primary_view_name = spec.views[0].name.clone();
        let crate_lib_stem = export_lib_stem(&spec);
        let npm_package_name = manifest.resolved_export_package_name(&info);
        let version = manifest.resolved_export_version(&info);
        let ios_module_name =
            manifest.resolved_export_ios_module_name(Some(&primary_view_name), &info);
        Ok(Self {
            spec_path,
            spec,
            npm_package_name,
            version,
            android_package,
            ios_module_name,
            primary_view_name,
            crate_lib_stem,
        })
    }

    pub(crate) fn view_names(&self) -> Vec<&str> {
        self.spec.views.iter().map(|v| v.name.as_str()).collect()
    }
}

/// Summary of an emitted embeddable package returned by [`build_export_package`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuiltExportPackage {
    pub target: BuildTarget,
    pub out_dir: PathBuf,
    pub package_name: String,
    pub version: String,
    pub views: Vec<String>,
    pub notes: Vec<String>,
}

impl BuiltExportPackage {
    pub(crate) fn format_summary(&self) -> String {
        let mut summary = format!(
            "==> Export package ({}) complete:\n    package: {}@{}\n    views:   {}\n    out_dir: {}\n",
            self.target.as_str(),
            self.package_name,
            self.version,
            self.views.join(", "),
            self.out_dir.display(),
        );
        for note in &self.notes {
            summary.push_str(&format!("    {note}\n"));
        }
        summary
    }
}

pub(crate) fn write_text_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(path, content).map_err(|e| format!("failed to write '{}': {e}", path.display()))
}

fn normalize_for_safety(path: &Path) -> Result<PathBuf, String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|e| format!("failed to read current working directory: {e}"))?
            .join(path)
    };
    if abs.exists() {
        return abs
            .canonicalize()
            .map_err(|e| format!("failed to canonicalize '{}': {e}", abs.display()));
    }
    let mut normalized = PathBuf::new();
    for comp in abs.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    Ok(normalized)
}

/// Validates `out_dir` is safe to wipe and recreate (refuses filesystem roots, `.`, `..`,
/// `manifest_dir`, `workspace_root`, `sdk_root`, or any ancestor of them).
pub(crate) fn prepare_clean_out_dir(
    out_dir: &Path,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
) -> Result<(), String> {
    let raw_str = out_dir.as_os_str();
    if raw_str.is_empty() || raw_str == "." || raw_str == ".." {
        return Err(format!(
            "refusing to wipe unsafe --out directory '{}'; choose a dedicated output subdirectory",
            out_dir.display()
        ));
    }
    let target = normalize_for_safety(out_dir)?;
    if target.parent().is_none() {
        return Err(format!("refusing to wipe filesystem root '{}'", target.display()));
    }
    for protected in [&app.manifest_dir, &app.workspace_root, sdk_root.path()] {
        let prot = normalize_for_safety(protected)?;
        if target == prot || prot.starts_with(&target) {
            return Err(format!(
                "refusing to wipe --out '{}' because it equals or contains protected workspace directory '{}'",
                target.display(),
                prot.display()
            ));
        }
    }
    if target.exists() {
        fs::remove_dir_all(&target)
            .map_err(|e| format!("failed to clean '{}': {e}", target.display()))?;
    }
    fs::create_dir_all(&target)
        .map_err(|e| format!("failed to create '{}': {e}", target.display()))
}

const SKIP_COPY_DIRS: &[&str] = &[".git", "target", "node_modules", ".build", "build"];

pub(crate) fn copy_tree_filtered(
    src: &Path,
    dst: &Path,
    accept: &dyn Fn(&Path) -> bool,
) -> Result<(), String> {
    if !src.is_dir() {
        return Err(format!("required source directory not found: '{}'", src.display()));
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(src)
        .map_err(|e| format!("failed to read '{}': {e}", src.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("failed to iterate '{}': {e}", src.display()))?
        .into_iter()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for from in entries {
        let Some(name) = from.file_name() else {
            continue;
        };
        let to = dst.join(name);
        if from.is_dir() {
            let name_str = name.to_str().unwrap_or("");
            if SKIP_COPY_DIRS.contains(&name_str) || !accept(&from) {
                continue;
            }
            copy_tree_filtered(&from, &to, accept)?;
        } else if accept(&from) {
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
            }
            fs::copy(&from, &to).map_err(|e| {
                format!("failed to copy '{}' -> '{}': {e}", from.display(), to.display())
            })?;
        }
    }
    Ok(())
}

/// Formats a deterministic `--dry-run` plan for `web-pkg`, `rn-pkg`, or `nitro-ui-pkg`.
pub(crate) fn format_export_plan(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    platforms_opt: Option<&str>,
) -> Result<String, String> {
    let ctx = ExportContext::resolve(app, manifest)?;
    let platforms = ExportPlatformSelection::parse(platforms_opt, env::consts::OS, plan.release)?;
    match plan.target {
        BuildTarget::WebPkg => Ok(web_pkg::format_web_pkg_plan(app, sdk_root, &ctx, plan)),
        BuildTarget::RnPkg => {
            Ok(native_pkg::format_rn_pkg_plan(app, sdk_root, manifest, &ctx, plan, &platforms))
        }
        BuildTarget::NitroUiPkg => {
            Ok(native_pkg::format_nitro_ui_pkg_plan(app, sdk_root, manifest, &ctx, plan, &platforms))
        }
        other => Err(format!("internal error: '{}' is not an export package target", other.as_str())),
    }
}

/// Executes a live turnkey export package build (`web-pkg`, `rn-pkg`, or `nitro-ui-pkg`).
pub(crate) fn build_export_package(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    platforms_opt: Option<&str>,
) -> Result<BuiltExportPackage, String> {
    let ctx = ExportContext::resolve(app, manifest)?;
    let platforms = ExportPlatformSelection::parse(platforms_opt, env::consts::OS, plan.release)?;
    match plan.target {
        BuildTarget::WebPkg => web_pkg::build_web_pkg(app, sdk_root, &ctx, &plan.out_dir, plan.release),
        BuildTarget::RnPkg => {
            native_pkg::build_rn_pkg(app, sdk_root, manifest, &ctx, &plan.out_dir, plan.release, &platforms)
        }
        BuildTarget::NitroUiPkg => native_pkg::build_nitro_ui_pkg(
            app,
            sdk_root,
            manifest,
            &ctx,
            &plan.out_dir,
            plan.release,
            &platforms,
        ),
        other => Err(format!("internal error: '{}' is not an export package target", other.as_str())),
    }
}
