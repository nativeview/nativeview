//! Single authoritative release publication layout shared by `nv release manifest`,
//! `nv release ota`, and `nv deploy s3` so every emitted feed download/delta URL matches the
//! exact object key uploaded to S3/R2 or CDN storage 1:1.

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

/// Returns `true` when `path_or_url` already terminates in `<version>` or `v<version>` (such as
/// GitHub Releases `.../releases/download/v2.0.0` or a pre-versioned base URL `.../v2.0.0`).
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
    /// When `true`, place `<channel>/` between root/prefix and feeds/artifacts.
    pub include_channel_segment: bool,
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
    /// - Otherwise, mutable feeds live at `<base_url>/<feed>` and immutable binaries/deltas live
    ///   at `<base_url>/<version>/<filename>` — matching `nv deploy s3` 1:1.
    pub fn from_base_url(
        raw_base_url: &str,
        channel: &str,
        version: &str,
    ) -> Result<Self, String> {
        let vars = LayoutVars { channel, version, target: None, arch: None };
        let had_version_tpl = raw_base_url.contains("{{version}}");
        let expanded = expand_layout_template(raw_base_url.trim(), &vars)?;
        let normalized = expanded.trim().trim_end_matches('/').to_owned();
        if !normalized.starts_with("https://") && !normalized.starts_with("http://") {
            return Err(format!(
                "base_url must start with https:// or http:// (got '{raw_base_url}')"
            ));
        }
        let versioned_artifact_dir =
            !(had_version_tpl || ends_with_version_segment(&normalized, version));
        Ok(Self {
            base_url: normalized,
            prefix: None,
            channel: channel.trim().to_owned(),
            version: version.trim().to_owned(),
            include_channel_segment: false,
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
        let vars = LayoutVars { channel, version, target: None, arch: None };
        let expanded = expand_layout_template(endpoint_template.trim(), &vars)?;
        let (parent, _) = expanded.rsplit_once('/').ok_or_else(|| {
            format!("updater endpoint '{endpoint_template}' has no parent URL path")
        })?;
        Self::from_base_url(parent, channel, version)
    }

    /// Constructs an S3/R2 object-key layout for `nv deploy s3`, expanding any `{{channel}}` or
    /// `{{version}}` templates in `prefix`.
    pub fn for_s3(
        raw_prefix: Option<&str>,
        channel: &str,
        version: &str,
        include_channel_segment: bool,
    ) -> Result<Self, String> {
        let vars = LayoutVars { channel, version, target: None, arch: None };
        let had_version_tpl = raw_prefix.is_some_and(|p| p.contains("{{version}}"));
        let prefix = normalize_prefix(raw_prefix, &vars)?;
        let versioned_artifact_dir = !(had_version_tpl
            || prefix
                .as_deref()
                .is_some_and(|p| ends_with_version_segment(p, version)));
        Ok(Self {
            base_url: String::new(),
            prefix,
            channel: channel.trim().to_owned(),
            version: version.trim().to_owned(),
            include_channel_segment,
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

    /// Relative path (below `base_url` / `prefix`) for a mutable release feed file
    /// (`latest.json`, `ota-manifest.json`, `appcast.xml`, `<App>.appinstaller`, `sw-manifest.json`).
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

    /// Resolves any relative object path (or explicit override) under `self.prefix`.
    #[must_use]
    pub fn join_prefix(&self, rel_path: &str) -> String {
        let clean = rel_path.trim_start_matches('/');
        match self.prefix.as_deref() {
            Some(p) if !p.is_empty() => format!("{p}/{clean}"),
            _ => clean.to_owned(),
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
