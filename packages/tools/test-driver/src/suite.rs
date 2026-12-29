//! Shared test configuration (`Viewport`, `Polarity`, env inheritance) and structured suite
//! summary types used by `nativeview-test-driver` and `nv test`.

use std::ffi::OsString;
use std::fmt;

use nativeview_engine::Viewport;
use serde::{Deserialize, Serialize};

/// Environment variable forwarding `--viewport <WxH[@scale]>` into app test processes.
pub const ENV_VIEWPORT: &str = "NV_TEST_VIEWPORT";
/// Environment variable forwarding `--polarity <light|dark>` into app test processes.
pub const ENV_POLARITY: &str = "NV_TEST_POLARITY";
/// Environment variable forwarding text scale multiplier (e.g. `1.0`, `2.0`).
pub const ENV_TEXT_SCALE: &str = "NV_TEST_TEXT_SCALE";
/// Environment variable forwarding `--timeout <secs>` into app test processes.
pub const ENV_TIMEOUT_SECS: &str = "NV_TEST_TIMEOUT_SECS";

const MIN_VIEWPORT_DIM: f32 = 1.0;
const MAX_VIEWPORT_DIM: f32 = 16_384.0;
const MIN_SCALE_FACTOR: f32 = 0.25;
const MAX_SCALE_FACTOR: f32 = 8.0;

/// Color scheme polarity for headless and live test runs.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Polarity {
    /// Light appearance.
    #[default]
    Light,
    /// Dark appearance.
    Dark,
}

impl Polarity {
    /// Parses `"light"` or `"dark"` (case-insensitive, trimmed).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("light") {
            Ok(Self::Light)
        } else if trimmed.eq_ignore_ascii_case("dark") {
            Ok(Self::Dark)
        } else {
            Err(format!(
                "invalid polarity '{trimmed}': expected 'light' or 'dark'"
            ))
        }
    }

    /// Canonical lowercase name (`"light"` or `"dark"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// Returns `true` for [`Polarity::Dark`].
    #[must_use]
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }
}

impl fmt::Display for Polarity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Parses `<width>x<height>` or `<width>x<height>@<scale>` into a validated [`Viewport`].
pub fn parse_viewport(raw: &str) -> Result<Viewport, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("viewport cannot be empty (expected <width>x<height>, e.g. 800x600)".to_owned());
    }
    let (dims, scale_raw) = match trimmed.split_once('@') {
        Some((d, s)) => (d.trim(), Some(s.trim())),
        None => (trimmed, None),
    };
    let (w_str, h_str) = dims
        .split_once('x')
        .or_else(|| dims.split_once('X'))
        .ok_or_else(|| {
            format!("invalid viewport '{raw}': expected <width>x<height> (e.g. 800x600 or 390x844@2)")
        })?;
    let width = w_str
        .trim()
        .parse::<f32>()
        .map_err(|_| format!("invalid viewport width '{w_str}' in '{raw}'"))?;
    let height = h_str
        .trim()
        .parse::<f32>()
        .map_err(|_| format!("invalid viewport height '{h_str}' in '{raw}'"))?;
    if !width.is_finite() || !(MIN_VIEWPORT_DIM..=MAX_VIEWPORT_DIM).contains(&width) {
        return Err(format!(
            "viewport width {width} out of range ({MIN_VIEWPORT_DIM}..={MAX_VIEWPORT_DIM}) in '{raw}'"
        ));
    }
    if !height.is_finite() || !(MIN_VIEWPORT_DIM..=MAX_VIEWPORT_DIM).contains(&height) {
        return Err(format!(
            "viewport height {height} out of range ({MIN_VIEWPORT_DIM}..={MAX_VIEWPORT_DIM}) in '{raw}'"
        ));
    }
    let scale_factor = match scale_raw {
        None => 1.0,
        Some(s) => {
            let parsed = s
                .parse::<f32>()
                .map_err(|_| format!("invalid viewport scale '{s}' in '{raw}'"))?;
            if !parsed.is_finite() || !(MIN_SCALE_FACTOR..=MAX_SCALE_FACTOR).contains(&parsed) {
                return Err(format!(
                    "viewport scale {parsed} out of range ({MIN_SCALE_FACTOR}..={MAX_SCALE_FACTOR}) in '{raw}'"
                ));
            }
            parsed
        }
    };
    Ok(Viewport {
        width,
        height,
        scale_factor,
    })
}

/// Formats a [`Viewport`] as `<width>x<height>` (or `<width>x<height>@<scale>` when scale != 1).
#[must_use]
pub fn format_viewport(vp: Viewport) -> String {
    let fmt_num = |v: f32| {
        if (v - v.round()).abs() < 1e-4 {
            format!("{}", v.round() as i64)
        } else {
            format!("{v}")
        }
    };
    if (vp.scale_factor - 1.0).abs() < 1e-4 {
        format!("{}x{}", fmt_num(vp.width), fmt_num(vp.height))
    } else {
        format!(
            "{}x{}@{}",
            fmt_num(vp.width),
            fmt_num(vp.height),
            fmt_num(vp.scale_factor)
        )
    }
}

/// Mounting configuration for [`crate::TestDriver`] sessions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriverConfig {
    /// Logical surface viewport.
    pub viewport: Viewport,
    /// Light or dark color scheme polarity.
    pub polarity: Polarity,
    /// Dynamic text scale multiplier (`1.0` = 100%).
    pub text_scale: f32,
}

impl Default for DriverConfig {
    fn default() -> Self {
        Self {
            viewport: Viewport {
                width: 800.0,
                height: 600.0,
                scale_factor: 1.0,
            },
            polarity: Polarity::Light,
            text_scale: 1.0,
        }
    }
}

impl DriverConfig {
    /// Reads `NV_TEST_VIEWPORT`, `NV_TEST_POLARITY`, and `NV_TEST_TEXT_SCALE` from the process
    /// environment, returning an error on non-UTF-8 or malformed values and falling back to
    /// [`DriverConfig::default`] for unset variables.
    pub fn from_env() -> Result<Self, String> {
        Self::from_os_lookup(|key| std::env::var_os(key))
    }

    /// Pure configuration loader accepting an arbitrary OS-string lookup closure (rejecting
    /// non-UTF-8 environment values instead of silently falling back to defaults).
    pub fn from_os_lookup<F>(lookup: F) -> Result<Self, String>
    where
        F: Fn(&str) -> Option<OsString>,
    {
        let read_utf8 = |key: &str| -> Result<Option<String>, String> {
            match lookup(key) {
                None => Ok(None),
                Some(raw) => raw
                    .into_string()
                    .map(Some)
                    .map_err(|_| format!("{key} is not valid UTF-8")),
            }
        };
        let viewport = read_utf8(ENV_VIEWPORT)?;
        let polarity = read_utf8(ENV_POLARITY)?;
        let text_scale = read_utf8(ENV_TEXT_SCALE)?;
        Self::from_lookup(|key| match key {
            ENV_VIEWPORT => viewport.clone(),
            ENV_POLARITY => polarity.clone(),
            ENV_TEXT_SCALE => text_scale.clone(),
            _ => None,
        })
    }

    /// Pure configuration loader accepting an arbitrary UTF-8 key lookup closure.
    pub fn from_lookup<F>(lookup: F) -> Result<Self, String>
    where
        F: Fn(&str) -> Option<String>,
    {
        let mut cfg = Self::default();
        if let Some(raw) = lookup(ENV_VIEWPORT)
            && !raw.trim().is_empty()
        {
            cfg.viewport = parse_viewport(&raw)?;
        }
        if let Some(raw) = lookup(ENV_POLARITY)
            && !raw.trim().is_empty()
        {
            cfg.polarity = Polarity::parse(&raw)?;
        }
        if let Some(raw) = lookup(ENV_TEXT_SCALE)
            && !raw.trim().is_empty()
        {
            let scale = raw
                .trim()
                .parse::<f32>()
                .map_err(|_| format!("invalid {ENV_TEXT_SCALE}='{raw}'"))?;
            if !scale.is_finite() || !(0.5..=4.0).contains(&scale) {
                return Err(format!(
                    "{ENV_TEXT_SCALE} {scale} out of range (0.5..=4.0)"
                ));
            }
            cfg.text_scale = scale;
        }
        Ok(cfg)
    }
}

/// Outcome status of one test case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TestStatus {
    /// Test case passed.
    Passed,
    /// Test case failed or timed out.
    Failed,
    /// Test case was skipped / ignored.
    Skipped,
}

/// Structured outcome of a single test case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestCaseOutcome {
    /// Qualified test name.
    pub name: String,
    /// Execution status.
    pub status: TestStatus,
    /// Wall-clock duration in milliseconds.
    pub duration_ms: u64,
    /// Optional failure or skip message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Machine-readable summary emitted by `nv test --json` and `nativeview-test-driver` sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuiteSummary {
    /// Driver execution mode (`"cargo"`, `"headless"`, `"socket"`, or `"live"`).
    pub mode: String,
    /// Formatted viewport specification (e.g. `"800x600"`, `"390x844@2"`, or `"live"`).
    pub viewport: String,
    /// Polarity applied for the run (`None` when observing an external live host whose appearance
    /// is owned by the host rather than set by `nv test`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polarity: Option<Polarity>,
    /// Total number of recorded test cases.
    pub total: usize,
    /// Number of passing test cases.
    pub passed: usize,
    /// Number of failing test cases.
    pub failed: usize,
    /// Number of skipped/ignored test cases.
    pub skipped: usize,
    /// Total suite wall-clock duration in milliseconds.
    pub duration_ms: u64,
    /// Individual test case outcomes.
    pub tests: Vec<TestCaseOutcome>,
}

impl SuiteSummary {
    /// Aggregates `tests` into a consistent [`SuiteSummary`] for runs with an applied viewport
    /// and polarity.
    #[must_use]
    pub fn from_outcomes(
        mode: impl Into<String>,
        viewport: Viewport,
        polarity: Polarity,
        duration_ms: u64,
        tests: Vec<TestCaseOutcome>,
    ) -> Self {
        Self::from_raw_metadata(
            mode,
            format_viewport(viewport),
            Some(polarity),
            duration_ms,
            tests,
        )
    }

    /// Aggregates `tests` with explicit viewport label and optional polarity (used by live
    /// DevTools sessions that report observed host viewport without overriding host polarity).
    #[must_use]
    pub fn from_raw_metadata(
        mode: impl Into<String>,
        viewport: impl Into<String>,
        polarity: Option<Polarity>,
        duration_ms: u64,
        tests: Vec<TestCaseOutcome>,
    ) -> Self {
        let mut passed = 0usize;
        let mut failed = 0usize;
        let mut skipped = 0usize;
        for outcome in &tests {
            match outcome.status {
                TestStatus::Passed => passed += 1,
                TestStatus::Failed => failed += 1,
                TestStatus::Skipped => skipped += 1,
            }
        }
        Self {
            mode: mode.into(),
            viewport: viewport.into(),
            polarity,
            total: tests.len(),
            passed,
            failed,
            skipped,
            duration_ms,
            tests,
        }
    }

    /// Returns `true` when zero test cases failed.
    #[must_use]
    pub const fn all_passed(&self) -> bool {
        self.failed == 0
    }
}

/// Returns `true` when `name` matches an optional substring filter (matching libtest semantics).
#[must_use]
pub fn matches_filter(name: &str, filter: Option<&str>) -> bool {
    match filter.map(str::trim).filter(|s| !s.is_empty()) {
        None => true,
        Some(pattern) => name.contains(pattern),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_and_polarity_parsers_validate_bounds() {
        let vp = parse_viewport("390x844@2").expect("valid viewport");
        assert_eq!(vp.width, 390.0);
        assert_eq!(vp.height, 844.0);
        assert_eq!(vp.scale_factor, 2.0);
        assert_eq!(format_viewport(vp), "390x844@2");
        assert_eq!(format_viewport(parse_viewport("1280X720").unwrap()), "1280x720");

        for bad in [
            "",
            "800",
            "0x600",
            "-10x600",
            "800x0",
            "abcx600",
            "800x600@0",
            "800x600@9",
            "20000x600",
            "NaNx600",
            "infx600",
        ] {
            assert!(parse_viewport(bad).is_err(), "should reject '{bad}'");
        }

        assert_eq!(Polarity::parse("LIGHT").unwrap(), Polarity::Light);
        assert_eq!(Polarity::parse(" dark ").unwrap(), Polarity::Dark);
        assert!(Polarity::parse("sepia").is_err());
    }

    #[test]
    fn driver_config_from_lookup_reads_env_and_rejects_bad_values() {
        let cfg = DriverConfig::from_lookup(|k| match k {
            ENV_VIEWPORT => Some("412x915@3".into()),
            ENV_POLARITY => Some("dark".into()),
            ENV_TEXT_SCALE => Some("1.5".into()),
            _ => None,
        })
        .expect("valid config");
        assert_eq!(cfg.viewport.width, 412.0);
        assert_eq!(cfg.viewport.height, 915.0);
        assert_eq!(cfg.viewport.scale_factor, 3.0);
        assert_eq!(cfg.polarity, Polarity::Dark);
        assert_eq!(cfg.text_scale, 1.5);

        assert!(
            DriverConfig::from_lookup(|k| (k == ENV_TEXT_SCALE).then(|| "9.0".into())).is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn driver_config_from_os_lookup_rejects_non_utf8_env_values() {
        use std::os::unix::ffi::OsStringExt;

        let bad = DriverConfig::from_os_lookup(|k| {
            (k == ENV_VIEWPORT).then(|| OsString::from_vec(vec![0xff, 0xfe]))
        });
        let err = bad.expect_err("non-UTF-8 env var must fail instead of falling back");
        assert!(err.contains(ENV_VIEWPORT) && err.contains("UTF-8"), "{err}");
    }
}
