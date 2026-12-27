//! Strict ZIP + XML inspection for Windows `.msix`, `.appx`, `.msixbundle`, and `.appxbundle`
//! packages extracting package identity (`<Identity Name="...">`), architecture, and
//! `<TargetDeviceFamily Name="...">` coverage for fail-closed Microsoft Store replacement.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::Path;

use flate2::read::DeflateDecoder;
use flate2::Crc;

use crate::build::package::zip::read_zip_entry_bytes;

use super::super::{ends_with_ignore_ascii_case, DeployArtifact};

/// Maximum XML manifest size read from an `.msix`/`.msixbundle` archive (4 MiB).
const MAX_APPX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum nested `.msix`/`.appx` archive size read from an `.msixbundle` for TDF fallback (64 MiB).
const MAX_NESTED_MSIX_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum central directory entry count inspected inside a nested `.msix`/`.appx` archive.
const MAX_NESTED_MSIX_ENTRIES: usize = 65_536;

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
    file_name: Option<String>,
    tdfs: BTreeSet<CiName>,
}

fn validate_nested_pkg_filename(raw: &str) -> Result<String, String> {
    let norm = raw.trim().replace('\\', "/");
    if norm.is_empty()
        || norm.starts_with('/')
        || norm.ends_with('/')
        || norm.contains(':')
        || norm.chars().any(char::is_control)
        || norm.split('/').any(|s| s.is_empty() || s == "." || s == "..")
    {
        return Err(format!("unsafe nested package FileName '{raw}' (fail-closed)"));
    }
    if !(ends_with_ignore_ascii_case(&norm, ".msix") || ends_with_ignore_ascii_case(&norm, ".appx")) {
        return Err(format!("nested bundle package FileName '{raw}' is not an .msix/.appx archive (fail-closed)"));
    }
    Ok(norm)
}

fn le_u16(b: &[u8], off: usize) -> Option<u16> {
    b.get(off..off.checked_add(2)?).map(|s| u16::from_le_bytes([s[0], s[1]]))
}

fn le_u32(b: &[u8], off: usize) -> Option<u32> {
    b.get(off..off.checked_add(4)?).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_zip_entry_from_bytes(bytes: &[u8], wanted_name: &str, max_entry_bytes: u64) -> Result<Option<Vec<u8>>, String> {
    if bytes.len() < 22 {
        return Err("nested MSIX archive too short for ZIP EOCD".to_owned());
    }
    let tail_start = bytes.len().saturating_sub(65_557);
    let eocd = (tail_start..=bytes.len() - 22)
        .rev()
        .find(|&p| &bytes[p..p + 4] == b"PK\x05\x06")
        .ok_or_else(|| "nested MSIX archive missing ZIP EOCD".to_owned())?;
    let total_entries = usize::from(le_u16(bytes, eocd + 10).ok_or("truncated EOCD")?);
    let cd_size = le_u32(bytes, eocd + 12).ok_or("truncated EOCD")? as usize;
    let cd_off = le_u32(bytes, eocd + 16).ok_or("truncated EOCD")? as usize;
    if total_entries > MAX_NESTED_MSIX_ENTRIES {
        return Err(format!("nested MSIX entry count {total_entries} exceeds limit"));
    }
    let cd = bytes
        .get(cd_off..cd_off.checked_add(cd_size).ok_or("nested MSIX CD overflow")?)
        .ok_or("nested MSIX CD exceeds archive")?;

    let mut pos = 0usize;
    for _ in 0..total_entries {
        if cd.get(pos..pos + 4) != Some(b"PK\x01\x02") || pos + 46 > cd.len() {
            return Err("invalid central directory entry in nested MSIX".to_owned());
        }
        let method = le_u16(cd, pos + 10).ok_or("truncated CD")?;
        let expected_crc = le_u32(cd, pos + 16).ok_or("truncated CD")?;
        let comp32 = le_u32(cd, pos + 20).ok_or("truncated CD")?;
        let uncomp32 = le_u32(cd, pos + 24).ok_or("truncated CD")?;
        let name_len = usize::from(le_u16(cd, pos + 28).ok_or("truncated CD")?);
        let extra_len = usize::from(le_u16(cd, pos + 30).ok_or("truncated CD")?);
        let comment_len = usize::from(le_u16(cd, pos + 32).ok_or("truncated CD")?);
        let local_off32 = le_u32(cd, pos + 42).ok_or("truncated CD")?;
        let name_end = pos + 46 + name_len;
        let name_raw = std::str::from_utf8(cd.get(pos + 46..name_end).ok_or("truncated CD name")?)
            .map_err(|_| "non-UTF-8 entry name in nested MSIX".to_owned())?;
        pos = name_end.checked_add(extra_len).and_then(|v| v.checked_add(comment_len)).ok_or("nested MSIX CD overflow")?;
        if !name_raw.trim_start_matches("./").eq_ignore_ascii_case(wanted_name) {
            continue;
        }
        if comp32 == u32::MAX || uncomp32 == u32::MAX || local_off32 == u32::MAX {
            return Err("nested MSIX manifest uses unsupported ZIP64 entry size".to_owned());
        }
        let (comp, uncomp, local_off) = (comp32 as usize, u64::from(uncomp32), local_off32 as usize);
        if uncomp > max_entry_bytes {
            return Err(format!("nested MSIX '{wanted_name}' exceeds {max_entry_bytes}-byte limit"));
        }
        let lfh = bytes.get(local_off..local_off + 30).ok_or("truncated nested MSIX LFH")?;
        if &lfh[0..4] != b"PK\x03\x04" {
            return Err("invalid nested MSIX LFH signature".to_owned());
        }
        let data_start = local_off
            .checked_add(30)
            .and_then(|v| v.checked_add(usize::from(le_u16(lfh, 26).unwrap_or(0))))
            .and_then(|v| v.checked_add(usize::from(le_u16(lfh, 28).unwrap_or(0))))
            .ok_or("nested MSIX LFH overflow")?;
        let payload = bytes
            .get(data_start..data_start.checked_add(comp).ok_or("nested payload overflow")?)
            .ok_or("truncated nested MSIX payload")?;
        let out = match method {
            0 if payload.len() as u64 == uncomp => payload.to_vec(),
            0 => return Err("nested MSIX stored entry size mismatch".to_owned()),
            8 => {
                let mut inflated = Vec::with_capacity(uncomp.min(max_entry_bytes) as usize);
                DeflateDecoder::new(payload)
                    .take(max_entry_bytes.saturating_add(1))
                    .read_to_end(&mut inflated)
                    .map_err(|e| format!("failed inflating nested MSIX '{wanted_name}': {e}"))?;
                if inflated.len() as u64 > max_entry_bytes || inflated.len() as u64 != uncomp {
                    return Err(format!("nested MSIX '{wanted_name}' size/budget mismatch"));
                }
                inflated
            }
            other => return Err(format!("unsupported nested MSIX compression method {other}")),
        };
        let mut crc = Crc::new();
        crc.update(&out);
        if crc.sum() != expected_crc {
            return Err(format!("nested MSIX '{wanted_name}' CRC-32 mismatch"));
        }
        return Ok(Some(out));
    }
    Ok(None)
}

fn inspect_nested_bundle_pkg_tdfs(
    bundle_path: &Path, bundle_filename: &str, bundle_identity: &CiName,
    expected_arch: MsixArchKey, raw_nested_name: Option<&str>,
) -> Result<BTreeSet<CiName>, String> {
    let raw_name = raw_nested_name.ok_or_else(|| format!(
        "MSIX bundle '{bundle_filename}' application package ({}) declares no TargetDeviceFamily/@Name and no Package/@FileName (fail-closed)",
        expected_arch.as_str()
    ))?;
    let norm_name = validate_nested_pkg_filename(raw_name)?;
    let nested_bytes = read_zip_entry_bytes(bundle_path, &norm_name, MAX_NESTED_MSIX_BYTES)
        .map_err(|e| format!("failed reading nested package '{norm_name}' from '{bundle_filename}': {e}"))?
        .ok_or_else(|| format!("MSIX bundle '{bundle_filename}' references missing nested package '{norm_name}' (fail-closed)"))?;
    let inner_manifest = read_zip_entry_from_bytes(&nested_bytes, "AppxManifest.xml", MAX_APPX_MANIFEST_BYTES)
        .map_err(|e| format!("failed reading AppxManifest.xml from nested '{norm_name}': {e}"))?
        .ok_or_else(|| format!("nested MSIX package '{norm_name}' is missing AppxManifest.xml (fail-closed)"))?;
    let inner_xml = std::str::from_utf8(&inner_manifest)
        .map_err(|e| format!("nested MSIX package '{norm_name}' has non-UTF-8 AppxManifest.xml: {e}"))?;
    let unit = parse_appx_manifest_unit(inner_xml, &norm_name)?;
    if unit.identity_name != *bundle_identity {
        return Err(format!(
            "nested MSIX package '{norm_name}' identity '{}' disagrees with bundle identity '{}' (fail-closed)",
            unit.identity_name.as_str(), bundle_identity.as_str()
        ));
    }
    if unit.arch != expected_arch {
        return Err(format!(
            "nested MSIX package '{norm_name}' architecture '{}' disagrees with bundle package architecture '{}' (fail-closed)",
            unit.arch.as_str(), expected_arch.as_str()
        ));
    }
    Ok(unit.target_device_families)
}

fn parse_appx_bundle_manifest(
    xml: &str,
    bundle_path: &Path,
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
                let file_name = extract_xml_attr_ci(tag, "FileName").map(str::to_owned);
                pkgs.push(BundlePkgDecl { arch: parsed, file_name, tdfs: BTreeSet::new() });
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
            tdfs = inspect_nested_bundle_pkg_tdfs(
                bundle_path,
                filename,
                &identity_name,
                pkg.arch,
                pkg.file_name.as_deref(),
            )?;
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
        return parse_appx_bundle_manifest(xml, &artifact.path, &artifact.filename)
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
