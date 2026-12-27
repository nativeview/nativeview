//! Cloud-signing `.xcarchive` entitlement stamping for headless / CI iOS releases.
//!
//! When `xcodebuild archive` runs with `-allowProvisioningUpdates` and an App Store Connect API
//! key on an ephemeral CI runner (empty keychain), Xcode mints a brand-new `"Apple Development:
//! Created via API"` certificate on every build and orphans its private key when the runner
//! exits, eventually exhausting the Apple Developer team's certificate quota — even though
//! `xcodebuild -exportArchive` re-signs everything with Cloud Managed Apple Distribution.
//!
//! To avoid minting ephemeral development certificates, Cloud Signing builds archive with
//! `CODE_SIGNING_ALLOWED=NO` and then stamp the archived bundles inside-out with ad-hoc
//! signatures carrying the expanded `.entitlements` (so `IDEDistribution` preserves all
//! capabilities, App Clip relationships, and `associated-domains` during `-exportArchive`).

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_codegen::xml_escape;

use super::ios::{plist_string_value, AppClipValidation, IosArchiveExportSpec};
use crate::build::apple::macos_bundle::run_checked;

const EMPTY_PLIST_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n";

fn has_plist_key(xml: &str, key: &str) -> bool {
    let needle = format!("<key>{key}</key>");
    xml.contains(&needle)
}

/// Expands Xcode `$(AppIdentifierPrefix)` / `$(TeamIdentifierPrefix)` placeholders in an
/// `.entitlements` plist and ensures `application-identifier`, `com.apple.developer.team-identifier`,
/// and (when embedding an App Clip) `com.apple.developer.associated-appclip-app-identifiers` are
/// present so `xcodebuild -exportArchive` resolves all App ID capabilities cleanly.
pub(crate) fn render_adhoc_archive_entitlements(
    base_entitlements_xml: Option<&str>,
    team_id: &str,
    bundle_id: &str,
    associated_clip_bundle_id: Option<&str>,
) -> String {
    let team = team_id.trim();
    let bid = bundle_id.trim();
    let prefix = format!("{team}.");

    let mut xml = match base_entitlements_xml.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => raw
            .replace("$(AppIdentifierPrefix)", &prefix)
            .replace("$(TeamIdentifierPrefix)", &prefix),
        None => format!("{EMPTY_PLIST_HEAD}</dict>\n</plist>\n"),
    };

    if xml.contains("<dict/>") {
        xml = xml.replacen("<dict/>", "<dict>\n</dict>", 1);
    }

    let mut extra = String::new();
    if !team.is_empty() && !bid.is_empty() && !has_plist_key(&xml, "application-identifier") {
        extra.push_str(&format!(
            "  <key>application-identifier</key>\n  <string>{}</string>\n",
            xml_escape(&format!("{team}.{bid}")),
        ));
    }
    if !team.is_empty() && !has_plist_key(&xml, "com.apple.developer.team-identifier") {
        extra.push_str(&format!(
            "  <key>com.apple.developer.team-identifier</key>\n  <string>{}</string>\n",
            xml_escape(team),
        ));
    }
    if let Some(clip_bid) = associated_clip_bundle_id.map(str::trim).filter(|s| !s.is_empty())
        && !team.is_empty()
        && !has_plist_key(&xml, "com.apple.developer.associated-appclip-app-identifiers")
    {
        extra.push_str(&format!(
            "  <key>com.apple.developer.associated-appclip-app-identifiers</key>\n  <array>\n    <string>{}</string>\n  </array>\n",
            xml_escape(&format!("{team}.{clip_bid}")),
        ));
    }

    if !extra.is_empty() {
        if let Some(pos) = xml.rfind("</dict>") {
            xml.insert_str(pos, &extra);
        } else {
            xml = format!("{EMPTY_PLIST_HEAD}{extra}</dict>\n</plist>\n");
        }
    }
    if !xml.ends_with('\n') {
        xml.push('\n');
    }
    xml
}

/// Resolves the embedded App Clip's `CFBundleIdentifier` from `out_dir/ClipInfo.plist` (emitted
/// as UTF-8 XML by `emit_ios_xcode_project`) or from the archived bundle's `Info.plist`.
pub(crate) fn resolve_embedded_clip_bundle_id(
    out_dir: &Path,
    clip_bundle: &Path,
) -> Result<String, String> {
    for candidate in [out_dir.join("ClipInfo.plist"), clip_bundle.join("Info.plist")] {
        if let Ok(xml) = fs::read_to_string(&candidate)
            && let Some(bid) = plist_string_value(&xml, "CFBundleIdentifier")
        {
            return Ok(bid);
        }
    }
    if cfg!(target_os = "macos") {
        let plist_path = clip_bundle.join("Info.plist");
        let output = std::process::Command::new("plutil")
            .args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"])
            .arg(&plist_path)
            .output()
            .map_err(|e| format!("failed to run `plutil` on '{}': {e}", plist_path.display()))?;
        if output.status.success() {
            let bid = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if !bid.is_empty() {
                return Ok(bid);
            }
        }
    }
    Err(format!(
        "failed to resolve CFBundleIdentifier for archived App Clip '{}'",
        clip_bundle.display()
    ))
}

fn adhoc_sign_nested_frameworks(bundle: &Path) -> Result<(), String> {
    let fw_dir = bundle.join("Frameworks");
    if !fw_dir.is_dir() {
        return Ok(());
    }
    let mut targets: Vec<PathBuf> = fs::read_dir(&fw_dir)
        .map_err(|e| format!("failed to read '{}': {e}", fw_dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let Some(ext) = p.extension().and_then(|e| e.to_str()) else {
                return false;
            };
            (ext.eq_ignore_ascii_case("dylib") && p.is_file())
                || (ext.eq_ignore_ascii_case("framework") && p.is_dir())
        })
        .collect();
    targets.sort();
    for target in targets {
        run_checked(
            "codesign",
            &["--force".to_owned(), "--sign".to_owned(), "-".to_owned(), target.display().to_string()],
        )?;
    }
    Ok(())
}

fn adhoc_sign_app_bundle(
    out_dir: &Path,
    temp_name: &str,
    bundle: &Path,
    entitlements_xml: &str,
) -> Result<(), String> {
    adhoc_sign_nested_frameworks(bundle)?;
    let tmp_ent = out_dir.join(temp_name);
    fs::write(&tmp_ent, entitlements_xml)
        .map_err(|e| format!("failed to write '{}': {e}", tmp_ent.display()))?;
    let sign_result = (|| -> Result<(), String> {
        run_checked("plutil", &["-lint".to_owned(), tmp_ent.display().to_string()])?;
        run_checked(
            "codesign",
            &[
                "--force".to_owned(),
                "--sign".to_owned(),
                "-".to_owned(),
                "--entitlements".to_owned(),
                tmp_ent.display().to_string(),
                "--generate-entitlement-der".to_owned(),
                bundle.display().to_string(),
            ],
        )
    })();
    let _ = fs::remove_file(&tmp_ent);
    sign_result
}

/// Stamps an unsigned `.xcarchive` (`CODE_SIGNING_ALLOWED=NO`) with inside-out ad-hoc signatures
/// and expanded entitlements so `xcodebuild -exportArchive` can re-sign it via Cloud Signing
/// without requiring an ephemeral Apple Development certificate during `xcodebuild archive`.
pub(crate) fn stamp_archived_bundles_for_export(
    spec: &IosArchiveExportSpec<'_>,
    archived_app: &Path,
    app_clip: Option<&AppClipValidation>,
) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Ok(());
    }
    let mut embedded_clip_bid: Option<String> = None;
    if !spec.standalone_app_clip
        && let (Some(clip_exe), Some(clip_val)) = (spec.clip_exe, app_clip)
    {
        let clip_bid = resolve_embedded_clip_bundle_id(spec.out_dir, &clip_val.clip_bundle)?;
        let clip_ent_path = spec.out_dir.join(format!("{clip_exe}.entitlements"));
        let base_clip_ent = fs::read_to_string(&clip_ent_path).ok();
        let rendered_clip_ent = render_adhoc_archive_entitlements(
            base_clip_ent.as_deref(),
            &spec.signing.team_id,
            &clip_bid,
            None,
        );
        adhoc_sign_app_bundle(
            spec.out_dir,
            ".nv-adhoc-clip.entitlements",
            &clip_val.clip_bundle,
            &rendered_clip_ent,
        )?;
        embedded_clip_bid = Some(clip_bid);
    }

    let main_ent_path = spec.out_dir.join(format!("{}.entitlements", spec.scheme_name));
    let base_main_ent = fs::read_to_string(&main_ent_path).ok();
    let rendered_main_ent = render_adhoc_archive_entitlements(
        base_main_ent.as_deref(),
        &spec.signing.team_id,
        spec.bundle_id,
        embedded_clip_bid.as_deref(),
    );
    adhoc_sign_app_bundle(
        spec.out_dir,
        ".nv-adhoc-app.entitlements",
        archived_app,
        &rendered_main_ent,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_expanded_entitlements_for_parent_and_app_clip() {
        let clip_src = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
            <plist version=\"1.0\">\n\
            <dict>\n\
              <key>com.apple.developer.associated-domains</key>\n\
              <array><string>appclips:samuelscheit.com</string></array>\n\
              <key>com.apple.developer.on-demand-install-capable</key>\n\
              <true/>\n\
              <key>com.apple.developer.parent-application-identifiers</key>\n\
              <array><string>$(AppIdentifierPrefix)com.samuelscheit.portfolio</string></array>\n\
            </dict>\n\
            </plist>\n";
        let clip_out = render_adhoc_archive_entitlements(
            Some(clip_src),
            "PQY57Y26G7",
            "com.samuelscheit.portfolio.Clip",
            None,
        );
        assert!(clip_out.contains("<string>PQY57Y26G7.com.samuelscheit.portfolio</string>"));
        assert!(!clip_out.contains("$(AppIdentifierPrefix)"));
        assert!(clip_out.contains("<key>application-identifier</key>\n  <string>PQY57Y26G7.com.samuelscheit.portfolio.Clip</string>"));
        assert!(clip_out.contains("<key>com.apple.developer.team-identifier</key>\n  <string>PQY57Y26G7</string>"));
        assert!(!clip_out.contains("associated-appclip-app-identifiers"));

        let main_src = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
            <plist version=\"1.0\">\n\
            <dict>\n\
              <key>com.apple.developer.associated-domains</key>\n\
              <array><string>applinks:samuelscheit.com</string></array>\n\
            </dict>\n\
            </plist>\n";
        let main_out = render_adhoc_archive_entitlements(
            Some(main_src),
            "PQY57Y26G7",
            "com.samuelscheit.portfolio",
            Some("com.samuelscheit.portfolio.Clip"),
        );
        assert!(main_out.contains("<string>applinks:samuelscheit.com</string>"));
        assert!(main_out.contains("<key>com.apple.developer.associated-appclip-app-identifiers</key>"));
        assert!(main_out.contains("<string>PQY57Y26G7.com.samuelscheit.portfolio.Clip</string>"));
        assert!(main_out.contains("<key>application-identifier</key>\n  <string>PQY57Y26G7.com.samuelscheit.portfolio</string>"));
    }

    #[test]
    fn synthesizes_minimal_entitlements_when_none_exist_or_dict_is_empty() {
        let from_none = render_adhoc_archive_entitlements(None, "A1B2C3D4E5", "com.acme.demo", None);
        assert!(from_none.contains("<key>application-identifier</key>\n  <string>A1B2C3D4E5.com.acme.demo</string>"));
        assert!(from_none.contains("<key>com.apple.developer.team-identifier</key>\n  <string>A1B2C3D4E5</string>"));

        let from_empty = render_adhoc_archive_entitlements(
            Some("<plist version=\"1.0\"><dict/></plist>"),
            "A1B2C3D4E5",
            "com.acme.demo",
            None,
        );
        assert!(!from_empty.contains("<dict/>"));
        assert!(from_empty.contains("<key>application-identifier</key>"));
    }

    #[test]
    fn resolves_clip_bundle_id_from_clip_info_plist() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let clip_bundle = tmp.path().join("DemoClip.app");
        fs::create_dir_all(&clip_bundle).unwrap();
        fs::write(
            tmp.path().join("ClipInfo.plist"),
            "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>com.acme.demo.Clip</string></dict></plist>",
        )
        .unwrap();
        assert_eq!(
            resolve_embedded_clip_bundle_id(tmp.path(), &clip_bundle).unwrap(),
            "com.acme.demo.Clip"
        );
    }
}
