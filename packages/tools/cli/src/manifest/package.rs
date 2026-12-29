//! Declarative `[package]` and `[package.{macos,windows,linux,android,ios,web}]` sections of
//! `nativeview.toml` (`#[serde(deny_unknown_fields)]`).
//!
//! Secrets and signing identities are never stored directly; any secret or identity reference uses
//! a validated `*_env` variable name.

use serde::Deserialize;

use super::validate::{
    validate_env_var_name, validate_http_url, validate_non_empty_label, validate_rel_asset_path,
    validate_single_filename,
};
use super::ManifestError;

const MACOS_FORMATS: &[&str] = &["app", "dmg", "pkg", "tar.zst"];
const WINDOWS_FORMATS: &[&str] = &["msix", "appinstaller", "zip", "exe"];
const LINUX_FORMATS: &[&str] = &["appimage", "deb", "rpm", "tar.zst"];
const ANDROID_FORMATS: &[&str] = &["apk", "aab"];
const IOS_FORMATS: &[&str] = &["xcarchive", "ipa", "sim-zip", "app-clip"];
const WEB_FORMATS: &[&str] = &["pwa", "extension", "sw-manifest", "tar.zst", "zip"];

/// Windows `.exe` installer builder selected in `[package.windows].installer_tool`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WindowsInstallerTool {
    /// Automatically choose the best available installer generator (`stub` when no external tool is installed).
    #[default]
    Auto,
    /// Pure-Rust self-extracting installer stub.
    Stub,
    /// NSIS (`makensis`) installer script backend.
    Nsis,
    /// Inno Setup (`iscc`) installer script backend.
    Inno,
}

impl WindowsInstallerTool {
    /// Parses a `[package.windows].installer_tool` value (`"auto"`, `"stub"`, `"nsis"`, or `"inno"`).
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("auto") {
            Ok(Self::Auto)
        } else if trimmed.eq_ignore_ascii_case("stub") {
            Ok(Self::Stub)
        } else if trimmed.eq_ignore_ascii_case("nsis") {
            Ok(Self::Nsis)
        } else if trimmed.eq_ignore_ascii_case("inno") {
            Ok(Self::Inno)
        } else {
            Err(ManifestError::InvalidField {
                field: "package.windows.installer_tool",
                reason: format!(
                    "invalid installer tool '{raw}' (expected one of: auto, stub, nsis, inno)"
                ),
            })
        }
    }

    /// Returns the canonical lowercase spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Stub => "stub",
            Self::Nsis => "nsis",
            Self::Inno => "inno",
        }
    }
}

/// Windows installer target scope declared in `[package.windows].installer_scope`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WindowsInstallerScope {
    /// Install per-user under `%LOCALAPPDATA%` without UAC elevation.
    #[default]
    PerUser,
    /// Install system-wide under `%ProgramFiles%` (requires elevation).
    PerMachine,
}

impl WindowsInstallerScope {
    /// Parses a `[package.windows].installer_scope` value (`"per-user"` or `"per-machine"`).
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("per-user")
            || trimmed.eq_ignore_ascii_case("per_user")
            || trimmed.eq_ignore_ascii_case("user")
        {
            Ok(Self::PerUser)
        } else if trimmed.eq_ignore_ascii_case("per-machine")
            || trimmed.eq_ignore_ascii_case("per_machine")
            || trimmed.eq_ignore_ascii_case("machine")
        {
            Ok(Self::PerMachine)
        } else {
            Err(ManifestError::InvalidField {
                field: "package.windows.installer_scope",
                reason: format!(
                    "invalid installer scope '{raw}' (expected one of: per-user, per-machine)"
                ),
            })
        }
    }

    /// Returns the canonical kebab-case spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PerUser => "per-user",
            Self::PerMachine => "per-machine",
        }
    }
}

/// iOS `xcodebuild -exportArchive` distribution method declared in `[package.ios].export_method`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum IosExportMethod {
    /// App Store Connect / TestFlight distribution (`app-store-connect`).
    #[default]
    AppStoreConnect,
    /// Ad-hoc device distribution (`ad-hoc`).
    AdHoc,
    /// Development device distribution (`development`).
    Development,
    /// Apple Developer Enterprise Program distribution (`enterprise`).
    Enterprise,
}

impl IosExportMethod {
    /// Parses an `[package.ios].export_method` value.
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("app-store-connect")
            || trimmed.eq_ignore_ascii_case("app-store")
        {
            Ok(Self::AppStoreConnect)
        } else if trimmed.eq_ignore_ascii_case("ad-hoc") {
            Ok(Self::AdHoc)
        } else if trimmed.eq_ignore_ascii_case("development") {
            Ok(Self::Development)
        } else if trimmed.eq_ignore_ascii_case("enterprise") {
            Ok(Self::Enterprise)
        } else {
            Err(ManifestError::InvalidField {
                field: "package.ios.export_method",
                reason: format!(
                    "invalid iOS export method '{raw}' (expected one of: app-store-connect, ad-hoc, development, enterprise)"
                ),
            })
        }
    }

    /// Returns the canonical `xcodebuild` `ExportOptions.plist` method spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AppStoreConnect => "app-store-connect",
            Self::AdHoc => "ad-hoc",
            Self::Development => "development",
            Self::Enterprise => "enterprise",
        }
    }
}

/// Web Service Worker caching strategy declared in `[package.web].sw_strategy`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WebSwStrategy {
    /// Serve cached assets immediately and update in the background.
    #[default]
    StaleWhileRevalidate,
    /// Serve from cache first and fall back to network on miss.
    CacheFirst,
    /// Fetch from network first and fall back to cache when offline.
    NetworkFirst,
}

impl WebSwStrategy {
    /// Parses a `[package.web].sw_strategy` value.
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("stale-while-revalidate") {
            Ok(Self::StaleWhileRevalidate)
        } else if trimmed.eq_ignore_ascii_case("cache-first") {
            Ok(Self::CacheFirst)
        } else if trimmed.eq_ignore_ascii_case("network-first") {
            Ok(Self::NetworkFirst)
        } else {
            Err(ManifestError::InvalidField {
                field: "package.web.sw_strategy",
                reason: format!(
                    "invalid service worker strategy '{raw}' (expected one of: stale-while-revalidate, cache-first, network-first)"
                ),
            })
        }
    }

    /// Returns the canonical kebab-case spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StaleWhileRevalidate => "stale-while-revalidate",
            Self::CacheFirst => "cache-first",
            Self::NetworkFirst => "network-first",
        }
    }
}

/// `[package.macos]` packaging configuration.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MacosPackageSection {
    /// Packaging formats to produce (`app`, `dmg`, `pkg`, `tar.zst`).
    pub formats: Vec<String>,
    /// Produce universal (`arm64` + `x86_64`) binaries via `lipo`.
    pub universal: bool,
    /// Optional `.pkg` install location (e.g. `"/Applications"`).
    pub pkg_install_location: Option<String>,
    /// Optional relative directory containing `.pkg` `preinstall` / `postinstall` scripts.
    pub pkg_scripts_dir: Option<String>,
    /// Env var holding the `Developer ID Installer` signing identity for `productsign`.
    pub pkg_identity_env: Option<String>,
}

/// `[package.windows]` packaging configuration.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WindowsPackageSection {
    /// Packaging formats to produce (`msix`, `appinstaller`, `zip`, `exe`).
    pub formats: Vec<String>,
    /// Public HTTPS URI where the `.appinstaller` XML will be hosted.
    pub appinstaller_uri: Option<String>,
    /// Public HTTPS URI where the `.msix` package will be hosted.
    pub appinstaller_msix_uri: Option<String>,
    /// MSIX AppInstaller `HoursBetweenUpdateChecks` (0..=255; default 24 when omitted).
    pub appinstaller_hours_between_checks: Option<u32>,
    /// `.exe` installer builder (`auto`, `stub`, `nsis`, or `inno`).
    pub installer_tool: WindowsInstallerTool,
    /// `.exe` installer target scope (`per-user` or `per-machine`).
    pub installer_scope: WindowsInstallerScope,
    /// Optional relative path to a license file displayed by the installer.
    pub license: Option<String>,
}

/// `[package.linux]` packaging configuration.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LinuxPackageSection {
    /// Packaging formats to produce (`appimage`, `deb`, `rpm`, `tar.zst`).
    pub formats: Vec<String>,
    /// Maintainer metadata for `.deb` / `.rpm` packages (e.g. `"Acme <ops@example.com>"`).
    pub maintainer: Option<String>,
    /// SPDX license identifier for `.deb` / `.rpm` metadata.
    pub license: Option<String>,
    /// Project homepage URL for `.deb` / `.rpm` metadata.
    pub homepage: Option<String>,
    /// One-line package summary / description.
    pub summary: Option<String>,
    /// Debian `Depends:` package constraints.
    pub depends_deb: Vec<String>,
    /// RPM `Requires:` package constraints.
    pub depends_rpm: Vec<String>,
    /// Debian `Section:` category (e.g. `"utils"`, `"graphics"`).
    pub section: Option<String>,
}

/// `[package.android]` packaging configuration.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AndroidPackageSection {
    /// Packaging formats to produce (`apk`, `aab`).
    pub formats: Vec<String>,
}

/// `[package.ios]` packaging configuration.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IosPackageSection {
    /// Packaging formats to produce (`xcarchive`, `ipa`, `sim-zip`, `app-clip`).
    pub formats: Vec<String>,
    /// `xcodebuild -exportArchive` distribution method.
    pub export_method: IosExportMethod,
    /// When `true`, emits `testFlightInternalTestingOnly = true` in `ExportOptions.plist` (default `false`).
    pub testflight_internal_only: bool,
}

/// `[package.web]` packaging configuration.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WebPackageSection {
    /// Packaging formats to produce (`pwa`, `extension`, `sw-manifest`, `tar.zst`, `zip`).
    pub formats: Vec<String>,
    /// Service Worker asset caching strategy.
    pub sw_strategy: WebSwStrategy,
    /// Optional Service Worker cache storage name prefix.
    pub sw_cache_prefix: Option<String>,
}

/// Root `[package]` section of `nativeview.toml`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PackageSection {
    /// Optional base filename stem for generated distributable artifacts.
    pub artifact_name: Option<String>,
    /// macOS packaging options (`[package.macos]`).
    pub macos: MacosPackageSection,
    /// Windows packaging options (`[package.windows]`).
    pub windows: WindowsPackageSection,
    /// Linux packaging options (`[package.linux]`).
    pub linux: LinuxPackageSection,
    /// Android packaging options (`[package.android]`).
    pub android: AndroidPackageSection,
    /// iOS packaging options (`[package.ios]`).
    pub ios: IosPackageSection,
    /// Web packaging options (`[package.web]`).
    pub web: WebPackageSection,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawPackageSection {
    artifact_name: Option<String>,
    #[serde(default)]
    macos: RawMacosPackageSection,
    #[serde(default)]
    windows: RawWindowsPackageSection,
    #[serde(default)]
    linux: RawLinuxPackageSection,
    #[serde(default)]
    android: RawAndroidPackageSection,
    #[serde(default)]
    pub(super) ios: RawIosPackageSection,
    #[serde(default)]
    web: RawWebPackageSection,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMacosPackageSection {
    #[serde(default)]
    formats: Vec<String>,
    #[serde(default)]
    universal: bool,
    pkg_install_location: Option<String>,
    pkg_scripts_dir: Option<String>,
    pkg_identity_env: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWindowsPackageSection {
    #[serde(default)]
    formats: Vec<String>,
    appinstaller_uri: Option<String>,
    appinstaller_msix_uri: Option<String>,
    appinstaller_hours_between_checks: Option<u32>,
    installer_tool: Option<String>,
    installer_scope: Option<String>,
    license: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLinuxPackageSection {
    #[serde(default)]
    formats: Vec<String>,
    maintainer: Option<String>,
    license: Option<String>,
    homepage: Option<String>,
    summary: Option<String>,
    #[serde(default)]
    depends_deb: Vec<String>,
    #[serde(default)]
    depends_rpm: Vec<String>,
    section: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAndroidPackageSection {
    #[serde(default)]
    formats: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawIosPackageSection {
    #[serde(default)]
    formats: Vec<String>,
    export_method: Option<String>,
    pub(super) testflight_internal_only: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWebPackageSection {
    #[serde(default)]
    formats: Vec<String>,
    sw_strategy: Option<String>,
    sw_cache_prefix: Option<String>,
}

fn validate_format_list(
    field: &'static str,
    raw: Vec<String>,
    allowed: &[&str],
) -> Result<Vec<String>, ManifestError> {
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let trimmed = validate_non_empty_label(field, &item)?;
        let Some(&canonical) = allowed.iter().find(|&&cand| cand.eq_ignore_ascii_case(&trimmed))
        else {
            return Err(ManifestError::InvalidField {
                field,
                reason: format!(
                    "unsupported format '{trimmed}' (expected one of: {})",
                    allowed.join(", ")
                ),
            });
        };
        if !out.iter().any(|existing: &String| existing == canonical) {
            out.push(canonical.to_owned());
        }
    }
    Ok(out)
}

fn validate_pkg_install_location(raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label("package.macos.pkg_install_location", raw)?;
    if !trimmed.starts_with('/') || trimmed.contains("..") || trimmed.contains('\\') {
        return Err(ManifestError::InvalidField {
            field: "package.macos.pkg_install_location",
            reason: format!(
                "invalid install location '{trimmed}' (expected an absolute POSIX path without '..')"
            ),
        });
    }
    Ok(trimmed)
}

fn validate_label_list(
    field: &'static str,
    raw: Vec<String>,
) -> Result<Vec<String>, ManifestError> {
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let clean = validate_non_empty_label(field, &item)?;
        if !out.contains(&clean) {
            out.push(clean);
        }
    }
    Ok(out)
}

pub(super) fn parse_package_section(
    raw: Option<RawPackageSection>,
) -> Result<PackageSection, ManifestError> {
    let Some(raw) = raw else {
        return Ok(PackageSection::default());
    };

    let artifact_name = raw
        .artifact_name
        .as_deref()
        .map(|v| validate_single_filename("package.artifact_name", v))
        .transpose()?;

    let macos = MacosPackageSection {
        formats: validate_format_list("package.macos.formats", raw.macos.formats, MACOS_FORMATS)?,
        universal: raw.macos.universal,
        pkg_install_location: raw
            .macos
            .pkg_install_location
            .as_deref()
            .map(validate_pkg_install_location)
            .transpose()?,
        pkg_scripts_dir: raw
            .macos
            .pkg_scripts_dir
            .as_deref()
            .map(|v| validate_rel_asset_path("package.macos.pkg_scripts_dir", v))
            .transpose()?,
        pkg_identity_env: raw
            .macos
            .pkg_identity_env
            .as_deref()
            .map(|v| validate_env_var_name("package.macos.pkg_identity_env", v))
            .transpose()?,
    };

    if let Some(hours) = raw.windows.appinstaller_hours_between_checks
        && hours > 255
    {
        return Err(ManifestError::InvalidField {
            field: "package.windows.appinstaller_hours_between_checks",
            reason: format!(
                "invalid hours value {hours} (MSIX AppInstaller schema requires 0..=255)"
            ),
        });
    }
    let windows = WindowsPackageSection {
        formats: validate_format_list(
            "package.windows.formats",
            raw.windows.formats,
            WINDOWS_FORMATS,
        )?,
        appinstaller_uri: raw
            .windows
            .appinstaller_uri
            .as_deref()
            .map(|v| validate_http_url("package.windows.appinstaller_uri", v))
            .transpose()?,
        appinstaller_msix_uri: raw
            .windows
            .appinstaller_msix_uri
            .as_deref()
            .map(|v| validate_http_url("package.windows.appinstaller_msix_uri", v))
            .transpose()?,
        appinstaller_hours_between_checks: raw.windows.appinstaller_hours_between_checks,
        installer_tool: match raw.windows.installer_tool.as_deref() {
            Some(v) => WindowsInstallerTool::parse(v)?,
            None => WindowsInstallerTool::Auto,
        },
        installer_scope: match raw.windows.installer_scope.as_deref() {
            Some(v) => WindowsInstallerScope::parse(v)?,
            None => WindowsInstallerScope::PerUser,
        },
        license: raw
            .windows
            .license
            .as_deref()
            .map(|v| validate_rel_asset_path("package.windows.license", v))
            .transpose()?,
    };

    let linux = LinuxPackageSection {
        formats: validate_format_list("package.linux.formats", raw.linux.formats, LINUX_FORMATS)?,
        maintainer: raw
            .linux
            .maintainer
            .as_deref()
            .map(|v| validate_non_empty_label("package.linux.maintainer", v))
            .transpose()?,
        license: raw
            .linux
            .license
            .as_deref()
            .map(|v| validate_non_empty_label("package.linux.license", v))
            .transpose()?,
        homepage: raw
            .linux
            .homepage
            .as_deref()
            .map(|v| validate_http_url("package.linux.homepage", v))
            .transpose()?,
        summary: raw
            .linux
            .summary
            .as_deref()
            .map(|v| validate_non_empty_label("package.linux.summary", v))
            .transpose()?,
        depends_deb: validate_label_list("package.linux.depends_deb", raw.linux.depends_deb)?,
        depends_rpm: validate_label_list("package.linux.depends_rpm", raw.linux.depends_rpm)?,
        section: raw
            .linux
            .section
            .as_deref()
            .map(|v| validate_non_empty_label("package.linux.section", v))
            .transpose()?,
    };

    let android = AndroidPackageSection {
        formats: validate_format_list(
            "package.android.formats",
            raw.android.formats,
            ANDROID_FORMATS,
        )?,
    };

    let ios_export_method = match raw.ios.export_method.as_deref() {
        Some(v) => IosExportMethod::parse(v)?,
        None => IosExportMethod::AppStoreConnect,
    };
    let pkg_internal = raw.ios.testflight_internal_only.unwrap_or(false);
    if pkg_internal && ios_export_method != IosExportMethod::AppStoreConnect {
        return Err(ManifestError::InvalidField {
            field: "package.ios.testflight_internal_only",
            reason: format!(
                "testflight_internal_only requires export_method = \"app-store-connect\" (got \"{}\")",
                ios_export_method.as_str()
            ),
        });
    }
    let ios = IosPackageSection {
        formats: validate_format_list("package.ios.formats", raw.ios.formats, IOS_FORMATS)?,
        export_method: ios_export_method,
        testflight_internal_only: pkg_internal,
    };

    let web = WebPackageSection {
        formats: validate_format_list("package.web.formats", raw.web.formats, WEB_FORMATS)?,
        sw_strategy: match raw.web.sw_strategy.as_deref() {
            Some(v) => WebSwStrategy::parse(v)?,
            None => WebSwStrategy::StaleWhileRevalidate,
        },
        sw_cache_prefix: raw
            .web
            .sw_cache_prefix
            .as_deref()
            .map(|v| validate_single_filename("package.web.sw_cache_prefix", v))
            .transpose()?,
    };

    Ok(PackageSection { artifact_name, macos, windows, linux, android, ios, web })
}
