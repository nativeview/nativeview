use std::fs;
use std::path::{Path, PathBuf};

use nativeview_shader_compiler::TargetMask;
use tempfile::TempDir;

use super::io::write_atomic;
use super::{
    decode_shader_bundle_words, format_depfile, parse_feature_flags, parse_target_mask,
    resolve_output_stem,
};

#[test]
fn parse_target_mask_accepts_all_subsets_and_glsl_es300_alias_and_rejects_duplicates() {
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
    assert_eq!(
        parse_target_mask("glsl_es300,wgsl").unwrap(),
        TargetMask::GLSL_ES300 | TargetMask::WGSL
    );
    assert!(parse_target_mask("").is_err());
    assert!(parse_target_mask("sksl,").is_err());
    assert!(parse_target_mask("dxil").is_err());
    assert!(parse_target_mask("sksl,sksl").is_err());
    assert!(parse_target_mask("glsl-es300,glsl_es300").is_err());
    assert!(parse_target_mask("all,wgsl").is_err());
    assert!(parse_target_mask("wgsl,all").is_err());
}

#[test]
fn parse_feature_flags_validates_identifier_syntax_and_duplicates() {
    let parsed = parse_feature_flags(&[
        "warm_theme=true".to_owned(),
        "_debug_grid2=false".to_owned(),
    ])
    .unwrap();
    assert_eq!(parsed.get("warm_theme"), Some(&true));
    assert_eq!(parsed.get("_debug_grid2"), Some(&false));

    assert!(parse_feature_flags(&["missing_eq".to_owned()]).is_err());
    assert!(parse_feature_flags(&["=true".to_owned()]).is_err());
    assert!(parse_feature_flags(&["flag=1".to_owned()]).is_err());
    assert!(parse_feature_flags(&["1leading_digit=true".to_owned()]).is_err());
    assert!(parse_feature_flags(&["bad-hyphen=true".to_owned()]).is_err());
    assert!(parse_feature_flags(&["bad space=true".to_owned()]).is_err());
    assert!(
        parse_feature_flags(&["dup=true".to_owned(), "dup=false".to_owned()]).is_err()
    );
}

#[test]
fn resolve_output_stem_rejects_traversal_drive_prefix_and_control_chars() {
    assert_eq!(
        resolve_output_stem(Path::new("shaders/aurora.wesl"), None).unwrap(),
        "aurora"
    );
    assert_eq!(
        resolve_output_stem(Path::new("shaders/aurora.wesl"), Some("custom_fx")).unwrap(),
        "custom_fx"
    );
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some(".")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("..")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("../escape")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("sub/name")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some(r"sub\name")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("C:evil")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("bad\nname")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("bad\rname")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("bad\x7fname")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("bad\0name")).is_err());
    assert!(resolve_output_stem(Path::new("a.wgsl"), Some("bad\n")).is_err());
}

#[test]
fn depfile_escapes_spaces_windows_verbatim_backslashes_and_special_chars() {
    let rendered = format_depfile(
        &[PathBuf::from("out dir/card.sksl")],
        &[
            PathBuf::from("src/my shader.wesl"),
            PathBuf::from("src/$shared#1.wesl"),
        ],
    )
    .unwrap();
    assert_eq!(
        rendered,
        "out\\ dir/card.sksl: src/my\\ shader.wesl src/$$shared\\#1.wesl\n"
    );

    // Strip Windows `\\?\` verbatim drive prefix and preserve drive colon unescaped.
    let win_verbatim = format_depfile(
        &[PathBuf::from(r"\\?\C:\out dir\card.sksl")],
        &[PathBuf::from(r"\\?\C:\dir with space\a.wesl")],
    )
    .unwrap();
    assert_eq!(
        win_verbatim,
        "C:\\out\\ dir\\card.sksl: C:\\dir\\ with\\ space\\a.wesl\n"
    );

    // Double literal backslashes immediately preceding escaped whitespace or `#`.
    let bs_before_special = format_depfile(
        &[PathBuf::from(r"C:\dir\ with\tspace\out.sksl")],
        &[
            PathBuf::from(r"C:\foo\ bar.wesl"),
            PathBuf::from("C:\\baz\\\\#1\tx.wesl"),
        ],
    )
    .unwrap();
    assert_eq!(
        bs_before_special,
        "C:\\dir\\\\\\ with\\tspace\\out.sksl: C:\\foo\\\\\\ bar.wesl C:\\baz\\\\\\\\\\#1\\\tx.wesl\n"
    );

    // Reject newline / carriage-return control chars in depfile paths.
    assert!(format_depfile(&[PathBuf::from("a\nb.sksl")], &[]).is_err());
    assert!(format_depfile(&[PathBuf::from("a.sksl")], &[PathBuf::from("c\rd.wesl")]).is_err());
}

#[test]
fn write_atomic_creates_overwrites_and_leaves_no_temp_files() {
    let dir = TempDir::new().expect("tempdir");
    let target = dir.path().join("shader.wgsl");

    write_atomic(&target, b"first version").expect("initial atomic write");
    assert_eq!(fs::read(&target).unwrap(), b"first version");

    write_atomic(&target, b"second version").expect("overwrite atomic write");
    assert_eq!(fs::read(&target).unwrap(), b"second version");

    let entries: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(entries.len(), 1, "unexpected leftover temp files: {entries:?}");
}

#[test]
fn decode_shader_bundle_rejects_corrupt_or_unaligned_bytes() {
    assert!(decode_shader_bundle_words(&[]).is_err());
    assert!(decode_shader_bundle_words(&[1, 2, 3]).is_err());
    assert!(decode_shader_bundle_words(&[0u8; 36]).is_err());
}
