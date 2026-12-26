//! Pre-upload Android artifact inspection for Google Play policy compliance.
//!
//! Reads `AndroidManifest.xml` inside `.apk` (`AndroidManifest.xml`) and `.aab`
//! (`base/manifest/AndroidManifest.xml` plus any dynamic feature module manifests) via
//! [`crate::build::package::zip::read_zip_entries`] and rejects any artifact declaring
//! `android.permission.REQUEST_INSTALL_PACKAGES` (matching UTF-8, protobuf, and UTF-16LE AXML
//! string pools) BEFORE calling the Google Play API.

use std::path::Path;

use crate::build::package::zip::read_zip_entries;

const REQUEST_INSTALL_PACKAGES_UTF8: &[u8] = b"android.permission.REQUEST_INSTALL_PACKAGES";

/// Android package container kind uploaded to Google Play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayArtifactKind {
    /// Play App Bundle (`.aab`).
    Bundle,
    /// Android Package (`.apk`).
    Apk,
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn encode_ascii_utf16le(ascii: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(ascii.len() * 2);
    for &b in ascii {
        out.push(b);
        out.push(0);
    }
    out
}

/// Returns `true` if compiled AXML (UTF-8 or UTF-16LE string pool), protobuf `AndroidManifest.xml`,
/// or plain XML bytes contain `android.permission.REQUEST_INSTALL_PACKAGES`.
#[must_use]
pub(crate) fn manifest_bytes_contain_request_install_packages(bytes: &[u8]) -> bool {
    if contains_subslice(bytes, REQUEST_INSTALL_PACKAGES_UTF8) {
        return true;
    }
    let utf16le = encode_ascii_utf16le(REQUEST_INSTALL_PACKAGES_UTF8);
    contains_subslice(bytes, &utf16le)
}

fn is_target_manifest_entry(entry_path: &str, kind: PlayArtifactKind) -> bool {
    match kind {
        PlayArtifactKind::Apk => entry_path.eq_ignore_ascii_case("AndroidManifest.xml"),
        PlayArtifactKind::Bundle => {
            entry_path.eq_ignore_ascii_case("base/manifest/AndroidManifest.xml")
                || (entry_path.ends_with("/manifest/AndroidManifest.xml")
                    && !entry_path.contains(".."))
        }
    }
}

/// Inspects a packaged `.aab` or `.apk` ZIP archive on disk and rejects it if any merged
/// `AndroidManifest.xml` declares `android.permission.REQUEST_INSTALL_PACKAGES`.
pub(crate) fn inspect_play_artifact_manifest(
    path: &Path,
    kind: PlayArtifactKind,
) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!(
            "Google Play deploy artifact not found on disk: '{}'",
            path.display()
        ));
    }
    let entries = read_zip_entries(path).map_err(|e| {
        format!(
            "failed to inspect Google Play artifact '{}' as ZIP archive: {e}",
            path.display()
        )
    })?;

    let mut inspected_manifests = 0usize;
    for entry in &entries {
        if !is_target_manifest_entry(&entry.path, kind) {
            continue;
        }
        inspected_manifests += 1;
        if manifest_bytes_contain_request_install_packages(&entry.data) {
            return Err(format!(
                "refusing Google Play upload for '{}': merged '{}' declares forbidden permission \
                 `android.permission.REQUEST_INSTALL_PACKAGES` (use `[android.updater].distribution = \"play\"` \
                 for Google Play builds and remove direct APK install permissions before uploading)",
                path.display(),
                entry.path
            ));
        }
    }

    if inspected_manifests == 0 {
        let expected = match kind {
            PlayArtifactKind::Bundle => "base/manifest/AndroidManifest.xml",
            PlayArtifactKind::Apk => "AndroidManifest.xml",
        };
        return Err(format!(
            "Google Play artifact '{}' is missing required '{expected}' entry inside archive",
            path.display()
        ));
    }

    Ok(())
}
