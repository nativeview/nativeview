//! Declarative `[signing]` section of `nativeview.toml` (`#[serde(deny_unknown_fields)]`) for
//! cross-platform code signing across Apple (macOS/iOS), Android, Windows, and Linux.
//!
//! Secrets (passwords, passphrases, API keys) are never stored in `nativeview.toml`; this schema
//! stores only environment-variable names (`*_env`) and non-secret metadata.

use serde::Deserialize;

use super::{validate_apple_team_id, validate_non_empty_label, ManifestError};

/// Top-level code-signing policy declared in `[signing].mode`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SigningModeConfig {
    /// Ad-hoc / debug signing when unconfigured; real signing when configured.
    #[default]
    Auto,
    /// Force ad-hoc (Apple `-`) or debug keystore (Android) signing; unsigned on Windows/Linux.
    Adhoc,
    /// Require real release signing credentials and tools; fail closed if anything is missing.
    Release,
    /// Explicitly disable signing steps (where permitted by the platform).
    Disabled,
}

impl SigningModeConfig {
    /// Parses a `[signing].mode` string (`"auto"`, `"adhoc"`, `"release"`, or `"disabled"`).
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("auto") {
            Ok(Self::Auto)
        } else if trimmed.eq_ignore_ascii_case("adhoc") || trimmed.eq_ignore_ascii_case("ad-hoc") {
            Ok(Self::Adhoc)
        } else if trimmed.eq_ignore_ascii_case("release") || trimmed.eq_ignore_ascii_case("required")
        {
            Ok(Self::Release)
        } else if trimmed.eq_ignore_ascii_case("disabled") || trimmed.eq_ignore_ascii_case("none") {
            Ok(Self::Disabled)
        } else {
            Err(ManifestError::InvalidField {
                field: "signing.mode",
                reason: format!(
                    "invalid signing mode '{raw}' (expected one of: auto, adhoc, release, disabled)"
                ),
            })
        }
    }

    /// Returns the canonical lowercase spelling of this signing mode.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Adhoc => "adhoc",
            Self::Release => "release",
            Self::Disabled => "disabled",
        }
    }
}

/// Optional Apple notarization configuration (`[signing.apple.notarize]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppleNotarizeSection {
    /// Enable `xcrun notarytool submit --wait` after signing.
    pub enabled: bool,
    /// Keychain profile name stored via `xcrun notarytool store-credentials`.
    pub keychain_profile: Option<String>,
    /// Env var holding the Apple ID email (default: `NV_SIGN_APPLE_ID`).
    pub apple_id_env: Option<String>,
    /// Optional 10-char Apple Team ID override for notarization.
    pub team_id: Option<String>,
    /// Env var holding the Apple app-specific password (default: `NV_SIGN_APPLE_PASSWORD`).
    pub password_env: Option<String>,
    /// Env var holding the App Store Connect `.p8` API key file path (default: `NV_SIGN_APPLE_API_KEY_PATH`).
    pub api_key_path_env: Option<String>,
    /// Env var holding the App Store Connect API Key ID (default: `NV_SIGN_APPLE_API_KEY_ID`).
    pub api_key_id_env: Option<String>,
    /// Env var holding the App Store Connect Issuer UUID (default: `NV_SIGN_APPLE_API_ISSUER`).
    pub api_issuer_env: Option<String>,
    /// Run `xcrun stapler staple` after successful notarization (default: `true`).
    pub staple: bool,
}

impl Default for AppleNotarizeSection {
    fn default() -> Self {
        Self {
            enabled: false,
            keychain_profile: None,
            apple_id_env: None,
            team_id: None,
            password_env: None,
            api_key_path_env: None,
            api_key_id_env: None,
            api_issuer_env: None,
            staple: true,
        }
    }
}

/// `[signing.apple]` section of `nativeview.toml`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AppleSigningSection {
    /// Signing identity name or SHA-1 fingerprint (or `"-"` for ad-hoc).
    pub identity: Option<String>,
    /// Env var name holding the signing identity (default: `NV_SIGN_APPLE_IDENTITY`).
    pub identity_env: Option<String>,
    /// Optional 10-char Apple Team ID (falls back to `[apple].team_id`).
    pub team_id: Option<String>,
    /// Path to `.provisionprofile` (macOS) or `.mobileprovision` (iOS) to embed in the `.app`.
    pub provisioning_profile: Option<String>,
    /// Enable macOS Hardened Runtime (`--options runtime`); defaults to `true` for real macOS certs.
    pub hardened_runtime: Option<bool>,
    /// Enable secure RFC-3161 timestamping (`--timestamp`); defaults to `true` for real certs.
    pub timestamp: Option<bool>,
    /// Optional explicit `.entitlements` plist path overriding `[apple.entitlements]`.
    pub entitlements_file: Option<String>,
    /// Optional macOS keychain path passed via `codesign --keychain`.
    pub keychain: Option<String>,
    /// Optional Apple notarization & stapling settings (`[signing.apple.notarize]`).
    pub notarize: Option<AppleNotarizeSection>,
}

/// Target Android package artifact format for signing (`[signing.android].format`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AndroidArtifactFormat {
    /// Android Package (`.apk`), aligned via `zipalign` and signed via `apksigner`.
    #[default]
    Apk,
    /// Android App Bundle (`.aab`), signed via `jarsigner`.
    Aab,
}

impl AndroidArtifactFormat {
    /// Parses an `[signing.android].format` string (`"apk"` or `"aab"`).
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("apk") {
            Ok(Self::Apk)
        } else if trimmed.eq_ignore_ascii_case("aab") {
            Ok(Self::Aab)
        } else {
            Err(ManifestError::InvalidField {
                field: "signing.android.format",
                reason: format!("invalid Android artifact format '{raw}' (expected: apk, aab)"),
            })
        }
    }

    /// Returns the canonical lowercase spelling (`"apk"` or `"aab"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Apk => "apk",
            Self::Aab => "aab",
        }
    }
}

/// `[signing.android]` section of `nativeview.toml`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AndroidSigningSection {
    /// Path to release keystore (`.jks`, `.keystore`, or `.p12`).
    pub keystore: Option<String>,
    /// Env var name holding the keystore path (default: `NV_SIGN_ANDROID_KEYSTORE`).
    pub keystore_env: Option<String>,
    /// Signing key alias inside the keystore.
    pub key_alias: Option<String>,
    /// Env var name holding the key alias (default: `NV_SIGN_ANDROID_KEY_ALIAS`).
    pub key_alias_env: Option<String>,
    /// Env var name holding the keystore password (default: `NV_SIGN_ANDROID_STORE_PASS`).
    pub store_password_env: Option<String>,
    /// Env var name holding the key password (default: `NV_SIGN_ANDROID_KEY_PASS`).
    pub key_password_env: Option<String>,
    /// Android artifact format (`apk` or `aab`).
    pub format: AndroidArtifactFormat,
    /// Optional `apksigner --v1-signing-enabled` toggle.
    pub v1_signing: Option<bool>,
    /// Optional `apksigner --v2-signing-enabled` toggle.
    pub v2_signing: Option<bool>,
    /// Optional `apksigner --v3-signing-enabled` toggle.
    pub v3_signing: Option<bool>,
    /// Optional `apksigner --v4-signing-enabled` toggle.
    pub v4_signing: Option<bool>,
}

/// Windows Authenticode signing backend (`[signing.windows].tool`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WindowsSignTool {
    /// Auto-select available tool (`signtool` on Windows, else `osslsigncode`, else `rcodesign`).
    #[default]
    Auto,
    /// Microsoft Windows SDK `signtool.exe`.
    Signtool,
    /// Cross-platform OpenSSL-based `osslsigncode`.
    Osslsigncode,
    /// Cross-platform Rust `rcodesign`.
    Rcodesign,
}

impl WindowsSignTool {
    /// Parses a `[signing.windows].tool` value (`"auto"`, `"signtool"`, `"osslsigncode"`, `"rcodesign"`).
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("auto") {
            Ok(Self::Auto)
        } else if trimmed.eq_ignore_ascii_case("signtool") {
            Ok(Self::Signtool)
        } else if trimmed.eq_ignore_ascii_case("osslsigncode") {
            Ok(Self::Osslsigncode)
        } else if trimmed.eq_ignore_ascii_case("rcodesign") {
            Ok(Self::Rcodesign)
        } else {
            Err(ManifestError::InvalidField {
                field: "signing.windows.tool",
                reason: format!(
                    "invalid Windows signing tool '{raw}' (expected one of: auto, signtool, osslsigncode, rcodesign)"
                ),
            })
        }
    }

    /// Returns the canonical lowercase tool name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Signtool => "signtool",
            Self::Osslsigncode => "osslsigncode",
            Self::Rcodesign => "rcodesign",
        }
    }
}

/// `[signing.windows]` section of `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsSigningSection {
    /// Authenticode signing tool (`auto`, `signtool`, `osslsigncode`, or `rcodesign`).
    pub tool: WindowsSignTool,
    /// Optional path to `.pfx`/`.p12` Authenticode certificate.
    pub pfx_path: Option<String>,
    /// Env var name holding the PFX path (default: `NV_SIGN_WINDOWS_PFX`).
    pub pfx_path_env: Option<String>,
    /// Env var name holding the PFX password (default: `NV_SIGN_WINDOWS_PFX_PASS`).
    pub pfx_password_env: Option<String>,
    /// Optional SHA-1 / SHA-256 certificate thumbprint in the Windows certificate store.
    pub thumbprint: Option<String>,
    /// Require RFC-3161 timestamping (fails closed if `true` and no `timestamp_url` is set).
    pub timestamp: Option<bool>,
    /// RFC-3161 timestamp server URL (overridden by `--timestamp-url` / `NV_SIGN_WINDOWS_TIMESTAMP_URL`).
    pub timestamp_url: Option<String>,
    /// Digest algorithm (`sha256`, `sha384`, or `sha512`; default `"sha256"`).
    pub digest_algorithm: String,
    /// Optional Authenticode description metadata (`/d` / `-n`).
    pub description: Option<String>,
    /// Optional Authenticode info URL metadata (`/du` / `-i`).
    pub description_url: Option<String>,
}

impl Default for WindowsSigningSection {
    fn default() -> Self {
        Self {
            tool: WindowsSignTool::Auto,
            pfx_path: None,
            pfx_path_env: None,
            pfx_password_env: None,
            thumbprint: None,
            timestamp: None,
            timestamp_url: None,
            digest_algorithm: "sha256".to_owned(),
            description: None,
            description_url: None,
        }
    }
}

/// Linux artifact signing backend (`[signing.linux].tool`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LinuxSignTool {
    /// GNU Privacy Guard detached signature (`gpg --batch --yes --detach-sign`).
    #[default]
    Gpg,
    /// Custom package signing hook executable invoked with `<artifact_path>`.
    Hook,
}

impl LinuxSignTool {
    /// Parses a `[signing.linux].tool` value (`"gpg"` or `"hook"`).
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("gpg") {
            Ok(Self::Gpg)
        } else if trimmed.eq_ignore_ascii_case("hook") {
            Ok(Self::Hook)
        } else {
            Err(ManifestError::InvalidField {
                field: "signing.linux.tool",
                reason: format!("invalid Linux signing tool '{raw}' (expected one of: gpg, hook)"),
            })
        }
    }

    /// Returns the canonical lowercase tool name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gpg => "gpg",
            Self::Hook => "hook",
        }
    }
}

/// `[signing.linux]` section of `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxSigningSection {
    /// Linux signing backend (`gpg` or `hook`).
    pub tool: LinuxSignTool,
    /// Optional GPG key ID or fingerprint (`--local-user`).
    pub gpg_key_id: Option<String>,
    /// Env var name holding the GPG key ID (default: `NV_SIGN_LINUX_GPG_KEY`).
    pub gpg_key_id_env: Option<String>,
    /// Env var name holding the GPG key passphrase (default: `NV_SIGN_LINUX_GPG_PASSPHRASE`).
    pub passphrase_env: Option<String>,
    /// Optional GPG home directory (`--homedir`).
    pub gpg_homedir: Option<String>,
    /// Emit ASCII-armored `.asc` signatures (`--armor`, default: `true`); binary `.sig` when `false`.
    pub armor: bool,
    /// GPG digest algorithm (`SHA256`, `SHA384`, or `SHA512`; default `"SHA256"`).
    pub digest_algorithm: String,
    /// Custom package signing hook executable path/name when `tool = "hook"`.
    pub hook_command: Option<String>,
}

impl Default for LinuxSigningSection {
    fn default() -> Self {
        Self {
            tool: LinuxSignTool::Gpg,
            gpg_key_id: None,
            gpg_key_id_env: None,
            passphrase_env: None,
            gpg_homedir: None,
            armor: true,
            digest_algorithm: "SHA256".to_owned(),
            hook_command: None,
        }
    }
}

/// Root `[signing]` section of `nativeview.toml`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SigningSection {
    /// Global signing mode (`auto`, `adhoc`, `release`, or `disabled`).
    pub mode: SigningModeConfig,
    /// Apple (macOS & iOS) signing and notarization configuration.
    pub apple: AppleSigningSection,
    /// Android APK / AAB keystore signing configuration.
    pub android: AndroidSigningSection,
    /// Windows Authenticode signing configuration.
    pub windows: WindowsSigningSection,
    /// Linux GPG / package hook signing configuration.
    pub linux: LinuxSigningSection,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawSigningSection {
    mode: Option<String>,
    #[serde(default)]
    apple: RawAppleSigningSection,
    #[serde(default)]
    android: RawAndroidSigningSection,
    #[serde(default)]
    windows: RawWindowsSigningSection,
    #[serde(default)]
    linux: RawLinuxSigningSection,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppleNotarizeSection {
    #[serde(default)]
    enabled: bool,
    keychain_profile: Option<String>,
    apple_id_env: Option<String>,
    team_id: Option<String>,
    password_env: Option<String>,
    api_key_path_env: Option<String>,
    api_key_id_env: Option<String>,
    api_issuer_env: Option<String>,
    staple: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppleSigningSection {
    identity: Option<String>,
    identity_env: Option<String>,
    team_id: Option<String>,
    provisioning_profile: Option<String>,
    hardened_runtime: Option<bool>,
    timestamp: Option<bool>,
    entitlements_file: Option<String>,
    keychain: Option<String>,
    notarize: Option<RawAppleNotarizeSection>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAndroidSigningSection {
    keystore: Option<String>,
    keystore_env: Option<String>,
    key_alias: Option<String>,
    key_alias_env: Option<String>,
    store_password_env: Option<String>,
    key_password_env: Option<String>,
    format: Option<String>,
    v1_signing: Option<bool>,
    v2_signing: Option<bool>,
    v3_signing: Option<bool>,
    v4_signing: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWindowsSigningSection {
    tool: Option<String>,
    pfx_path: Option<String>,
    pfx_path_env: Option<String>,
    pfx_password_env: Option<String>,
    thumbprint: Option<String>,
    timestamp: Option<bool>,
    timestamp_url: Option<String>,
    digest_algorithm: Option<String>,
    description: Option<String>,
    description_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLinuxSigningSection {
    tool: Option<String>,
    gpg_key_id: Option<String>,
    gpg_key_id_env: Option<String>,
    passphrase_env: Option<String>,
    gpg_homedir: Option<String>,
    armor: Option<bool>,
    digest_algorithm: Option<String>,
    hook_command: Option<String>,
}

fn validate_env_var_name(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    let mut bytes = trimmed.bytes();
    let Some(first) = bytes.next() else {
        return Err(ManifestError::InvalidField { field, reason: "must not be empty".to_owned() });
    };
    if !(first.is_ascii_alphabetic() || first == b'_')
        || !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "must be an environment variable name matching [A-Za-z_][A-Za-z0-9_]* (never put secret values directly in nativeview.toml); got '{trimmed}'"
            ),
        });
    }
    Ok(trimmed)
}

fn validate_http_url(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    if (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid URL '{trimmed}' (expected http:// or https:// without whitespace)"
            ),
        });
    }
    Ok(trimmed)
}

fn validate_hex_thumbprint(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    let cleaned: String = trimmed
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != ':')
        .collect();
    if (cleaned.len() != 40 && cleaned.len() != 64)
        || !cleaned.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid certificate thumbprint '{trimmed}' (expected 40-char SHA-1 or 64-char SHA-256 hex)"
            ),
        });
    }
    Ok(cleaned.to_ascii_uppercase())
}

fn validate_digest_algo(
    field: &'static str,
    raw: &str,
    uppercase: bool,
) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    let canonical = if trimmed.eq_ignore_ascii_case("sha256") {
        "sha256"
    } else if trimmed.eq_ignore_ascii_case("sha384") {
        "sha384"
    } else if trimmed.eq_ignore_ascii_case("sha512") {
        "sha512"
    } else {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!("unsupported digest algorithm '{trimmed}' (expected: sha256, sha384, sha512)"),
        });
    };
    Ok(if uppercase { canonical.to_ascii_uppercase() } else { canonical.to_owned() })
}

fn opt_label(field: &'static str, v: Option<String>) -> Result<Option<String>, ManifestError> {
    v.as_deref().map(|s| validate_non_empty_label(field, s)).transpose()
}

fn opt_env(field: &'static str, v: Option<String>) -> Result<Option<String>, ManifestError> {
    v.as_deref().map(|s| validate_env_var_name(field, s)).transpose()
}

pub(super) fn parse_signing_section(
    raw: Option<RawSigningSection>,
) -> Result<SigningSection, ManifestError> {
    let Some(raw) = raw else {
        return Ok(SigningSection::default());
    };
    let mode = match raw.mode.as_deref() {
        Some(m) => SigningModeConfig::parse(m)?,
        None => SigningModeConfig::Auto,
    };

    let notarize = match raw.apple.notarize {
        Some(n) => Some(AppleNotarizeSection {
            enabled: n.enabled,
            keychain_profile: opt_label("signing.apple.notarize.keychain_profile", n.keychain_profile)?,
            apple_id_env: opt_env("signing.apple.notarize.apple_id_env", n.apple_id_env)?,
            team_id: n
                .team_id
                .as_deref()
                .map(|v| validate_apple_team_id("signing.apple.notarize.team_id", v))
                .transpose()?,
            password_env: opt_env("signing.apple.notarize.password_env", n.password_env)?,
            api_key_path_env: opt_env("signing.apple.notarize.api_key_path_env", n.api_key_path_env)?,
            api_key_id_env: opt_env("signing.apple.notarize.api_key_id_env", n.api_key_id_env)?,
            api_issuer_env: opt_env("signing.apple.notarize.api_issuer_env", n.api_issuer_env)?,
            staple: n.staple.unwrap_or(true),
        }),
        None => None,
    };
    let apple = AppleSigningSection {
        identity: opt_label("signing.apple.identity", raw.apple.identity)?,
        identity_env: opt_env("signing.apple.identity_env", raw.apple.identity_env)?,
        team_id: raw
            .apple
            .team_id
            .as_deref()
            .map(|v| validate_apple_team_id("signing.apple.team_id", v))
            .transpose()?,
        provisioning_profile: opt_label("signing.apple.provisioning_profile", raw.apple.provisioning_profile)?,
        hardened_runtime: raw.apple.hardened_runtime,
        timestamp: raw.apple.timestamp,
        entitlements_file: opt_label("signing.apple.entitlements_file", raw.apple.entitlements_file)?,
        keychain: opt_label("signing.apple.keychain", raw.apple.keychain)?,
        notarize,
    };

    let android = AndroidSigningSection {
        keystore: opt_label("signing.android.keystore", raw.android.keystore)?,
        keystore_env: opt_env("signing.android.keystore_env", raw.android.keystore_env)?,
        key_alias: opt_label("signing.android.key_alias", raw.android.key_alias)?,
        key_alias_env: opt_env("signing.android.key_alias_env", raw.android.key_alias_env)?,
        store_password_env: opt_env("signing.android.store_password_env", raw.android.store_password_env)?,
        key_password_env: opt_env("signing.android.key_password_env", raw.android.key_password_env)?,
        format: match raw.android.format.as_deref() {
            Some(f) => AndroidArtifactFormat::parse(f)?,
            None => AndroidArtifactFormat::Apk,
        },
        v1_signing: raw.android.v1_signing,
        v2_signing: raw.android.v2_signing,
        v3_signing: raw.android.v3_signing,
        v4_signing: raw.android.v4_signing,
    };

    let windows = WindowsSigningSection {
        tool: match raw.windows.tool.as_deref() {
            Some(t) => WindowsSignTool::parse(t)?,
            None => WindowsSignTool::Auto,
        },
        pfx_path: opt_label("signing.windows.pfx_path", raw.windows.pfx_path)?,
        pfx_path_env: opt_env("signing.windows.pfx_path_env", raw.windows.pfx_path_env)?,
        pfx_password_env: opt_env("signing.windows.pfx_password_env", raw.windows.pfx_password_env)?,
        thumbprint: raw
            .windows
            .thumbprint
            .as_deref()
            .map(|v| validate_hex_thumbprint("signing.windows.thumbprint", v))
            .transpose()?,
        timestamp: raw.windows.timestamp,
        timestamp_url: raw
            .windows
            .timestamp_url
            .as_deref()
            .map(|v| validate_http_url("signing.windows.timestamp_url", v))
            .transpose()?,
        digest_algorithm: match raw.windows.digest_algorithm.as_deref() {
            Some(d) => validate_digest_algo("signing.windows.digest_algorithm", d, false)?,
            None => "sha256".to_owned(),
        },
        description: opt_label("signing.windows.description", raw.windows.description)?,
        description_url: raw
            .windows
            .description_url
            .as_deref()
            .map(|v| validate_http_url("signing.windows.description_url", v))
            .transpose()?,
    };

    let linux = LinuxSigningSection {
        tool: match raw.linux.tool.as_deref() {
            Some(t) => LinuxSignTool::parse(t)?,
            None => LinuxSignTool::Gpg,
        },
        gpg_key_id: opt_label("signing.linux.gpg_key_id", raw.linux.gpg_key_id)?,
        gpg_key_id_env: opt_env("signing.linux.gpg_key_id_env", raw.linux.gpg_key_id_env)?,
        passphrase_env: opt_env("signing.linux.passphrase_env", raw.linux.passphrase_env)?,
        gpg_homedir: opt_label("signing.linux.gpg_homedir", raw.linux.gpg_homedir)?,
        armor: raw.linux.armor.unwrap_or(true),
        digest_algorithm: match raw.linux.digest_algorithm.as_deref() {
            Some(d) => validate_digest_algo("signing.linux.digest_algorithm", d, true)?,
            None => "SHA256".to_owned(),
        },
        hook_command: opt_label("signing.linux.hook_command", raw.linux.hook_command)?,
    };

    Ok(SigningSection { mode, apple, android, windows, linux })
}
