//! Microsoft Store Partner Center package diffing (per-package identity and target device
//! family replacement compatibility backed by real `AppxManifest.xml` / `AppxBundleManifest.xml`
//! inspection) and typed writable submission sanitization (stripping read-only and
//! credential-bearing fields before `PUT .../submissions/{id}`).

use std::collections::BTreeSet;

use serde_json::{json, Map, Value};

use super::super::{ends_with_ignore_ascii_case, DeployArtifact};
pub(crate) use super::manifest::{inspect_msix_package, MsixArchKey, MsixPackageDescriptor};
use super::manifest::{parse_arch_token, CiName, MsixPackageUnit};

#[cfg(test)]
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

/// Classifies an MSIX/APPX architecture from explicit architecture metadata or filename conventions.
#[cfg(test)]
#[must_use]
pub(crate) fn classify_msix_arch(arch: Option<&str>, filename: &str) -> MsixArchKey {
    if ends_with_ignore_ascii_case(filename, ".msixbundle")
        || ends_with_ignore_ascii_case(filename, ".appxbundle")
    {
        return MsixArchKey::Bundle;
    }
    if let Some(raw) = arch.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_arch_token(raw).unwrap_or(MsixArchKey::Unknown);
    }
    let stem = filename.rsplit_once('.').map(|(s, _)| s).unwrap_or(filename);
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

enum ExistingIdentity {
    Present(CiName),
    Absent,
    Invalid,
}

fn extract_existing_identity(pkg_obj: &Map<String, Value>) -> ExistingIdentity {
    for key in ["packageIdentityName", "identityName"] {
        if let Some(val) = pkg_obj.get(key) {
            return match val.as_str().and_then(CiName::parse) {
                Some(id) => ExistingIdentity::Present(id),
                None => ExistingIdentity::Invalid,
            };
        }
    }
    for key in ["packageFullName", "packageFamilyName"] {
        if let Some(val) = pkg_obj.get(key) {
            let parsed = val
                .as_str()
                .map(str::trim)
                .and_then(|raw| raw.split('_').next())
                .and_then(CiName::parse);
            return match parsed {
                Some(id) => ExistingIdentity::Present(id),
                None => ExistingIdentity::Invalid,
            };
        }
    }
    ExistingIdentity::Absent
}

fn is_valid_dotted_version(v: &str) -> bool {
    !v.is_empty()
        && !v.starts_with('.')
        && !v.ends_with('.')
        && !v.contains("..")
        && v.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

/// Parses a Partner Center `targetDeviceFamilies` entry accepting both bare family names
/// (`"Windows.Desktop"`) and live Submission API formatted strings
/// (`"Windows.Desktop min version 10.0.17763.0"`), rejecting malformed or unexpected tokens.
pub(crate) fn parse_partner_center_tdf(raw: &str) -> Option<CiName> {
    let mut tokens = raw.split_whitespace();
    let family = tokens.next()?;
    match tokens.next() {
        None => CiName::parse(family),
        Some(tok_min) => {
            if !tok_min.eq_ignore_ascii_case("min") {
                return None;
            }
            let tok_ver = tokens.next()?;
            if !tok_ver.eq_ignore_ascii_case("version") {
                return None;
            }
            let ver_num = tokens.next()?;
            if !is_valid_dotted_version(ver_num) || tokens.next().is_some() {
                return None;
            }
            CiName::parse(family)
        }
    }
}

fn extract_existing_tdfs(pkg_obj: &Map<String, Value>) -> Option<BTreeSet<CiName>> {
    let arr = pkg_obj.get("targetDeviceFamilies")?.as_array()?;
    if arr.is_empty() {
        return None;
    }
    let mut set = BTreeSet::new();
    for item in arr {
        let name_str = if let Some(s) = item.as_str() {
            s
        } else if let Some(obj) = item.as_object() {
            obj.get("name")
                .or_else(|| obj.get("Name"))
                .and_then(Value::as_str)?
        } else {
            return None;
        };
        let parsed = parse_partner_center_tdf(name_str)?;
        set.insert(parsed);
    }
    (!set.is_empty()).then_some(set)
}

/// Validates that every incoming `.msix`/`.msixbundle` unit's `Identity/@Name` matches the
/// Partner Center application resource's `packageIdentityName` when known (fail-closed).
pub(crate) fn validate_incoming_against_app_identity(
    incoming: &[(MsixPackageDescriptor, &DeployArtifact)],
    app_package_identity_name: Option<&str>,
) -> Result<Option<CiName>, String> {
    let Some(raw_app_id) = app_package_identity_name else {
        return Ok(None);
    };
    let expected = CiName::parse(raw_app_id).ok_or_else(|| {
        format!(
            "Partner Center application packageIdentityName '{raw_app_id}' is invalid (fail-closed)"
        )
    })?;
    for (desc, art) in incoming {
        for unit in &desc.units {
            if unit.identity_name != expected {
                return Err(format!(
                    "uploaded Microsoft Store package '{}' Identity/@Name '{}' disagrees with Partner Center application packageIdentityName '{}' (fail-closed)",
                    art.filename,
                    unit.identity_name.as_str(),
                    expected.as_str()
                ));
            }
        }
    }
    Ok(Some(expected))
}

fn extract_existing_arches(
    pkg_obj: &Map<String, Value>,
    existing_name: &str,
) -> (MsixArchKey, Option<BTreeSet<MsixArchKey>>) {
    let is_bundle_name = ends_with_ignore_ascii_case(existing_name, ".msixbundle")
        || ends_with_ignore_ascii_case(existing_name, ".appxbundle");

    if let Some(arch_val) = pkg_obj.get("architecture") {
        let Some(raw) = arch_val.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            return (MsixArchKey::Unknown, None);
        };
        let Some(parsed) = parse_arch_token(raw) else {
            // Unrecognized explicit architecture token MUST stay Unknown (never fall back to filename).
            return (MsixArchKey::Unknown, None);
        };
        if parsed == MsixArchKey::Bundle {
            return (MsixArchKey::Bundle, extract_existing_bundle_arches(pkg_obj));
        }
        if parsed == MsixArchKey::Unknown {
            return (MsixArchKey::Unknown, None);
        }
        let mut s = BTreeSet::new();
        s.insert(parsed);
        return (parsed, Some(s));
    }

    if pkg_obj.get("architectures").is_some() || is_bundle_name {
        return (MsixArchKey::Bundle, extract_existing_bundle_arches(pkg_obj));
    }

    // Missing explicit architecture metadata -> treat as Unknown and retain safely.
    (MsixArchKey::Unknown, None)
}

fn extract_existing_bundle_arches(pkg_obj: &Map<String, Value>) -> Option<BTreeSet<MsixArchKey>> {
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

/// Evaluates whether `incoming_units` completely supersede an existing package with proven
/// `(identity_name, target_device_families, arches)` without globally aggregating across
/// unrelated package identities or target device families.
fn is_existing_package_superseded(
    existing_identity: Option<&CiName>,
    existing_tdfs: Option<&BTreeSet<CiName>>,
    existing_arches: Option<&BTreeSet<MsixArchKey>>,
    incoming_units: &[&MsixPackageUnit],
) -> bool {
    let (Some(ex_id), Some(ex_tdfs), Some(ex_arches)) =
        (existing_identity, existing_tdfs, existing_arches)
    else {
        return false;
    };
    if ex_tdfs.is_empty() || ex_arches.is_empty() {
        return false;
    }
    for &arch in ex_arches {
        for tdf in ex_tdfs {
            let pair_covered = incoming_units.iter().any(|u| {
                &u.identity_name == ex_id
                    && u.arch == arch
                    && u.target_device_families.contains(tdf)
            });
            if !pair_covered {
                return false;
            }
        }
    }
    true
}

/// Summary of package mutations applied to `applicationPackages` / `flightPackages`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct StorePackageDiff {
    /// Newly uploaded packages added as `PendingUpload`.
    pub added: Vec<String>,
    /// Existing packages marked `PendingDelete` because they are superseded by uploaded coverage.
    pub replaced: Vec<String>,
    /// Existing packages preserved untouched (uncovered identity, device family, architecture, or unknown metadata).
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

fn format_tdf_set(set: &BTreeSet<CiName>) -> String {
    set.iter().map(CiName::as_str).collect::<Vec<_>>().join("+")
}

/// Updates `applicationPackages` / `flightPackages` in `submission` using strict fail-closed
/// per-package `(identity_name, target_device_families, architectures)` containment:
/// - Fails closed (`Err`) if any incoming `.msix`/`.msixbundle` cannot be inspected to establish
///   its exact identity, architecture(s), and target device family set.
/// - Marks an existing package or bundle `PendingDelete` ONLY when incoming units with the
///   **same package identity** cover every `(architecture, target_device_family)` pair of that
///   existing package.
/// - Retains any existing package whose explicit `architecture`, `packageIdentityName`, or
///   `targetDeviceFamilies` metadata is missing or unrecognized (never falling back to filename
///   heuristics).
/// - Refuses same-filename uploads against an existing package that is not provably superseded.
pub(crate) fn update_submission_packages(
    submission: &mut Value,
    is_flight: bool,
    artifacts: &[&DeployArtifact],
    rollout_bps: Option<u16>,
    app_package_identity_name: Option<&str>,
) -> Result<StorePackageDiff, String> {
    let packages_key = if is_flight { "flightPackages" } else { "applicationPackages" };
    let obj = submission
        .as_object_mut()
        .ok_or_else(|| "Microsoft Store submission payload is not a JSON object".to_owned())?;

    let mut incoming: Vec<(MsixPackageDescriptor, &DeployArtifact)> =
        Vec::with_capacity(artifacts.len());
    for &art in artifacts {
        incoming.push((inspect_msix_package(art)?, art));
    }
    let app_identity = validate_incoming_against_app_identity(&incoming, app_package_identity_name)?;
    let incoming_units: Vec<&MsixPackageUnit> =
        incoming.iter().flat_map(|(desc, _)| desc.units.iter()).collect();
    if incoming_units.is_empty() {
        return Err(
            "cannot update Microsoft Store submission with empty incoming package coverage (fail-closed)"
                .to_owned(),
        );
    }

    let packages = obj
        .entry(packages_key.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    let arr = packages
        .as_array_mut()
        .ok_or_else(|| format!("submission field '{packages_key}' is not a JSON array"))?;

    // First pass: evaluate compatibility & reject same-filename conflicts BEFORE mutating any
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
        let existing_id = match extract_existing_identity(pkg_obj) {
            ExistingIdentity::Present(id) => Some(id),
            ExistingIdentity::Absent => app_identity.clone(),
            ExistingIdentity::Invalid => None,
        };
        let existing_tdfs = extract_existing_tdfs(pkg_obj);
        let (existing_arch_label, existing_arches) = extract_existing_arches(pkg_obj, &existing_name);

        let is_fully_covered = is_existing_package_superseded(
            existing_id.as_ref(),
            existing_tdfs.as_ref(),
            existing_arches.as_ref(),
            &incoming_units,
        );
        let same_filename = incoming
            .iter()
            .any(|(_, inc_art)| existing_name.eq_ignore_ascii_case(&inc_art.filename));

        if same_filename && !is_fully_covered {
            let reason = match (&existing_id, &existing_tdfs, &existing_arches) {
                (None, _, _) => "existing package identity metadata is missing or unrecognized".to_owned(),
                (_, None, _) => {
                    "existing package targetDeviceFamilies metadata is missing or unrecognized"
                        .to_owned()
                }
                (_, _, None) => "existing package architecture coverage is unknown".to_owned(),
                (Some(id), Some(tdfs), Some(arches)) => format!(
                    "existing package identity '{}' covering arch=[{}] tdf=[{}] is not fully superseded by compatible incoming packages",
                    id.as_str(),
                    format_arch_set(arches),
                    format_tdf_set(tdfs),
                ),
            };
            return Err(format!(
                "refusing to delete or overwrite existing Microsoft Store package '{existing_name}' \
                 on same-filename upload: {reason} (fail-closed)"
            ));
        }

        decisions.push((idx, existing_name, existing_arch_label, is_fully_covered));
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

    for (desc, art) in &incoming {
        let arch_key = desc.primary_key();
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
        diff.added.push(format!("{} ({})", art.filename, desc.describe()));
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
