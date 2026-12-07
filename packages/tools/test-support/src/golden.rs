//! Checked-in text snapshots (`<crate>/tests/golden/*`; `tests/goldens/` holds only PNG references
//! [INV:golden-artifacts-out-of-tree]): compare, or bless with `NV_UPDATE_GOLDENS=1` (refused under
//! `CI`, like the PNG goldens of `nativeview-golden`).

use std::path::Path;

/// L1 channel distance (`|dr| + |dg| + |db|`) between two 8-bit RGB pixels.
#[inline]
pub const fn rgb_l1(a: (u8, u8, u8), b: (u8, u8, u8)) -> i32 {
    (a.0 as i32 - b.0 as i32).abs()
        + (a.1 as i32 - b.1 as i32).abs()
        + (a.2 as i32 - b.2 as i32).abs()
}

/// Upper bound of one checked-in golden reference.
pub const MAX_GOLDEN_BYTES: usize = 16 * 1024;

/// Asserts `actual` equals the reference at `path` (line endings normalized). With
/// `NV_UPDATE_GOLDENS=1` outside CI it (re)writes the reference instead.
pub fn assert_text_golden(path: &Path, actual: &str) {
    assert!(
        actual.len() <= MAX_GOLDEN_BYTES,
        "golden {} is {} bytes (> {MAX_GOLDEN_BYTES}): shrink the fixture",
        path.display(),
        actual.len()
    );
    if std::env::var_os("NV_UPDATE_GOLDENS").is_some_and(|v| v == "1") {
        let in_ci = std::env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "0" && v != "false");
        assert!(!in_ci, "NV_UPDATE_GOLDENS=1 is refused under CI; bless goldens locally");
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).expect("create goldens dir");
        }
        std::fs::write(path, actual).expect("write golden");
    }
    let golden = std::fs::read_to_string(path)
        .map_err(|e| format!("read golden {} ({e}); bless it with NV_UPDATE_GOLDENS=1", path.display()))
        .expect("golden reference");
    assert!(
        actual == golden.replace("\r\n", "\n"),
        "output drifted from {} (bless with NV_UPDATE_GOLDENS=1 after a deliberate change)\n--- actual ---\n{actual}",
        path.display()
    );
}
