//! Lightweight manifest version resolution, native ELF/PE/Mach-O architecture detection, and
//! unambiguous prebuilt binary/dylib discovery for `nv package --from-build`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest, WindowsArch};

use crate::build::package::inventory::{BuildInventory, BUILD_INVENTORY_FILENAME};
use crate::build::target::BuildTarget;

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
    let bytes = fs::read(path).ok()?;
    if bytes.len() >= 20 && &bytes[0..4] == b"\x7fELF" {
        let machine = match bytes[5] {
            1 => u16::from_le_bytes([bytes[18], bytes[19]]),
            2 => u16::from_be_bytes([bytes[18], bytes[19]]),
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
    if bytes.len() >= 64 && &bytes[0..2] == b"MZ" {
        let pe_off = u32::from_le_bytes([bytes[60], bytes[61], bytes[62], bytes[63]]) as usize;
        if bytes.get(pe_off..pe_off + 4) == Some(b"PE\0\0") && bytes.len() >= pe_off + 6 {
            let machine = u16::from_le_bytes([bytes[pe_off + 4], bytes[pe_off + 5]]);
            return match machine {
                0x8664 => Some("x86_64"),
                0xAA64 => Some("aarch64"),
                0x014C => Some("x86"),
                _ => None,
            };
        }
        return None;
    }
    if bytes.len() >= 8 {
        let magic = [bytes[0], bytes[1], bytes[2], bytes[3]];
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
                u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]])
            }
            [0xFE, 0xED, 0xFA, 0xCF] | [0xFE, 0xED, 0xFA, 0xCE] => {
                u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]])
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
        || (b.len() >= 13 && b[..13].eq_ignore_ascii_case(b"libnv_runtime"))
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

pub(super) fn find_universal_slices(
    from_build: &Path,
    executable: &str,
    lib_name: &str,
) -> Result<(Vec<PathBuf>, Option<Vec<PathBuf>>), String> {
    let mut bin_slices = Vec::new();
    let mut dylib_slices = Vec::new();
    for subdir in ["aarch64", "arm64", "x86_64"] {
        let dir = from_build.join(subdir);
        if !dir.is_dir() {
            continue;
        }
        let bin = if let Some((base, inv)) = BuildInventory::read_optional(&dir)? {
            inv.executable_path
                .as_deref()
                .map(|p| BuildInventory::resolve_path(&base, p))
                .ok_or_else(|| format!("slice inventory in '{}' missing executable_path", dir.display()))?
        } else {
            find_prebuilt_binary(&dir, executable, false)?
        };
        if !bin_slices.contains(&bin) {
            bin_slices.push(bin);
        }
        let dylib = if let Some((base, inv)) = BuildInventory::read_optional(&dir)? {
            inv.app_dylib_path
                .as_deref()
                .map(|p| BuildInventory::resolve_path(&base, p))
        } else {
            find_prebuilt_dylib(&dir, lib_name, BuildTarget::Macos)?
        };
        if let Some(d) = dylib
            && !dylib_slices.contains(&d)
        {
            dylib_slices.push(d);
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
    Ok((bin_slices, (!dylib_slices.is_empty()).then_some(dylib_slices)))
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
