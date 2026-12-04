//! PNG round trips, the out-of-tree artifact directory, and the checked-in reference workflow
//! (compare, bless, refuse bless under CI).

use std::ffi::OsStr;
use std::path::PathBuf;

use nativeview_golden::{
    GoldenArtifactDir, GoldenDiffConfig, GoldenDiffError, GoldenFileMode, GoldenFileOutcome, RgbaImage,
    check_golden_file, compare_golden, decode_png, diff_rgba, encode_png,
};

fn scratch(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("nv-golden-{tag}-{}-{nanos}", std::process::id()))
}

fn card(color: [u8; 4]) -> RgbaImage {
    let mut img = RgbaImage::new(120, 64, [15, 23, 42, 255]);
    img.fill_rect(12, 12, 108, 52, color);
    img.fill_rect(20, 20, 52, 36, [250, 204, 21, 160]);
    img
}

#[test]
fn png_round_trip_is_lossless_including_alpha() {
    let mut src = RgbaImage::new(4, 3, [0, 0, 0, 0]);
    src.set_pixel(0, 0, [255, 10, 20, 0]);
    src.set_pixel(1, 0, [30, 200, 40, 77]);
    src.set_pixel(3, 0, [250, 251, 252, 255]);
    src.set_pixel(2, 2, [128, 128, 128, 128]);
    let decoded = decode_png(&encode_png(src.view()).expect("encode")).expect("decode");
    assert_eq!(decoded, src);
    assert!(encode_png(RgbaImage::new(0, 4, [0; 4]).view()).is_err());
    assert!(matches!(decode_png(b"\x89PNG truncated"), Err(GoldenDiffError::PngDecode(_))));
}

#[test]
fn artifact_dir_rejects_in_tree_paths_and_writes_only_on_failure() {
    let ws_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().expect("root");
    for forbidden in [
        ws_root.clone(),
        ws_root.join("foo.diff.png"),
        ws_root.join("packages/backends/skia/golden-out"),
        ws_root.join("docs/golden"),
        ws_root.join("target/../packages/escape"),
        ws_root.join("target_sneaky"),
    ] {
        assert!(GoldenArtifactDir::new(&forbidden).is_err(), "must reject {}", forbidden.display());
    }
    assert!(GoldenArtifactDir::new(ws_root.join("target/nv-golden-dir-check")).is_ok());

    // The calling crate's compile-time `CARGO_TARGET_TMPDIR` (what `assert_golden!` passes) wins
    // over the system temp dir; Cargo never sets it at run time.
    if std::env::var_os("NV_GOLDEN_DIFF_DIR").is_none() {
        let tmpdir = env!("CARGO_TARGET_TMPDIR");
        assert!(std::env::var_os("CARGO_TARGET_TMPDIR").is_none(), "only a compile-time variable");
        let dir = GoldenArtifactDir::resolve(Some(tmpdir)).expect("target tmpdir accepted");
        assert!(dir.path().ends_with("nv-golden-diffs") && dir.path().starts_with(std::fs::canonicalize(tmpdir).expect("tmpdir")));
        let fallback = GoldenArtifactDir::resolve(None).expect("temp dir accepted");
        assert!(fallback.path().ends_with("nv-golden-diffs") && !fallback.path().starts_with(std::fs::canonicalize(tmpdir).expect("tmpdir")));
        assert_eq!(GoldenArtifactDir::resolve(Some("")).expect("empty is unset"), fallback);
    }

    let tmp = scratch("artifacts");
    let dir = GoldenArtifactDir::new(&tmp).expect("temp dir accepted");
    let a = RgbaImage::new(8, 8, [10, 20, 30, 255]);
    let (pass, files) =
        compare_golden("suite", "pass", a.view(), a.view(), &GoldenDiffConfig::strict(), Some(&dir)).expect("pass");
    assert!(pass.passed && files.is_none());
    assert!(!tmp.exists(), "a passing comparison must not create the artifact dir");

    let mut c = a.clone();
    c.set_pixel(2, 3, [250, 20, 30, 255]);
    let (fail, files) =
        compare_golden("suite/unsafe", "../fail", a.view(), c.view(), &GoldenDiffConfig::strict(), Some(&dir))
            .expect("fail");
    assert!(!fail.passed);
    let written = files.expect("failure artifacts written");
    for path in [&written.expected_png, &written.actual_png] {
        assert!(path.starts_with(dir.path()) && path.is_file(), "{}", path.display());
    }
    let diff_path = written.diff_png.expect("diff png");
    assert!(diff_path.starts_with(dir.path()), "slugged names stay inside the dir");
    let diff = decode_png(&std::fs::read(&diff_path).expect("read")).expect("decode");
    assert_eq!(diff.pixel(2, 3), Some([255, 32, 64, 255]));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn bless_is_refused_under_ci_and_only_enabled_by_exact_opt_in() {
    let one = Some(OsStr::new("1"));
    assert_eq!(GoldenFileMode::from_vars(None, None), Ok(GoldenFileMode::Compare));
    assert_eq!(GoldenFileMode::from_vars(Some(OsStr::new("true")), None), Ok(GoldenFileMode::Compare));
    assert_eq!(GoldenFileMode::from_vars(one, None), Ok(GoldenFileMode::Bless));
    for local in ["", "0", "false"] {
        assert_eq!(GoldenFileMode::from_vars(one, Some(OsStr::new(local))), Ok(GoldenFileMode::Bless), "{local:?}");
    }
    for ci in ["true", "1", "yes"] {
        assert_eq!(
            GoldenFileMode::from_vars(one, Some(OsStr::new(ci))),
            Err(GoldenDiffError::BlessRefusedInCi),
            "{ci:?}"
        );
    }
}

#[test]
fn reference_workflow_missing_bless_match_repair_rewrite_and_mismatch() {
    let root = scratch("files");
    let reference = root.join("goldens/card.png");
    let artifacts = GoldenArtifactDir::new(root.join("artifacts")).expect("artifact dir");
    let cfg = GoldenDiffConfig::cross_os_perceptual();
    let check = |img: &RgbaImage, mode| check_golden_file(&reference, img.view(), &cfg, mode, &artifacts);
    let blue = card([37, 99, 235, 255]);
    let red = card([220, 38, 38, 255]);

    assert_eq!(check(&blue, GoldenFileMode::Compare), Err(GoldenDiffError::MissingReference(reference.clone())));
    assert_eq!(check(&blue, GoldenFileMode::Bless), Ok(GoldenFileOutcome::Blessed));
    let blessed = std::fs::read(&reference).expect("reference written");

    // A within-tolerance re-bless compares first and never churns the checked-in bytes.
    let near_blue = card([38, 99, 235, 255]);
    assert_ne!(near_blue, blue);
    assert!(matches!(check(&near_blue, GoldenFileMode::Bless), Ok(GoldenFileOutcome::Matched(r)) if r.passed));
    assert_eq!(std::fs::read(&reference).expect("reference"), blessed);

    // A corrupt reference fails comparison but blessing repairs it.
    std::fs::write(&reference, b"\x89PNG truncated").expect("corrupt");
    assert!(check(&blue, GoldenFileMode::Compare).is_err());
    assert_eq!(check(&blue, GoldenFileMode::Bless), Ok(GoldenFileOutcome::Blessed));
    assert_eq!(std::fs::read(&reference).expect("reference"), blessed);

    // A size change is a difference too: bless rewrites instead of comparing.
    let small = RgbaImage::new(2, 2, [1, 2, 3, 255]);
    assert_eq!(check(&small, GoldenFileMode::Bless), Ok(GoldenFileOutcome::Blessed));
    assert!(matches!(check(&blue, GoldenFileMode::Compare), Err(GoldenDiffError::DimensionMismatch { .. })));
    assert_eq!(check(&blue, GoldenFileMode::Bless), Ok(GoldenFileOutcome::Blessed));

    match check(&red, GoldenFileMode::Compare) {
        Ok(GoldenFileOutcome::Mismatched { report, artifacts: written }) => {
            assert!(report.mismatched_pixels > 1_000, "{report:?}");
            assert!(written.expected_png.is_file() && written.actual_png.is_file());
            assert!(written.diff_png.as_ref().is_some_and(|p| p.is_file()));
            assert!(written.actual_png.starts_with(artifacts.path()));
        }
        other => panic!("expected a mismatch, got {other:?}"),
    }
    assert_eq!(check(&red, GoldenFileMode::Bless), Ok(GoldenFileOutcome::Blessed));
    assert!(matches!(check(&red, GoldenFileMode::Compare), Ok(GoldenFileOutcome::Matched(_))));
    let decoded = decode_png(&std::fs::read(&reference).expect("reference")).expect("decode");
    assert!(diff_rgba(decoded.view(), red.view(), &GoldenDiffConfig::strict(), None).expect("diff").passed);
    let _ = std::fs::remove_dir_all(&root);
}
