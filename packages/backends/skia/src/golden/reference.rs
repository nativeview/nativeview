//! Checked-in golden reference PNGs: compare a render against `tests/goldens/<name>.png`, or bless
//! (re)write the reference with `NVE_UPDATE_GOLDENS=1`.

use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use crate::raster::PixelBuffer;

use super::artifacts::{
    GoldenArtifactDir, GoldenFailureArtifacts, compare_golden, decode_png_to_pixel_buffer,
    encode_pixel_buffer_rgba_png,
};
use super::diff::{GoldenDiffConfig, GoldenDiffError, GoldenDiffReport, diff_pixel_buffers};

/// Environment variable that switches [`assert_golden_file`] into bless mode when set to `1`.
pub const UPDATE_GOLDENS_ENV: &str = "NVE_UPDATE_GOLDENS";

/// Whether [`check_golden_file`] compares against the reference or (re)writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoldenFileMode {
    Compare,
    Bless,
}

impl GoldenFileMode {
    /// [`Self::Bless`] when `NVE_UPDATE_GOLDENS=1`, otherwise [`Self::Compare`]; blessing is
    /// refused under CI (see [`Self::from_vars`]).
    pub fn from_env() -> Result<Self, GoldenDiffError> {
        Self::from_vars(
            std::env::var_os(UPDATE_GOLDENS_ENV).as_deref(),
            std::env::var_os("CI").as_deref(),
        )
    }

    /// Mode from the raw `NVE_UPDATE_GOLDENS` and `CI` values. Blessing while `CI` is set (to
    /// anything but empty, `0` or `false`) is an error, so a misconfigured pipeline can never
    /// silently accept new renders (like `insta`'s CI behaviour).
    pub fn from_vars(update: Option<&OsStr>, ci: Option<&OsStr>) -> Result<Self, GoldenDiffError> {
        if update != Some(OsStr::new("1")) {
            return Ok(Self::Compare);
        }
        let in_ci = ci.is_some_and(|v| !v.is_empty() && v != "0" && v != "false");
        if in_ci {
            return Err(GoldenDiffError::BlessRefusedInCi);
        }
        Ok(Self::Bless)
    }
}

/// Result of [`check_golden_file`].
#[derive(Debug, Clone, PartialEq)]
pub enum GoldenFileOutcome {
    Matched(GoldenDiffReport),
    /// Differs beyond `config`; expected/actual/diff PNGs were written out of tree.
    Mismatched {
        report: GoldenDiffReport,
        artifacts: GoldenFailureArtifacts,
    },
    /// The reference was (re)written from `actual`.
    Blessed,
}

/// Compares `actual` against the reference PNG at `reference` (or blesses it in
/// [`GoldenFileMode::Bless`]). A mismatch writes failure artifacts to `artifacts`.
pub fn check_golden_file(
    reference: &Path,
    actual: &PixelBuffer,
    config: &GoldenDiffConfig,
    mode: GoldenFileMode,
    artifacts: &GoldenArtifactDir,
) -> Result<GoldenFileOutcome, GoldenDiffError> {
    let io_err = |what: &str, e: std::io::Error| {
        GoldenDiffError::Io(format!("{what} {}: {e}", reference.display()))
    };
    let reference_bytes = match fs::read(reference) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(io_err("read", e)),
    };
    if mode == GoldenFileMode::Bless {
        // Only rewrite on a real difference, so an unchanged render never churns the PNG bytes.
        // An undecodable (corrupt / truncated) reference is a difference: blessing repairs it.
        if let Some(expected) = reference_bytes
            .as_deref()
            .and_then(|bytes| decode_png_to_pixel_buffer(bytes).ok())
            && (expected.width(), expected.height()) == (actual.width(), actual.height())
        {
            let report = diff_pixel_buffers(&expected, actual, config, None)?;
            if report.passed {
                return Ok(GoldenFileOutcome::Matched(report));
            }
        }
        if let Some(dir) = reference.parent() {
            fs::create_dir_all(dir).map_err(|e| io_err("create dir for", e))?;
        }
        fs::write(reference, encode_pixel_buffer_rgba_png(actual)?)
            .map_err(|e| io_err("write", e))?;
        return Ok(GoldenFileOutcome::Blessed);
    }
    let Some(reference_bytes) = reference_bytes else {
        return Err(GoldenDiffError::MissingReference(reference.to_path_buf()));
    };
    let expected = decode_png_to_pixel_buffer(&reference_bytes)?;
    let case = reference
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("golden");
    match compare_golden(
        "reference",
        case,
        &expected,
        actual,
        config,
        Some(artifacts),
    )? {
        (report, None) => Ok(GoldenFileOutcome::Matched(report)),
        (report, Some(artifacts)) => Ok(GoldenFileOutcome::Mismatched { report, artifacts }),
    }
}

/// Test assertion over [`check_golden_file`] using [`GoldenFileMode::from_env`] and
/// [`GoldenArtifactDir::resolve`]: panics on a mismatch (naming the written artifacts) or a
/// missing reference.
#[track_caller]
#[expect(
    clippy::panic,
    reason = "golden assertion helper: failing the test is its contract"
)]
pub fn assert_golden_file(reference: &Path, actual: &PixelBuffer, config: &GoldenDiffConfig) {
    let outcome = GoldenFileMode::from_env().and_then(|mode| {
        check_golden_file(
            reference,
            actual,
            config,
            mode,
            &GoldenArtifactDir::resolve()?,
        )
    });
    match outcome {
        Ok(GoldenFileOutcome::Matched(_) | GoldenFileOutcome::Blessed) => {}
        Ok(GoldenFileOutcome::Mismatched { report, artifacts }) => panic!(
            "golden mismatch for {}: {report:?}\n  expected: {}\n  actual:   {}\n  diff:     {:?}\n\
             re-run with {UPDATE_GOLDENS_ENV}=1 to accept the new render",
            reference.display(),
            artifacts.expected_png.display(),
            artifacts.actual_png.display(),
            artifacts.diff_png,
        ),
        Err(err) => panic!("golden check failed: {err}"),
    }
}

/// Asserts a render against `<calling crate>/tests/goldens/<name>.png` (see
/// [`assert_golden_file`]): `assert_golden!("card", buffer, GoldenDiffConfig::strict())`.
#[macro_export]
macro_rules! assert_golden {
    ($name:literal, $actual:expr, $config:expr $(,)?) => {
        $crate::golden::assert_golden_file(
            &::std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/goldens")
                .join(concat!($name, ".png")),
            &$actual,
            &$config,
        )
    };
}
