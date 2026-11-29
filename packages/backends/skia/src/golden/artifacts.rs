//! Out-of-tree golden failure artifact writer (`[INV:golden-artifacts-out-of-tree]`) and RGBA PNG
//! helpers over [`crate::image_cache::{decode_png, encode_rgba_png}`].

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::image_cache::{decode_png, encode_rgba_png};
use crate::raster::PixelBuffer;

use super::diff::{GoldenDiffConfig, GoldenDiffError, GoldenDiffReport, diff_pixel_buffers};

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
    /// Resolves the default artifact directory in precedence order:
    /// 1. `$NVE_GOLDEN_DIFF_DIR` (when set and non-empty)
    /// 2. `$CARGO_TARGET_TMPDIR` (when set and non-empty)
    /// 3. `std::env::temp_dir().join("nve-golden-diffs")`
    pub fn resolve() -> Result<Self, GoldenDiffError> {
        if let Some(dir) = std::env::var_os("NVE_GOLDEN_DIFF_DIR")
            && !dir.is_empty()
        {
            return Self::new(PathBuf::from(dir));
        }
        if let Some(dir) = std::env::var_os("CARGO_TARGET_TMPDIR")
            && !dir.is_empty()
        {
            return Self::new(PathBuf::from(dir).join("nve-golden-diffs"));
        }
        Self::new(std::env::temp_dir().join("nve-golden-diffs"))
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
        expected: &PixelBuffer,
        actual: &PixelBuffer,
        diff: Option<&PixelBuffer>,
    ) -> Result<GoldenFailureArtifacts, GoldenDiffError> {
        fs::create_dir_all(&self.root).map_err(|e| {
            GoldenDiffError::Io(format!("create_dir_all {}: {e}", self.root.display()))
        })?;
        let prefix = format!("{}_{}", sanitize_slug(suite), sanitize_slug(case));
        let expected_png = self.root.join(format!("{prefix}.expected.png"));
        let actual_png = self.root.join(format!("{prefix}.actual.png"));

        let exp_bytes = encode_pixel_buffer_rgba_png(expected)?;
        let act_bytes = encode_pixel_buffer_rgba_png(actual)?;
        fs::write(&expected_png, exp_bytes)
            .map_err(|e| GoldenDiffError::Io(format!("write {}: {e}", expected_png.display())))?;
        fs::write(&actual_png, act_bytes)
            .map_err(|e| GoldenDiffError::Io(format!("write {}: {e}", actual_png.display())))?;

        let diff_png = if let Some(diff_buf) = diff {
            let p = self.root.join(format!("{prefix}.diff.png"));
            let diff_bytes = encode_pixel_buffer_rgba_png(diff_buf)?;
            fs::write(&p, diff_bytes)
                .map_err(|e| GoldenDiffError::Io(format!("write {}: {e}", p.display())))?;
            Some(p)
        } else {
            None
        };

        Ok(GoldenFailureArtifacts {
            expected_png,
            actual_png,
            diff_png,
        })
    }
}

/// Encodes a [`PixelBuffer`] as a straight-alpha RFC 2083 RGBA PNG, treating `has_alpha == false`
/// buffers as opaque (`alpha = 255`) without indexing an empty alpha slice.
pub fn encode_pixel_buffer_rgba_png(buf: &PixelBuffer) -> Result<Vec<u8>, GoldenDiffError> {
    let mut rgba = Vec::with_capacity(
        (buf.width() as usize)
            .saturating_mul(buf.height() as usize)
            .saturating_mul(4),
    );
    let alpha = buf.alpha();
    for (idx, &px) in buf.pixels().iter().enumerate() {
        let (r, g, b) = PixelBuffer::unpack_rgb(px);
        let a = alpha.map_or(255, |al| al[idx]);
        rgba.extend_from_slice(&[r, g, b, a]);
    }
    encode_rgba_png(buf.width(), buf.height(), &rgba)
        .map_err(|e| GoldenDiffError::PngEncode(e.to_string()))
}

/// Decodes RFC 2083 PNG bytes into an alpha-tracking (`has_alpha() == true`) [`PixelBuffer`].
pub fn decode_png_to_pixel_buffer(bytes: &[u8]) -> Result<PixelBuffer, GoldenDiffError> {
    let decoded = decode_png(bytes).map_err(|e| GoldenDiffError::PngDecode(e.to_string()))?;
    PixelBuffer::from_rgba8(decoded.width(), decoded.height(), decoded.rgba())
        .ok_or_else(|| GoldenDiffError::PngDecode("decoded RGBA length mismatch".to_string()))
}

/// Compares `expected` against `actual` under `config` without panicking; when `!report.passed`
/// and `artifacts` is `Some`, paints a diff buffer and writes failure PNGs to `artifacts`.
pub fn compare_golden(
    suite: &str,
    case: &str,
    expected: &PixelBuffer,
    actual: &PixelBuffer,
    config: &GoldenDiffConfig,
    artifacts: Option<&GoldenArtifactDir>,
) -> Result<(GoldenDiffReport, Option<GoldenFailureArtifacts>), GoldenDiffError> {
    let report = diff_pixel_buffers(expected, actual, config, None)?;
    if report.passed {
        return Ok((report, None));
    }
    let written = if let Some(dir) = artifacts {
        let mut diff_buf = PixelBuffer::new_transparent_rgba(expected.width(), expected.height());
        let _ = diff_pixel_buffers(expected, actual, config, Some(&mut diff_buf))?;
        Some(dir.write_failure_artifacts(suite, case, expected, actual, Some(&diff_buf))?)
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
