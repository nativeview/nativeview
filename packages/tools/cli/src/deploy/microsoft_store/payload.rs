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

/// Real architecture coverage determined from `AppxManifest.xml` / `AppxBundleManifest.xml`.
/// Never falls back to an opaque wildcard: unreadable or unparseable packages fail closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MsixArchCoverage {
    Single(MsixArchKey),
    Bundle(BTreeSet<MsixArchKey>),
}

impl MsixArchCoverage {
    #[must_use]
    pub(crate) fn primary_key(&self) -> MsixArchKey {
        match self {
            Self::Single(k) => *k,
            Self::Bundle(_) => MsixArchKey::Bundle,
        }
    }

    #[must_use]
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Single(k) => k.as_str().to_owned(),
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

fn parse_appx_bundle_manifest_arches(xml: &str) -> Result<BTreeSet<MsixArchKey>, String> {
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
        let pkg_type = extract_xml_attr_ci(tag, "Type");
        if pkg_type.is_some_and(|t| t.eq_ignore_ascii_case("resource")) {
            continue;
        }
        if let Some(raw_arch) = extract_xml_attr_ci(tag, "Architecture") {
            let Some(parsed) = parse_arch_token(raw_arch) else {
                return Err(format!(
                    "AppxBundleManifest.xml declares unrecognized application package Architecture '{raw_arch}' (fail-closed)"
                ));
            };
            if matches!(parsed, MsixArchKey::Bundle | MsixArchKey::Unknown) {
                return Err(format!(
                    "AppxBundleManifest.xml declares unsupported application package Architecture '{raw_arch}' (fail-closed)"
                ));
            }
            arches.insert(parsed);
        } else if pkg_type.is_some_and(|t| t.eq_ignore_ascii_case("application")) {
            return Err(
                "AppxBundleManifest.xml application <Package> is missing required Architecture attribute (fail-closed)"
                    .to_owned(),
            );
        }
    }
    Ok(arches)
}

fn file_looks_like_zip(path: &std::path::Path) -> bool {
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && &magic == b"PK\x03\x04"
}

/// Strictly inspects an `.msix`/`.msixbundle`/`.appx`/`.appxbundle` artifact's actual
/// `AppxManifest.xml` or `AppxMetadata/AppxBundleManifest.xml` ZIP entry via targeted
/// `read_zip_entry_bytes` to establish its exact architecture coverage.
///
/// Fails closed (`Err`) whenever the file is unreadable, not a valid ZIP archive, missing its
/// manifest, invalid UTF-8, or declares no recognizable architecture — never collapsing failures
/// into an opaque wildcard with permission to delete existing store packages.
pub(crate) fn inspect_msix_arch_coverage(
    artifact: &DeployArtifact,
) -> Result<MsixArchCoverage, String> {
    if !artifact.path.is_file() {
        return Err(format!(
            "Microsoft Store package '{}' does not exist on disk: '{}'",
            artifact.filename,
            artifact.path.display()
        ));
    }
    if !file_looks_like_zip(&artifact.path) {
        return Err(format!(
            "cannot inspect Microsoft Store package '{}': file is not a valid ZIP/MSIX archive (fail-closed)",
            artifact.filename
        ));
    }

    let is_bundle_name = ends_with_ignore_ascii_case(&artifact.filename, ".msixbundle")
        || ends_with_ignore_ascii_case(&artifact.filename, ".appxbundle");

    if is_bundle_name {
        let primary = read_zip_entry_bytes(
            &artifact.path,
            "AppxMetadata/AppxBundleManifest.xml",
            MAX_APPX_MANIFEST_BYTES,
        )
        .map_err(|e| {
            format!(
                "failed reading AppxMetadata/AppxBundleManifest.xml from '{}': {e}",
                artifact.filename
            )
        })?;
        let manifest_bytes = match primary {
            Some(bytes) => Some(bytes),
            None => read_zip_entry_bytes(
                &artifact.path,
                "AppxBundleManifest.xml",
                MAX_APPX_MANIFEST_BYTES,
            )
            .map_err(|e| {
                format!(
                    "failed reading AppxBundleManifest.xml from '{}': {e}",
                    artifact.filename
                )
            })?,
        };
        let bytes = manifest_bytes.ok_or_else(|| {
            format!(
                "MSIX bundle '{}' is missing AppxMetadata/AppxBundleManifest.xml; refusing to guess architecture coverage",
                artifact.filename
            )
        })?;
        let xml = std::str::from_utf8(&bytes).map_err(|e| {
            format!(
                "MSIX bundle '{}' has non-UTF-8 AppxBundleManifest.xml: {e}",
                artifact.filename
            )
        })?;
        let arches = parse_appx_bundle_manifest_arches(xml).map_err(|e| {
            format!("MSIX bundle '{}' manifest rejected: {e}", artifact.filename)
        })?;
        if arches.is_empty() {
            return Err(format!(
                "MSIX bundle '{}' manifest declares no application package architectures; refusing unverified package replacement",
                artifact.filename
            ));
        }
        return Ok(MsixArchCoverage::Bundle(arches));
    }

    let manifest_bytes =
        read_zip_entry_bytes(&artifact.path, "AppxManifest.xml", MAX_APPX_MANIFEST_BYTES)
            .map_err(|e| {
                format!("failed reading AppxManifest.xml from '{}': {e}", artifact.filename)
            })?
            .ok_or_else(|| {
                format!(
                    "MSIX package '{}' is missing AppxManifest.xml; refusing unverified architecture classification",
                    artifact.filename
                )
            })?;
    let xml = std::str::from_utf8(&manifest_bytes).map_err(|e| {
        format!("MSIX package '{}' has non-UTF-8 AppxManifest.xml: {e}", artifact.filename)
    })?;
    let arch = parse_appx_manifest_arch(xml).ok_or_else(|| {
        format!(
            "MSIX package '{}' AppxManifest.xml missing valid Identity/@ProcessorArchitecture",
            artifact.filename
        )
    })?;
    if matches!(arch, MsixArchKey::Bundle | MsixArchKey::Unknown) {
        return Err(format!(
            "MSIX package '{}' AppxManifest.xml resolved unsupported architecture '{}'",
            artifact.filename,
            arch.as_str()
        ));
    }
    Ok(MsixArchCoverage::Single(arch))
}

fn existing_bundle_arches(pkg_obj: &Map<String, Value>) -> Option<BTreeSet<MsixArchKey>> {
    let arr = pkg_obj.get("architectures").and_then(Value::as_array)?;
    let mut set = BTreeSet::new();
    for item in arr {
        let token = item.as_str()?;
        let parsed = parse_arch_token(token)?;
        if matches!(parsed, MsixArchKey::Bundle | MsixArchKey::Unknown) {
            return None;
        }
        set.insert(parsed);
    }
    (!set.is_empty()).then_some(set)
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

fn format_arch_set(set: &BTreeSet<MsixArchKey>) -> String {
    set.iter().map(|k| k.as_str()).collect::<Vec<_>>().join("+")
}

/// Updates `applicationPackages` / `flightPackages` in `submission` using strict fail-closed
/// manifest-inspected architecture containment:
/// - Fails closed (`Err`) if any incoming `.msix`/`.msixbundle` cannot be inspected to establish
///   its exact known architecture set.
/// - Marks an existing package or bundle `PendingDelete` ONLY when incoming packages have a
///   non-empty known architecture set that is a proven superset of the existing package/bundle's
///   non-empty known architecture set (`incoming_arches.is_superset(existing_arches)`).
/// - Filename equality NEVER bypasses architecture containment: if an incoming file shares a
///   filename with an existing package/bundle whose architecture set is unknown or not fully
///   covered by incoming, returns `Err(...)` (fail-closed) without marking anything `PendingDelete`.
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

    let mut incoming = Vec::with_capacity(artifacts.len());
    let mut covered_arches = BTreeSet::new();
    for &art in artifacts {
        let cov = inspect_msix_arch_coverage(art)?;
        match &cov {
            MsixArchCoverage::Single(k) => {
                covered_arches.insert(*k);
            }
            MsixArchCoverage::Bundle(set) => {
                covered_arches.extend(set.iter().copied());
            }
        }
        incoming.push((cov, art));
    }
    if covered_arches.is_empty() {
        return Err(
            "cannot update Microsoft Store submission with empty incoming architecture coverage (fail-closed)"
                .to_owned(),
        );
    }

    let packages = obj
        .entry(packages_key.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    let arr = packages
        .as_array_mut()
        .ok_or_else(|| format!("submission field '{packages_key}' is not a JSON array"))?;

    // First pass: evaluate containment & reject same-filename conflicts BEFORE mutating any
    // `fileStatus` entry in `submission` so failures leave `submission` untouched.
    let mut decisions: Vec<(usize, String, MsixArchKey, bool)> = Vec::with_capacity(arr.len());
    for (idx, existing) in arr.iter().enumerate() {
        let Some(pkg_obj) = existing.as_object() else {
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
        let existing_arches: Option<BTreeSet<MsixArchKey>> = if existing_arch == MsixArchKey::Bundle
        {
            existing_bundle_arches(pkg_obj)
        } else if existing_arch != MsixArchKey::Unknown {
            let mut s = BTreeSet::new();
            s.insert(existing_arch);
            Some(s)
        } else {
            None
        };
        let is_fully_covered = existing_arches
            .as_ref()
            .is_some_and(|ex| !ex.is_empty() && covered_arches.is_superset(ex));
        let same_filename = incoming
            .iter()
            .any(|(_, inc_art)| existing_name.eq_ignore_ascii_case(&inc_art.filename));

        if same_filename && !is_fully_covered {
            let reason = match existing_arches {
                Some(ref ex) => format!(
                    "existing package covers [{}], which is not covered by incoming [{}]",
                    format_arch_set(ex),
                    format_arch_set(&covered_arches)
                ),
                None => "existing package architecture coverage is unknown".to_owned(),
            };
            return Err(format!(
                "refusing to delete or overwrite existing Microsoft Store package '{existing_name}' \
                 on same-filename upload: {reason} (fail-closed)"
            ));
        }

        decisions.push((idx, existing_name, existing_arch, is_fully_covered));
    }

    let mut diff = StorePackageDiff::default();
    for (idx, existing_name, existing_arch, should_replace) in decisions {
        if let Some(pkg_obj) = arr[idx].as_object_mut() {
            if should_replace {
                pkg_obj.insert("fileStatus".to_owned(), Value::String("PendingDelete".to_owned()));
                diff.replaced.push(format!("{existing_name} ({})", existing_arch.as_str()));
            } else {
                diff.kept.push(format!("{existing_name} ({})", existing_arch.as_str()));
            }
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
