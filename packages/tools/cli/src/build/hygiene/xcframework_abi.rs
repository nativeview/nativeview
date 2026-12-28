//! Swift XCFramework ABI stability helpers & validators (`BUILD_LIBRARY_FOR_DISTRIBUTION=YES`,
//! `SKIP_INSTALL=NO`, and `.swiftinterface` textual module interface verification).
//!
//! Prebuilt Swift `.xcframework` archives built without `BUILD_LIBRARY_FOR_DISTRIBUTION=YES`
//! emit binary `.swiftmodule` files locked to a single Xcode/Swift compiler version, breaking
//! downstream apps on newer Xcode releases.

use std::fs;
use std::path::{Path, PathBuf};

/// Canonical Xcode build settings required on every distributed Swift XCFramework archive slice.
#[cfg(test)]
pub(crate) const SWIFT_XCFRAMEWORK_ARCHIVE_SETTINGS: &[(&str, &str)] = &[
    ("BUILD_LIBRARY_FOR_DISTRIBUTION", "YES"),
    ("SKIP_INSTALL", "NO"),
];

/// Specification for archiving one platform slice of a distributed Swift `.xcframework`.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SwiftXcframeworkSliceSpec<'a> {
    pub project_or_workspace: &'a Path,
    pub is_workspace: bool,
    pub scheme: &'a str,
    pub configuration: &'a str,
    pub destination: &'a str,
    pub archive_path: &'a Path,
}

/// Builds deterministic `xcodebuild archive` arguments for one distributed Swift framework slice,
/// unconditionally setting `BUILD_LIBRARY_FOR_DISTRIBUTION=YES` and `SKIP_INSTALL=NO`.
#[cfg(test)]
pub(crate) fn build_swift_xcframework_archive_args(
    spec: &SwiftXcframeworkSliceSpec<'_>,
) -> Vec<String> {
    let mut args = vec!["archive".to_owned()];
    if spec.is_workspace {
        args.push("-workspace".to_owned());
    } else {
        args.push("-project".to_owned());
    }
    args.push(spec.project_or_workspace.display().to_string());
    args.push("-scheme".to_owned());
    args.push(spec.scheme.to_owned());
    args.push("-configuration".to_owned());
    args.push(spec.configuration.to_owned());
    args.push("-destination".to_owned());
    args.push(spec.destination.to_owned());
    args.push("-archivePath".to_owned());
    args.push(spec.archive_path.display().to_string());
    for &(key, val) in SWIFT_XCFRAMEWORK_ARCHIVE_SETTINGS {
        args.push(format!("{key}={val}"));
    }
    args
}

/// Validates that an `xcodebuild archive` argument list for a distributed Swift XCFramework
/// specifies `BUILD_LIBRARY_FOR_DISTRIBUTION=YES` and `SKIP_INSTALL=NO` as their final values.
#[cfg(test)]
pub(crate) fn validate_swift_xcframework_archive_args(args: &[String]) -> Result<(), String> {
    for &(key, expected) in SWIFT_XCFRAMEWORK_ARCHIVE_SETTINGS {
        let prefix = format!("{key}=");
        let effective = args
            .iter()
            .filter_map(|a| a.strip_prefix(&prefix))
            .next_back();
        match effective {
            Some(val) if val == expected => {}
            Some(other) => {
                return Err(format!(
                    "Swift XCFramework ABI stability check failed: `{key}={other}` (expected `{key}={expected}`); \
                     distributed Swift xcframeworks must enable library evolution so they remain compatible across Xcode versions"
                ));
            }
            None => {
                return Err(format!(
                    "Swift XCFramework ABI stability check failed: missing `{key}={expected}` in xcodebuild archive invocation; \
                     distributed Swift xcframeworks must pass BUILD_LIBRARY_FOR_DISTRIBUTION=YES and SKIP_INSTALL=NO"
                ));
            }
        }
    }
    Ok(())
}

/// Validates an assembled `.xcframework` bundle on disk for Swift ABI stability:
/// - Verifies `Info.plist` exists at the XCFramework root.
/// - For any slice containing a `.swiftmodule` directory (i.e. a Swift framework slice), verifies
///   at least one `.swiftinterface` textual module interface file is present (proving it was
///   compiled with `BUILD_LIBRARY_FOR_DISTRIBUTION=YES`).
/// - Pure C / Objective-C / Rust XCFrameworks (no `.swiftmodule` directory) pass cleanly.
pub(crate) fn validate_xcframework_swift_abi_stability(xcframework_dir: &Path) -> Result<(), String> {
    if !xcframework_dir.is_dir() {
        return Err(format!(
            "XCFramework does not exist or is not a directory: '{}'",
            xcframework_dir.display()
        ));
    }
    let root_plist = xcframework_dir.join("Info.plist");
    if !root_plist.is_file() {
        return Err(format!(
            "XCFramework '{}' is missing root Info.plist",
            xcframework_dir.display()
        ));
    }

    let mut swiftmodule_dirs = Vec::new();
    collect_swiftmodule_dirs(xcframework_dir, &mut swiftmodule_dirs)?;
    swiftmodule_dirs.sort();

    let mut missing_interfaces: Vec<String> = Vec::new();
    for sm_dir in swiftmodule_dirs {
        let mut public_arches = std::collections::BTreeSet::new();
        let mut binary_arches = std::collections::BTreeSet::new();
        for entry in fs::read_dir(&sm_dir)
            .map_err(|e| format!("failed to read '{}': {e}", sm_dir.display()))?
            .flatten()
        {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if let Some(stem) = name.strip_suffix(".swiftinterface") {
                if !stem.ends_with(".private") && !stem.ends_with(".package") && !stem.is_empty() {
                    public_arches.insert(stem.to_owned());
                }
            } else if let Some(stem) = name.strip_suffix(".swiftmodule")
                && !stem.is_empty()
            {
                binary_arches.insert(stem.to_owned());
            }
        }
        if public_arches.is_empty() {
            missing_interfaces.push(format!("{} (no public .swiftinterface found)", sm_dir.display()));
        } else {
            for arch in &binary_arches {
                if !public_arches.contains(arch) {
                    missing_interfaces.push(format!(
                        "{} (missing public `{arch}.swiftinterface`)",
                        sm_dir.display()
                    ));
                }
            }
        }
    }

    if missing_interfaces.is_empty() {
        return Ok(());
    }

    let mut msg = format!(
        "Swift XCFramework ABI stability check failed for '{}': Swift module(s) lack public `.swiftinterface` files (locked to a single Xcode/Swift compiler version):\n",
        xcframework_dir.display()
    );
    for detail in missing_interfaces {
        msg.push_str(&format!("  - {detail}\n"));
    }
    msg.push_str(
        "Fix: archive every distributed Swift framework slice with `BUILD_LIBRARY_FOR_DISTRIBUTION=YES` and `SKIP_INSTALL=NO`.",
    );
    Err(msg)
}

fn collect_swiftmodule_dirs(root: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(root)
        .map_err(|e| format!("failed to read '{}': {e}", root.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        if p.extension().and_then(|e| e.to_str()) == Some("swiftmodule") {
            out.push(p);
        } else {
            collect_swiftmodule_dirs(&p, out)?;
        }
    }
    Ok(())
}
