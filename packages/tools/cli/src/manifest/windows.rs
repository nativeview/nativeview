//! `[windows]` section and the MSIX `Package.appxmanifest` emitter.
//!
//! ```toml
//! [windows]
//! publisher = "CN=Contoso Ltd, O=Contoso Ltd, C=US"   # must match the signing certificate
//! publisher_display_name = "Contoso"
//!
//! [windows.capabilities]          # escape hatch, applied after [permissions]
//! "rescap:broadFileSystemAccess" = true
//! internetClient = false           # drop a capability [permissions] added
//! ```

use std::collections::{BTreeMap, BTreeSet};

use nativeview_codegen::xml_escape;
use serde::Deserialize;

use super::types::{ManifestAppInfo, ManifestError, NvManifest};
use super::validate_non_empty_label;

/// Default `TargetDeviceFamily MinVersion` (Windows 10 1809, the first release with the MSIX
/// desktop features the shells use).
pub const DEFAULT_WINDOWS_MIN_VERSION: &str = "10.0.17763.0";
/// Default `TargetDeviceFamily MaxVersionTested` (Windows 11 24H2).
pub const DEFAULT_WINDOWS_MAX_VERSION_TESTED: &str = "10.0.26100.0";

/// XML element family a capability is declared with; the declaration order inside
/// `<Capabilities>` follows this enum (the schema requires `DeviceCapability` last).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WindowsCapabilityKind {
    /// `<Capability Name="…" />` (foundation namespace).
    General,
    /// `<uap:Capability Name="…" />`.
    Uap,
    /// `<rescap:Capability Name="…" />` (restricted; Store review required).
    Restricted,
    /// `<DeviceCapability Name="…" />`.
    Device,
}

/// One Windows package capability, e.g. `DeviceCapability webcam`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowsCapability {
    /// Element family the capability is declared with.
    pub kind: WindowsCapabilityKind,
    /// Capability name as Windows spells it, e.g. `"webcam"`.
    pub name: String,
}

const KNOWN: &[(WindowsCapabilityKind, &[&str])] = &[
    (
        WindowsCapabilityKind::General,
        &["internetClient", "internetClientServer", "privateNetworkClientServer", "allJoyn", "codeGeneration"],
    ),
    (
        WindowsCapabilityKind::Uap,
        &[
            "picturesLibrary", "videosLibrary", "musicLibrary", "documentsLibrary",
            "removableStorage", "contacts", "appointments", "phoneCall", "userAccountInformation",
            "enterpriseAuthentication", "sharedUserCertificates", "objects3D", "voipCall", "chat",
        ],
    ),
    (
        WindowsCapabilityKind::Restricted,
        &["runFullTrust", "broadFileSystemAccess", "unvirtualizedResources", "confirmAppClose", "packageManagement"],
    ),
    (
        WindowsCapabilityKind::Device,
        &[
            "webcam", "microphone", "location", "bluetooth", "proximity", "activity", "radios",
            "serialcommunication", "usb", "humaninterfacedevice", "wiFiControl", "gazeInput",
            "lowLevel", "pointOfService",
        ],
    ),
];

impl WindowsCapability {
    /// Parses `webcam` (a known name) or an explicit `uap:` / `rescap:` / `device:` /
    /// `general:` prefix for names this table does not know yet.
    pub fn parse(spec: &str) -> Result<Self, ManifestError> {
        let invalid = |reason: String| ManifestError::InvalidField { field: "windows.capabilities", reason };
        let (kind, name) = match spec.split_once(':') {
            Some((prefix, name)) => {
                let kind = match prefix {
                    "general" => WindowsCapabilityKind::General,
                    "uap" => WindowsCapabilityKind::Uap,
                    "rescap" => WindowsCapabilityKind::Restricted,
                    "device" => WindowsCapabilityKind::Device,
                    other => {
                        return Err(invalid(format!(
                            "unknown prefix '{other}:' in '{spec}' (use general:, uap:, rescap:, or device:)"
                        )));
                    }
                };
                (kind, name)
            }
            None => {
                let kind = KNOWN
                    .iter()
                    .find(|(_, names)| names.contains(&spec))
                    .map(|(kind, _)| *kind)
                    .ok_or_else(|| {
                        invalid(format!(
                            "unknown capability '{spec}'; write it with its namespace, e.g. 'uap:{spec}' or 'device:{spec}'"
                        ))
                    })?;
                (kind, spec)
            }
        };
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(invalid(format!("capability name in '{spec}' must be ASCII letters and digits")));
        }
        Ok(Self { kind, name: name.to_owned() })
    }

    fn element(&self) -> String {
        let tag = match self.kind {
            WindowsCapabilityKind::General => "Capability",
            WindowsCapabilityKind::Uap => "uap:Capability",
            WindowsCapabilityKind::Restricted => "rescap:Capability",
            WindowsCapabilityKind::Device => "DeviceCapability",
        };
        format!("    <{tag} Name=\"{}\" />\n", xml_escape(&self.name))
    }
}

/// `[windows]` section of `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsSection {
    /// Package publisher distinguished name (`Identity Publisher`); it must equal the subject of
    /// the signing certificate. Default: `CN=<app name>`.
    pub publisher: Option<String>,
    /// Publisher name shown in Settings and the Store. Default: the app name.
    pub publisher_display_name: Option<String>,
    /// Oldest Windows build the package installs on, e.g. `"10.0.17763.0"`.
    pub min_version: String,
    /// Newest Windows build the app was tested on, e.g. `"10.0.26100.0"`.
    pub max_version_tested: String,
    /// Final capability set: `[permissions]` lowering plus `[windows.capabilities]`.
    pub capabilities: BTreeSet<WindowsCapability>,
}

impl Default for WindowsSection {
    fn default() -> Self {
        Self {
            publisher: None,
            publisher_display_name: None,
            min_version: DEFAULT_WINDOWS_MIN_VERSION.to_owned(),
            max_version_tested: DEFAULT_WINDOWS_MAX_VERSION_TESTED.to_owned(),
            capabilities: BTreeSet::new(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawWindowsSection {
    publisher: Option<String>,
    publisher_display_name: Option<String>,
    min_version: Option<String>,
    max_version_tested: Option<String>,
    #[serde(default)]
    capabilities: BTreeMap<String, bool>,
}

fn validate_windows_version(field: &'static str, v: &str) -> Result<String, ManifestError> {
    let parts: Vec<&str> = v.split('.').collect();
    if parts.len() == 4 && parts.iter().all(|p| p.parse::<u16>().is_ok()) {
        return Ok(v.to_owned());
    }
    Err(ManifestError::InvalidField { field, reason: format!("'{v}' must be four numbers like 10.0.17763.0") })
}

/// Validates `[windows]`, applying `[windows.capabilities]` on top of `lowered`.
pub(crate) fn parse_windows_section(
    raw: RawWindowsSection,
    mut capabilities: BTreeSet<WindowsCapability>,
) -> Result<WindowsSection, ManifestError> {
    for (spec, enabled) in raw.capabilities {
        let capability = WindowsCapability::parse(&spec)?;
        if enabled {
            capabilities.insert(capability);
        } else {
            capabilities.remove(&capability);
        }
    }
    let publisher = raw.publisher.as_deref().map(|p| validate_non_empty_label("windows.publisher", p)).transpose()?;
    if let Some(p) = &publisher
        && !p.starts_with("CN=")
    {
        return Err(ManifestError::InvalidField {
            field: "windows.publisher",
            reason: format!("'{p}' must be a distinguished name starting with 'CN=' (the certificate subject)"),
        });
    }
    Ok(WindowsSection {
        publisher,
        publisher_display_name: raw
            .publisher_display_name
            .as_deref()
            .map(|p| validate_non_empty_label("windows.publisher_display_name", p))
            .transpose()?,
        min_version: match raw.min_version.as_deref() {
            Some(v) => validate_windows_version("windows.min_version", v)?,
            None => DEFAULT_WINDOWS_MIN_VERSION.to_owned(),
        },
        max_version_tested: match raw.max_version_tested.as_deref() {
            Some(v) => validate_windows_version("windows.max_version_tested", v)?,
            None => DEFAULT_WINDOWS_MAX_VERSION_TESTED.to_owned(),
        },
        capabilities,
    })
}

/// Package identity name: `[-.A-Za-z0-9]`, 3–50 characters.
fn package_identity_name(id: &str) -> String {
    let mut name: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '-' })
        .take(50)
        .collect();
    while name.len() < 3 {
        name.push('0');
    }
    name
}

/// Four-part package version from a SemVer string (`"1.2.3-beta"` -> `"1.2.3.0"`).
fn package_version(semver: &str) -> String {
    let core = semver.split(['-', '+']).next().unwrap_or_default();
    let mut parts: Vec<u16> = core.split('.').map(|p| p.parse().unwrap_or(0)).take(3).collect();
    parts.resize(4, 0);
    parts.iter().map(u16::to_string).collect::<Vec<_>>().join(".")
}

/// Application id: `[A-Za-z][A-Za-z0-9]*`, at most 64 characters.
fn application_id(executable: &str) -> String {
    let id: String = super::to_pascal_case(executable).chars().filter(char::is_ascii_alphanumeric).take(64).collect();
    match id.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => id,
        _ => format!("App{id}").chars().take(64).collect(),
    }
}

/// Logo files the manifest references, relative to the package root, with their pixel sizes.
pub const WINDOWS_LOGOS: &[(&str, u32)] = &[
    ("Assets\\StoreLogo.png", 50),
    ("Assets\\Square44x44Logo.png", 44),
    ("Assets\\Square150x150Logo.png", 150),
];

/// Emits a complete MSIX `Package.appxmanifest` for a full-trust desktop app whose entry
/// executable is `executable` (file name inside the package, e.g. `"app-shell.exe"`).
pub(super) fn emit_windows_appxmanifest(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    executable: &str,
) -> String {
    let name = manifest.resolved_name(info);
    let windows = &manifest.windows;
    let publisher = windows.publisher.clone().unwrap_or_else(|| {
        let cn: String = name.chars().filter(|c| !",=+<>#;\"\\".contains(*c)).collect();
        format!("CN={}", cn.trim())
    });
    let publisher_display = windows.publisher_display_name.as_deref().unwrap_or(&name);
    let background = manifest.app.splash.as_ref().map_or("transparent", |s| s.background.as_str());
    let mut capabilities = windows.capabilities.clone();
    capabilities.insert(WindowsCapability { kind: WindowsCapabilityKind::Restricted, name: "runFullTrust".to_owned() });

    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <Package\n\
         \x20 xmlns=\"http://schemas.microsoft.com/appx/manifest/foundation/windows10\"\n\
         \x20 xmlns:uap=\"http://schemas.microsoft.com/appx/manifest/uap/windows10\"\n\
         \x20 xmlns:rescap=\"http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities\"\n\
         \x20 IgnorableNamespaces=\"uap rescap\">\n",
    );
    out.push_str(&format!(
        "  <Identity Name=\"{}\" Publisher=\"{}\" Version=\"{}\" />\n",
        xml_escape(&package_identity_name(&manifest.resolved_id(info))),
        xml_escape(&publisher),
        package_version(&info.package_version),
    ));
    out.push_str(&format!(
        "  <Properties>\n    <DisplayName>{}</DisplayName>\n    <PublisherDisplayName>{}</PublisherDisplayName>\n    <Logo>{}</Logo>\n  </Properties>\n",
        xml_escape(&name),
        xml_escape(publisher_display),
        WINDOWS_LOGOS[0].0,
    ));
    out.push_str(&format!(
        "  <Dependencies>\n    <TargetDeviceFamily Name=\"Windows.Desktop\" MinVersion=\"{}\" MaxVersionTested=\"{}\" />\n  </Dependencies>\n",
        windows.min_version, windows.max_version_tested,
    ));
    out.push_str("  <Resources>\n    <Resource Language=\"en-us\" />\n  </Resources>\n");
    out.push_str(&format!(
        "  <Applications>\n    <Application Id=\"{}\" Executable=\"{}\" EntryPoint=\"Windows.FullTrustApplication\">\n",
        application_id(executable.trim_end_matches(".exe")),
        xml_escape(executable),
    ));
    out.push_str(&format!(
        "      <uap:VisualElements DisplayName=\"{0}\" Description=\"{0}\" BackgroundColor=\"{1}\" Square150x150Logo=\"{2}\" Square44x44Logo=\"{3}\" />\n",
        xml_escape(&name),
        xml_escape(background),
        WINDOWS_LOGOS[2].0,
        WINDOWS_LOGOS[1].0,
    ));
    out.push_str("    </Application>\n  </Applications>\n  <Capabilities>\n");
    // `Ord` sorts by kind first, which is the order the schema requires.
    for capability in &capabilities {
        out.push_str(&capability.element());
    }
    out.push_str("  </Capabilities>\n</Package>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::{application_id, package_identity_name, package_version};

    #[test]
    fn identity_fields_follow_msix_rules() {
        assert_eq!(package_version("1.2.3"), "1.2.3.0");
        assert_eq!(package_version("0.1.0-beta.2+build"), "0.1.0.0");
        assert_eq!(package_version("7"), "7.0.0.0");
        assert_eq!(package_identity_name("io.github.my_app"), "io.github.my-app");
        assert_eq!(package_identity_name("a"), "a00");
        assert_eq!(package_identity_name(&"x".repeat(80)).len(), 50);
        assert_eq!(application_id("nativeview-camera-shell"), "NativeviewCameraShell");
        assert_eq!(application_id("2fa-shell"), "App2faShell");
    }
}
