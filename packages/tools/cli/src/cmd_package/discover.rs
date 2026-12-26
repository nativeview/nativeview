//! Lightweight manifest version resolution, native ELF/PE/Mach-O architecture detection, and
//! unambiguous prebuilt binary/dylib/runtime-library discovery for `nv package --from-build`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest, WindowsArch};

use crate::build::package::inventory::{
    collect_staged_runtime_libs, detect_native_binary_arch, BuildInventory, BUILD_INVENTORY_FILENAME,
};
use crate::build::target::BuildTarget;

/// Universal macOS slices discovered under `--from-build` (`arm64`/`aarch64` + `x86_64`).
pub(super) struct DiscoveredUniversalSlices {
    pub bin_slices: Vec<PathBuf>,
    pub dylib_slices: Option<Vec<PathBuf>>,
    pub runtime_lib_slices: BTreeMap<String, Vec<PathBuf>>,
    pub host_modules: Vec<String>,
}

fn resolve_workspace_inherited_version(manifest_dir: &Path) -> Option<String> {
    for ancestor in manifest_dir.ancestors().skip(1) {
        let candidate = ancestor.join("Cargo.toml");
        if !candidate.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(&candidate) else {
            continue;
        };
        let Ok(doc) = toml::from_str::<toml::Table>(&text) else {
            continue;
        };
        if let Some(ver) = doc
            .get("workspace")
            .and_then(|w| w.get("package"))
            .and_then(|p| p.get("version"))
            .and_then(toml::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(ver.to_owned());
        }
    }
    None
}

fn resolve_version_via_cargo_metadata(cargo_toml: &Path, pkg_name: &str) -> Option<String> {
    let out = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1", "--manifest-path"])
        .arg(cargo_toml)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    json.get("packages")?
        .as_array()?
        .iter()
        .find(|p| p.get("name").and_then(|n| n.as_str()) == Some(pkg_name))
        .and_then(|p| p.get("version"))
        .and_then(|v| v.as_str())
        .map(str::to_owned)
}

/// Loads `NvManifest` + `ManifestAppInfo` directly from an app directory without requiring Cargo
/// when `version` is explicitly present in `Cargo.toml`, parent workspace `Cargo.toml`, or
/// `inventory_version`. Never silently defaults to `"0.1.0"`.
pub(super) fn load_lightweight_manifest_info(
    app_dir: &Path,
    inventory_version: Option<&str>,
) -> Result<(PathBuf, NvManifest, ManifestAppInfo), String> {
    let manifest_dir = if app_dir.is_file() {
        app_dir.parent().unwrap_or(app_dir).to_path_buf()
    } else {
        app_dir.to_path_buf()
    };
    let manifest = NvManifest::load_for_dir(&manifest_dir).map_err(|e| e.to_string())?;
    let mut pkg_name = manifest_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("app")
        .to_owned();
    let mut pkg_version: Option<String> = inventory_version.map(str::to_owned);

    let cargo_toml = manifest_dir.join("Cargo.toml");
    if cargo_toml.is_file() {
        let text = fs::read_to_string(&cargo_toml)
            .map_err(|e| format!("failed to read '{}': {e}", cargo_toml.display()))?;
        let doc: toml::Table = toml::from_str(&text)
            .map_err(|e| format!("invalid '{}': {e}", cargo_toml.display()))?;
        if let Some(pkg) = doc.get("package").and_then(toml::Value::as_table) {
            if let Some(name) = pkg.get("name").and_then(toml::Value::as_str) {
                pkg_name = name.to_owned();
            }
            if pkg_version.is_none() {
                if let Some(ver) = pkg.get("version").and_then(toml::Value::as_str) {
                    pkg_version = Some(ver.to_owned());
                } else if pkg
                    .get("version")
                    .and_then(toml::Value::as_table)
                    .and_then(|t| t.get("workspace"))
                    .and_then(toml::Value::as_bool)
                    == Some(true)
                {
                    pkg_version = resolve_workspace_inherited_version(&manifest_dir)
                        .or_else(|| resolve_version_via_cargo_metadata(&cargo_toml, &pkg_name));
                    if pkg_version.is_none() {
                        return Err(format!(
                            "cannot resolve workspace-inherited `[package].version` for '{}': no parent workspace `Cargo.toml` with `[workspace.package].version` and no `{BUILD_INVENTORY_FILENAME}` found",
                            cargo_toml.display()
                        ));
                    }
                }
            }
        }
    }

    let resolved_version = pkg_version.ok_or_else(|| {
        format!(
            "cannot resolve package version in '{}': provide `{BUILD_INVENTORY_FILENAME}` or a `Cargo.toml` with `[package].version`",
            manifest_dir.display()
        )
    })?;
    let lib_name = pkg_name.replace('-', "_");
    let info = ManifestAppInfo {
        package_name: pkg_name,
        lib_name,
        package_version: resolved_version,
    };
    Ok((manifest_dir, manifest, info))
}

/// Detects the CPU architecture directly from a native ELF, PE, or Mach-O binary header.
pub(super) fn detect_binary_arch(path: &Path) -> Option<&'static str> {
    detect_native_binary_arch(path)
}

/// Parses a Rust or Windows architecture token (`x86_64`, `x64`, `aarch64`, `arm64`, `x86`) into
/// [`WindowsArch`].
pub(super) fn parse_windows_arch(raw: &str) -> Result<WindowsArch, String> {
    if let Some(arch) = WindowsArch::from_rust_arch(raw) {
        return Ok(arch);
    }
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("x64") || trimmed.eq_ignore_ascii_case("amd64") {
        Ok(WindowsArch::X64)
    } else if trimmed.eq_ignore_ascii_case("arm64") {
        Ok(WindowsArch::Arm64)
    } else if trimmed.eq_ignore_ascii_case("x86") || trimmed.eq_ignore_ascii_case("i686") {
        Ok(WindowsArch::X86)
    } else {
        Err(format!("unsupported Windows architecture '{raw}'"))
    }
}

pub(super) fn find_prebuilt_binary(
    from_build: &Path,
    executable: &str,
    windows: bool,
) -> Result<PathBuf, String> {
    if from_build.is_file() {
        return Ok(from_build.to_path_buf());
    }
    if !from_build.is_dir() {
        return Err(format!("--from-build path does not exist: '{}'", from_build.display()));
    }
    let direct_names: Vec<String> = if windows {
        vec![format!("{executable}.exe"), executable.to_owned()]
    } else {
        vec![executable.to_owned()]
    };
    for name in &direct_names {
        let candidate = from_build.join(name);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    let app_candidate = from_build
        .join(format!("{executable}.app"))
        .join("Contents/MacOS")
        .join(executable);
    if app_candidate.is_file() {
        return Ok(app_candidate);
    }
    let mut files: Vec<PathBuf> = fs::read_dir(from_build)
        .map_err(|e| format!("failed to read '{}': {e}", from_build.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && !p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    n.starts_with('.')
                        || n.ends_with(".json")
                        || n.ends_with(".xml")
                        || n.ends_with(".dylib")
                        || n.ends_with(".so")
                        || n.ends_with(".dll")
                        || n.ends_with(".txt")
                        || n.ends_with(".sig")
                        || n.ends_with(".png")
                })
        })
        .collect();
    files.sort();
    match files.len() {
        0 => Err(format!(
            "no prebuilt executable found under --from-build '{}' (expected '{executable}' or `{BUILD_INVENTORY_FILENAME}`)",
            from_build.display()
        )),
        1 => Ok(files.remove(0)),
        _ => Err(format!(
            "ambiguous prebuilt executables under --from-build '{}' ({}): emit `{BUILD_INVENTORY_FILENAME}` via `nv build` or stage only '{executable}'",
            from_build.display(),
            files
                .iter()
                .filter_map(|p| p.file_name().and_then(|n| n.to_str()))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn is_runtime_support_lib(name: &str) -> bool {
    let b = name.as_bytes();
    b.windows(21)
        .any(|w| w.eq_ignore_ascii_case(b"accessibility_windows"))
        || b.windows(18).any(|w| w.eq_ignore_ascii_case(b"nativeview_updater"))
        || (b.len() >= 13 && b[..13].eq_ignore_ascii_case(b"libnv_runtime"))
        || (b.len() >= 10 && b[..10].eq_ignore_ascii_case(b"nv_runtime"))
        || name.eq_ignore_ascii_case("libc++_shared.so")
}

pub(super) fn find_prebuilt_dylib(
    from_build: &Path,
    lib_name: &str,
    target: BuildTarget,
) -> Result<Option<PathBuf>, String> {
    if !from_build.is_dir() {
        return Ok(None);
    }
    let ext = match target {
        BuildTarget::Windows => "dll",
        BuildTarget::Macos => "dylib",
        _ => "so",
    };
    let mut matches: Vec<PathBuf> = fs::read_dir(from_build)
        .map_err(|e| format!("failed to read '{}': {e}", from_build.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().and_then(|e| e.to_str()) == Some(ext)
                && !p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(is_runtime_support_lib)
        })
        .collect();
    matches.sort();
    match matches.len() {
        0 => Ok(None),
        1 => Ok(Some(matches.remove(0))),
        _ => {
            let preferred = [
                format!("lib{lib_name}.{ext}"),
                format!("{lib_name}.{ext}"),
                format!("libnv_app.{ext}"),
                format!("nv_app.{ext}"),
            ];
            let exact: Vec<PathBuf> = matches
                .iter()
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| preferred.iter().any(|cand| cand == n))
                })
                .cloned()
                .collect();
            if exact.len() == 1 {
                Ok(Some(exact[0].clone()))
            } else {
                Err(format!(
                    "ambiguous prebuilt app dylibs under --from-build '{}' ({}): emit `{BUILD_INVENTORY_FILENAME}` via `nv build` to disambiguate",
                    from_build.display(),
                    matches
                        .iter()
                        .filter_map(|p| p.file_name().and_then(|n| n.to_str()))
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            }
        }
    }
}

pub(super) fn find_prebuilt_windows_a11y_dll(from_build: &Path) -> Option<PathBuf> {
    if !from_build.is_dir() {
        return None;
    }
    let candidate = from_build.join("nativeview_accessibility_windows.dll");
    candidate.is_file().then_some(candidate)
}

/// Discovers runtime support libraries staged beside `shell_binary` (or in `Contents/Frameworks/`
/// for an `.app` bundle) when no `BuildInventory` is present.
pub(super) fn find_prebuilt_runtime_libs(
    shell_binary: &Path,
    app_dylib: Option<&Path>,
) -> Vec<PathBuf> {
    let mut exclude = Vec::new();
    if let Some(name) = app_dylib.and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
        exclude.push(name);
    }
    let mut libs = collect_staged_runtime_libs(shell_binary, &exclude);
    // Also check `<bundle>.app/Contents/Frameworks/` if `shell_binary` is inside `Contents/MacOS/`.
    if let Some(macos_dir) = shell_binary.parent()
        && macos_dir.file_name().and_then(|n| n.to_str()) == Some("MacOS")
        && let Some(contents) = macos_dir.parent()
    {
        let fw = contents.join("Frameworks");
        if fw.is_dir() {
            let fake_anchor = fw.join("__anchor__");
            for lib in collect_staged_runtime_libs(&fake_anchor, &exclude) {
                if !libs.iter().any(|existing| existing.file_name() == lib.file_name()) {
                    libs.push(lib);
                }
            }
        }
    }
    libs.sort();
    libs
}

pub(super) fn find_universal_slices(
    from_build: &Path,
    executable: &str,
    lib_name: &str,
) -> Result<DiscoveredUniversalSlices, String> {
    let mut bin_slices = Vec::new();
    let mut dylib_slices = Vec::new();
    let mut runtime_lib_slices: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut host_modules = BTreeSet::new();

    for subdir in ["aarch64", "arm64", "x86_64"] {
        let dir = from_build.join(subdir);
        if !dir.is_dir() {
            continue;
        }
        let inv_opt = BuildInventory::read_optional(&dir)?;
        let bin = if let Some((ref base, ref inv)) = inv_opt {
            inv.executable_path
                .as_deref()
                .map(|p| BuildInventory::resolve_path(base, p))
                .ok_or_else(|| format!("slice inventory in '{}' missing executable_path", dir.display()))?
        } else {
            find_prebuilt_binary(&dir, executable, false)?
        };
        if !bin_slices.contains(&bin) {
            bin_slices.push(bin.clone());
        }
        let dylib = if let Some((ref base, ref inv)) = inv_opt {
            inv.app_dylib_path
                .as_deref()
                .map(|p| BuildInventory::resolve_path(base, p))
        } else {
            find_prebuilt_dylib(&dir, lib_name, BuildTarget::Macos)?
        };
        if let Some(ref d) = dylib
            && !dylib_slices.contains(d)
        {
            dylib_slices.push(d.clone());
        }
        let slice_rt_libs = if let Some((ref base, ref inv)) = inv_opt {
            for m in &inv.host_modules {
                host_modules.insert(m.clone());
            }
            inv.resolved_all_runtime_libs(base)
        } else {
            find_prebuilt_runtime_libs(&bin, dylib.as_deref())
        };
        for rt in slice_rt_libs {
            if let Some(name) = rt.file_name().and_then(|n| n.to_str()) {
                let entry = runtime_lib_slices.entry(name.to_owned()).or_default();
                if !entry.contains(&rt) {
                    entry.push(rt);
                }
            }
        }
    }
    if bin_slices.len() < 2 {
        return Err(format!(
            "--universal with --from-build requires both arm64/aarch64 and x86_64 binaries under '{}' (found {})",
            from_build.display(),
            bin_slices.len()
        ));
    }
    if !dylib_slices.is_empty() && dylib_slices.len() != bin_slices.len() {
        return Err(format!(
            "--universal with --from-build found {} host binary slices but {} app dylib slice(s) under '{}' (all slices must match)",
            bin_slices.len(),
            dylib_slices.len(),
            from_build.display()
        ));
    }
    for (name, slices) in &runtime_lib_slices {
        if slices.len() != bin_slices.len() {
            return Err(format!(
                "--universal with --from-build found runtime library '{name}' in {} of {} slices under '{}' (all slices must match)",
                slices.len(),
                bin_slices.len(),
                from_build.display()
            ));
        }
    }
    Ok(DiscoveredUniversalSlices {
        bin_slices,
        dylib_slices: (!dylib_slices.is_empty()).then_some(dylib_slices),
        runtime_lib_slices,
        host_modules: host_modules.into_iter().collect(),
    })
}

pub(super) fn resolve_target_arch_for_from_build(
    inventory: Option<&BuildInventory>,
    binary: &Path,
    target: BuildTarget,
) -> Result<String, String> {
    if let Some(inv) = inventory {
        return Ok(inv.arch.clone());
    }
    if let Some(detected) = detect_binary_arch(binary) {
        return Ok(detected.to_owned());
    }
    Err(format!(
        "cannot determine target architecture for --from-build '{}' (target={}): emit `{BUILD_INVENTORY_FILENAME}` via `nv build` or supply a native executable with a valid ELF/PE/Mach-O header",
        binary.display(),
        target.as_str()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_workspace_inherited_version_and_rejects_unresolvable() {
        let tmp = tempfile::tempdir().expect("tempdir");
        fs::write(
            tmp.path().join("Cargo.toml"),
            "[workspace]\nmembers = [\"app\"]\n[workspace.package]\nversion = \"3.5.7\"\n",
        )
        .unwrap();
        let app_dir = tmp.path().join("app");
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(
            app_dir.join("Cargo.toml"),
            "[package]\nname = \"ws-app\"\nversion.workspace = true\n",
        )
        .unwrap();
        fs::write(app_dir.join("nativeview.toml"), "[app]\nname = \"WS App\"\n").unwrap();

        let (_, _, info) = load_lightweight_manifest_info(&app_dir, None).expect("workspace ver");
        assert_eq!(info.package_version, "3.5.7");

        let orphan = tempfile::tempdir().expect("orphan");
        fs::write(
            orphan.path().join("Cargo.toml"),
            "[package]\nname = \"orphan\"\nversion.workspace = true\n",
        )
        .unwrap();
        fs::write(orphan.path().join("nativeview.toml"), "[app]\nname = \"Orphan\"\n").unwrap();
        assert!(load_lightweight_manifest_info(orphan.path(), None).is_err());
    }

    #[test]
    fn rejects_ambiguous_prebuilt_dylib_and_detects_elf_arch() {
        let tmp = tempfile::tempdir().expect("tempdir");
        fs::write(tmp.path().join("libalpha.so"), b"a").unwrap();
        fs::write(tmp.path().join("libbeta.so"), b"b").unwrap();
        assert!(find_prebuilt_dylib(tmp.path(), "my_app", BuildTarget::Linux).is_err());

        fs::write(tmp.path().join("libmy_app.so"), b"c").unwrap();
        let found = find_prebuilt_dylib(tmp.path(), "my_app", BuildTarget::Linux)
            .expect("disambiguated")
            .expect("some");
        assert_eq!(found.file_name().unwrap(), "libmy_app.so");

        let elf = tmp.path().join("bin");
        let mut hdr = vec![0u8; 64];
        hdr[0..4].copy_from_slice(b"\x7fELF");
        hdr[5] = 1;
        hdr[18..20].copy_from_slice(&0x003Eu16.to_le_bytes());
        fs::write(&elf, &hdr).unwrap();
        assert_eq!(detect_binary_arch(&elf), Some("x86_64"));
        assert_eq!(parse_windows_arch("x64").unwrap(), WindowsArch::X64);
        assert_eq!(parse_windows_arch("arm64").unwrap(), WindowsArch::Arm64);
    }
}
