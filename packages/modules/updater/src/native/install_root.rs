//! Typed `.nv-install-root` installation ownership descriptor (`InstallRootDescriptor`)
//! and app-owned directory validation for whole-directory desktop native swaps.

use std::fmt::Write as _;
use std::fs;
use std::path::{Component, Path, PathBuf};

use nativeview_codec::json::{JsonLimits, JsonScanner, JsonValueKind, push_string};

use crate::error::UpdaterError;
use crate::policy::MAX_STATE_FILE_BYTES;

/// Marker file denoting an app-owned multi-file native installation directory.
pub const INSTALL_ROOT_MARKER_FILENAME: &str = ".nv-install-root";

/// Current schema version required in `.nv-install-root`.
pub const INSTALL_ROOT_SCHEMA_VERSION: u32 = 1;

/// Canonical `target_kind` value for Linux app-owned installation directories.
pub const INSTALL_ROOT_TARGET_LINUX_DIR: &str = "linux_install_dir";

/// Canonical `target_kind` value for Windows app-owned staged directories.
pub const INSTALL_ROOT_TARGET_WINDOWS_DIR: &str = "windows_staged_dir";

/// Typed whole-directory installation target kind persisted inside `.nv-install-root`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallRootTargetKind {
    /// Linux app-owned multi-file installation directory (`"linux_install_dir"`).
    LinuxInstallDir,
    /// Windows app-owned staged installation directory (`"windows_staged_dir"`).
    WindowsStagedDir,
}

impl InstallRootTargetKind {
    /// Returns the canonical wire string for this installation target kind.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LinuxInstallDir => INSTALL_ROOT_TARGET_LINUX_DIR,
            Self::WindowsStagedDir => INSTALL_ROOT_TARGET_WINDOWS_DIR,
        }
    }

    /// Parses a canonical wire string into [`InstallRootTargetKind`].
    pub fn parse(raw: &str) -> Result<Self, UpdaterError> {
        match raw {
            INSTALL_ROOT_TARGET_LINUX_DIR => Ok(Self::LinuxInstallDir),
            INSTALL_ROOT_TARGET_WINDOWS_DIR => Ok(Self::WindowsStagedDir),
            other => Err(UpdaterError::Unsupported(format!(
                "`{INSTALL_ROOT_MARKER_FILENAME}` has invalid `target_kind` `{other}` (expected `{INSTALL_ROOT_TARGET_LINUX_DIR}` or `{INSTALL_ROOT_TARGET_WINDOWS_DIR}`)"
            ))),
        }
    }
}

/// Typed installation ownership descriptor persisted at `<install_root>/.nv-install-root`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallRootDescriptor {
    /// Descriptor schema version (must be [`INSTALL_ROOT_SCHEMA_VERSION`] == `1`).
    pub schema_version: u32,
    /// Reverse-DNS application identifier owning this installation root.
    pub app_id: String,
    /// Non-empty installed native semantic version string.
    pub version: String,
    /// Forward-slash relative path (zero traversal) to the primary executable inside the root.
    pub executable: String,
    /// Optional forward-slash relative path to bundled shared libraries (e.g. `"usr/lib"`).
    pub lib_dir: Option<String>,
    /// Mandatory typed installation target kind (`linux_install_dir` or `windows_staged_dir`).
    pub target_kind: InstallRootTargetKind,
}

impl InstallRootDescriptor {
    /// Constructs and validates a canonical [`InstallRootDescriptor`] with
    /// `schema_version == INSTALL_ROOT_SCHEMA_VERSION`.
    pub fn new(
        app_id: impl Into<String>,
        version: impl Into<String>,
        executable: impl Into<String>,
        lib_dir: Option<String>,
        target_kind: InstallRootTargetKind,
    ) -> Result<Self, UpdaterError> {
        let desc = Self {
            schema_version: INSTALL_ROOT_SCHEMA_VERSION,
            app_id: app_id.into(),
            version: version.into(),
            executable: executable.into(),
            lib_dir,
            target_kind,
        };
        desc.validate()?;
        Ok(desc)
    }

    /// Validates all schema, identifier, version, and relative-path invariants on this descriptor.
    pub fn validate(&self) -> Result<(), UpdaterError> {
        if self.schema_version != INSTALL_ROOT_SCHEMA_VERSION {
            return Err(UpdaterError::Unsupported(format!(
                "unsupported `{INSTALL_ROOT_MARKER_FILENAME}` schema_version {} (expected {INSTALL_ROOT_SCHEMA_VERSION})",
                self.schema_version
            )));
        }
        validate_descriptor_app_id(&self.app_id)?;
        validate_descriptor_version(&self.version)?;
        let _ = validate_safe_rel_path("executable", &self.executable)?;
        if let Some(ref lib) = self.lib_dir {
            let _ = validate_safe_rel_path("lib_dir", lib)?;
        }
        Ok(())
    }

    /// Serializes this descriptor to deterministic JSON for writing `.nv-install-root`.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(256);
        let _ = write!(out, "{{\"schema_version\":{},\"app_id\":", self.schema_version);
        push_string(&mut out, &self.app_id);
        out.push_str(",\"version\":");
        push_string(&mut out, &self.version);
        out.push_str(",\"executable\":");
        push_string(&mut out, &self.executable);
        if let Some(ref lib_dir) = self.lib_dir {
            out.push_str(",\"lib_dir\":");
            push_string(&mut out, lib_dir);
        }
        out.push_str(",\"target_kind\":");
        push_string(&mut out, self.target_kind.as_str());
        out.push('}');
        out
    }

    /// Parses and validates an `.nv-install-root` JSON document, requiring `schema_version == 1`,
    /// non-empty `version`, safe `executable`, and mandatory typed `target_kind`.
    pub fn from_json_bytes(raw: &[u8]) -> Result<Self, UpdaterError> {
        let raw = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(raw);
        if raw.len() > MAX_STATE_FILE_BYTES as usize {
            return Err(UpdaterError::PayloadTooLarge {
                actual: raw.len() as u64,
                max: u64::from(MAX_STATE_FILE_BYTES),
            });
        }
        let limits = JsonLimits {
            max_depth: 6,
            max_bytes: MAX_STATE_FILE_BYTES as usize,
            max_members: 64,
        };
        let mut s = JsonScanner::from_bytes(raw, limits).map_err(|e| {
            UpdaterError::Unsupported(format!(
                "invalid `{INSTALL_ROOT_MARKER_FILENAME}` JSON: {e}"
            ))
        })?;
        s.begin_object().map_err(|e| {
            UpdaterError::Unsupported(format!(
                "`{INSTALL_ROOT_MARKER_FILENAME}` must be a JSON object: {e}"
            ))
        })?;

        let mut schema_version: Option<u32> = None;
        let mut app_id: Option<String> = None;
        let mut version: Option<String> = None;
        let mut executable: Option<String> = None;
        let mut lib_dir: Option<String> = None;
        let mut target_kind: Option<InstallRootTargetKind> = None;

        while let Some(key) = s.next_key().map_err(desc_json_err)? {
            match &*key {
                "schema_version" => {
                    let v = s.parse_u64().map_err(desc_json_err)?;
                    schema_version = Some(u32::try_from(v).map_err(|_| {
                        UpdaterError::Unsupported("install root schema_version overflows u32".into())
                    })?);
                }
                "app_id" => app_id = Some(s.parse_str().map_err(desc_json_err)?.into_owned()),
                "version" => version = Some(s.parse_str().map_err(desc_json_err)?.into_owned()),
                "executable" => {
                    executable = Some(s.parse_str().map_err(desc_json_err)?.into_owned());
                }
                "lib_dir" => lib_dir = parse_opt_desc_str(&mut s)?,
                "target_kind" => {
                    let raw_kind = s.parse_str().map_err(desc_json_err)?;
                    target_kind = Some(InstallRootTargetKind::parse(&raw_kind)?);
                }
                _ => s.skip_value().map_err(desc_json_err)?,
            }
        }
        s.finish().map_err(desc_json_err)?;

        let schema_version = schema_version.ok_or_else(|| {
            UpdaterError::Unsupported(format!(
                "`{INSTALL_ROOT_MARKER_FILENAME}` missing `schema_version`"
            ))
        })?;
        let target_kind = target_kind.ok_or_else(|| {
            UpdaterError::Unsupported(format!(
                "`{INSTALL_ROOT_MARKER_FILENAME}` missing required `target_kind`"
            ))
        })?;
        let desc = Self {
            schema_version,
            app_id: app_id.unwrap_or_default(),
            version: version.unwrap_or_default(),
            executable: executable.unwrap_or_default(),
            lib_dir,
            target_kind,
        };
        desc.validate()?;
        Ok(desc)
    }
}

fn desc_json_err(err: nativeview_codec::json::JsonError) -> UpdaterError {
    UpdaterError::Unsupported(format!(
        "invalid `{INSTALL_ROOT_MARKER_FILENAME}` JSON: {err}"
    ))
}

fn parse_opt_desc_str(s: &mut JsonScanner<'_>) -> Result<Option<String>, UpdaterError> {
    if s.peek_kind().map_err(desc_json_err)? == JsonValueKind::Null {
        s.parse_null().map_err(desc_json_err)?;
        Ok(None)
    } else {
        Ok(Some(s.parse_str().map_err(desc_json_err)?.into_owned()))
    }
}

fn validate_descriptor_app_id(app_id: &str) -> Result<(), UpdaterError> {
    if app_id.trim().is_empty()
        || app_id.contains('/')
        || app_id.contains('\\')
        || app_id.contains("..")
        || app_id.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return Err(UpdaterError::Unsupported(format!(
            "`{INSTALL_ROOT_MARKER_FILENAME}` contains missing or unsafe `app_id` `{app_id}`"
        )));
    }
    Ok(())
}

fn validate_descriptor_version(version: &str) -> Result<(), UpdaterError> {
    if version.trim().is_empty() || version.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(UpdaterError::Unsupported(format!(
            "`{INSTALL_ROOT_MARKER_FILENAME}` requires a non-empty `version` without control characters"
        )));
    }
    Ok(())
}

fn validate_safe_rel_path(field: &str, raw: &str) -> Result<PathBuf, UpdaterError> {
    if raw.is_empty()
        || raw.starts_with('/')
        || raw.starts_with('\\')
        || raw.contains('\\')
        || raw.bytes().any(|b| b == 0 || b < 0x20 || b == 0x7f)
    {
        return Err(UpdaterError::Unsupported(format!(
            "`{INSTALL_ROOT_MARKER_FILENAME}` field `{field}` must be a non-empty forward-slash relative path, got `{raw}`"
        )));
    }
    if raw.len() >= 2 && raw.as_bytes()[0].is_ascii_alphabetic() && raw.as_bytes()[1] == b':' {
        return Err(UpdaterError::Unsupported(format!(
            "`{INSTALL_ROOT_MARKER_FILENAME}` field `{field}` must not contain a drive prefix"
        )));
    }
    let mut clean = PathBuf::new();
    for comp in Path::new(raw).components() {
        match comp {
            Component::Normal(seg) => {
                if seg.to_string_lossy().contains(':') {
                    return Err(UpdaterError::Unsupported(format!(
                        "`{INSTALL_ROOT_MARKER_FILENAME}` field `{field}` contains disallowed `:`"
                    )));
                }
                clean.push(seg);
            }
            Component::CurDir | Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(UpdaterError::Unsupported(format!(
                    "`{INSTALL_ROOT_MARKER_FILENAME}` field `{field}` contains disallowed path traversal `{raw}`"
                )));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(UpdaterError::Unsupported(format!(
            "`{INSTALL_ROOT_MARKER_FILENAME}` field `{field}` resolves to empty path"
        )));
    }
    Ok(clean)
}

/// Reads and validates `<dir>/.nv-install-root` and verifies that `<dir>/<executable>` is an
/// existing regular file strictly contained within `dir`.
pub fn load_install_root_descriptor(dir: &Path) -> Result<InstallRootDescriptor, UpdaterError> {
    let marker = dir.join(INSTALL_ROOT_MARKER_FILENAME);
    let raw = fs::read(&marker).map_err(|_| {
        UpdaterError::Unsupported(format!(
            "refusing to replace directory `{}` lacking `{INSTALL_ROOT_MARKER_FILENAME}`",
            dir.display()
        ))
    })?;
    let desc = InstallRootDescriptor::from_json_bytes(&raw)?;
    let exe_rel = validate_safe_rel_path("executable", &desc.executable)?;
    let exe_path = dir.join(&exe_rel);
    let meta = fs::symlink_metadata(&exe_path).map_err(|_| {
        UpdaterError::Unsupported(format!(
            "`{INSTALL_ROOT_MARKER_FILENAME}` declared executable `{}` does not exist inside `{}`",
            desc.executable,
            dir.display()
        ))
    })?;
    if !meta.file_type().is_file() {
        return Err(UpdaterError::Unsupported(format!(
            "`{INSTALL_ROOT_MARKER_FILENAME}` declared executable `{}` is not a regular file",
            desc.executable
        )));
    }
    if let (Ok(canon_dir), Ok(canon_exe)) = (fs::canonicalize(dir), fs::canonicalize(&exe_path))
        && !canon_exe.starts_with(&canon_dir)
    {
        return Err(UpdaterError::Unsupported(format!(
            "`{INSTALL_ROOT_MARKER_FILENAME}` declared executable `{}` escapes `{}`",
            desc.executable,
            dir.display()
        )));
    }
    Ok(desc)
}

/// Single canonical multi-file install-root entrypoint resolver shared across verification,
/// digest calculation, and launch.
///
/// Requires a valid `.nv-install-root` matching `expected_kind` and returns both the parsed
/// [`InstallRootDescriptor`] and the verified contained path to `<dir>/<executable>`.
pub fn resolve_install_root_entrypoint(
    dir: &Path,
    expected_kind: InstallRootTargetKind,
) -> Result<(InstallRootDescriptor, PathBuf), UpdaterError> {
    let desc = load_install_root_descriptor(dir)?;
    if desc.target_kind != expected_kind {
        return Err(UpdaterError::Unsupported(format!(
            "`{INSTALL_ROOT_MARKER_FILENAME}` target_kind `{}` does not match expected `{}`",
            desc.target_kind.as_str(),
            expected_kind.as_str()
        )));
    }
    let exe_path = dir.join(&desc.executable);
    Ok((desc, exe_path))
}

/// Returns `true` when `dir` is a shared/system path that MUST NEVER be swapped as a whole
/// directory (`C:\`, `/`, `Windows`, `System32`, `Program Files`, `Program Files (x86)`, `Users`,
/// `Desktop`, `Downloads`, `Temp`, `/usr`, `/usr/bin`, `/bin`, `/tmp`, etc.).
#[must_use]
pub fn is_shared_or_system_dir(dir: &Path) -> bool {
    let raw = dir.to_string_lossy();
    if raw.trim().is_empty() {
        return true;
    }

    let mut segs: Vec<&str> = Vec::new();
    for comp in dir.components() {
        if let Component::Normal(os) = comp
            && let Some(s) = os.to_str()
        {
            for part in s.split(['/', '\\']) {
                if !part.is_empty() && !(part.len() == 2 && part.as_bytes()[1] == b':') {
                    segs.push(part);
                }
            }
        }
    }
    if segs.is_empty() {
        return true;
    }

    let first = segs[0];
    let last = *segs.last().unwrap_or(&"");

    if first.eq_ignore_ascii_case("windows") {
        return true;
    }
    if segs.len() <= 2 && (first.eq_ignore_ascii_case("users") || first.eq_ignore_ascii_case("home")) {
        return true;
    }

    let exact_shared: &[&[&str]] = &[
        &["usr"],
        &["usr", "bin"],
        &["usr", "local"],
        &["usr", "local", "bin"],
        &["bin"],
        &["sbin"],
        &["lib"],
        &["lib64"],
        &["etc"],
        &["opt"],
        &["var"],
        &["var", "tmp"],
        &["tmp"],
        &["applications"],
        &["program files"],
        &["program files (x86)"],
        &["programdata"],
    ];
    for pattern in exact_shared {
        if segs.len() == pattern.len()
            && segs
                .iter()
                .zip(pattern.iter())
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
        {
            return true;
        }
    }

    let shared_leaves = [
        "windows",
        "system32",
        "syswow64",
        "program files",
        "program files (x86)",
        "programdata",
        "users",
        "desktop",
        "downloads",
        "documents",
        "temp",
        "tmp",
        "bin",
        "sbin",
        "usr",
    ];
    shared_leaves.iter().any(|s| last.eq_ignore_ascii_case(s))
}

/// Returns `true` when `dir` is a verified app-owned installation root containing a valid
/// `.nv-install-root` [`InstallRootDescriptor`] matching `expected_app_id` (when provided).
#[must_use]
pub fn is_verified_app_owned_install_root(dir: &Path, expected_app_id: Option<&str>) -> bool {
    validate_app_owned_install_root(dir, expected_app_id).is_ok()
}

/// Verifies that `dir` is an app-owned installation root suitable for whole-directory replacement
/// (`WindowsStagedDir` / `LinuxInstallDir`).
///
/// Requires a valid typed `.nv-install-root` [`InstallRootDescriptor`] with `schema_version == 1`,
/// non-empty `version`, typed `target_kind`, `app_id == expected_app_id` (when provided), and an
/// existing regular `executable` inside `dir`.
/// NEVER accepts a bare `nv_updater_config.json` alone as directory-ownership authorization.
pub fn validate_app_owned_install_root(
    dir: &Path,
    expected_app_id: Option<&str>,
) -> Result<InstallRootDescriptor, UpdaterError> {
    if is_shared_or_system_dir(dir) {
        return Err(UpdaterError::Unsupported(format!(
            "refusing to replace shared or system directory `{}`",
            dir.display()
        )));
    }
    if !dir.is_dir() {
        return Err(UpdaterError::Unsupported(format!(
            "install root `{}` is not a directory",
            dir.display()
        )));
    }
    let desc = load_install_root_descriptor(dir)?;
    if let Some(expected) = expected_app_id
        && (expected.trim().is_empty() || desc.app_id != expected)
    {
        return Err(UpdaterError::Unsupported(format!(
            "`{INSTALL_ROOT_MARKER_FILENAME}` app_id `{}` does not match expected `{expected}`",
            desc.app_id
        )));
    }
    Ok(desc)
}
