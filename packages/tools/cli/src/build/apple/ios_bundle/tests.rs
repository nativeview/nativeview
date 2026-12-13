use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_cli::manifest::AppleAppClipSection;

use super::*;
use crate::cargo_env::{ArtifactKind, BuildArtifactSpec, BuildProfile};

fn write_sized_file(path: &Path, len: usize) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, vec![0u8; len]).unwrap();
}

#[test]
fn format_app_clip_size_report_sorts_components_and_checks_thresholds() {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("nv-clip-size-test-{nanos}"));

    // 1. Within 15 MB physical/QR/NFC limit, sorted descending by size.
    let small = root.join("SmallClip.app");
    write_sized_file(&small.join("SmallClip"), 2 * 1024 * 1024);
    write_sized_file(&small.join("Frameworks/NvApp.framework/NvApp"), 5 * 1024 * 1024);
    write_sized_file(&small.join("Assets.car"), 512 * 1024);
    write_sized_file(&small.join("Info.plist"), 2048);

    let small_report = format_app_clip_size_report(&small);
    assert!(
        small_report.contains("within Apple's 15 MB physical/QR/NFC limit"),
        "{small_report}"
    );
    let fw_pos = small_report.find("Frameworks/NvApp.framework").expect("framework listed");
    let bin_pos = small_report.find("SmallClip").expect("host binary listed");
    let assets_pos = small_report.find("Assets.car").expect("Assets.car listed");
    let plist_pos = small_report.find("Info.plist").expect("Info.plist listed");
    assert!(fw_pos < bin_pos && bin_pos < assets_pos && assets_pos < plist_pos, "{small_report}");

    // 2. Between 15 MB and 50 MB -> exceeds 15 MB physical, within 50 MB digital.
    let medium = root.join("MediumClip.app");
    write_sized_file(&medium.join("libnv_app.dylib"), 16 * 1024 * 1024);
    let medium_report = format_app_clip_size_report(&medium);
    assert!(
        medium_report.contains("within Apple's 50 MB digital limit, exceeds 15 MB physical/QR/NFC limit"),
        "{medium_report}"
    );
    assert!(medium_report.contains("libnv_app.dylib"), "{medium_report}");

    // 3. Over 50 MB -> exceeds both 50 MB digital and 15 MB physical limits.
    let large = root.join("LargeClip.app");
    write_sized_file(&large.join("LargeClip"), 51 * 1024 * 1024);
    let large_report = format_app_clip_size_report(&large);
    assert!(
        large_report.contains("exceeds Apple's 50 MB digital limit and 15 MB physical/QR/NFC limit"),
        "{large_report}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn build_artifact_spec_custom_profile_and_app_clip_size_opt_args() {
    let mut spec = BuildArtifactSpec {
        manifest_path: Some(PathBuf::from("/repo/Cargo.toml")),
        working_dir: PathBuf::from("/repo"),
        package: "demo".into(),
        package_id: String::new(),
        artifact_name: "demo".into(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: None,
        target_triple: Some(IOS_SIM_RUST_TARGET.into()),
        no_default_features: true,
        features: vec!["native-clip".into()],
        profile: BuildProfile::Release,
        custom_profile: Some("clip".into()),
        locked: false,
        target_dir: Some(PathBuf::from("/repo/target")),
        env: BTreeMap::new(),
        expected_suffix: ".dylib".into(),
    };
    let args = spec.cargo_args();
    assert!(args.windows(2).any(|w| w == ["--profile", "clip"]), "{args:?}");
    assert!(!args.contains(&"--release".to_owned()), "{args:?}");
    assert_eq!(spec.output_profile_dir(), "clip");

    // Explicit `custom_profile = Some("nv-size")` uses the `NvSize` `--config` overrides.
    spec.custom_profile = Some("nv-size".into());
    let nv_size_args = spec.cargo_args();
    assert!(nv_size_args.windows(2).any(|w| w == ["--profile", "nv-size"]), "{nv_size_args:?}");
    assert!(
        nv_size_args.iter().any(|a| a == "profile.nv-size.lto=\"fat\""),
        "{nv_size_args:?}"
    );
    assert!(
        nv_size_args.iter().any(|a| a == "profile.nv-size.strip=\"symbols\""),
        "{nv_size_args:?}"
    );

    // Debug builds ignore custom release profile.
    spec.profile = BuildProfile::Debug;
    let dbg_args = spec.cargo_args();
    assert!(!dbg_args.contains(&"--profile".to_owned()), "{dbg_args:?}");
    assert!(!dbg_args.contains(&"--release".to_owned()), "{dbg_args:?}");
    assert_eq!(spec.output_profile_dir(), "debug");

    // Without custom profile, release App Clip uses -C strip=symbols -C opt-level=s.
    let default_clip = AppleAppClipSection::default();
    assert_eq!(
        app_clip_size_opt_rustc_args(&default_clip, true),
        vec!["-C", "strip=symbols", "-C", "opt-level=s"]
    );
    assert!(app_clip_size_opt_rustc_args(&default_clip, false).is_empty());

    // With custom profile, profile controls optimization/stripping instead of extra rustc flags.
    let custom_clip = AppleAppClipSection { profile: Some("clip".into()), ..Default::default() };
    assert!(app_clip_size_opt_rustc_args(&custom_clip, true).is_empty());
}
