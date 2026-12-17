//! Host environment probes (`xcrun`, `xcodebuild`, ABI headers),
//! prerequisite checks, and `nv doctor` reporting for Apple Tier-3 SDKs.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::apple::tier3::{AppleTier3Target, NV_ABI_HEADER_FILE, NV_MODULE_MAP_FILE, NV_TABLES_HEADER_FILE};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingPrerequisite {
    Sdk(AppleTier3Target),
    Xcodebuild,
    AbiHeader,
    ModuleMap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrerequisiteIssue {
    pub kind: MissingPrerequisite,
    pub summary: String,
    pub remediation: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdkProbeStatus {
    pub target: AppleTier3Target,
    pub sdk_path: Option<PathBuf>,
}

/// Environment probe abstraction for `xcrun`, `xcodebuild`, and header checks.
pub trait EnvironmentProbe {
    fn sdk_path(&self, sdk_name: &str) -> Option<PathBuf>;
    fn has_xcodebuild(&self) -> bool;
    fn file_exists(&self, path: &Path) -> bool;
}

/// Live host probe backed by `xcrun`, `xcodebuild`, and `std::path::Path`.
pub struct SystemProbe;

impl EnvironmentProbe for SystemProbe {
    fn sdk_path(&self, sdk_name: &str) -> Option<PathBuf> {
        let out = Command::new("xcrun")
            .args(["--sdk", sdk_name, "--show-sdk-path"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!path.is_empty()).then(|| PathBuf::from(path))
    }



    fn has_xcodebuild(&self) -> bool {
        Command::new("xcodebuild")
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn file_exists(&self, path: &Path) -> bool {
        path.is_file()
    }
}

/// Validates all host prerequisites required to execute a Tier-3 build plan.
pub fn check_prerequisites(
    targets: &[AppleTier3Target],
    needs_xcframework: bool,
    headers_dir: &Path,
    probe: &dyn EnvironmentProbe,
) -> Vec<PrerequisiteIssue> {
    let mut issues = Vec::new();
    for &target in targets {
        let spec = target.spec();
        if probe.sdk_path(spec.sdk_name).is_none() {
            let platform = spec.family.xcode_download_name();
            issues.push(PrerequisiteIssue {
                kind: MissingPrerequisite::Sdk(target),
                summary: format!(
                    "Apple SDK '{}' for target '{}' ({}) was not found via xcrun",
                    spec.sdk_name, spec.cli_name, spec.rust_triple
                ),
                remediation: format!(
                    "On macOS with Xcode installed, run: xcodebuild -downloadPlatform {platform}"
                ),
            });
        }
    }
    if needs_xcframework {
        if !probe.has_xcodebuild() {
            issues.push(PrerequisiteIssue {
                kind: MissingPrerequisite::Xcodebuild,
                summary: "xcodebuild was not found (required for -create-xcframework)".into(),
                remediation: "Install Xcode and run: sudo xcode-select -s /Applications/Xcode.app/Contents/Developer".into(),
            });
        }
        // Both headers the `CNvAbi` module map exports.
        for header in [NV_ABI_HEADER_FILE, NV_TABLES_HEADER_FILE] {
            let header_path = headers_dir.join(header);
            if !probe.file_exists(&header_path) {
                issues.push(PrerequisiteIssue {
                    kind: MissingPrerequisite::AbiHeader,
                    summary: format!("generated C ABI header not found at '{}'", header_path.display()),
                    remediation: "Run: cargo run --locked -p nativeview-xtask -- codegen abi (or `nv sdk install` for prebuilt SDK headers)".into(),
                });
            }
        }
        // Without a module map the `.xcframework` cannot be imported from Swift (`import CNvAbi`).
        let module_map = headers_dir.join(NV_MODULE_MAP_FILE);
        if !probe.file_exists(&module_map) {
            issues.push(PrerequisiteIssue {
                kind: MissingPrerequisite::ModuleMap,
                summary: format!("Clang module map not found at '{}'", module_map.display()),
                remediation: "Pass --headers pointing at a directory with a `module.modulemap` declaring `CNvAbi` (packages/core/host-cxx/include has one)".into(),
            });
        }
    }
    issues
}

/// Probes all 6 Apple Tier-3 Xcode SDKs (reused by `nv doctor`).
pub fn probe_all_tier3_sdks(probe: &dyn EnvironmentProbe) -> Vec<SdkProbeStatus> {
    AppleTier3Target::ALL
        .iter()
        .map(|&target| SdkProbeStatus {
            target,
            sdk_path: probe.sdk_path(target.spec().sdk_name),
        })
        .collect()
}

/// Formats the Apple Tier-3 SDK readiness section for `nv doctor`.
pub fn format_tier3_doctor_section(probe: &dyn EnvironmentProbe) -> String {
    let mut out = String::from("\n  Apple Tier-3 SDKs (tvOS / visionOS / watchOS):\n");
    for status in probe_all_tier3_sdks(probe) {
        let spec = status.target.spec();
        match status.sdk_path {
            Some(path) => out.push_str(&format!(
                "  [OK]   {:<14} ({:<16} min {}) {}\n",
                spec.cli_name,
                spec.sdk_name,
                spec.min_os_version,
                path.display()
            )),
            None => out.push_str(&format!(
                "  [MISS] {:<14} ({:<16} min {}) xcrun --sdk {} not found\n",
                spec.cli_name, spec.sdk_name, spec.min_os_version, spec.sdk_name
            )),
        }
    }
    out
}
