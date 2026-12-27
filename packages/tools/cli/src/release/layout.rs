//! Single authoritative release publication layout and persisted `release-plan.json`
//! ([`ReleasePublicationPlan`]) shared by `nv release manifest`, `nv release ota`, and
//! `nv deploy s3` so every emitted feed download/delta URL matches the exact object key uploaded
//! to S3/R2 or CDN storage 1:1 across channels (`stable`, `beta`, etc.).

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_hash::is_sha256_hex;
use serde::{Deserialize, Serialize};

/// Canonical filename of the persisted release publication plan emitted by `nv release manifest`
/// and `nv release ota`, and consumed by `nv deploy s3` / `nv deploy`.
pub const RELEASE_PLAN_FILENAME: &str = "release-plan.json";
/// Current schema version of [`ReleasePublicationPlan`].
pub const RELEASE_PLAN_SCHEMA_VERSION: u32 = 1;

/// Publication role of a file entry inside `release-plan.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReleaseArtifactRole {
    /// Updater-eligible payload, desktop installer, delta, checksum, signature, or release feed.
    #[default]
    ReleaseAsset,
    /// Store-only mobile deliverable (`.ipa`, `.aab`, `.apk`) preserved in closed inventories for
    /// Apple ASC / Google Play while excluded from `latest.json`.
    StorePackage,
    /// Unpacked Web PWA file staged under `pwa/` for CDN/S3 hosting (skipped on flat asset hosts).
    PwaAsset,
}

/// One planned file entry inside `release-plan.json` binding local staging path, S3/CDN object
/// key, public URL, content digest, and cache immutability 1:1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleasePublicationEntry {
    /// Local staging relative path (filename or nested relative path inside the publish directory).
    pub relative_path: String,
    /// Explicit local staging path relative to the publish directory (e.g.
    /// `"2.0.0/assets/<sha256>/icons/logo.png"`). Defaults to `relative_path` when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
    /// Relative publication object key below the bucket/CDN root prefix (channel-scoped when
    /// channel separation is active).
    pub object_key: String,
    /// Exact public HTTP(S) URL emitted into feeds (`latest.json`, `ota-manifest.json`, etc.).
    pub public_url: String,
    /// Lowercase 64-char SHA-256 hex digest of the file bytes.
    pub sha256: String,
    /// Exact file byte size.
    pub size_bytes: u64,
    /// `true` for immutable versioned payloads uploaded first; `false` for mutable feeds uploaded last.
    pub immutable: bool,
    /// Optional target platform label (`"macos"`, `"windows"`, `"linux"`, `"android"`, `"ios"`, `"web"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Optional architecture label (`"arm64"`, `"x86_64"`, `"universal"`, `"arm64-v8a"`, `"wasm32"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    /// Publication role distinguishing release/CDN assets, store-only packages, and PWA tree files.
    #[serde(default)]
    pub role: ReleaseArtifactRole,
}

impl ReleasePublicationEntry {
    /// Attaches optional `(target, arch)` metadata and a [`ReleaseArtifactRole`].
    #[must_use]
    pub fn with_meta(
        mut self,
        target: Option<String>,
        arch: Option<String>,
        role: ReleaseArtifactRole,
    ) -> Self {
        self.target = target;
        self.arch = arch;
        self.role = role;
        self
    }

    /// Returns the local staging relative path (`local_path` when explicitly set, else
    /// `relative_path`).
    #[must_use]
    pub fn resolved_local_path(&self) -> &str {
        self.local_path
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.relative_path)
    }
}

/// Single resolved publication plan persisted as `release-plan.json` by `nv release manifest` and
/// `nv release ota` and consumed by `nv deploy` / `nv deploy s3`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleasePublicationPlan {
    /// Plan schema version (always [`RELEASE_PLAN_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Reverse-DNS application identifier (empty when inferred without a package manifest).
    #[serde(default)]
    pub app_id: String,
    /// Release channel name (e.g. `"stable"`, `"beta"`).
    pub channel: String,
    /// Release SemVer version string.
    pub version: String,
    /// Normalized public HTTP(S) base URL (without trailing `/`).
    pub base_url: String,
    /// Whether `<channel>/` is included in object keys below the root prefix.
    #[serde(default)]
    pub include_channel_segment: bool,
    /// Deterministically sorted publication entries.
    pub files: Vec<ReleasePublicationEntry>,
}

impl ReleasePublicationPlan {
    /// Creates an empty publication plan for `(app_id, channel, version, layout)`.
    #[must_use]
    pub fn new(
        app_id: impl Into<String>,
        channel: impl Into<String>,
        version: impl Into<String>,
        layout: &ReleasePublicationLayout,
    ) -> Self {
        Self {
            schema_version: RELEASE_PLAN_SCHEMA_VERSION,
            app_id: app_id.into(),
            channel: channel.into(),
            version: version.into(),
            base_url: layout.base_url.clone(),
            include_channel_segment: layout.include_channel_segment || layout.base_url_has_channel_segment,
            files: Vec::new(),
        }
    }

    /// Inserts or replaces an entry matching `relative_path`, rejecting contradictory digests or
    /// colliding destination `object_key`s across distinct local paths.
    pub fn upsert_entry(&mut self, entry: ReleasePublicationEntry) -> Result<(), String> {
        if let Some(collider) = self
            .files
            .iter()
            .find(|e| e.object_key == entry.object_key && e.relative_path != entry.relative_path)
        {
            return Err(format!(
                "conflicting release plan destination object_key '{}' for '{}' vs '{}'",
                entry.object_key, collider.relative_path, entry.relative_path
            ));
        }
        if let Some(existing) = self
            .files
            .iter_mut()
            .find(|e| e.relative_path == entry.relative_path)
        {
            if existing.object_key != entry.object_key {
                return Err(format!(
                    "conflicting object_key for release plan entry '{}' ('{}' vs '{}')",
                    entry.relative_path, existing.object_key, entry.object_key
                ));
            }
            if existing.sha256 != entry.sha256 && (existing.immutable || entry.immutable) {
                return Err(format!(
                    "conflicting SHA-256 for immutable release plan entry '{}' ({} vs {})",
                    entry.relative_path, existing.sha256, entry.sha256
                ));
            }
            *existing = entry;
        } else {
            self.files.push(entry);
        }
        self.files.sort_by(|a, b| a.object_key.cmp(&b.object_key).then_with(|| a.relative_path.cmp(&b.relative_path)));
        Ok(())
    }

    /// Looks up a planned file by basename / `relative_path`.
    #[must_use]
    pub fn find_by_filename(&self, filename: &str) -> Option<&ReleasePublicationEntry> {
        self.files.iter().find(|e| {
            e.relative_path == filename
                || Path::new(&e.relative_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    == Some(filename)
        })
    }

    /// Reads and validates a `release-plan.json` file.
    pub fn read_file(path: &Path) -> Result<Self, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
        let plan: Self = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid {RELEASE_PLAN_FILENAME} '{}': {e}", path.display()))?;
        if plan.schema_version != RELEASE_PLAN_SCHEMA_VERSION {
            return Err(format!(
                "unsupported {RELEASE_PLAN_FILENAME} schema_version {} (expected {})",
                plan.schema_version, RELEASE_PLAN_SCHEMA_VERSION
            ));
        }
        if plan.app_id.trim().is_empty() {
            return Err(format!("{RELEASE_PLAN_FILENAME} missing non-empty `app_id`"));
        }
        if plan.channel.trim().is_empty() {
            return Err(format!("{RELEASE_PLAN_FILENAME} missing non-empty `channel`"));
        }
        if plan.version.trim().is_empty() {
            return Err(format!("{RELEASE_PLAN_FILENAME} missing non-empty `version`"));
        }
        for entry in &plan.files {
            if !is_sha256_hex(&entry.sha256) {
                return Err(format!(
                    "{RELEASE_PLAN_FILENAME} entry '{}' has invalid sha256 '{}'",
                    entry.relative_path, entry.sha256
                ));
            }
        }
        Ok(plan)
    }

    /// Validates BEFORE writing any output files that `(app_id, channel, version)` is non-empty
    /// and does not conflict with an existing `<dir>/release-plan.json`. Never allows empty
    /// wildcard `app_id` matching.
    pub fn validate_dir_compatible(
        dir: &Path,
        app_id: &str,
        channel: &str,
        version: &str,
    ) -> Result<(), String> {
        let app_id = app_id.trim();
        let channel = channel.trim();
        let version = version.trim();
        if app_id.is_empty() {
            return Err(format!(
                "{RELEASE_PLAN_FILENAME} requires a non-empty `app_id` (wildcard empty app_id is forbidden)"
            ));
        }
        if channel.is_empty() {
            return Err(format!("{RELEASE_PLAN_FILENAME} requires a non-empty `channel`"));
        }
        if version.is_empty() {
            return Err(format!("{RELEASE_PLAN_FILENAME} requires a non-empty `version`"));
        }
        let dest = dir.join(RELEASE_PLAN_FILENAME);
        if dest.is_file() {
            let prev = Self::read_file(&dest)?;
            if prev.app_id != app_id
                || !prev.channel.eq_ignore_ascii_case(channel)
                || prev.version != version
            {
                return Err(format!(
                    "conflicting existing {RELEASE_PLAN_FILENAME} in '{}': existing=(app_id='{}', channel='{}', version='{}') vs incoming=(app_id='{}', channel='{}', version='{}'); refusing to overwrite stale release directory — use a clean output directory",
                    dir.display(), prev.app_id, prev.channel, prev.version, app_id, channel, version,
                ));
            }
        }
        Ok(())
    }

    /// Merges with an existing `<dir>/release-plan.json` in memory without modifying disk,
    /// rejecting incompatible `(app_id, channel, version)` or conflicting entries.
    pub fn merge_for_dir(&self, dir: &Path) -> Result<Self, String> {
        Self::validate_dir_compatible(dir, &self.app_id, &self.channel, &self.version)?;
        let dest = dir.join(RELEASE_PLAN_FILENAME);
        let mut merged = if dest.is_file() {
            let mut m = Self::read_file(&dest)?;
            m.include_channel_segment |= self.include_channel_segment;
            for entry in &self.files {
                m.upsert_entry(entry.clone())?;
            }
            m
        } else {
            self.clone()
        };
        merged.files.sort_by(|a, b| a.object_key.cmp(&b.object_key).then_with(|| a.relative_path.cmp(&b.relative_path)));
        Ok(merged)
    }

    /// Merges with an existing `<dir>/release-plan.json` ONLY when non-empty `(app_id, channel,
    /// version)` match exactly; strictly rejects conflicting existing plans or empty `app_id`.
    pub fn upsert_and_write(&self, dir: &Path) -> Result<PathBuf, String> {
        let merged = self.merge_for_dir(dir)?;
        fs::create_dir_all(dir)
            .map_err(|e| format!("failed to create '{}': {e}", dir.display()))?;
        let dest = dir.join(RELEASE_PLAN_FILENAME);
        let mut json = serde_json::to_string_pretty(&merged)
            .map_err(|e| format!("failed to serialize {RELEASE_PLAN_FILENAME}: {e}"))?;
        json.push('\n');
        let tmp = dir.join(format!(".{RELEASE_PLAN_FILENAME}.{}.nvtmp", std::process::id()));
        fs::write(&tmp, json.as_bytes())
            .map_err(|e| format!("failed to write '{}': {e}", tmp.display()))?;
        fs::rename(&tmp, &dest)
            .map_err(|e| format!("failed to publish '{}': {e}", dest.display()))?;
        Ok(dest)
    }
}

/// Template variables expanded across release URLs and S3/R2 prefixes (`{{channel}}`,
/// `{{version}}`, `{{target}}`, `{{arch}}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutVars<'a> {
    /// Release channel name (e.g. `"stable"`, `"beta"`).
    pub channel: &'a str,
    /// Release SemVer version string (e.g. `"2.0.0"`).
    pub version: &'a str,
    /// Optional target OS/platform token (e.g. `"macos"`, `"windows"`, `"linux"`).
    pub target: Option<&'a str>,
    /// Optional architecture token (e.g. `"arm64"`, `"x86_64"`).
    pub arch: Option<&'a str>,
}

/// Expands `{{channel}}`, `{{version}}`, `{{target}}`, and `{{arch}}` template placeholders in
/// `template`, returning an error if any placeholder cannot be resolved or remains unexpanded.
pub fn expand_layout_template(template: &str, vars: &LayoutVars<'_>) -> Result<String, String> {
    let mut out = template.replace("{{channel}}", vars.channel.trim());
    out = out.replace("{{version}}", vars.version.trim());
    if out.contains("{{target}}") {
        let target = vars
            .target
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                format!("template '{template}' contains '{{{{target}}}}' but no target was provided")
            })?;
        out = out.replace("{{target}}", target);
    }
    if out.contains("{{arch}}") {
        let arch = vars
            .arch
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                format!("template '{template}' contains '{{{{arch}}}}' but no arch was provided")
            })?;
        out = out.replace("{{arch}}", arch);
    }
    if let Some(start) = out.find("{{") {
        let rest = &out[start..];
        let token = rest
            .find("}}")
            .map(|end| &rest[..end + 2])
            .unwrap_or(rest);
        return Err(format!(
            "unsupported or unexpanded release layout template placeholder '{token}' in '{template}'"
        ));
    }
    Ok(out)
}

#[must_use]
fn ends_with_version_segment(path_or_url: &str, version: &str) -> bool {
    let trimmed = path_or_url.trim_end_matches('/');
    let ver = version.trim();
    if ver.is_empty() {
        return false;
    }
    let last_seg = trimmed.rsplit('/').next().unwrap_or("");
    last_seg == ver || last_seg == format!("v{ver}")
}

/// Returns `true` when the final `/`-delimited segment of `path_or_url` matches `channel`
/// (ASCII case-insensitive), ignoring trailing slashes.
#[must_use]
pub fn path_ends_with_channel_segment(path_or_url: &str, channel: &str) -> bool {
    let ch = channel.trim();
    if ch.is_empty() {
        return false;
    }
    let trimmed = path_or_url.trim_end_matches('/');
    trimmed
        .rsplit('/')
        .next()
        .is_some_and(|seg| seg.eq_ignore_ascii_case(ch))
}

/// Returns `true` when any path segment of `path_or_url` (excluding `scheme://authority` for
/// HTTP(S) URLs) equals `channel` (ASCII case-insensitive).
#[must_use]
pub fn path_has_channel_segment(path_or_url: &str, channel: &str) -> bool {
    let ch = channel.trim();
    if ch.is_empty() {
        return false;
    }
    let path_only = if let Some((_, rest)) = path_or_url.split_once("://") {
        match rest.find('/') {
            Some(idx) => &rest[idx + 1..],
            None => "",
        }
    } else {
        path_or_url
    };
    path_only
        .split('/')
        .any(|seg| !seg.is_empty() && seg.eq_ignore_ascii_case(ch))
}

fn normalize_prefix(raw: Option<&str>, vars: &LayoutVars<'_>) -> Result<Option<String>, String> {
    let Some(pfx) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let expanded = expand_layout_template(pfx, vars)?;
    let cleaned = expanded.trim_matches('/').to_owned();
    if cleaned.is_empty() {
        Ok(None)
    } else {
        Ok(Some(cleaned))
    }
}

/// Canonical publication layout mapping release feeds (`latest.json`, `ota-manifest.json`,
/// `appcast.xml`, `<App>.appinstaller`, `sw-manifest.json`) and immutable versioned payloads
/// (binaries, `.nvdelta`, `.sig`, `SHA256SUMS.txt`) to matching public URLs and S3/R2 object keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleasePublicationLayout {
    /// Normalized public HTTP(S) base URL (templates expanded, no trailing `/`).
    pub base_url: String,
    /// Optional S3/R2 object key prefix (templates expanded, no leading/trailing `/`).
    pub prefix: Option<String>,
    /// Release channel name (e.g. `"stable"`).
    pub channel: String,
    /// Release SemVer version string (e.g. `"2.0.0"`).
    pub version: String,
    /// When `true`, place `<channel>/` between `base_url`/prefix and feeds/artifacts.
    pub include_channel_segment: bool,
    /// `true` when `base_url` itself already carries `<channel>` (via `{{channel}}` or suffix).
    pub base_url_has_channel_segment: bool,
    /// When `true`, nest immutable artifacts under `<version>/<filename>`; when `false`,
    /// `base_url` / `prefix` is already version-scoped (e.g. GitHub Releases `.../download/v2.0.0`).
    pub versioned_artifact_dir: bool,
}

impl ReleasePublicationLayout {
    /// Constructs a layout from a public HTTP(S) `base_url` template, expanding `{{channel}}` and
    /// `{{version}}`.
    ///
    /// - If `raw_base_url` already ends with `<version>` or `v<version>` (or contains
    ///   `{{version}}`), artifacts sit directly under the expanded `base_url` (flat version dir).
    /// - If `channel` is non-default (`!= "stable"`) and `raw_base_url` does not already scope
    ///   by channel (`{{channel}}` or trailing `/<channel>`) or version, `include_channel_segment`
    ///   is enabled automatically so `beta` / `canary` never collide with `stable`.
    pub fn from_base_url(
        raw_base_url: &str,
        channel: &str,
        version: &str,
    ) -> Result<Self, String> {
        let ch = channel.trim();
        let vars = LayoutVars { channel: ch, version, target: None, arch: None };
        let had_version_tpl = raw_base_url.contains("{{version}}");
        let had_channel_tpl = raw_base_url.contains("{{channel}}");
        let expanded = expand_layout_template(raw_base_url.trim(), &vars)?;
        let normalized = expanded.trim().trim_end_matches('/').to_owned();
        if !normalized.starts_with("https://") && !normalized.starts_with("http://") {
            return Err(format!(
                "base_url must start with https:// or http:// (got '{raw_base_url}')"
            ));
        }
        let versioned_artifact_dir =
            !(had_version_tpl || ends_with_version_segment(&normalized, version));
        let base_url_has_channel_segment =
            had_channel_tpl || path_has_channel_segment(&normalized, ch);
        let include_channel_segment = !base_url_has_channel_segment
            && !ch.is_empty()
            && !ch.eq_ignore_ascii_case("stable");
        Ok(Self {
            base_url: normalized,
            prefix: None,
            channel: ch.to_owned(),
            version: version.trim().to_owned(),
            include_channel_segment,
            base_url_has_channel_segment,
            versioned_artifact_dir,
        })
    }

    /// Constructs a layout from an `[updater].endpoints` feed URL template such as
    /// `"https://cdn.example.com/releases/{{channel}}/latest.json"`, expanding templates and
    /// stripping the trailing feed filename.
    pub fn from_endpoint_template(
        endpoint_template: &str,
        channel: &str,
        version: &str,
    ) -> Result<Self, String> {
        let had_channel_tpl = endpoint_template.contains("{{channel}}");
        let vars = LayoutVars { channel, version, target: None, arch: None };
        let expanded = expand_layout_template(endpoint_template.trim(), &vars)?;
        let (parent, _) = expanded.rsplit_once('/').ok_or_else(|| {
            format!("updater endpoint '{endpoint_template}' has no parent URL path")
        })?;
        let mut layout = Self::from_base_url(parent, channel, version)?;
        if had_channel_tpl {
            layout.base_url_has_channel_segment = true;
            layout.include_channel_segment = false;
        }
        Ok(layout)
    }

    /// Constructs an S3/R2 object-key layout for `nv deploy s3`, expanding any `{{channel}}` or
    /// `{{version}}` templates in `prefix`.
    pub fn for_s3(
        raw_prefix: Option<&str>,
        channel: &str,
        version: &str,
        include_channel_segment: bool,
    ) -> Result<Self, String> {
        let ch = channel.trim();
        let vars = LayoutVars { channel: ch, version, target: None, arch: None };
        let had_version_tpl = raw_prefix.is_some_and(|p| p.contains("{{version}}"));
        let had_channel_tpl = raw_prefix.is_some_and(|p| p.contains("{{channel}}"));
        let prefix = normalize_prefix(raw_prefix, &vars)?;
        let versioned_artifact_dir = !(had_version_tpl
            || prefix
                .as_deref()
                .is_some_and(|p| ends_with_version_segment(p, version)));
        let prefix_has_channel = had_channel_tpl
            || prefix
                .as_deref()
                .is_some_and(|p| path_has_channel_segment(p, ch));
        let eff_include_channel = (include_channel_segment
            || (!ch.is_empty() && !ch.eq_ignore_ascii_case("stable")))
            && !prefix_has_channel;
        Ok(Self {
            base_url: String::new(),
            prefix,
            channel: ch.to_owned(),
            version: version.trim().to_owned(),
            include_channel_segment: eff_include_channel,
            base_url_has_channel_segment: prefix_has_channel,
            versioned_artifact_dir,
        })
    }

    /// Attaches an explicit S3/R2 key prefix (expanding templates) for combined URL + key resolution.
    pub fn with_prefix(mut self, raw_prefix: Option<&str>) -> Result<Self, String> {
        let vars = LayoutVars {
            channel: &self.channel,
            version: &self.version,
            target: None,
            arch: None,
        };
        self.prefix = normalize_prefix(raw_prefix, &vars)?;
        Ok(self)
    }

    /// Relative path (below `base_url` / `prefix`) for a mutable release feed file.
    #[must_use]
    pub fn feed_rel_path(&self, filename: &str) -> String {
        let clean = filename.trim_start_matches('/');
        if self.include_channel_segment {
            format!("{}/{clean}", self.channel)
        } else {
            clean.to_owned()
        }
    }

    /// Relative path (below `base_url` / `prefix`) for an immutable versioned artifact or delta.
    #[must_use]
    pub fn artifact_rel_path(&self, filename: &str) -> String {
        let clean = filename.trim_start_matches('/');
        match (self.include_channel_segment, self.versioned_artifact_dir) {
            (true, true) => format!("{}/{}/{clean}", self.channel, self.version),
            (true, false) => format!("{}/{clean}", self.channel),
            (false, true) => format!("{}/{clean}", self.version),
            (false, false) => clean.to_owned(),
        }
    }

    /// Canonical channel-aware object key stored in `release-plan.json` (includes `<channel>/`
    /// whenever channel separation is active on either `base_url` or `include_channel_segment`).
    #[must_use]
    pub fn plan_feed_object_key(&self, filename: &str) -> String {
        let clean = filename.trim_start_matches('/');
        if (self.include_channel_segment || self.base_url_has_channel_segment)
            && !self.channel.is_empty()
        {
            format!("{}/{clean}", self.channel)
        } else {
            clean.to_owned()
        }
    }

    /// Canonical channel-aware object key stored in `release-plan.json` for an immutable artifact.
    #[must_use]
    pub fn plan_artifact_object_key(&self, filename: &str) -> String {
        let clean = filename.trim_start_matches('/');
        let has_ch = (self.include_channel_segment || self.base_url_has_channel_segment)
            && !self.channel.is_empty();
        match (has_ch, self.versioned_artifact_dir) {
            (true, true) => format!("{}/{}/{clean}", self.channel, self.version),
            (true, false) => format!("{}/{clean}", self.channel),
            (false, true) => format!("{}/{clean}", self.version),
            (false, false) => clean.to_owned(),
        }
    }

    /// Full public HTTP(S) URL for a mutable release feed file.
    #[must_use]
    pub fn feed_url(&self, filename: &str) -> String {
        format!("{}/{}", self.base_url, self.feed_rel_path(filename))
    }

    /// Full public HTTP(S) URL for an immutable release artifact or `.nvdelta` patch.
    #[must_use]
    pub fn artifact_url(&self, filename: &str) -> String {
        format!("{}/{}", self.base_url, self.artifact_rel_path(filename))
    }

    /// Full S3/R2 object key for a mutable release feed file.
    #[must_use]
    pub fn feed_object_key(&self, filename: &str) -> String {
        self.join_prefix(&self.feed_rel_path(filename))
    }

    /// Full S3/R2 object key for an immutable release artifact or `.nvdelta` patch.
    #[must_use]
    pub fn artifact_object_key(&self, filename: &str) -> String {
        self.join_prefix(&self.artifact_rel_path(filename))
    }

    /// Resolves any relative object path (or explicit override from `release-plan.json`) under
    /// `self.prefix`, deduplicating a leading `<channel>/` if `self.prefix` already ends in `<channel>`.
    #[must_use]
    pub fn join_prefix(&self, rel_path: &str) -> String {
        let mut clean = rel_path.trim_start_matches('/');
        if let Some(p) = self.prefix.as_deref().filter(|p| !p.is_empty()) {
            if !self.channel.is_empty()
                && path_has_channel_segment(p, &self.channel)
                && let Some(rest) = clean.strip_prefix(&self.channel).and_then(|r| r.strip_prefix('/'))
            {
                clean = rest;
            }
            format!("{p}/{clean}")
        } else {
            clean.to_owned()
        }
    }

    /// Maps an emitted public URL back to its exact S3/R2 object key (for parity verification).
    #[must_use]
    pub fn url_to_object_key(&self, url: &str) -> Option<String> {
        let root = format!("{}/", self.base_url);
        let rel = url.strip_prefix(&root)?;
        Some(self.join_prefix(rel))
    }
}
