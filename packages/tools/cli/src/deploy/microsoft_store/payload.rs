//! Microsoft Store Partner Center package diffing (architecture/identity-scoped replacement)
//! and typed writable submission sanitization (stripping read-only and credential-bearing fields
//! such as `fileUploadUrl`, `status`, and `statusDetails` before `PUT .../submissions/{id}`).

use serde_json::{json, Map, Value};

use super::super::{ends_with_ignore_ascii_case, DeployArtifact};

/// Read-only and credential-bearing top-level Partner Center submission fields that must NEVER
/// be echoed back on `PUT .../submissions/{id}`.
pub(crate) const READ_ONLY_SUBMISSION_FIELDS: &[&str] = &[
    "id",
    "fileUploadUrl",
    "status",
    "statusDetails",
    "applicationId",
    "flightId",
    "createdDate",
    "lastModifiedDate",
    "publishedDate",
];

/// Architecture / bundle bucket used for safe Microsoft Store package replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum MsixArchKey {
    /// Multi-architecture `.msixbundle` / `.appxbundle` (supersedes all per-arch packages).
    Bundle,
    /// `x64` / `x86_64` / `amd64`.
    X64,
    /// `arm64` / `aarch64`.
    Arm64,
    /// `x86` / `i686` / `win32`.
    X86,
    /// Architecture-neutral package.
    Neutral,
    /// Architecture could not be inferred; falls back to filename matching.
    Unknown,
}

impl MsixArchKey {
    /// Canonical lowercase label for dry-run plans and diagnostics.
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Bundle => "bundle",
            Self::X64 => "x64",
            Self::Arm64 => "arm64",
            Self::X86 => "x86",
            Self::Neutral => "neutral",
            Self::Unknown => "unknown",
        }
    }
}

/// Classifies an MSIX/APPX package into its [`MsixArchKey`] from explicit architecture metadata
/// (Partner Center `architecture` or `package-artifacts.json` `arch`) and filename conventions.
#[must_use]
pub(crate) fn classify_msix_arch(arch: Option<&str>, filename: &str) -> MsixArchKey {
    if ends_with_ignore_ascii_case(filename, ".msixbundle")
        || ends_with_ignore_ascii_case(filename, ".appxbundle")
    {
        return MsixArchKey::Bundle;
    }
    if let Some(raw) = arch.map(str::trim).filter(|s| !s.is_empty()) {
        if raw.eq_ignore_ascii_case("x64")
            || raw.eq_ignore_ascii_case("x86_64")
            || raw.eq_ignore_ascii_case("amd64")
        {
            return MsixArchKey::X64;
        }
        if raw.eq_ignore_ascii_case("arm64") || raw.eq_ignore_ascii_case("aarch64") {
            return MsixArchKey::Arm64;
        }
        if raw.eq_ignore_ascii_case("x86")
            || raw.eq_ignore_ascii_case("i686")
            || raw.eq_ignore_ascii_case("win32")
        {
            return MsixArchKey::X86;
        }
        if raw.eq_ignore_ascii_case("neutral") {
            return MsixArchKey::Neutral;
        }
        if raw.eq_ignore_ascii_case("bundle") {
            return MsixArchKey::Bundle;
        }
    }

    let stem = filename
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(filename);
    for token in stem.split(['_', '-', '.']) {
        if token.eq_ignore_ascii_case("x64")
            || token.eq_ignore_ascii_case("x86_64")
            || token.eq_ignore_ascii_case("amd64")
        {
            return MsixArchKey::X64;
        }
        if token.eq_ignore_ascii_case("arm64") || token.eq_ignore_ascii_case("aarch64") {
            return MsixArchKey::Arm64;
        }
        if token.eq_ignore_ascii_case("x86")
            || token.eq_ignore_ascii_case("i686")
            || token.eq_ignore_ascii_case("win32")
        {
            return MsixArchKey::X86;
        }
        if token.eq_ignore_ascii_case("neutral") {
            return MsixArchKey::Neutral;
        }
    }
    if stem
        .as_bytes()
        .windows(6)
        .any(|w| w.eq_ignore_ascii_case(b"x86_64"))
    {
        return MsixArchKey::X64;
    }
    MsixArchKey::Unknown
}

/// Summary of package mutations applied to `applicationPackages` / `flightPackages`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct StorePackageDiff {
    /// Newly uploaded packages added as `PendingUpload`.
    pub added: Vec<String>,
    /// Existing packages marked `PendingDelete` because they match an uploaded architecture/bundle.
    pub replaced: Vec<String>,
    /// Existing packages preserved untouched (different architecture not being replaced).
    pub kept: Vec<String>,
}

impl StorePackageDiff {
    /// Formats a concise one-line summary for `--dry-run` plans and deploy outcome notes.
    #[must_use]
    pub(crate) fn summary_line(&self) -> String {
        let fmt_list = |items: &[String]| {
            if items.is_empty() {
                "none".to_owned()
            } else {
                items.join(", ")
            }
        };
        format!(
            "packages diff: added=[{}], replaced=[{}], kept=[{}]",
            fmt_list(&self.added),
            fmt_list(&self.replaced),
            fmt_list(&self.kept),
        )
    }
}

/// Updates `applicationPackages` / `flightPackages` in `submission` using architecture/bundle-scoped
/// replacement (preserving existing packages for architectures not being uploaded!), and applies
/// optional gradual rollout settings.
pub(crate) fn update_submission_packages(
    submission: &mut Value,
    is_flight: bool,
    artifacts: &[&DeployArtifact],
    rollout_bps: Option<u16>,
) -> Result<StorePackageDiff, String> {
    let packages_key = if is_flight { "flightPackages" } else { "applicationPackages" };
    let obj = submission
        .as_object_mut()
        .ok_or_else(|| "Microsoft Store submission payload is not a JSON object".to_owned())?;

    let incoming: Vec<(MsixArchKey, &DeployArtifact)> = artifacts
        .iter()
        .map(|a| (classify_msix_arch(a.arch.as_deref(), &a.filename), *a))
        .collect();
    let has_bundle = incoming.iter().any(|(k, _)| *k == MsixArchKey::Bundle);

    let packages = obj
        .entry(packages_key.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    let arr = packages
        .as_array_mut()
        .ok_or_else(|| format!("submission field '{packages_key}' is not a JSON array"))?;

    let mut diff = StorePackageDiff::default();

    for existing in arr.iter_mut() {
        let Some(pkg_obj) = existing.as_object_mut() else {
            continue;
        };
        let existing_name = pkg_obj
            .get("fileName")
            .and_then(Value::as_str)
            .unwrap_or("<unnamed>")
            .to_owned();
        let existing_arch = classify_msix_arch(
            pkg_obj.get("architecture").and_then(Value::as_str),
            &existing_name,
        );

        let should_replace = has_bundle
            || incoming.iter().any(|(inc_arch, inc_art)| {
                existing_name.eq_ignore_ascii_case(&inc_art.filename)
                    || (*inc_arch != MsixArchKey::Unknown && *inc_arch == existing_arch)
                    || (existing_arch == MsixArchKey::Bundle)
            });

        if should_replace {
            pkg_obj.insert("fileStatus".to_owned(), Value::String("PendingDelete".to_owned()));
            diff.replaced.push(format!("{existing_name} ({})", existing_arch.as_str()));
        } else {
            diff.kept.push(format!("{existing_name} ({})", existing_arch.as_str()));
        }
    }

    for (arch_key, art) in &incoming {
        let mut entry = Map::new();
        entry.insert("fileName".to_owned(), Value::String(art.filename.clone()));
        entry.insert("fileStatus".to_owned(), Value::String("PendingUpload".to_owned()));
        if !matches!(arch_key, MsixArchKey::Unknown | MsixArchKey::Bundle) {
            entry.insert(
                "architecture".to_owned(),
                Value::String(arch_key.as_str().to_owned()),
            );
        }
        arr.push(Value::Object(entry));
        diff.added.push(format!("{} ({})", art.filename, arch_key.as_str()));
    }

    if !is_flight
        && let Some(bps) = rollout_bps
    {
        let pct = f64::from(bps) / 100.0;
        let delivery = obj
            .entry("packageDeliveryOptions".to_owned())
            .or_insert_with(|| json!({}));
        if let Some(delivery_obj) = delivery.as_object_mut() {
            delivery_obj.insert(
                "packageRollout".to_owned(),
                json!({
                    "isPackageRollout": true,
                    "packageRolloutPercentage": pct,
                }),
            );
        }
    }

    Ok(diff)
}

/// Typed writable Microsoft Store Partner Center submission payload stripped of read-only and
/// credential-bearing fields (`fileUploadUrl`, `status`, `statusDetails`, `id`, etc.).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WritableStoreSubmission(Map<String, Value>);

impl WritableStoreSubmission {
    /// Builds a clean writable submission payload from a cloned Partner Center submission JSON.
    pub(crate) fn from_cloned_submission(submission: &Value) -> Result<Self, String> {
        let obj = submission
            .as_object()
            .ok_or_else(|| "Microsoft Store submission payload is not a JSON object".to_owned())?;
        let mut writable = Map::with_capacity(obj.len());
        for (k, v) in obj {
            if READ_ONLY_SUBMISSION_FIELDS.iter().any(|&ro| ro == k) {
                continue;
            }
            writable.insert(k.clone(), v.clone());
        }
        Ok(Self(writable))
    }

    /// Converts into a serializable JSON [`Value`].
    #[must_use]
    pub(crate) fn into_value(self) -> Value {
        Value::Object(self.0)
    }
}
