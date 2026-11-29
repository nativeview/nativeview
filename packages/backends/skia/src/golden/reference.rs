//! Checked-in golden reference PNGs: compare a render against `tests/goldens/<name>.png`, or bless
//! (re)write the reference with `NVE_UPDATE_GOLDENS=1`.

use std::fs;
use std::path::Path;

use crate::raster::PixelBuffer;

use super::artifacts::{
    GoldenArtifactDir, GoldenFailureArtifacts, compare_golden, decode_png_to_pixel_buffer,
    encode_pixel_buffer_rgba_png,
};
use super::diff::{GoldenDiffConfig, GoldenDiffError, GoldenDiffReport};

/// Environment variable that switches [`assert_golden_file`] into bless mode when set to `1`.
pub const UPDATE_GOLDENS_ENV: &str = "NVE_UPDATE_GOLDENS";

/// Whether [`check_golden_file`] compares against the reference or (re)writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoldenFileMode {
    Compare,
    Bless,
}

impl GoldenFileMode {
    /// [`Self::Bless`] when `NVE_UPDATE_GOLDENS=1`, otherwise [`Self::Compare`].
    pub fn from_env() -> Self {
        if std::env::var_os(UPDATE_GOLDENS_ENV).is_some_and(|v| v == "1") {
            Self::Bless
        } else {
            Self::Compare
        }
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
    if mode == GoldenFileMode::Bless {
        if let Some(dir) = reference.parent() {
            fs::create_dir_all(dir).map_err(|e| io_err("create dir for", e))?;
        }
        fs::write(reference, encode_pixel_buffer_rgba_png(actual)?)
            .map_err(|e| io_err("write", e))?;
        return Ok(GoldenFileOutcome::Blessed);
    }
    let bytes = match fs::read(reference) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(GoldenDiffError::MissingReference(reference.to_path_buf()));
        }
        Err(e) => return Err(io_err("read", e)),
    };
    let expected = decode_png_to_pixel_buffer(&bytes)?;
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
    let outcome = GoldenArtifactDir::resolve().and_then(|dir| {
        check_golden_file(reference, actual, config, GoldenFileMode::from_env(), &dir)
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
