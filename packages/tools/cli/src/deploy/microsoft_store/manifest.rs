//! Strict ZIP + XML inspection for Windows `.msix`, `.appx`, `.msixbundle`, and `.appxbundle`
//! packages extracting package identity (`<Identity Name="...">`), architecture, and
//! `<TargetDeviceFamily Name="...">` coverage for fail-closed Microsoft Store replacement.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;

use crate::build::package::zip::read_zip_entry_bytes;

use super::super::{ends_with_ignore_ascii_case, DeployArtifact};

/// Maximum XML manifest size read from an `.msix`/`.msixbundle` archive (4 MiB).
const MAX_APPX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

/// ASCII case-insensitive non-empty identifier preserving its original display spelling
/// with zero heap allocation during comparisons.
#[derive(Debug, Clone)]
pub(crate) struct CiName(String);

impl CiName {
    /// Parses a trimmed, non-empty identifier without whitespace or control characters.
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return None;
        }
        Some(Self(trimmed.to_owned()))
    }

    /// Returns the original display string.
    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

fn cmp_ascii_ci(a: &str, b: &str) -> Ordering {
    let mut ai = a.bytes().map(|c| if c.is_ascii_uppercase() { c + 32 } else { c });
    let mut bi = b.bytes().map(|c| if c.is_ascii_uppercase() { c + 32 } else { c });
    loop {
        match (ai.next(), bi.next()) {
            (Some(x), Some(y)) if x != y => return x.cmp(&y),
            (Some(_), Some(_)) => continue,
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
        }
    }
}

impl PartialEq for CiName {
    fn eq(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
    }
}

impl Eq for CiName {}

impl PartialOrd for CiName {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for CiName {
    fn cmp(&self, other: &Self) -> Ordering {
        cmp_ascii_ci(&self.0, &other.0)
    }
}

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
    /// Architecture is unrecognized or missing.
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

/// One application package unit (either a standalone `.msix` or one application `<Package>`
/// entry inside an `.msixbundle`) carrying its verified identity, architecture, and target
/// device families.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MsixPackageUnit {
    pub identity_name: CiName,
    pub arch: MsixArchKey,
    pub target_device_families: BTreeSet<CiName>,
}

/// Verified package identity, architecture, and target device family coverage extracted from
/// an incoming `.msix` / `.appx` / `.msixbundle` / `.appxbundle` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MsixPackageDescriptor {
    pub is_bundle: bool,
    pub units: Vec<MsixPackageUnit>,
}

impl MsixPackageDescriptor {
    #[must_use]
    pub(crate) fn primary_key(&self) -> MsixArchKey {
        if self.is_bundle {
            MsixArchKey::Bundle
        } else {
            self.units.first().map_or(MsixArchKey::Unknown, |u| u.arch)
        }
    }

    #[must_use]
    pub(crate) fn arches(&self) -> BTreeSet<MsixArchKey> {
        self.units.iter().map(|u| u.arch).collect()
    }

    #[must_use]
    pub(crate) fn describe(&self) -> String {
        if self.is_bundle {
            let parts: Vec<&str> = self.arches().into_iter().map(MsixArchKey::as_str).collect();
            format!("bundle[{}]", parts.join("+"))
        } else {
            self.primary_key().as_str().to_owned()
        }
    }
}

pub(crate) fn parse_arch_token(raw: &str) -> Option<MsixArchKey> {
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

/// Classifies an MSIX/APPX architecture from explicit architecture metadata or (only when no
/// explicit architecture metadata was provided) filename conventions.
///
/// When an explicit non-empty `arch` token is provided and unrecognized, returns
/// [`MsixArchKey::Unknown`] immediately without falling back to filename conventions.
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

    let stem = filename
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(filename);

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

fn local_xml_tag_name(raw_tag: &str) -> &str {
    let first = raw_tag.split_whitespace().next().unwrap_or("");
    let trimmed = first.trim_end_matches('/');
    trimmed.rsplit_once(':').map(|(_, local)| local).unwrap_or(trimmed)
}

fn parse_appx_manifest_unit(xml: &str, filename: &str) -> Result<MsixPackageUnit, String> {
    let mut identity_name: Option<CiName> = None;
    let mut arch: Option<MsixArchKey> = None;
    let mut tdfs: BTreeSet<CiName> = BTreeSet::new();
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
        if tag.starts_with('/') || tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        let name = local_xml_tag_name(tag);
        if name.eq_ignore_ascii_case("Identity") {
            if let Some(raw_id) = extract_xml_attr_ci(tag, "Name") {
                identity_name = CiName::parse(raw_id);
            }
            if let Some(raw_arch) = extract_xml_attr_ci(tag, "ProcessorArchitecture") {
                let parsed = parse_arch_token(raw_arch).ok_or_else(|| {
                    format!(
                        "MSIX package '{filename}' AppxManifest.xml declares unrecognized ProcessorArchitecture '{raw_arch}' (fail-closed)"
                    )
                })?;
                if matches!(parsed, MsixArchKey::Bundle | MsixArchKey::Unknown) {
                    return Err(format!(
                        "MSIX package '{filename}' AppxManifest.xml resolved unsupported architecture '{raw_arch}' (fail-closed)"
                    ));
                }
                arch = Some(parsed);
            }
        } else if name.eq_ignore_ascii_case("TargetDeviceFamily")
            && let Some(raw_tdf) = extract_xml_attr_ci(tag, "Name")
            && let Some(parsed_tdf) = CiName::parse(raw_tdf)
        {
            tdfs.insert(parsed_tdf);
        }
    }

    let identity_name = identity_name.ok_or_else(|| {
        format!(
            "MSIX package '{filename}' AppxManifest.xml missing valid Identity/@Name (fail-closed)"
        )
    })?;
    let arch = arch.ok_or_else(|| {
        format!(
            "MSIX package '{filename}' AppxManifest.xml missing valid Identity/@ProcessorArchitecture (fail-closed)"
        )
    })?;
    if tdfs.is_empty() {
        return Err(format!(
            "MSIX package '{filename}' AppxManifest.xml declares no TargetDeviceFamily/@Name (fail-closed)"
        ));
    }
    Ok(MsixPackageUnit { identity_name, arch, target_device_families: tdfs })
}

struct BundlePkgDecl {
    arch: MsixArchKey,
    tdfs: BTreeSet<CiName>,
}

fn parse_appx_bundle_manifest(
    xml: &str,
    filename: &str,
) -> Result<MsixPackageDescriptor, String> {
    let mut bundle_identity: Option<CiName> = None;
    let mut bundle_tdfs: BTreeSet<CiName> = BTreeSet::new();
    let mut pkgs: Vec<BundlePkgDecl> = Vec::new();
    let mut active_pkg_idx: Option<usize> = None;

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
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(close_name) = tag.strip_prefix('/') {
            if local_xml_tag_name(close_name).eq_ignore_ascii_case("Package") {
                active_pkg_idx = None;
            }
            continue;
        }
        let self_closing = tag.trim_end().ends_with('/');
        let name = local_xml_tag_name(tag);
        if name.eq_ignore_ascii_case("Identity") {
            if let Some(raw_id) = extract_xml_attr_ci(tag, "Name") {
                bundle_identity = CiName::parse(raw_id);
            }
        } else if name.eq_ignore_ascii_case("Package") {
            let pkg_type = extract_xml_attr_ci(tag, "Type");
            if pkg_type.is_some_and(|t| t.eq_ignore_ascii_case("resource")) {
                active_pkg_idx = None;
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
                pkgs.push(BundlePkgDecl { arch: parsed, tdfs: BTreeSet::new() });
                active_pkg_idx = if self_closing { None } else { Some(pkgs.len() - 1) };
            } else if pkg_type.is_some_and(|t| t.eq_ignore_ascii_case("application")) {
                return Err(
                    "AppxBundleManifest.xml application <Package> is missing required Architecture attribute (fail-closed)"
                        .to_owned(),
                );
            }
        } else if name.eq_ignore_ascii_case("TargetDeviceFamily")
            && let Some(raw_tdf) = extract_xml_attr_ci(tag, "Name")
            && let Some(parsed_tdf) = CiName::parse(raw_tdf)
        {
            if let Some(idx) = active_pkg_idx {
                pkgs[idx].tdfs.insert(parsed_tdf);
            } else {
                bundle_tdfs.insert(parsed_tdf);
            }
        }
    }

    let identity_name = bundle_identity.ok_or_else(|| {
        format!(
            "MSIX bundle '{filename}' AppxBundleManifest.xml missing valid Identity/@Name (fail-closed)"
        )
    })?;
    if pkgs.is_empty() {
        return Err(format!(
            "MSIX bundle '{filename}' manifest declares no application package architectures; refusing unverified package replacement"
        ));
    }

    let mut units = Vec::with_capacity(pkgs.len());
    for pkg in pkgs {
        let mut tdfs = pkg.tdfs;
        if tdfs.is_empty() {
            tdfs = bundle_tdfs.clone();
        }
        if tdfs.is_empty() {
            return Err(format!(
                "MSIX bundle '{filename}' application package ({}) declares no TargetDeviceFamily/@Name (fail-closed)",
                pkg.arch.as_str()
            ));
        }
        units.push(MsixPackageUnit {
            identity_name: identity_name.clone(),
            arch: pkg.arch,
            target_device_families: tdfs,
        });
    }

    Ok(MsixPackageDescriptor { is_bundle: true, units })
}

fn file_looks_like_zip(path: &std::path::Path) -> bool {
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && &magic == b"PK\x03\x04"
}

/// Strictly inspects an `.msix`/`.msixbundle`/`.appx`/`.appxbundle` artifact's actual
/// `AppxManifest.xml` or `AppxMetadata/AppxBundleManifest.xml` ZIP entry to establish its
/// exact package identity, architecture, and target device family coverage.
pub(crate) fn inspect_msix_package(
    artifact: &DeployArtifact,
) -> Result<MsixPackageDescriptor, String> {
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
        return parse_appx_bundle_manifest(xml, &artifact.filename)
            .map_err(|e| format!("MSIX bundle '{}' manifest rejected: {e}", artifact.filename));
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
    let unit = parse_appx_manifest_unit(xml, &artifact.filename)?;
    Ok(MsixPackageDescriptor { is_bundle: false, units: vec![unit] })
}
