use std::path::{Path, PathBuf};

use nativeview_shader_compiler::TargetMask;

use super::{
    decode_shader_bundle_words, format_depfile, parse_feature_flags, parse_target_mask,
    resolve_output_stem,
};

#[test]
fn parse_target_mask_accepts_all_and_subsets() {
    assert_eq!(parse_target_mask("all").unwrap(), TargetMask::ALL);
    assert_eq!(parse_target_mask("ALL").unwrap(), TargetMask::ALL);
    assert_eq!(
        parse_target_mask("sksl,spirv").unwrap(),
        TargetMask::SKSL | TargetMask::SPIRV
    );
    assert_eq!(
        parse_target_mask(" glsl-es300 , wgsl , msl , hlsl ").unwrap(),
        TargetMask::GLSL_ES300 | TargetMask::WGSL | TargetMask::MSL | TargetMask::HLSL
    );
    assert!(parse_target_mask("").is_err());
    assert!(parse_target_mask("sksl,").is_err());
    assert!(parse_target_mask("dxil").is_err());
}

#[test]
fn parse_feature_flags_validates_syntax() {
    let parsed = parse_feature_flags(&[
        "warm_theme=true".to_owned(),
        "debug_grid=false".to_owned(),
    ])
    .unwrap();
    assert_eq!(parsed.get("warm_theme"), Some(&true));
    assert_eq!(parsed.get("debug_grid"), Some(&false));

    assert!(parse_feature_flags(&["missing_eq".to_owned()]).is_err());
    assert!(parse_feature_flags(&["=true".to_owned()]).is_err());
    assert!(parse_feature_flags(&["flag=1".to_owned()]).is_err());
}

#[test]
fn resolve_output_stem_rejects_traversal() {
    assert_eq!(
        resolve_output_stem(Path::new("shaders/aurora.wesl"), None).unwrap(),
        "aurora"
    );
    assert_eq!(
        resolve_output_stem(Path::new("shaders/aurora.wesl"), Some("custom_fx")).unwrap(),
        "custom_fx"
    );
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("..")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("../escape")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("sub/name")).is_err());
}

#[test]
fn depfile_escapes_spaces_and_special_chars() {
    let rendered = format_depfile(
        &[PathBuf::from("out dir/card.sksl")],
        &[
            PathBuf::from("src/my shader.wesl"),
            PathBuf::from("src/$shared#1.wesl"),
        ],
    );
    assert_eq!(
        rendered,
        "out\\ dir/card.sksl: src/my\\ shader.wesl src/$$shared\\#1.wesl\n"
    );
}

#[test]
fn decode_shader_bundle_rejects_corrupt_or_unaligned_bytes() {
    assert!(decode_shader_bundle_words(&[]).is_err());
    assert!(decode_shader_bundle_words(&[1, 2, 3]).is_err());
    assert!(decode_shader_bundle_words(&[0u8; 36]).is_err());
}
