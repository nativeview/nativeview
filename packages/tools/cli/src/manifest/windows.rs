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
use super::{merge_url_schemes, validate_non_empty_label, validate_url_scheme};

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
    /// Optional explicit MSIX `Identity Name` (e.g. `"SamuelScheit.NativeViewCompanion"` as
    /// assigned by Microsoft Partner Center). Default: sanitized `[app].id`.
    pub identity_name: Option<String>,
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
    /// Custom URI protocols registered as `<uap:Protocol Name="...">` in `Package.appxmanifest`.
    pub url_schemes: Vec<String>,
}

impl Default for WindowsSection {
    fn default() -> Self {
        Self {
            identity_name: None,
            publisher: None,
            publisher_display_name: None,
            min_version: DEFAULT_WINDOWS_MIN_VERSION.to_owned(),
            max_version_tested: DEFAULT_WINDOWS_MAX_VERSION_TESTED.to_owned(),
            capabilities: BTreeSet::new(),
            url_schemes: Vec::new(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawWindowsSection {
    identity_name: Option<String>,
    publisher: Option<String>,
    publisher_display_name: Option<String>,
    min_version: Option<String>,
    max_version_tested: Option<String>,
    #[serde(default)]
    capabilities: BTreeMap<String, bool>,
    #[serde(default)]
    url_schemes: Vec<String>,
}

/// CPU architecture of the packaged executables (`Identity ProcessorArchitecture`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsArch {
    /// 64-bit x86 (`x64`).
    X64,
    /// 64-bit ARM (`arm64`).
    Arm64,
    /// 32-bit x86 (`x86`).
    X86,
}

impl WindowsArch {
    /// Maps a Rust `target_arch` (`std::env::consts::ARCH`) to its MSIX name; `None` for
    /// architectures Windows packages do not support.
    #[must_use]
    pub fn from_rust_arch(arch: &str) -> Option<Self> {
        match arch {
            "x86_64" => Some(Self::X64),
            "aarch64" => Some(Self::Arm64),
            "x86" => Some(Self::X86),
            _ => None,
        }
    }

    /// MSIX spelling, e.g. `"x64"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::Arm64 => "arm64",
            Self::X86 => "x86",
        }
    }
}

/// Parses `major.minor.build.revision`, each an ASCII-digit `u16` (no sign, no blanks).
fn parse_windows_version(v: &str) -> Option<[u16; 4]> {
    let mut out = [0u16; 4];
    let mut parts = v.split('.');
    for slot in &mut out {
        let p = parts.next()?;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = p.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

fn validate_windows_version(field: &'static str, v: &str) -> Result<[u16; 4], ManifestError> {
    parse_windows_version(v).ok_or_else(|| ManifestError::InvalidField {
        field,
        reason: format!("'{v}' must be four numbers from 0 to 65535 like 10.0.17763.0"),
    })
}

/// Validates a publisher distinguished name: `CN=<name>` first, with a non-blank name.
fn validate_publisher(p: &str) -> Result<String, ManifestError> {
    let p = validate_non_empty_label("windows.publisher", p)?;
    let common_name = p.strip_prefix("CN=").map(|rest| rest.split(',').next().unwrap_or_default().trim());
    match common_name {
        Some(cn) if !cn.is_empty() => Ok(p),
        _ => Err(ManifestError::InvalidField {
            field: "windows.publisher",
            reason: format!(
                "'{p}' must be a distinguished name starting with a non-empty 'CN=' (the certificate subject), e.g. 'CN=Contoso Ltd, O=Contoso Ltd, C=US'"
            ),
        }),
    }
}

/// Validates `[windows]`, applying `[windows.capabilities]` on top of `lowered` and merging
/// `[app].url_schemes` with `[windows].url_schemes`.
pub(crate) fn parse_windows_section(
    raw: RawWindowsSection,
    mut capabilities: BTreeSet<WindowsCapability>,
    app_url_schemes: &[String],
) -> Result<WindowsSection, ManifestError> {
    for (spec, enabled) in raw.capabilities {
        let capability = WindowsCapability::parse(&spec)?;
        if enabled {
            capabilities.insert(capability);
        } else {
            capabilities.remove(&capability);
        }
    }
    let identity_name = raw
        .identity_name
        .as_deref()
        .map(|s| validate_non_empty_label("windows.identity_name", s))
        .transpose()?;
    let publisher = raw.publisher.as_deref().map(validate_publisher).transpose()?;
    let min_version = raw.min_version.as_deref().unwrap_or(DEFAULT_WINDOWS_MIN_VERSION);
    let max_version_tested = raw.max_version_tested.as_deref().unwrap_or(DEFAULT_WINDOWS_MAX_VERSION_TESTED);
    let min = validate_windows_version("windows.min_version", min_version)?;
    let max = validate_windows_version("windows.max_version_tested", max_version_tested)?;
    if min > max {
        return Err(ManifestError::InvalidField {
            field: "windows.min_version",
            reason: format!(
                "min_version {min_version} is newer than max_version_tested {max_version_tested}; raise max_version_tested to the newest build you tested on"
            ),
        });
    }
    let mut explicit_schemes = Vec::with_capacity(raw.url_schemes.len());
    for s in raw.url_schemes {
        explicit_schemes.push(validate_url_scheme("windows.url_schemes", &s)?);
    }
    let url_schemes = merge_url_schemes(app_url_schemes, &explicit_schemes);
    Ok(WindowsSection {
        identity_name,
        publisher,
        publisher_display_name: raw
            .publisher_display_name
            .as_deref()
            .map(|p| validate_non_empty_label("windows.publisher_display_name", p))
            .transpose()?,
        min_version: min_version.to_owned(),
        max_version_tested: max_version_tested.to_owned(),
        capabilities,
        url_schemes,
    })
}

/// Package identity name: `[-.A-Za-z0-9]`, 3–50 characters, not ending in `.`, and not a
/// reserved device name (`CON`, `NUL`, `COM1`, …).
fn package_identity_name(id: &str) -> String {
    let mut name: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '-' })
        .take(50)
        .collect();
    name.truncate(name.trim_end_matches('.').len());
    if name.is_empty() {
        return "NativeView.App".to_owned();
    }
    while name.len() < 3 {
        name.push('0');
    }
    const RESERVED: &[&str] = &["CON", "PRN", "AUX", "NUL"];
    let upper = name.to_ascii_uppercase();
    let numbered = upper.len() == 4
        && (upper.starts_with("COM") || upper.starts_with("LPT"))
        && matches!(upper.as_bytes()[3], b'1'..=b'9');
    if RESERVED.contains(&upper.as_str()) || numbered {
        name.push_str("-app");
    }
    name
}

/// Default publisher `CN=<app name>`, keeping only characters a bare CN value may hold.
fn default_publisher(app_name: &str) -> String {
    let cn: String = app_name.chars().filter(|c| !",=+<>#;\"\\".contains(*c)).collect();
    match cn.trim() {
        "" => "CN=NativeView".to_owned(),
        cn => format!("CN={cn}"),
    }
}

/// `executable` without one trailing `.exe`, matched case-insensitively.
fn executable_stem(executable: &str) -> &str {
    let split = executable.len().saturating_sub(4);
    match (executable.get(..split), executable.get(split..)) {
        (Some(stem), Some(ext)) if ext.eq_ignore_ascii_case(".exe") => stem,
        _ => executable,
    }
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
/// executable is `executable` (file name inside the package, e.g. `"app-shell.exe"`) built for
/// `arch`.
pub(super) fn emit_windows_appxmanifest(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    executable: &str,
    arch: WindowsArch,
) -> String {
    let name = manifest.resolved_name(info);
    let windows = &manifest.windows;
    let publisher = windows.publisher.clone().unwrap_or_else(|| default_publisher(&name));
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
    let identity_name = windows
        .identity_name
        .as_deref()
        .map(package_identity_name)
        .unwrap_or_else(|| package_identity_name(&manifest.resolved_id(info)));
    out.push_str(&format!(
        "  <Identity Name=\"{}\" Publisher=\"{}\" Version=\"{}\" ProcessorArchitecture=\"{}\" />\n",
        xml_escape(&identity_name),
        xml_escape(&publisher),
        package_version(&info.package_version),
        arch.as_str(),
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
        application_id(executable_stem(executable)),
        xml_escape(executable),
    ));
    out.push_str(&format!(
        "      <uap:VisualElements DisplayName=\"{0}\" Description=\"{0}\" BackgroundColor=\"{1}\" Square150x150Logo=\"{2}\" Square44x44Logo=\"{3}\" />\n",
        xml_escape(&name),
        xml_escape(background),
        WINDOWS_LOGOS[2].0,
        WINDOWS_LOGOS[1].0,
    ));
    if !windows.url_schemes.is_empty() {
        out.push_str("      <Extensions>\n");
        for scheme in &windows.url_schemes {
            let lower: String = scheme.chars().map(|c| c.to_ascii_lowercase()).collect();
            out.push_str(&format!(
                "        <uap:Extension Category=\"windows.protocol\">\n\
                 \x20         <uap:Protocol Name=\"{}\">\n\
                 \x20           <uap:DisplayName>{}</uap:DisplayName>\n\
                 \x20         </uap:Protocol>\n\
                 \x20       </uap:Extension>\n",
                xml_escape(&lower),
                xml_escape(&name),
            ));
        }
        out.push_str("      </Extensions>\n");
    }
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
    use super::{
        application_id, default_publisher, executable_stem, package_identity_name, package_version,
        parse_windows_version, WindowsArch,
    };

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

    #[test]
    fn identity_name_never_ends_with_a_period_or_is_reserved() {
        // The 50-character cut lands right after a `.`.
        let id = format!("{}.tail", "a".repeat(49));
        assert_eq!(package_identity_name(&id), "a".repeat(49));
        assert_eq!(package_identity_name("io.example."), "io.example");
        assert_eq!(package_identity_name("a.."), "a00");
        assert_eq!(package_identity_name("..."), "NativeView.App");
        assert_eq!(package_identity_name(""), "NativeView.App");
        assert_eq!(package_identity_name("con"), "con-app");
        assert_eq!(package_identity_name("LPT1"), "LPT1-app");
        assert_eq!(package_identity_name("com0"), "com0");
        assert_eq!(package_identity_name("console"), "console");
    }

    #[test]
    fn default_publisher_is_never_a_bare_cn() {
        assert_eq!(default_publisher("Snap Camera"), "CN=Snap Camera");
        assert_eq!(default_publisher("A, B = C"), "CN=A B  C");
        assert_eq!(default_publisher(",=+<>#;\"\\"), "CN=NativeView");
        assert_eq!(default_publisher("  "), "CN=NativeView");
    }

    #[test]
    fn executable_stem_strips_one_exe_suffix_in_any_case() {
        assert_eq!(executable_stem("shell.exe"), "shell");
        assert_eq!(executable_stem("Shell.EXE"), "Shell");
        assert_eq!(executable_stem("shell.exe.exe"), "shell.exe");
        assert_eq!(executable_stem("shell"), "shell");
        assert_eq!(executable_stem(".exe"), "");
        assert_eq!(executable_stem("é.exe"), "é");
        assert_eq!(application_id(executable_stem("My-Shell.Exe")), "MyShell");
    }

    #[test]
    fn versions_are_four_unsigned_digit_quads() {
        assert_eq!(parse_windows_version("10.0.17763.0"), Some([10, 0, 17763, 0]));
        assert_eq!(parse_windows_version("65535.0.0.0"), Some([65535, 0, 0, 0]));
        for bad in ["+10.0.17763.0", "10.0.+1.0", "10.0.17763", "10.0.17763.0.1", "10..1.0", " 10.0.1.0", "65536.0.0.0", "-1.0.0.0", "10.0.1.٣"] {
            assert_eq!(parse_windows_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn arch_maps_rust_names() {
        assert_eq!(WindowsArch::from_rust_arch("x86_64").map(WindowsArch::as_str), Some("x64"));
        assert_eq!(WindowsArch::from_rust_arch("aarch64").map(WindowsArch::as_str), Some("arm64"));
        assert_eq!(WindowsArch::from_rust_arch("x86").map(WindowsArch::as_str), Some("x86"));
        assert_eq!(WindowsArch::from_rust_arch("riscv64"), None);
    }
}
