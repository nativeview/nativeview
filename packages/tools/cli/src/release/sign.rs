//! `nv release sign` — deterministic `SHA256SUMS.txt` generation, Ed25519 `.sig` artifact
//! signing, and `--verify <PUBKEY>` verification.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use nativeview_hash::is_sha256_hex;

use crate::net::{EnvLookup, SecretValue};

use super::crypto::{
    decode_ed25519_private_key_text, parse_ed25519_public_key_input, sha256_file_hex,
    sign_ed25519_base64, verify_ed25519,
};

/// Canonical checksum inventory filename emitted by `nv release sign`.
pub const SHA256SUMS_FILENAME: &str = "SHA256SUMS.txt";

/// Source for an Ed25519 private signing key (never printed in logs or errors).
#[derive(Clone)]
pub enum PrivateKeySource {
    /// Already-resolved secret material (PEM text or base64-encoded PKCS#8 PEM/DER).
    Secret(SecretValue),
    /// Path to a PKCS#8 PEM or DER key file on disk.
    File(PathBuf),
    /// Environment variable name holding PKCS#8 PEM text or base64-encoded DER/PEM.
    EnvVar(String),
}

impl std::fmt::Debug for PrivateKeySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Secret(s) => write!(f, "PrivateKeySource::Secret({s:?})"),
            Self::File(p) => write!(f, "PrivateKeySource::File({})", p.display()),
            Self::EnvVar(v) => write!(f, "PrivateKeySource::EnvVar({v})"),
        }
    }
}

/// Resolves a [`PrivateKeySource`] into validated PKCS#8 DER bytes wrapped in a redacted buffer.
pub fn resolve_private_key_der(
    source: &PrivateKeySource,
    env: &dyn EnvLookup,
) -> Result<Vec<u8>, String> {
    match source {
        PrivateKeySource::Secret(secret) => {
            decode_ed25519_private_key_text(secret.expose_secret()).map_err(|e| {
                format!("invalid Ed25519 private key from {}: {e}", secret.redacted_placeholder())
            })
        }
        PrivateKeySource::File(path) => {
            let bytes = fs::read(path)
                .map_err(|e| format!("failed to read private key '{}': {e}", path.display()))?;
            if let Ok(text) = std::str::from_utf8(&bytes) {
                decode_ed25519_private_key_text(text)
                    .map_err(|e| format!("invalid Ed25519 private key '{}': {e}", path.display()))
            } else {
                // Validate raw binary PKCS#8 DER.
                super::crypto::derive_ed25519_public_key(&bytes)
                    .map_err(|e| format!("invalid Ed25519 private key '{}': {e}", path.display()))?;
                Ok(bytes)
            }
        }
        PrivateKeySource::EnvVar(var_name) => {
            let val = env.get_var(var_name).ok_or_else(|| {
                format!("Ed25519 signing key environment variable `{var_name}` is unset or empty")
            })?;
            let secret = SecretValue::new(var_name.clone(), val);
            decode_ed25519_private_key_text(secret.expose_secret()).map_err(|e| {
                format!("invalid Ed25519 private key from {}: {e}", secret.redacted_placeholder())
            })
        }
    }
}

/// Options for [`run_sign`].
#[derive(Debug, Clone)]
pub struct SignOptions {
    /// Files and/or directories containing artifacts to checksum and sign.
    pub inputs: Vec<PathBuf>,
    /// Destination path for `SHA256SUMS.txt` (defaults to `<first_input_dir>/SHA256SUMS.txt`).
    pub sums_out: Option<PathBuf>,
    /// Ed25519 private key source for emitting `.sig` files (and `SHA256SUMS.txt.sig`).
    pub private_key: Option<PrivateKeySource>,
    /// Allow overwriting existing `SHA256SUMS.txt`, `SHA256SUMS.txt.sig`, and `<artifact>.sig` files.
    pub force: bool,
    /// Preview checksums and signatures without writing files to disk.
    pub dry_run: bool,
}

/// One checksummed and (optionally) signed release artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedArtifactEntry {
    /// Artifact filename written into `SHA256SUMS.txt`.
    pub filename: String,
    /// Full path to the artifact file on disk.
    pub path: PathBuf,
    /// Lowercase 64-char SHA-256 hex digest.
    pub sha256: String,
    /// Exact artifact byte size.
    pub size_bytes: u64,
    /// Path to the detached `<artifact>.sig` file when signed.
    pub signature_path: Option<PathBuf>,
    /// Standard base64-encoded 64-byte Ed25519 signature over the raw artifact bytes.
    pub signature_base64: Option<String>,
}

/// Structured summary returned by [`run_sign`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignReport {
    /// Path to the emitted `SHA256SUMS.txt` file.
    pub sums_path: PathBuf,
    /// Path to `SHA256SUMS.txt.sig` when signed.
    pub sums_signature_path: Option<PathBuf>,
    /// Exact UTF-8 contents of `SHA256SUMS.txt`.
    pub sums_content: String,
    /// Deterministically sorted list of signed/checksummed artifacts.
    pub artifacts: Vec<SignedArtifactEntry>,
    /// Whether `dry_run` suppressed all filesystem writes.
    pub dry_run: bool,
}

/// Options for [`run_verify`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyOptions {
    /// Directory containing `SHA256SUMS.txt` and artifacts, or direct path to `SHA256SUMS.txt`.
    pub target: PathBuf,
    /// Ed25519 public key (raw base64 32-byte key or path to `.pub` file).
    pub public_key: String,
    /// Require `SHA256SUMS.txt.sig` to be present and valid (default `true`).
    pub require_sums_signature: bool,
}

/// One verified artifact reported by [`run_verify`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedArtifactEntry {
    /// Artifact filename from `SHA256SUMS.txt`.
    pub filename: String,
    /// Resolved path on disk.
    pub path: PathBuf,
    /// Verified lowercase SHA-256 hex digest.
    pub sha256: String,
    /// Verified byte size.
    pub size_bytes: u64,
}

/// Structured summary returned by [`run_verify`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    /// Path to the verified `SHA256SUMS.txt`.
    pub sums_path: PathBuf,
    /// Whether `SHA256SUMS.txt.sig` was verified.
    pub sums_signature_verified: bool,
    /// Verified artifacts in `SHA256SUMS.txt` order.
    pub artifacts: Vec<VerifiedArtifactEntry>,
}

/// Appends `.sig` to `path` without replacing its existing extension (`foo.dmg` -> `foo.dmg.sig`).
#[must_use]
pub fn sig_path_for(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".sig");
    PathBuf::from(os)
}

/// Signs a single artifact file on disk with PKCS#8 DER bytes, returning standard base64 of the
/// 64-byte Ed25519 signature over the raw file bytes (Sparkle 2 compatible).
pub fn sign_artifact_file_base64(private_key_der: &[u8], path: &Path) -> Result<String, String> {
    let bytes = fs::read(path)
        .map_err(|e| format!("failed to read artifact '{}' for signing: {e}", path.display()))?;
    sign_ed25519_base64(private_key_der, &bytes)
        .map_err(|e| format!("failed to sign '{}': {e}", path.display()))
}

/// Verifies a `.sig` file (base64 64-byte Ed25519 signature) against `artifact_path` using
/// `public_key_base64`.
pub fn verify_artifact_sig_file(
    public_key_base64: &str,
    artifact_path: &Path,
    sig_path: &Path,
) -> Result<(), String> {
    if !sig_path.is_file() {
        return Err(format!(
            "missing detached signature file '{}' for '{}'",
            sig_path.display(),
            artifact_path.display()
        ));
    }
    let sig_text = fs::read_to_string(sig_path)
        .map_err(|e| format!("failed to read signature '{}': {e}", sig_path.display()))?;
    let sig_b64 = sig_text.trim();
    let sig_bytes = STANDARD.decode(sig_b64).map_err(|e| {
        format!("invalid base64 Ed25519 signature in '{}': {e}", sig_path.display())
    })?;
    let artifact_bytes = fs::read(artifact_path)
        .map_err(|e| format!("failed to read artifact '{}': {e}", artifact_path.display()))?;
    verify_ed25519(public_key_base64, &artifact_bytes, &sig_bytes).map_err(|e| {
        format!(
            "Ed25519 signature verification failed for '{}' ('{}'): {e}",
            artifact_path.display(),
            sig_path.display()
        )
    })
}

/// Collects regular artifact files from arbitrary file/directory inputs, sorted deterministically
/// by filename and rejecting duplicate basenames.
pub fn collect_signable_artifacts(inputs: &[PathBuf]) -> Result<Vec<(String, PathBuf)>, String> {
    if inputs.is_empty() {
        return Err("no artifact paths or directories provided".to_owned());
    }
    let mut by_name: BTreeMap<String, PathBuf> = BTreeMap::new();

    for input in inputs {
        if input.is_dir() {
            let mut entries: Vec<PathBuf> = fs::read_dir(input)
                .map_err(|e| format!("failed to read directory '{}': {e}", input.display()))?
                .map(|entry| {
                    entry
                        .map(|e| e.path())
                        .map_err(|e| format!("failed reading entry in '{}': {e}", input.display()))
                })
                .collect::<Result<_, _>>()?;
            entries.sort();
            for path in entries {
                if !path.is_file() {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
                    return Err(format!("non-UTF-8 artifact filename '{}'", path.display()));
                };
                if should_skip_dir_entry(&name) {
                    continue;
                }
                insert_unique_artifact(&mut by_name, &name, path)?;
            }
        } else if input.is_file() {
            let Some(name) = input.file_name().and_then(|n| n.to_str()) else {
                return Err(format!("non-UTF-8 artifact filename '{}'", input.display()));
            };
            insert_unique_artifact(&mut by_name, name, input.clone())?;
        } else {
            return Err(format!("artifact path does not exist: '{}'", input.display()));
        }
    }

    if by_name.is_empty() {
        return Err("no signable artifact files found in the provided paths".to_owned());
    }
    Ok(by_name.into_iter().collect())
}

fn should_skip_dir_entry(name: &str) -> bool {
    name.starts_with('.')
        || name == SHA256SUMS_FILENAME
        || name.ends_with(".sig")
        || name.ends_with(".tmp")
        || name.ends_with(".nvtmp")
}

fn insert_unique_artifact(
    map: &mut BTreeMap<String, PathBuf>,
    name: &str,
    path: PathBuf,
) -> Result<(), String> {
    if let Some(existing) = map.get(name) {
        return Err(format!(
            "duplicate artifact filename '{name}' from '{}' and '{}'",
            existing.display(),
            path.display()
        ));
    }
    map.insert(name.to_owned(), path);
    Ok(())
}

/// Computes deterministic `SHA256SUMS.txt` and Ed25519 `.sig` files for all supplied artifacts.
pub fn run_sign(opts: &SignOptions, env: &dyn EnvLookup) -> Result<SignReport, String> {
    let collected = collect_signable_artifacts(&opts.inputs)?;
    let key_der = match &opts.private_key {
        Some(src) => Some(resolve_private_key_der(src, env)?),
        None => None,
    };

    let sums_path = match &opts.sums_out {
        Some(p) => p.clone(),
        None => {
            let first = &opts.inputs[0];
            if first.is_dir() {
                first.join(SHA256SUMS_FILENAME)
            } else {
                first
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join(SHA256SUMS_FILENAME)
            }
        }
    };

    if !opts.dry_run && !opts.force {
        let mut planned_outputs = vec![sums_path.clone()];
        if key_der.is_some() {
            planned_outputs.push(sig_path_for(&sums_path));
            for (_, art_path) in &collected {
                planned_outputs.push(sig_path_for(art_path));
            }
        }
        let collisions: Vec<String> = planned_outputs
            .iter()
            .filter(|p| p.exists())
            .map(|p| format!("'{}'", p.display()))
            .collect();
        if !collisions.is_empty() {
            return Err(format!(
                "refusing to overwrite existing output file(s): {} (pass --force to overwrite)",
                collisions.join(", ")
            ));
        }
    }

    let mut sums_content = String::new();
    let mut artifacts = Vec::with_capacity(collected.len());
    let mut staged_writes: Vec<(PathBuf, Vec<u8>)> = Vec::with_capacity(collected.len() + 2);

    // Prepare all checksums and signatures in memory before writing anything to disk.
    for (filename, path) in collected {
        let (sha256, size_bytes) = sha256_file_hex(&path).map_err(|e| e.to_string())?;
        sums_content.push_str(&format!("{sha256}  {filename}\n"));

        let (signature_path, signature_base64) = if let Some(ref der) = key_der {
            let sig_b64 = sign_artifact_file_base64(der, &path)?;
            let sig_p = sig_path_for(&path);
            staged_writes.push((sig_p.clone(), format!("{sig_b64}\n").into_bytes()));
            (Some(sig_p), Some(sig_b64))
        } else {
            (None, None)
        };

        artifacts.push(SignedArtifactEntry {
            filename,
            path,
            sha256,
            size_bytes,
            signature_path,
            signature_base64,
        });
    }

    staged_writes.push((sums_path.clone(), sums_content.as_bytes().to_vec()));
    let sums_signature_path = if let Some(ref der) = key_der {
        let sums_sig_b64 = sign_ed25519_base64(der, sums_content.as_bytes())
            .map_err(|e| format!("failed to sign {SHA256SUMS_FILENAME}: {e}"))?;
        let sums_sig_path = sig_path_for(&sums_path);
        staged_writes.push((sums_sig_path.clone(), format!("{sums_sig_b64}\n").into_bytes()));
        Some(sums_sig_path)
    } else {
        None
    };

    if !opts.dry_run {
        publish_files_atomically(&staged_writes, opts.force)?;
    }

    Ok(SignReport {
        sums_path,
        sums_signature_path,
        sums_content,
        artifacts,
        dry_run: opts.dry_run,
    })
}

/// Publishes a batch of `(dest_path, bytes)` outputs atomically via sibling `.nvtmp` staging:
/// - `force == false`: pre-checks existence, atomically links/creates each file, and deletes any
///   newly created targets if a later step fails.
/// - `force == true`: backs up every pre-existing target into a sibling `.nvbak` before atomic
///   `rename`, and restores all backups (and removes newly created files) if a later step fails.
fn publish_files_atomically(writes: &[(PathBuf, Vec<u8>)], force: bool) -> Result<(), String> {
    static NONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for (dest, _) in writes {
        ensure_parent_dir(dest)?;
    }

    let pid = std::process::id();
    let run_id = NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let sibling = |dest: &Path, idx: usize, ext: &str| {
        let name = dest.file_name().and_then(|n| n.to_str()).unwrap_or("output");
        dest.parent()
            .unwrap_or_else(|| Path::new("."))
            .join(format!(".{name}.{pid}.{run_id}.{idx}.{ext}"))
    };

    let mut temps: Vec<(PathBuf, &Path)> = Vec::with_capacity(writes.len());
    for (idx, (dest, bytes)) in writes.iter().enumerate() {
        let tmp = sibling(dest, idx, "nvtmp");
        let res = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .and_then(|mut f| f.write_all(bytes));
        if let Err(e) = res {
            let _ = fs::remove_file(&tmp);
            cleanup_temp_pairs(&temps);
            return Err(format!("failed staging temp file '{}': {e}", tmp.display()));
        }
        temps.push((tmp, dest.as_path()));
    }

    if !force {
        if let Some((_, existing)) = temps.iter().find(|(_, d)| d.exists()) {
            cleanup_temp_pairs(&temps);
            return Err(format!(
                "refusing to overwrite existing output '{}' (pass --force to overwrite)",
                existing.display()
            ));
        }
        let mut created: Vec<&Path> = Vec::with_capacity(temps.len());
        for (tmp, dest) in &temps {
            if let Err(e) = fs::hard_link(tmp, dest) {
                for path in created.into_iter().rev() {
                    let _ = fs::remove_file(path);
                }
                cleanup_temp_pairs(&temps);
                return Err(format!(
                    "failed atomically publishing '{}' (strict atomic publish refuses non-atomic direct writes): {e}",
                    dest.display()
                ));
            }
            created.push(*dest);
        }
        cleanup_temp_pairs(&temps);
        return Ok(());
    }

    let mut backups: Vec<Option<PathBuf>> = Vec::with_capacity(temps.len());
    for (idx, (_, dest)) in temps.iter().enumerate() {
        if dest.is_file() {
            let bak = sibling(dest, idx, "nvbak");
            let bak_res = fs::hard_link(dest, &bak).or_else(|_| fs::copy(dest, &bak).map(|_| ()));
            if let Err(e) = bak_res {
                let _ = fs::remove_file(&bak);
                cleanup_backups(&backups, &BTreeSet::new());
                cleanup_temp_pairs(&temps);
                return Err(format!(
                    "failed backing up existing '{}' before overwrite: {e}",
                    dest.display()
                ));
            }
            backups.push(Some(bak));
        } else {
            backups.push(None);
        }
    }

    let mut committed: Vec<(&Path, Option<&Path>)> = Vec::with_capacity(temps.len());
    for (idx, (tmp, dest)) in temps.iter().enumerate() {
        if let Err(e) = fs::rename(tmp, dest) {
            let mut preserved_backups = BTreeSet::new();
            let mut restore_errors = Vec::new();
            for (c_dest, c_bak) in committed.into_iter().rev() {
                if let Some(bak) = c_bak {
                    if let Err(re) = fs::rename(bak, c_dest) {
                        preserved_backups.insert(bak.to_path_buf());
                        restore_errors.push(format!(
                            "'{}' -> '{}' ({re}; backup preserved)",
                            bak.display(),
                            c_dest.display()
                        ));
                    }
                } else {
                    let _ = fs::remove_file(c_dest);
                }
            }
            cleanup_temp_pairs(&temps[idx..]);
            cleanup_backups(&backups, &preserved_backups);
            let restore_note = if restore_errors.is_empty() {
                String::new()
            } else {
                format!("; rollback restore failed for: {}", restore_errors.join(", "))
            };
            return Err(format!(
                "failed publishing '{}' -> '{}': {e}{restore_note}",
                tmp.display(),
                dest.display()
            ));
        }
        committed.push((*dest, backups[idx].as_deref()));
    }
    cleanup_backups(&backups, &BTreeSet::new());
    Ok(())
}

fn cleanup_temp_pairs(temps: &[(PathBuf, &Path)]) {
    for (t, _) in temps {
        let _ = fs::remove_file(t);
    }
}

fn cleanup_backups(backups: &[Option<PathBuf>], preserve: &BTreeSet<PathBuf>) {
    for bak in backups.iter().flatten() {
        if !preserve.contains(bak) {
            let _ = fs::remove_file(bak);
        }
    }
}

/// Parses a `SHA256SUMS.txt` document into `(sha256_hex, filename)` pairs, validating format,
/// uniqueness, and path-traversal safety.
pub fn parse_sha256sums(content: &str) -> Result<Vec<(String, String)>, String> {
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();

    for (idx, raw_line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let Some((hash_raw, name)) = line.split_once("  ") else {
            return Err(format!(
                "{SHA256SUMS_FILENAME}:{line_no}: expected '<64-hex-sha256>  <filename>'"
            ));
        };
        let hash: String = hash_raw.chars().map(|c| c.to_ascii_lowercase()).collect();
        if !is_sha256_hex(&hash) {
            return Err(format!(
                "{SHA256SUMS_FILENAME}:{line_no}: invalid SHA-256 hex digest '{hash_raw}'"
            ));
        }
        let mut comps = Path::new(name).components();
        let single_normal =
            matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none();
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.contains('/')
            || name.contains('\\')
            || name.contains(':')
            || name.contains('\0')
            || !single_normal
        {
            return Err(format!(
                "{SHA256SUMS_FILENAME}:{line_no}: unsafe or invalid filename '{name}'"
            ));
        }
        if !seen.insert(name.to_owned()) {
            return Err(format!(
                "{SHA256SUMS_FILENAME}:{line_no}: duplicate filename '{name}'"
            ));
        }
        entries.push((hash, name.to_owned()));
    }

    if entries.is_empty() {
        return Err(format!("{SHA256SUMS_FILENAME} contains no entries"));
    }
    Ok(entries)
}

/// Verifies `SHA256SUMS.txt`, its detached Ed25519 `.sig` (when required or present), and every
/// referenced artifact's SHA-256 digest and `.sig` file against `opts.public_key`.
pub fn run_verify(opts: &VerifyOptions) -> Result<VerifyReport, String> {
    let pubkey_b64 = parse_ed25519_public_key_input(&opts.public_key).map_err(|e| e.to_string())?;
    let (sums_path, base_dir) = if opts.target.is_dir() {
        (opts.target.join(SHA256SUMS_FILENAME), opts.target.clone())
    } else {
        let dir = opts
            .target
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        (opts.target.clone(), dir)
    };

    if !sums_path.is_file() {
        return Err(format!("checksum file not found: '{}'", sums_path.display()));
    }
    let sums_sig_path = sig_path_for(&sums_path);
    let sums_signature_verified = if sums_sig_path.is_file() || opts.require_sums_signature {
        verify_artifact_sig_file(&pubkey_b64, &sums_path, &sums_sig_path)?;
        true
    } else {
        false
    };

    let content = fs::read_to_string(&sums_path)
        .map_err(|e| format!("failed to read '{}': {e}", sums_path.display()))?;
    let parsed = parse_sha256sums(&content)?;

    let mut verified = Vec::with_capacity(parsed.len());
    for (expected_hash, filename) in parsed {
        let artifact_path = base_dir.join(&filename);
        if !artifact_path.is_file() {
            return Err(format!(
                "missing artifact '{filename}' listed in '{}' (expected at '{}')",
                sums_path.display(),
                artifact_path.display()
            ));
        }
        let (actual_hash, size_bytes) =
            sha256_file_hex(&artifact_path).map_err(|e| e.to_string())?;
        if actual_hash != expected_hash {
            return Err(format!(
                "SHA-256 mismatch for '{filename}': expected {expected_hash}, got {actual_hash}"
            ));
        }
        let sig_path = sig_path_for(&artifact_path);
        verify_artifact_sig_file(&pubkey_b64, &artifact_path, &sig_path)?;

        verified.push(VerifiedArtifactEntry {
            filename,
            path: artifact_path,
            sha256: actual_hash,
            size_bytes,
        });
    }

    Ok(VerifyReport {
        sums_path,
        sums_signature_verified,
        artifacts: verified,
    })
}

fn ensure_parent_dir(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    Ok(())
}
