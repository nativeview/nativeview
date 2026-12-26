//! Typed `nv-build-inventory.json` emitted by `nv build` and consumed by
//! `nv package --from-build` so CI packaging runners receive exact version, target triple,
//! architecture, executable, app dylib, runtime libraries (including `a11y_dll` and
//! `libnativeview_updater.*`), enabled `host_modules`, and assets.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};
use serde::{Deserialize, Serialize};

use crate::build::target::{BuildTarget, BuiltAppArtifact};
use crate::cargo_env::host_target_triple;

/// Canonical filename of the build inventory emitted into every `nv build` output directory.
pub(crate) const BUILD_INVENTORY_FILENAME: &str = "nv-build-inventory.json";
/// Current schema version of [`BuildInventory`].
pub(crate) const BUILD_INVENTORY_SCHEMA_VERSION: u32 = 1;

/// Typed build inventory emitted by `nv build` and read by `nv package --from-build`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BuildInventory {
    /// Inventory format version (always [`BUILD_INVENTORY_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Target platform token (`"macos"`, `"linux"`, `"windows"`, `"web"`, `"ios-sim"`, `"android"`).
    pub target: String,
    /// Rust target triple used for compilation, when known (e.g. `"aarch64-apple-darwin"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_triple: Option<String>,
    /// Target architecture token (e.g. `"aarch64"`, `"x86_64"`, `"universal"`, `"wasm32"`).
    pub arch: String,
    /// Application reverse-DNS identifier.
    pub app_id: String,
    /// Application display name.
    pub app_name: String,
    /// Resolved application SemVer version (including workspace-inherited versions).
    pub version: String,
    /// Resolved application executable stem.
    pub executable_name: String,
    /// Path to the built executable or primary bundle artifact (relative to inventory dir when possible).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable_path: Option<PathBuf>,
    /// Path to the built app `cdylib`, if dynamically linked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_dylib_path: Option<PathBuf>,
    /// Additional runtime shared libraries (e.g. `libnativeview_updater.*`, `nv_accessibility_windows.dll`,
    /// `libnv_runtime.*`) staged alongside the app.
    #[serde(default)]
    pub runtime_libs: Vec<PathBuf>,
    /// Enabled native host modules linked into the host shell (e.g. `["camera", "updater"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub host_modules: Vec<String>,
    /// Explicit Windows accessibility DLL path when staged (also recorded in `runtime_libs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a11y_dll: Option<PathBuf>,
    /// Optional staged assets directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets_dir: Option<PathBuf>,
}

fn relativize_to(base_dir: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(base_dir).map(Path::to_path_buf).unwrap_or_else(|_| path.to_path_buf())
}

fn ends_with_ci(s: &str, suffix: &str) -> bool {
    let Some(start) = s.len().checked_sub(suffix.len()) else {
        return false;
    };
    s.is_char_boundary(start) && s[start..].eq_ignore_ascii_case(suffix)
}

/// Returns `true` when `filename` is a shared runtime library (`.dylib`, `.so`, `.so.<ver>`, `.dll`).
#[must_use]
pub(crate) fn is_shared_runtime_lib_filename(filename: &str) -> bool {
    if filename.starts_with('.') {
        return false;
    }
    if ends_with_ci(filename, ".dylib")
        || ends_with_ci(filename, ".dll")
        || ends_with_ci(filename, ".so")
    {
        return true;
    }
    if let Some((_, tail)) = filename.rsplit_once(".so.") {
        return !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    }
    false
}

/// Collects all runtime shared libraries staged beside `shell_binary` (excluding any filenames
/// in `exclude_filenames` and app `libnv_app.*` / `nv_app.*`), sorted deterministically.
#[must_use]
pub(crate) fn collect_staged_runtime_libs(
    shell_binary: &Path,
    exclude_filenames: &[&str],
) -> Vec<PathBuf> {
    let Some(dir) = shell_binary.parent() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_shared_runtime_lib_filename(name) {
            continue;
        }
        if name.eq_ignore_ascii_case("libnv_app.dylib")
            || name.eq_ignore_ascii_case("libnv_app.so")
            || name.eq_ignore_ascii_case("nv_app.dll")
            || exclude_filenames.iter().any(|ex| name.eq_ignore_ascii_case(ex))
        {
            continue;
        }
        found.push(path);
    }
    found.sort();
    found
}

/// Detects the CPU architecture directly from a native ELF, PE, or Mach-O binary header
/// (reading only the initial header bytes, never the entire binary).
#[must_use]
pub(crate) fn detect_native_binary_arch(path: &Path) -> Option<&'static str> {
    let mut file = fs::File::open(path).ok()?;
    let mut bytes = [0u8; 256];
    let n = file.read(&mut bytes).ok()?;
    let hdr = &bytes[..n];
    if hdr.len() >= 20 && &hdr[0..4] == b"\x7fELF" {
        let machine = match hdr[5] {
            1 => u16::from_le_bytes([hdr[18], hdr[19]]),
            2 => u16::from_be_bytes([hdr[18], hdr[19]]),
            _ => return None,
        };
        return match machine {
            0x003E => Some("x86_64"),
            0x00B7 => Some("aarch64"),
            0x0028 => Some("arm"),
            0x0003 => Some("x86"),
            0x00F3 => Some("riscv64"),
            _ => None,
        };
    }
    if hdr.len() >= 64 && &hdr[0..2] == b"MZ" {
        let pe_off = u32::from_le_bytes([hdr[60], hdr[61], hdr[62], hdr[63]]) as usize;
        if let Some(sig) = hdr.get(pe_off..pe_off.saturating_add(6))
            && &sig[0..4] == b"PE\0\0"
        {
            let machine = u16::from_le_bytes([sig[4], sig[5]]);
            return match machine {
                0x8664 => Some("x86_64"),
                0xAA64 => Some("aarch64"),
                0x014C => Some("x86"),
                _ => None,
            };
        }
        // PE header offset may lie beyond 256 bytes; read at pe_off if needed.
        if pe_off >= hdr.len() && pe_off < 65_536 {
            use std::io::{Seek, SeekFrom};
            if file.seek(SeekFrom::Start(pe_off as u64)).is_ok() {
                let mut pe_hdr = [0u8; 6];
                if file.read_exact(&mut pe_hdr).is_ok() && &pe_hdr[0..4] == b"PE\0\0" {
                    let machine = u16::from_le_bytes([pe_hdr[4], pe_hdr[5]]);
                    return match machine {
                        0x8664 => Some("x86_64"),
                        0xAA64 => Some("aarch64"),
                        0x014C => Some("x86"),
                        _ => None,
                    };
                }
            }
        }
        return None;
    }
    if hdr.len() >= 8 {
        let magic = [hdr[0], hdr[1], hdr[2], hdr[3]];
        if matches!(
            magic,
            [0xCA, 0xFE, 0xBA, 0xBE]
                | [0xBE, 0xBA, 0xFE, 0xCA]
                | [0xCA, 0xFE, 0xBA, 0xBF]
                | [0xBF, 0xBA, 0xFE, 0xCA]
        ) {
            return Some("universal");
        }
        let cputype = match magic {
            [0xCF, 0xFA, 0xED, 0xFE] | [0xCE, 0xFA, 0xED, 0xFE] => {
                u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]])
            }
            [0xFE, 0xED, 0xFA, 0xCF] | [0xFE, 0xED, 0xFA, 0xCE] => {
                u32::from_be_bytes([hdr[4], hdr[5], hdr[6], hdr[7]])
            }
            _ => return None,
        };
        return match cputype {
            0x0100_000C => Some("aarch64"),
            0x0100_0007 => Some("x86_64"),
            _ => None,
        };
    }
    None
}

impl BuildInventory {
    /// Reads and validates `<path>` (either a directory containing `nv-build-inventory.json` or
    /// the JSON file itself). Returns `Ok(None)` when the inventory file does not exist.
    pub(crate) fn read_optional(from_build: &Path) -> Result<Option<(PathBuf, Self)>, String> {
        let (base_dir, path) = if from_build.is_dir() {
            (from_build.to_path_buf(), from_build.join(BUILD_INVENTORY_FILENAME))
        } else if from_build.file_name().and_then(|n| n.to_str()) == Some(BUILD_INVENTORY_FILENAME) {
            (
                from_build.parent().unwrap_or(from_build).to_path_buf(),
                from_build.to_path_buf(),
            )
        } else {
            return Ok(None);
        };
        if !path.is_file() {
            return Ok(None);
        }
        let inv = Self::read_file(&path)?;
        Ok(Some((base_dir, inv)))
    }

    /// Reads and validates a `nv-build-inventory.json` file.
    pub(crate) fn read_file(path: &Path) -> Result<Self, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
        let inv: Self = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid build inventory '{}': {e}", path.display()))?;
        if inv.schema_version != BUILD_INVENTORY_SCHEMA_VERSION {
            return Err(format!(
                "unsupported {BUILD_INVENTORY_FILENAME} schema_version {} (expected {})",
                inv.schema_version, BUILD_INVENTORY_SCHEMA_VERSION
            ));
        }
        if inv.version.trim().is_empty() {
            return Err(format!("{BUILD_INVENTORY_FILENAME} missing non-empty `version`"));
        }
        if inv.arch.trim().is_empty() {
            return Err(format!("{BUILD_INVENTORY_FILENAME} missing non-empty `arch`"));
        }
        Ok(inv)
    }

    /// Writes `nv-build-inventory.json` atomically into `out_dir`.
    pub(crate) fn write_to_dir(&self, out_dir: &Path) -> Result<PathBuf, String> {
        fs::create_dir_all(out_dir)
            .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;
        let dest = out_dir.join(BUILD_INVENTORY_FILENAME);
        let mut json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("failed to serialize {BUILD_INVENTORY_FILENAME}: {e}"))?;
        json.push('\n');
        let tmp = out_dir.join(format!(".{BUILD_INVENTORY_FILENAME}.tmp"));
        fs::write(&tmp, json.as_bytes())
            .map_err(|e| format!("failed to write '{}': {e}", tmp.display()))?;
        fs::rename(&tmp, &dest)
            .map_err(|e| format!("failed to move '{}' to '{}': {e}", tmp.display(), dest.display()))?;
        Ok(dest)
    }

    /// Resolves a stored inventory path against `base_dir` when relative.
    #[must_use]
    pub(crate) fn resolve_path(base_dir: &Path, stored: &Path) -> PathBuf {
        if stored.is_absolute() {
            stored.to_path_buf()
        } else {
            base_dir.join(stored)
        }
    }

    /// Resolves the Windows accessibility DLL path from `a11y_dll` or `runtime_libs`.
    #[must_use]
    pub(crate) fn resolved_a11y_dll(&self, base_dir: &Path) -> Option<PathBuf> {
        if let Some(ref p) = self.a11y_dll {
            return Some(Self::resolve_path(base_dir, p));
        }
        self.runtime_libs
            .iter()
            .find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| {
                        let b = n.as_bytes();
                        b.len() >= 4
                            && b[b.len() - 4..].eq_ignore_ascii_case(b".dll")
                            && b.windows(13).any(|w| w.eq_ignore_ascii_case(b"accessibility"))
                    })
            })
            .map(|p| Self::resolve_path(base_dir, p))
    }

    /// Resolves all non-a11y runtime shared libraries recorded in `runtime_libs`.
    #[must_use]
    pub(crate) fn resolved_extra_runtime_libs(&self, base_dir: &Path) -> Vec<PathBuf> {
        let a11y = self.resolved_a11y_dll(base_dir);
        self.runtime_libs
            .iter()
            .map(|p| Self::resolve_path(base_dir, p))
            .filter(|p| a11y.as_ref() != Some(p))
            .collect()
    }

    /// Resolves ALL runtime shared libraries recorded in `runtime_libs` (plus `a11y_dll` if not
    /// already present), deduplicated deterministically.
    #[must_use]
    pub(crate) fn resolved_all_runtime_libs(&self, base_dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::with_capacity(self.runtime_libs.len() + 1);
        for p in &self.runtime_libs {
            let resolved = Self::resolve_path(base_dir, p);
            if !out.contains(&resolved) {
                out.push(resolved);
            }
        }
        if let Some(ref a11y) = self.a11y_dll {
            let resolved = Self::resolve_path(base_dir, a11y);
            if !out.contains(&resolved) {
                out.push(resolved);
            }
        }
        out
    }
}

/// Emits `<out_dir>/nv-build-inventory.json` for a completed `nv build` output.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_build_inventory(
    out_dir: &Path,
    target: BuildTarget,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    built: &BuiltAppArtifact,
    runtime_libs: &[PathBuf],
    a11y_dll: Option<&Path>,
    host_modules: &[String],
) -> Result<Option<PathBuf>, String> {
    let app_name = manifest.resolved_name(info);
    let executable_name = manifest.resolved_executable(info);
    let mut app_id = manifest.resolved_id(info);
    let version = info.package_version.clone();

    let (target_triple, arch, executable_path, app_dylib_path, assets_dir) = match built {
        BuiltAppArtifact::MacosApp { executable, dylib, bundle_id, app_bundle, .. } => {
            app_id = bundle_id.clone();
            let arch = super::macos::macos_arch_label(Some(executable)).to_owned();
            let res_assets = app_bundle.join("Contents/Resources/assets");
            (
                host_target_triple().map(str::to_owned),
                arch,
                Some(relativize_to(out_dir, executable)),
                dylib.as_deref().map(|p| relativize_to(out_dir, p)),
                res_assets.is_dir().then(|| relativize_to(out_dir, &res_assets)),
            )
        }
        BuiltAppArtifact::DesktopStaged { shell_binary, app_dylib, .. } => {
            let assets = out_dir.join("assets");
            let arch = detect_native_binary_arch(shell_binary)
                .unwrap_or(env::consts::ARCH)
                .to_owned();
            (
                host_target_triple().map(str::to_owned),
                arch,
                Some(relativize_to(out_dir, shell_binary)),
                app_dylib.as_deref().map(|p| relativize_to(out_dir, p)),
                assets.is_dir().then(|| relativize_to(out_dir, &assets)),
            )
        }
        BuiltAppArtifact::WebBundle { pwa_dir, .. } => {
            let assets = pwa_dir.join("assets");
            (
                Some(crate::build::target::WASM_TARGET.to_owned()),
                "wasm32".to_owned(),
                Some(relativize_to(out_dir, pwa_dir)),
                None,
                assets.is_dir().then(|| relativize_to(out_dir, &assets)),
            )
        }
        BuiltAppArtifact::IosSimApp { app_bundle, dylib, bundle_id, .. } => {
            app_id = bundle_id.clone();
            (
                Some("aarch64-apple-ios-sim".to_owned()),
                "aarch64".to_owned(),
                Some(relativize_to(out_dir, app_bundle)),
                dylib.as_deref().map(|p| relativize_to(out_dir, p)),
                None,
            )
        }
        BuiltAppArtifact::AndroidApk { apk_path, app_id: android_id, .. } => {
            app_id = android_id.clone();
            let arch = manifest
                .android
                .abis
                .first()
                .cloned()
                .unwrap_or_else(|| "arm64-v8a".to_owned());
            (
                Some("aarch64-linux-android".to_owned()),
                arch,
                Some(relativize_to(out_dir, apk_path)),
                None,
                None,
            )
        }
        BuiltAppArtifact::IosDeviceApp { .. }
        | BuiltAppArtifact::WasmGuest { .. }
        | BuiltAppArtifact::CompanionPackage { .. } => return Ok(None),
    };

    let mut rel_runtime_libs: Vec<PathBuf> =
        runtime_libs.iter().map(|p| relativize_to(out_dir, p)).collect();
    let rel_a11y = a11y_dll.map(|p| relativize_to(out_dir, p));
    if let Some(ref a11y_rel) = rel_a11y
        && !rel_runtime_libs.contains(a11y_rel)
    {
        rel_runtime_libs.push(a11y_rel.clone());
    }
    rel_runtime_libs.sort();
    rel_runtime_libs.dedup();

    let norm_modules: Vec<String> = host_modules
        .iter()
        .map(|m| m.trim().to_owned())
        .filter(|m| !m.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let inv = BuildInventory {
        schema_version: BUILD_INVENTORY_SCHEMA_VERSION,
        target: target.as_str().to_owned(),
        target_triple,
        arch,
        app_id,
        app_name,
        version,
        executable_name,
        executable_path,
        app_dylib_path,
        runtime_libs: rel_runtime_libs,
        host_modules: norm_modules,
        a11y_dll: rel_a11y,
        assets_dir,
    };
    inv.write_to_dir(out_dir).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_inventory_round_trips_runtime_libs_and_host_modules() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let inv = BuildInventory {
            schema_version: BUILD_INVENTORY_SCHEMA_VERSION,
            target: "windows".to_owned(),
            target_triple: Some("x86_64-pc-windows-msvc".to_owned()),
            arch: "x86_64".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            app_name: "Acme Studio".to_owned(),
            version: "2.4.0".to_owned(),
            executable_name: "acme-studio".to_owned(),
            executable_path: Some(PathBuf::from("nv_windows_shell.exe")),
            app_dylib_path: Some(PathBuf::from("acme_studio.dll")),
            runtime_libs: vec![
                PathBuf::from("nativeview_accessibility_windows.dll"),
                PathBuf::from("nativeview_updater.dll"),
            ],
            host_modules: vec!["camera".to_owned(), "updater".to_owned()],
            a11y_dll: Some(PathBuf::from("nativeview_accessibility_windows.dll")),
            assets_dir: Some(PathBuf::from("assets")),
        };
        let path = inv.write_to_dir(tmp.path()).expect("write inventory");
        assert_eq!(path, tmp.path().join(BUILD_INVENTORY_FILENAME));

        let (base, loaded) = BuildInventory::read_optional(tmp.path())
            .expect("read optional")
            .expect("inventory present");
        assert_eq!(base, tmp.path());
        assert_eq!(loaded, inv);
        assert_eq!(
            loaded.resolved_a11y_dll(&base),
            Some(tmp.path().join("nativeview_accessibility_windows.dll"))
        );
        assert_eq!(
            loaded.resolved_extra_runtime_libs(&base),
            vec![tmp.path().join("nativeview_updater.dll")]
        );
        assert_eq!(loaded.host_modules, vec!["camera", "updater"]);
    }

    #[test]
    fn collects_staged_runtime_libs_and_excludes_app_cdylib() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let shell = tmp.path().join("nv_macos_shell");
        fs::write(&shell, b"bin").unwrap();
        fs::write(tmp.path().join("libnativeview_updater.dylib"), b"upd").unwrap();
        fs::write(tmp.path().join("libnv_runtime.dylib"), b"rt").unwrap();
        fs::write(tmp.path().join("libnv_app.dylib"), b"app").unwrap();
        fs::write(tmp.path().join("libmy_app.dylib"), b"my-app").unwrap();
        fs::write(tmp.path().join("README.txt"), b"txt").unwrap();

        let libs = collect_staged_runtime_libs(&shell, &["libmy_app.dylib"]);
        let names: Vec<&str> = libs
            .iter()
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()))
            .collect();
        assert_eq!(names, vec!["libnativeview_updater.dylib", "libnv_runtime.dylib"]);
    }
}
