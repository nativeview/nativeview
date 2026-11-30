//! Out-of-tree golden failure artifact writer (`[INV:golden-artifacts-out-of-tree]`).

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::config::{GoldenDiffConfig, GoldenDiffError, GoldenDiffReport};
use crate::diff::diff_rgba;
use crate::image::{RgbaImage, RgbaView};
use crate::png_codec::encode_png;

/// Paths written on a failed golden comparison (`<suite>_<case>.{expected,actual,diff}.png`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoldenFailureArtifacts {
    pub expected_png: PathBuf,
    pub actual_png: PathBuf,
    pub diff_png: Option<PathBuf>,
}

/// Validated out-of-tree directory for golden failure artifacts (`[INV:golden-artifacts-out-of-tree]`).
///
/// Rejects any path inside the workspace repository root EXCEPT `<workspace_root>/target/` so test
/// failures can never pollute tracked source trees (`packages/`, `hosts/`, `examples/`, `docs/`,
/// `scripts/`, or repo root).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoldenArtifactDir {
    root: PathBuf,
}

impl GoldenArtifactDir {
    /// Resolves the artifact directory in precedence order:
    /// 1. `$NVE_GOLDEN_DIFF_DIR` (runtime, when set and non-empty)
    /// 2. `<target_tmpdir>/nve-golden-diffs`: the calling integration test's `CARGO_TARGET_TMPDIR`,
    ///    which Cargo sets only at **compile** time, so [`crate::assert_golden!`] passes
    ///    `option_env!("CARGO_TARGET_TMPDIR")` of the calling crate (`None` for unit tests)
    /// 3. `std::env::temp_dir().join("nve-golden-diffs")`
    pub fn resolve(target_tmpdir: Option<&str>) -> Result<Self, GoldenDiffError> {
        if let Some(dir) = std::env::var_os("NVE_GOLDEN_DIFF_DIR")
            && !dir.is_empty()
        {
            return Self::new(PathBuf::from(dir));
        }
        match target_tmpdir.filter(|d| !d.is_empty()) {
            Some(dir) => Self::new(Path::new(dir).join("nve-golden-diffs")),
            None => Self::new(std::env::temp_dir().join("nve-golden-diffs")),
        }
    }

    /// Validates that `path` resolves outside tracked workspace source trees (allowing temp dirs
    /// and `<workspace_root>/target/...` only).
    pub fn new(path: impl Into<PathBuf>) -> Result<Self, GoldenDiffError> {
        let raw = path.into();
        if raw.as_os_str().is_empty() {
            return Err(GoldenDiffError::InvalidArtifactPath {
                path: raw,
                reason: "artifact directory path must not be empty",
            });
        }
        let abs = if raw.is_absolute() {
            raw.clone()
        } else {
            std::env::current_dir()
                .map_err(|e| GoldenDiffError::Io(format!("read current_dir failed: {e}")))?
                .join(&raw)
        };
        let normalized = canonicalize_or_normalize(&abs);

        let mut workspace_roots = Vec::new();
        if let Some(ws) = find_workspace_root(&normalized) {
            workspace_roots.push(ws);
        }
        if let Ok(cwd) = std::env::current_dir()
            && let Some(ws) = find_workspace_root(&cwd)
            && !workspace_roots.contains(&ws)
        {
            workspace_roots.push(ws);
        }
        if let Some(manifest_dir) = option_env!("CARGO_MANIFEST_DIR")
            && let Some(ws) = find_workspace_root(Path::new(manifest_dir))
            && !workspace_roots.contains(&ws)
        {
            workspace_roots.push(ws);
        }

        for ws_root in workspace_roots {
            if normalized.starts_with(&ws_root) {
                let allowed_target = ws_root.join("target");
                if !normalized.starts_with(&allowed_target) {
                    return Err(GoldenDiffError::InvalidArtifactPath {
                        path: raw,
                        reason: "golden artifacts must live outside tracked workspace trees (only temp dirs or <workspace>/target/ are allowed)",
                    });
                }
            }
        }

        Ok(Self { root: normalized })
    }

    #[inline]
    pub fn path(&self) -> &Path {
        &self.root
    }

    /// Writes `<suite>_<case>.{expected,actual,diff}.png` into this directory.
    pub fn write_failure_artifacts(
        &self,
        suite: &str,
        case: &str,
        expected: RgbaView<'_>,
        actual: RgbaView<'_>,
        diff: Option<RgbaView<'_>>,
    ) -> Result<GoldenFailureArtifacts, GoldenDiffError> {
        fs::create_dir_all(&self.root).map_err(|e| {
            GoldenDiffError::Io(format!("create_dir_all {}: {e}", self.root.display()))
        })?;
        let prefix = format!("{}_{}", sanitize_slug(suite), sanitize_slug(case));
        let write = |kind: &str, image: RgbaView<'_>| {
            let path = self.root.join(format!("{prefix}.{kind}.png"));
            fs::write(&path, encode_png(image)?)
                .map_err(|e| GoldenDiffError::Io(format!("write {}: {e}", path.display())))?;
            Ok::<_, GoldenDiffError>(path)
        };
        Ok(GoldenFailureArtifacts {
            expected_png: write("expected", expected)?,
            actual_png: write("actual", actual)?,
            diff_png: diff.map(|d| write("diff", d)).transpose()?,
        })
    }
}

/// Compares `expected` against `actual` under `config` without panicking; when `!report.passed`
/// and `artifacts` is `Some`, paints a diff image and writes failure PNGs to `artifacts`.
pub fn compare_golden(
    suite: &str,
    case: &str,
    expected: RgbaView<'_>,
    actual: RgbaView<'_>,
    config: &GoldenDiffConfig,
    artifacts: Option<&GoldenArtifactDir>,
) -> Result<(GoldenDiffReport, Option<GoldenFailureArtifacts>), GoldenDiffError> {
    let report = diff_rgba(expected, actual, config, None)?;
    if report.passed {
        return Ok((report, None));
    }
    let written = if let Some(dir) = artifacts {
        let mut diff = RgbaImage::new(expected.width(), expected.height(), [0; 4]);
        diff_rgba(expected, actual, config, Some(&mut diff))?;
        Some(dir.write_failure_artifacts(suite, case, expected, actual, Some(diff.view()))?)
    } else {
        None
    };
    Ok((report, written))
}

fn sanitize_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().max(1));
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push_str("unnamed");
    }
    out
}

fn canonicalize_or_normalize(path: &Path) -> PathBuf {
    let lex = lexical_normalize(path);
    if let Ok(canon) = fs::canonicalize(&lex) {
        return canon;
    }
    // Walk up until we find an existing ancestor, canonicalize it, then re-append tail.
    let mut tail = Vec::new();
    let mut cur = lex.as_path();
    while !cur.exists() {
        let Some(name) = cur.file_name() else {
            return lex;
        };
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            return lex;
        };
        cur = parent;
    }
    let mut base = fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
    for seg in tail.into_iter().rev() {
        base.push(seg);
    }
    base
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp);
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    let mut cur = if start.is_file() {
        start.parent()?
    } else {
        start
    };
    loop {
        let manifest = cur.join("Cargo.toml");
        if manifest.is_file()
            && let Ok(text) = fs::read_to_string(&manifest)
            && text.contains("[workspace]")
        {
            return Some(fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf()));
        }
        cur = cur.parent()?;
    }
}
