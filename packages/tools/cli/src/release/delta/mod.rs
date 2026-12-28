//! `nv release delta` — `.nvdelta` (`NVDELTA1`) zstd binary delta generation, batch directory
//! matching, optional Ed25519 signing, and bit-for-bit verification.

mod batch;
mod codec;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use nativeview_hash::hex_lower;
use serde::{Deserialize, Serialize};

use crate::net::EnvLookup;

use super::crypto::{parse_ed25519_public_key_input, sha256_bytes_hex, sign_ed25519_base64};
use super::sign::{
    resolve_private_key_der, sig_path_for, verify_artifact_sig_file, PrivateKeySource,
};

pub use batch::normalize_versionless_stem;
pub use codec::{
    apply_nvdelta, apply_nvdelta_file, compute_delta_window_log, create_nvdelta,
    create_nvdelta_file, parse_nvdelta_header, validate_delta_target_len, NvDeltaHeader,
    DEFAULT_DELTA_ZSTD_LEVEL, MAX_DELTA_TARGET_BYTES, NVDELTA_HEADER_LEN, NVDELTA_MAGIC,
    NVDELTA_VERSION,
};

/// Canonical batch delta inventory sidecar emitted into `--out-dir`.
pub const DELTA_INDEX_FILENAME: &str = "delta-index.json";

/// Operating mode for [`run_delta`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeltaMode {
    /// Generate a single `.nvdelta` patch from one old file to one new file.
    Single {
        /// Base (previous version) artifact path.
        from: PathBuf,
        /// Target (new version) artifact path.
        to: PathBuf,
        /// Destination `.nvdelta` output path.
        out: PathBuf,
        /// Optional source version string recorded in reports.
        from_version: Option<String>,
    },
    /// Batch-generate `.nvdelta` patches across two artifact directories matched by target/arch/format.
    Batch {
        /// Directory holding previous-version artifacts (optionally containing `package-artifacts.json`).
        from_dir: PathBuf,
        /// Directory holding new-version artifacts (optionally containing `package-artifacts.json`).
        to_dir: PathBuf,
        /// Output directory where `.nvdelta` patches, optional `.sig` files, and `delta-index.json` are written.
        out_dir: PathBuf,
        /// Optional source version string (inferred from `package-artifacts.json` or filenames if omitted).
        from_version: Option<String>,
        /// Optional target version string (inferred from `package-artifacts.json` or filenames if omitted).
        to_version: Option<String>,
    },
    /// Verify an existing `.nvdelta` patch against `from` (and optionally `expected_to` and `.sig`).
    Verify {
        /// Base (previous version) artifact path.
        from: PathBuf,
        /// Existing `.nvdelta` patch path.
        delta: PathBuf,
        /// Optional expected target artifact path for bit-for-bit equality verification.
        expected_to: Option<PathBuf>,
        /// Optional Ed25519 public key (raw base64 or `.pub` path) to verify `<delta>.sig`.
        public_key: Option<String>,
    },
}

/// Options for [`run_delta`].
#[derive(Debug, Clone)]
pub struct DeltaOptions {
    /// Selected delta mode (`Single`, `Batch`, or `Verify`).
    pub mode: DeltaMode,
    /// Zstd compression level (defaults to [`DEFAULT_DELTA_ZSTD_LEVEL`] = `9`).
    pub level: i32,
    /// Optional Ed25519 private key to sign generated `.nvdelta` patches (`<patch>.sig`).
    pub private_key: Option<PrivateKeySource>,
    /// Re-apply every generated patch against its base in memory and verify bit-for-bit equality.
    pub verify: bool,
    /// Preview generation and stats without writing any output files.
    pub dry_run: bool,
}

impl DeltaOptions {
    /// Creates options for single-pair delta generation.
    #[must_use]
    pub fn single(from: impl Into<PathBuf>, to: impl Into<PathBuf>, out: impl Into<PathBuf>) -> Self {
        Self {
            mode: DeltaMode::Single {
                from: from.into(),
                to: to.into(),
                out: out.into(),
                from_version: None,
            },
            level: DEFAULT_DELTA_ZSTD_LEVEL,
            private_key: None,
            verify: false,
            dry_run: false,
        }
    }

    /// Creates options for batch directory delta generation.
    #[must_use]
    pub fn batch(
        from_dir: impl Into<PathBuf>,
        to_dir: impl Into<PathBuf>,
        out_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            mode: DeltaMode::Batch {
                from_dir: from_dir.into(),
                to_dir: to_dir.into(),
                out_dir: out_dir.into(),
                from_version: None,
                to_version: None,
            },
            level: DEFAULT_DELTA_ZSTD_LEVEL,
            private_key: None,
            verify: false,
            dry_run: false,
        }
    }
}

/// Metadata sidecar entry written to `delta-index.json` in batch output directories so
/// `nv release manifest --delta-dir` maps patches to targets without filename guessing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeltaIndexEntry {
    /// Source version patched from (e.g. `"1.0.0"`).
    pub from_version: String,
    /// Delta filename inside the delta directory.
    pub filename: String,
    /// SHA-256 hex digest of the `.nvdelta` patch file itself.
    pub sha256: String,
    /// Exact byte size of the `.nvdelta` patch file.
    pub size_bytes: u64,
    /// SHA-256 hex digest of the base artifact.
    pub base_sha256: String,
    /// SHA-256 hex digest of the reconstructed target artifact.
    pub target_sha256: String,
    /// Target artifact filename.
    pub target_filename: String,
    /// Optional canonical `<os>-<arch>` platform key when known from `package-artifacts.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_platform: Option<String>,
}

/// Top-level `delta-index.json` schema emitted by batch delta generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeltaIndex {
    /// Index schema version (`1`).
    pub schema_version: u32,
    /// Generated delta entries.
    pub deltas: Vec<DeltaIndexEntry>,
}

/// Per-patch report returned inside [`DeltaSummary`].
#[derive(Debug, Clone, PartialEq)]
pub struct DeltaArtifactReport {
    /// Source (old) artifact path.
    pub from_path: PathBuf,
    /// Target (new) artifact path (when known).
    pub to_path: Option<PathBuf>,
    /// Output or verified `.nvdelta` path.
    pub delta_path: PathBuf,
    /// Detached `.nvdelta.sig` path when signed.
    pub sig_path: Option<PathBuf>,
    /// Source artifact byte length.
    pub base_bytes: u64,
    /// Target artifact byte length (raw bytes).
    pub target_bytes: u64,
    /// Generated `.nvdelta` byte length.
    pub delta_bytes: u64,
    /// Percentage reduction vs. raw target size (`(1 - delta / target) * 100.0`).
    pub savings_percent: f64,
    /// Wall-clock elapsed time in milliseconds.
    pub elapsed_ms: u64,
    /// Zstd `window_log` recorded in the `NVDELTA1` header.
    pub window_log: u32,
    /// Lowercase SHA-256 hex digest of the `.nvdelta` bytes.
    pub delta_sha256: String,
    /// Lowercase SHA-256 hex digest of the base artifact.
    pub base_sha256: String,
    /// Lowercase SHA-256 hex digest of the target artifact.
    pub target_sha256: String,
    /// Whether bit-for-bit patch reconstruction was verified.
    pub verified: bool,
    /// Whether an Ed25519 `.sig` was written or verified.
    pub signed: bool,
}

/// Aggregate summary returned by [`run_delta`].
#[derive(Debug, Clone, PartialEq)]
pub struct DeltaSummary {
    /// Per-patch reports in deterministic order.
    pub patches: Vec<DeltaArtifactReport>,
    /// Total raw target bytes across all patches.
    pub total_target_bytes: u64,
    /// Total `.nvdelta` bytes across all patches.
    pub total_delta_bytes: u64,
    /// Aggregate savings percentage across all patches.
    pub total_savings_percent: f64,
    /// Total elapsed milliseconds across the run.
    pub elapsed_ms: u64,
    /// Path to `delta-index.json` when emitted in batch mode.
    pub index_path: Option<PathBuf>,
    /// Whether `dry_run` suppressed filesystem writes.
    pub dry_run: bool,
}

/// Executes `nv release delta` in single-pair, batch-directory, or verify mode.
pub fn run_delta(opts: &DeltaOptions, env: &dyn EnvLookup) -> Result<DeltaSummary, String> {
    let run_start = Instant::now();
    let key_der = match &opts.private_key {
        Some(src) => Some(resolve_private_key_der(src, env)?),
        None => None,
    };

    match &opts.mode {
        DeltaMode::Single { from, to, out, .. } => {
            let report = build_one_delta(
                from,
                to,
                out,
                opts.level,
                key_der.as_deref(),
                opts.verify,
                opts.dry_run,
            )?;
            let total_target_bytes = report.target_bytes;
            let total_delta_bytes = report.delta_bytes;
            Ok(DeltaSummary {
                total_savings_percent: compute_savings_percent(
                    total_target_bytes,
                    total_delta_bytes,
                ),
                patches: vec![report],
                total_target_bytes,
                total_delta_bytes,
                elapsed_ms: run_start.elapsed().as_millis() as u64,
                index_path: None,
                dry_run: opts.dry_run,
            })
        }
        DeltaMode::Batch { from_dir, to_dir, out_dir, from_version, to_version } => {
            let (inferred_from_ver, pairs) = batch::match_batch_directories(
                from_dir,
                to_dir,
                from_version.as_deref(),
                to_version.as_deref(),
            )?;
            let from_ver_label = from_version
                .clone()
                .or(inferred_from_ver)
                .unwrap_or_else(|| "prev".to_owned());

            let mut patches = Vec::with_capacity(pairs.len());
            let mut index_entries = Vec::with_capacity(pairs.len());
            let mut total_target_bytes = 0u64;
            let mut total_delta_bytes = 0u64;

            for pair in pairs {
                let delta_filename =
                    format!("{}.from-{from_ver_label}.nvdelta", pair.target_filename);
                let out_path = out_dir.join(&delta_filename);
                let report = build_one_delta(
                    &pair.from_path,
                    &pair.to_path,
                    &out_path,
                    opts.level,
                    key_der.as_deref(),
                    opts.verify,
                    opts.dry_run,
                )?;
                total_target_bytes = total_target_bytes.saturating_add(report.target_bytes);
                total_delta_bytes = total_delta_bytes.saturating_add(report.delta_bytes);
                index_entries.push(DeltaIndexEntry {
                    from_version: from_ver_label.clone(),
                    filename: delta_filename,
                    sha256: report.delta_sha256.clone(),
                    size_bytes: report.delta_bytes,
                    base_sha256: report.base_sha256.clone(),
                    target_sha256: report.target_sha256.clone(),
                    target_filename: pair.target_filename,
                    target_platform: pair.target_platform,
                });
                patches.push(report);
            }

            let index_path = out_dir.join(DELTA_INDEX_FILENAME);
            if !opts.dry_run {
                fs::create_dir_all(out_dir)
                    .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;
                let index = DeltaIndex { schema_version: 1, deltas: index_entries };
                let mut json = serde_json::to_string_pretty(&index)
                    .map_err(|e| format!("failed to serialize delta index: {e}"))?;
                json.push('\n');
                fs::write(&index_path, json.as_bytes())
                    .map_err(|e| format!("failed to write '{}': {e}", index_path.display()))?;
            }

            Ok(DeltaSummary {
                patches,
                total_target_bytes,
                total_delta_bytes,
                total_savings_percent: compute_savings_percent(
                    total_target_bytes,
                    total_delta_bytes,
                ),
                elapsed_ms: run_start.elapsed().as_millis() as u64,
                index_path: Some(index_path),
                dry_run: opts.dry_run,
            })
        }
        DeltaMode::Verify { from, delta, expected_to, public_key } => {
            let item_start = Instant::now();
            let base = fs::read(from)
                .map_err(|e| format!("failed to read base '{}': {e}", from.display()))?;
            let delta_bytes = fs::read(delta)
                .map_err(|e| format!("failed to read delta '{}': {e}", delta.display()))?;
            let header = parse_nvdelta_header(&delta_bytes)?;
            let reconstructed = apply_nvdelta(&base, &delta_bytes)?;

            if let Some(expected_path) = expected_to {
                let expected = fs::read(expected_path).map_err(|e| {
                    format!("failed to read expected target '{}': {e}", expected_path.display())
                })?;
                if reconstructed != expected {
                    return Err(format!(
                        "reconstructed delta output does not match '{}'",
                        expected_path.display()
                    ));
                }
            }

            let mut signed = false;
            let mut sig_path = None;
            if let Some(pubkey_raw) = public_key {
                let pubkey_b64 =
                    parse_ed25519_public_key_input(pubkey_raw).map_err(|e| e.to_string())?;
                let sp = sig_path_for(delta);
                verify_artifact_sig_file(&pubkey_b64, delta, &sp)?;
                signed = true;
                sig_path = Some(sp);
            }

            let delta_len = delta_bytes.len() as u64;
            let target_len = header.target_len.raw();
            let report = DeltaArtifactReport {
                from_path: from.clone(),
                to_path: expected_to.clone(),
                delta_path: delta.clone(),
                sig_path,
                base_bytes: header.base_len.raw(),
                target_bytes: target_len,
                delta_bytes: delta_len,
                savings_percent: compute_savings_percent(target_len, delta_len),
                elapsed_ms: item_start.elapsed().as_millis() as u64,
                window_log: header.window_log,
                delta_sha256: sha256_bytes_hex(&delta_bytes),
                base_sha256: hex_lower(&header.base_sha256),
                target_sha256: hex_lower(&header.target_sha256),
                verified: true,
                signed,
            };
            Ok(DeltaSummary {
                total_savings_percent: report.savings_percent,
                total_target_bytes: target_len,
                total_delta_bytes: delta_len,
                patches: vec![report],
                elapsed_ms: run_start.elapsed().as_millis() as u64,
                index_path: None,
                dry_run: opts.dry_run,
            })
        }
    }
}

fn build_one_delta(
    from: &Path,
    to: &Path,
    out: &Path,
    level: i32,
    private_key_der: Option<&[u8]>,
    verify: bool,
    dry_run: bool,
) -> Result<DeltaArtifactReport, String> {
    let start = Instant::now();
    let base = fs::read(from)
        .map_err(|e| format!("failed to read base '{}': {e}", from.display()))?;
    let target = fs::read(to)
        .map_err(|e| format!("failed to read target '{}': {e}", to.display()))?;
    let patch = create_nvdelta(&base, &target, level)?;
    let header = parse_nvdelta_header(&patch)?;

    if verify {
        let reconstructed = apply_nvdelta(&base, &patch)?;
        if reconstructed != target {
            return Err(format!(
                "delta verification failed for '{}' -> '{}': reconstructed bytes differ",
                from.display(),
                to.display()
            ));
        }
    }

    let sig_b64 = match private_key_der {
        Some(der) => Some(
            sign_ed25519_base64(der, &patch)
                .map_err(|e| format!("failed to sign delta '{}': {e}", out.display()))?,
        ),
        None => None,
    };
    let sig_path = sig_b64.as_ref().map(|_| sig_path_for(out));

    if !dry_run {
        if let Some(parent) = out.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        fs::write(out, &patch)
            .map_err(|e| format!("failed to write delta '{}': {e}", out.display()))?;
        if let (Some(sp), Some(sig)) = (&sig_path, &sig_b64) {
            fs::write(sp, format!("{sig}\n"))
                .map_err(|e| format!("failed to write delta signature '{}': {e}", sp.display()))?;
        }
    }

    let delta_bytes = patch.len() as u64;
    let target_bytes = target.len() as u64;
    Ok(DeltaArtifactReport {
        from_path: from.to_path_buf(),
        to_path: Some(to.to_path_buf()),
        delta_path: out.to_path_buf(),
        sig_path,
        base_bytes: base.len() as u64,
        target_bytes,
        delta_bytes,
        savings_percent: compute_savings_percent(target_bytes, delta_bytes),
        elapsed_ms: start.elapsed().as_millis() as u64,
        window_log: header.window_log,
        delta_sha256: sha256_bytes_hex(&patch),
        base_sha256: hex_lower(&header.base_sha256),
        target_sha256: hex_lower(&header.target_sha256),
        verified: verify,
        signed: sig_b64.is_some(),
    })
}

fn compute_savings_percent(target_bytes: u64, delta_bytes: u64) -> f64 {
    if target_bytes == 0 {
        return 0.0;
    }
    (1.0 - (delta_bytes as f64 / target_bytes as f64)) * 100.0
}
