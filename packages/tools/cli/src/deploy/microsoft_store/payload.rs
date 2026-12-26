//! Microsoft Store Partner Center package diffing (architecture/identity-scoped replacement
//! backed by real `AppxManifest.xml` / `AppxBundleManifest.xml` ZIP inspection) and typed
//! writable submission sanitization (stripping read-only and credential-bearing fields such as
//! `fileUploadUrl`, `status`, and `statusDetails` before `PUT .../submissions/{id}`).

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;

use serde_json::{json, Map, Value};

use crate::build::package::zip::read_zip_entry_bytes;

use super::super::{ends_with_ignore_ascii_case, DeployArtifact};

/// Maximum XML manifest size read from an `.msix`/`.msixbundle` archive (4 MiB).
const MAX_APPX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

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
    /// Multi-architecture `.msixbundle` / `.appxbundle`.
    Bundle,
    /// `x64` / `x86_64` / `amd64` / `win64`.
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

/// Real architecture coverage determined from `AppxManifest.xml` / `AppxBundleManifest.xml` (or
/// filename/metadata fallback when the archive is synthetic).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MsixArchCoverage {
    Single(MsixArchKey),
    Bundle(BTreeSet<MsixArchKey>),
    OpaqueBundle,
}

impl MsixArchCoverage {
    #[must_use]
    pub(crate) fn primary_key(&self) -> MsixArchKey {
        match self {
            Self::Single(k) => *k,
            Self::Bundle(_) | Self::OpaqueBundle => MsixArchKey::Bundle,
        }
    }

    #[must_use]
    pub(crate) fn is_bundle(&self) -> bool {
        matches!(self, Self::Bundle(_) | Self::OpaqueBundle)
    }

    #[must_use]
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Single(k) => k.as_str().to_owned(),
            Self::OpaqueBundle => "bundle".to_owned(),
            Self::Bundle(set) => {
                let parts: Vec<&str> = set.iter().map(|k| k.as_str()).collect();
                format!("bundle[{}]", parts.join("+"))
            }
        }
    }
}

fn parse_arch_token(raw: &str) -> Option<MsixArchKey> {
    let t = raw.trim();
    if t.eq_ignore_ascii_case("x86_64")
        || t.eq_ignore_ascii_case("amd64")
        || t.eq_ignore_ascii_case("win64")
        || t.eq_ignore_ascii_case("x64")
    {
        Some(MsixArchKey::X64)
    } else if t.eq_ignore_ascii_case("arm64") || t.eq_ignore_ascii_case("aarch64") {
        Some(MsixArchKey::Arm64)
    } else if t.eq_ignore_ascii_case("x86")
        || t.eq_ignore_ascii_case("i686")
        || t.eq_ignore_ascii_case("win32")
    {
        Some(MsixArchKey::X86)
    } else if t.eq_ignore_ascii_case("neutral") {
        Some(MsixArchKey::Neutral)
    } else if t.eq_ignore_ascii_case("bundle") {
        Some(MsixArchKey::Bundle)
    } else {
        None
    }
}

fn contains_delimited_ci(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || hb.len() < nb.len() {
        return false;
    }
    let is_sep = |b: u8| matches!(b, b'_' | b'-' | b'.' | b'/' | b' ');
    for start in 0..=hb.len() - nb.len() {
        if !hb[start..start + nb.len()].eq_ignore_ascii_case(nb) {
            continue;
        }
        let left_ok = start == 0 || is_sep(hb[start - 1]);
        let right_ok = start + nb.len() == hb.len() || is_sep(hb[start + nb.len()]);
        if left_ok && right_ok {
            return true;
        }
    }
    false
}

/// Classifies an MSIX/APPX package into its [`MsixArchKey`] from explicit architecture metadata
/// (Partner Center `architecture` or `package-artifacts.json` `arch`) and filename conventions.
///
/// Always matches `x86_64` / `amd64` / `win64` BEFORE `x86` so filenames like
/// `App-1.0.0-x86_64.msix` are never misclassified as 32-bit `x86`!
#[must_use]
pub(crate) fn classify_msix_arch(arch: Option<&str>, filename: &str) -> MsixArchKey {
    if ends_with_ignore_ascii_case(filename, ".msixbundle")
        || ends_with_ignore_ascii_case(filename, ".appxbundle")
    {
        return MsixArchKey::Bundle;
    }
    if let Some(raw) = arch.map(str::trim).filter(|s| !s.is_empty())
        && let Some(parsed) = parse_arch_token(raw)
    {
        return parsed;
    }

    let stem = filename
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(filename);

    // Match multi-segment / unambiguous 64-bit identifiers BEFORE splitting on `_` (which would
    // otherwise split `x86_64` into `x86` + `64`).
    if contains_delimited_ci(stem, "x86_64")
        || contains_delimited_ci(stem, "amd64")
        || contains_delimited_ci(stem, "win64")
        || contains_delimited_ci(stem, "x64")
    {
        return MsixArchKey::X64;
    }
    if contains_delimited_ci(stem, "aarch64") || contains_delimited_ci(stem, "arm64") {
        return MsixArchKey::Arm64;
    }
    if contains_delimited_ci(stem, "x86")
        || contains_delimited_ci(stem, "i686")
        || contains_delimited_ci(stem, "win32")
    {
        return MsixArchKey::X86;
    }
    if contains_delimited_ci(stem, "neutral") {
        return MsixArchKey::Neutral;
    }
    MsixArchKey::Unknown
}

fn extract_xml_attr_ci<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let bytes = tag.as_bytes();
    let needle = attr.as_bytes();
    if bytes.len() <= needle.len() + 2 {
        return None;
    }
    for i in 0..=bytes.len() - needle.len() {
        if !bytes[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            continue;
        }
        let left_ok = i == 0 || bytes[i - 1].is_ascii_whitespace() || bytes[i - 1] == b':';
        if !left_ok {
            continue;
        }
        let mut j = i + needle.len();
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || bytes[j] != b'=' {
            continue;
        }
        j += 1;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() {
            return None;
        }
        let quote = bytes[j];
        if quote != b'"' && quote != b'\'' {
            continue;
        }
        let val_start = j + 1;
        let rest = &tag[val_start..];
        let end_rel = rest.find(quote as char)?;
        return Some(&rest[..end_rel]);
    }
    None
}

fn parse_appx_manifest_arch(xml: &str) -> Option<MsixArchKey> {
    let mut rest = xml;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        if let Some(after_comment) = rest.strip_prefix("!--") {
            let Some(end) = after_comment.find("-->") else { break };
            rest = &after_comment[end + 3..];
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[..gt];
        rest = &rest[gt + 1..];
        let tag_name = tag.split_whitespace().next().unwrap_or("");
        if tag_name.eq_ignore_ascii_case("Identity")
            && let Some(raw_arch) = extract_xml_attr_ci(tag, "ProcessorArchitecture")
            && let Some(parsed) = parse_arch_token(raw_arch)
        {
            return Some(parsed);
        }
    }
    None
}

fn parse_appx_bundle_manifest_arches(xml: &str) -> BTreeSet<MsixArchKey> {
    let mut arches = BTreeSet::new();
    let mut rest = xml;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        if let Some(after_comment) = rest.strip_prefix("!--") {
            let Some(end) = after_comment.find("-->") else { break };
            rest = &after_comment[end + 3..];
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[..gt];
        rest = &rest[gt + 1..];
        let tag_name = tag.split_whitespace().next().unwrap_or("");
        if !tag_name.eq_ignore_ascii_case("Package") {
            continue;
        }
        if let Some(pkg_type) = extract_xml_attr_ci(tag, "Type")
            && pkg_type.eq_ignore_ascii_case("resource")
        {
            continue;
        }
        if let Some(raw_arch) = extract_xml_attr_ci(tag, "Architecture")
            && let Some(parsed) = parse_arch_token(raw_arch)
            && !matches!(parsed, MsixArchKey::Bundle | MsixArchKey::Unknown)
        {
            arches.insert(parsed);
        }
    }
    arches
}

fn file_looks_like_zip(path: &std::path::Path) -> bool {
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && &magic == b"PK\x03\x04"
}

/// Inspects an `.msix`/`.msixbundle` artifact's actual `AppxManifest.xml` or
/// `AppxMetadata/AppxBundleManifest.xml` ZIP entry via targeted `read_zip_entry_bytes` to
/// determine real architecture coverage, falling back to metadata/filename classification when
/// the file is not a ZIP archive.
#[must_use]
pub(crate) fn inspect_msix_arch_coverage(artifact: &DeployArtifact) -> MsixArchCoverage {
    let is_bundle_name = ends_with_ignore_ascii_case(&artifact.filename, ".msixbundle")
        || ends_with_ignore_ascii_case(&artifact.filename, ".appxbundle");
    if file_looks_like_zip(&artifact.path) {
        if is_bundle_name {
            let manifest_bytes =
                read_zip_entry_bytes(&artifact.path, "AppxMetadata/AppxBundleManifest.xml", MAX_APPX_MANIFEST_BYTES)
                    .ok()
                    .flatten()
                    .or_else(|| {
                        read_zip_entry_bytes(&artifact.path, "AppxBundleManifest.xml", MAX_APPX_MANIFEST_BYTES)
                            .ok()
                            .flatten()
                    });
            if let Some(bytes) = manifest_bytes
                && let Ok(xml) = std::str::from_utf8(&bytes)
            {
                let arches = parse_appx_bundle_manifest_arches(xml);
                if !arches.is_empty() {
                    return MsixArchCoverage::Bundle(arches);
                }
            }
            return MsixArchCoverage::OpaqueBundle;
        }
        if let Ok(Some(bytes)) =
            read_zip_entry_bytes(&artifact.path, "AppxManifest.xml", MAX_APPX_MANIFEST_BYTES)
            && let Ok(xml) = std::str::from_utf8(&bytes)
            && let Some(arch) = parse_appx_manifest_arch(xml)
        {
            return MsixArchCoverage::Single(arch);
        }
    }
    match classify_msix_arch(artifact.arch.as_deref(), &artifact.filename) {
        MsixArchKey::Bundle => MsixArchCoverage::OpaqueBundle,
        other => MsixArchCoverage::Single(other),
    }
}

/// Summary of package mutations applied to `applicationPackages` / `flightPackages`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct StorePackageDiff {
    /// Newly uploaded packages added as `PendingUpload`.
    pub added: Vec<String>,
    /// Existing packages marked `PendingDelete` because they are superseded by uploaded coverage.
    pub replaced: Vec<String>,
    /// Existing packages preserved untouched (uncovered architectures or bundles).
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

/// Updates `applicationPackages` / `flightPackages` in `submission` using real manifest-inspected
/// architecture coverage:
/// - Never marks an existing multi-architecture `.msixbundle` as `PendingDelete` when uploading a
///   single-architecture `.msix` unless `replace_pending` is set (preserving uncovered arches!).
/// - When uploading a `.msixbundle` with explicit `AppxBundleManifest.xml` architecture entries,
///   only marks existing per-arch `.msix` packages whose architecture is covered by the bundle
///   (unless `replace_pending` is set).
pub(crate) fn update_submission_packages(
    submission: &mut Value,
    is_flight: bool,
    artifacts: &[&DeployArtifact],
    rollout_bps: Option<u16>,
    replace_pending: bool,
) -> Result<StorePackageDiff, String> {
    let packages_key = if is_flight { "flightPackages" } else { "applicationPackages" };
    let obj = submission
        .as_object_mut()
        .ok_or_else(|| "Microsoft Store submission payload is not a JSON object".to_owned())?;

    let incoming: Vec<(MsixArchCoverage, &DeployArtifact)> = artifacts
        .iter()
        .map(|a| (inspect_msix_arch_coverage(a), *a))
        .collect();
    let has_any_bundle = incoming.iter().any(|(cov, _)| cov.is_bundle());
    let has_opaque_bundle = incoming
        .iter()
        .any(|(cov, _)| matches!(cov, MsixArchCoverage::OpaqueBundle));
    let mut covered_arches = BTreeSet::new();
    for (cov, _) in &incoming {
        match cov {
            MsixArchCoverage::Single(k) if *k != MsixArchKey::Unknown => {
                covered_arches.insert(*k);
            }
            MsixArchCoverage::Bundle(set) => {
                covered_arches.extend(set.iter().copied());
            }
            _ => {}
        }
    }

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
        let same_filename = incoming
            .iter()
            .any(|(_, inc_art)| existing_name.eq_ignore_ascii_case(&inc_art.filename));

        let should_replace = if existing_arch == MsixArchKey::Bundle {
            // Preserve existing multi-arch `.msixbundle` when uploading single-arch `.msix` unless
            // explicitly replaced (`--replace-pending`) or superseded by another bundle / same name.
            same_filename || has_any_bundle || replace_pending
        } else {
            same_filename
                || has_opaque_bundle
                || (replace_pending && has_any_bundle)
                || (existing_arch != MsixArchKey::Unknown
                    && covered_arches.contains(&existing_arch))
        };

        if should_replace {
            pkg_obj.insert("fileStatus".to_owned(), Value::String("PendingDelete".to_owned()));
            diff.replaced.push(format!("{existing_name} ({})", existing_arch.as_str()));
        } else {
            diff.kept.push(format!("{existing_name} ({})", existing_arch.as_str()));
        }
    }

    for (cov, art) in &incoming {
        let arch_key = cov.primary_key();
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
        diff.added.push(format!("{} ({})", art.filename, cov.describe()));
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
