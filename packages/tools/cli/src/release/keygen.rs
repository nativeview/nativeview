//! `nv release keygen` — Ed25519 updater keypair generator and surgical `nativeview.toml`
//! `[updater]` public-key updater.
//!
//! Private keys are written as PKCS#8 PEM with strict `0600` permissions on Unix and are never
//! written to `nativeview.toml` or echoed into debug logs.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;

use crate::manifest::NvManifest;

use super::crypto::{generate_ed25519_keypair, sha256_bytes_hex, Ed25519KeypairMaterial};

/// Options for [`run_keygen`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeygenOptions {
    /// Destination path for the PKCS#8 PEM private key (written with `0600` perms on Unix).
    pub private_key_out: PathBuf,
    /// Optional destination path for the base64 32-byte raw public key (defaults to sibling `.pub`).
    pub public_key_out: Option<PathBuf>,
    /// Optional explicit key identifier (defaults to deterministic 16-hex-char SHA-256 fingerprint).
    pub key_id: Option<String>,
    /// Allow overwriting existing private/public key files.
    pub force: bool,
    /// Optional path to `nativeview.toml` whose `[updater].pubkey` / `[updater.pubkeys]` will be updated.
    pub write_manifest: Option<PathBuf>,
    /// Append/update `[updater.pubkeys]` for multi-key rotation without removing prior keys.
    pub rotate: bool,
    /// Preview all outputs without writing any files to disk.
    pub dry_run: bool,
}

impl KeygenOptions {
    /// Constructs default options targeting `private_key_out`.
    #[must_use]
    pub fn new(private_key_out: impl Into<PathBuf>) -> Self {
        Self {
            private_key_out: private_key_out.into(),
            public_key_out: None,
            key_id: None,
            force: false,
            write_manifest: None,
            rotate: false,
            dry_run: false,
        }
    }
}

/// Structured summary returned by [`run_keygen`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeygenReport {
    /// Path to the generated PKCS#8 PEM private key.
    pub private_key_path: PathBuf,
    /// Path to the generated base64 public key file.
    pub public_key_path: PathBuf,
    /// Key identifier (`key_id`) associated with the generated public key.
    pub key_id: String,
    /// Base64-encoded 32-byte raw Ed25519 public key.
    pub public_key_base64: String,
    /// Path to `nativeview.toml` if updated (or planned for update under `dry_run`).
    pub manifest_path: Option<PathBuf>,
    /// Updated `nativeview.toml` contents when `write_manifest` was provided.
    pub updated_manifest_toml: Option<String>,
    /// Whether `dry_run` suppressed all filesystem writes.
    pub dry_run: bool,
}

/// Generates an Ed25519 release signing keypair, writes key files safely, and optionally updates
/// `[updater].pubkey` / `[updater.pubkeys]` in `nativeview.toml`.
pub fn run_keygen(opts: &KeygenOptions) -> Result<KeygenReport, String> {
    let keypair = generate_ed25519_keypair().map_err(|e| e.to_string())?;
    run_keygen_with_material(opts, &keypair)
}

/// Executes keygen using pre-generated [`Ed25519KeypairMaterial`] (useful for deterministic tests).
pub fn run_keygen_with_material(
    opts: &KeygenOptions,
    keypair: &Ed25519KeypairMaterial,
) -> Result<KeygenReport, String> {
    let key_id = match opts.key_id.as_deref() {
        Some(custom) => validate_key_id(custom)?,
        None => keypair.key_id.clone(),
    };
    let private_path = opts.private_key_out.clone();
    let public_path = opts
        .public_key_out
        .clone()
        .unwrap_or_else(|| default_public_key_path(&private_path));

    if private_path == public_path {
        return Err(format!(
            "private and public key output paths must differ ('{}')",
            private_path.display()
        ));
    }
    if !opts.force {
        if private_path.exists() {
            return Err(format!(
                "refusing to overwrite existing private key '{}' (pass --force to overwrite)",
                private_path.display()
            ));
        }
        if public_path.exists() {
            return Err(format!(
                "refusing to overwrite existing public key '{}' (pass --force to overwrite)",
                public_path.display()
            ));
        }
    }

    let updated_manifest_toml = if let Some(manifest_path) = &opts.write_manifest {
        let original = fs::read_to_string(manifest_path)
            .map_err(|e| format!("failed to read manifest '{}': {e}", manifest_path.display()))?;
        let use_pubkeys = opts.rotate || opts.key_id.is_some() || has_toml_section(&original, "updater.pubkeys");
        let updated = update_manifest_updater_pubkey(
            &original,
            &key_id,
            &keypair.public_key_base64,
            use_pubkeys,
        )?;
        // Hard security invariant: never allow private key material into nativeview.toml.
        if updated.contains("PRIVATE KEY") || updated.contains(keypair.pkcs8_pem.trim()) {
            return Err("internal error: refusing to write private key material to nativeview.toml".to_owned());
        }
        // Round-trip validate against the real NvManifest parser.
        NvManifest::parse_toml(&updated).map_err(|e| {
            format!(
                "updated manifest '{}' failed NvManifest validation: {e}",
                manifest_path.display()
            )
        })?;
        Some(updated)
    } else {
        None
    };

    if !opts.dry_run {
        write_private_key_file(&private_path, &keypair.pkcs8_pem, opts.force)?;
        write_public_key_file(&public_path, &keypair.public_key_base64, opts.force)?;
        if let (Some(manifest_path), Some(updated)) = (&opts.write_manifest, &updated_manifest_toml)
        {
            atomic_write_text(manifest_path, updated)?;
        }
    }

    Ok(KeygenReport {
        private_key_path: private_path,
        public_key_path: public_path,
        key_id,
        public_key_base64: keypair.public_key_base64.clone(),
        manifest_path: opts.write_manifest.clone(),
        updated_manifest_toml,
        dry_run: opts.dry_run,
    })
}

fn default_public_key_path(private_path: &Path) -> PathBuf {
    let mut os = private_path.as_os_str().to_os_string();
    os.push(".pub");
    PathBuf::from(os)
}

fn validate_key_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(format!(
            "invalid key_id '{raw}' (expected non-empty ASCII [A-Za-z0-9._-])"
        ));
    }
    Ok(trimmed.to_owned())
}

fn write_private_key_file(path: &Path, pem: &str, force: bool) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }

    let mut open = OpenOptions::new();
    open.write(true);
    if force {
        open.create(true).truncate(true);
    } else {
        open.create_new(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    let mut file = open
        .open(path)
        .map_err(|e| format!("failed to create private key '{}': {e}", path.display()))?;
    file.write_all(pem.as_bytes())
        .map_err(|e| format!("failed to write private key '{}': {e}", path.display()))?;
    file.sync_all()
        .map_err(|e| format!("failed to sync private key '{}': {e}", path.display()))?;
    drop(file);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|e| {
            format!("failed to enforce 0600 permissions on '{}': {e}", path.display())
        })?;
    }
    Ok(())
}

fn write_public_key_file(path: &Path, pubkey_b64: &str, force: bool) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    let mut open = OpenOptions::new();
    open.write(true);
    if force {
        open.create(true).truncate(true);
    } else {
        open.create_new(true);
    }
    let mut file = open
        .open(path)
        .map_err(|e| format!("failed to create public key '{}': {e}", path.display()))?;
    let line = format!("{pubkey_b64}\n");
    file.write_all(line.as_bytes())
        .map_err(|e| format!("failed to write public key '{}': {e}", path.display()))?;
    Ok(())
}

fn atomic_write_text(path: &Path, content: &str) -> Result<(), String> {
    let tmp = path.with_extension("toml.nvtmp");
    fs::write(&tmp, content.as_bytes())
        .map_err(|e| format!("failed to write temporary file '{}': {e}", tmp.display()))?;
    fs::rename(&tmp, path)
        .map_err(|e| format!("failed to replace '{}': {e}", path.display()))
}

fn parse_section_header(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if trimmed.starts_with("[[") || !trimmed.starts_with('[') {
        return None;
    }
    let without_comment = trimmed.split('#').next()?.trim();
    let inner = without_comment.strip_prefix('[')?.strip_suffix(']')?.trim();
    if inner.is_empty() {
        return None;
    }
    Some(inner)
}

fn has_toml_section(doc: &str, section_name: &str) -> bool {
    doc.lines()
        .any(|line| parse_section_header(line) == Some(section_name))
}

fn format_toml_key(key: &str) -> String {
    if !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        key.to_owned()
    } else {
        format!("\"{}\"", key.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

fn extract_assignment_key(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
        return None;
    }
    let (lhs, _) = trimmed.split_once('=')?;
    let key = lhs.trim();
    if let Some(unquoted) = key.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        Some(unquoted.to_owned())
    } else if let Some(unquoted) = key.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        Some(unquoted.to_owned())
    } else {
        Some(key.to_owned())
    }
}

fn extract_assignment_string_value(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
        return None;
    }
    let (_, rhs) = trimmed.split_once('=')?;
    let val = rhs.split('#').next()?.trim();
    if let Some(unquoted) = val.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        Some(unquoted.to_owned())
    } else {
        val.strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .map(str::to_owned)
    }
}

fn derive_pubkey_key_id(pubkey_b64: &str) -> Result<String, String> {
    let bytes = STANDARD
        .decode(pubkey_b64.trim())
        .map_err(|e| format!("invalid legacy [updater].pubkey base64 during rotation: {e}"))?;
    if bytes.len() != 32 {
        return Err(format!(
            "legacy [updater].pubkey must decode to 32 raw bytes during rotation (got {})",
            bytes.len()
        ));
    }
    Ok(sha256_bytes_hex(&bytes)[..16].to_owned())
}

fn strip_legacy_updater_pubkey(lines: &mut Vec<String>) -> Option<String> {
    let mut in_updater = false;
    let mut found_idx = None;
    let mut found_val = None;
    for (idx, line) in lines.iter().enumerate() {
        if let Some(header) = parse_section_header(line) {
            in_updater = header == "updater";
            continue;
        }
        if in_updater && extract_assignment_key(line).as_deref() == Some("pubkey") {
            found_val = extract_assignment_string_value(line);
            found_idx = Some(idx);
            break;
        }
    }
    if let Some(idx) = found_idx {
        lines.remove(idx);
    }
    found_val
}

fn upsert_section_key(
    out_lines: &mut Vec<String>,
    target_section: &str,
    target_key: &str,
    pubkey_b64: &str,
    insert_after_updater: bool,
) {
    let assignment_line = format!("{} = \"{pubkey_b64}\"", format_toml_key(target_key));

    let mut section_start: Option<usize> = None;
    let mut section_end: usize = out_lines.len();
    for (idx, line) in out_lines.iter().enumerate() {
        if let Some(header) = parse_section_header(line) {
            if section_start.is_some() {
                section_end = idx;
                break;
            }
            if header == target_section {
                section_start = Some(idx);
            }
        }
    }

    if let Some(start) = section_start {
        for line in &mut out_lines[start + 1..section_end] {
            if extract_assignment_key(line).as_deref() == Some(target_key) {
                *line = assignment_line;
                return;
            }
        }
        let mut insert_at = section_end;
        while insert_at > start + 1 && out_lines[insert_at - 1].trim().is_empty() {
            insert_at -= 1;
        }
        out_lines.insert(insert_at, assignment_line);
        return;
    }

    let mut insert_at = out_lines.len();
    if insert_after_updater {
        let mut updater_start = None;
        for (idx, line) in out_lines.iter().enumerate() {
            if let Some(header) = parse_section_header(line) {
                if updater_start.is_some() {
                    insert_at = idx;
                    break;
                }
                if header == "updater" {
                    updater_start = Some(idx);
                }
            }
        }
    }

    let mut block = Vec::new();
    if insert_at > 0 && !out_lines[insert_at - 1].trim().is_empty() {
        block.push(String::new());
    }
    block.push(format!("[{target_section}]"));
    block.push(assignment_line);
    if insert_at < out_lines.len() && !out_lines[insert_at].trim().is_empty() {
        block.push(String::new());
    }
    out_lines.splice(insert_at..insert_at, block);
}

/// Surgically updates `[updater].pubkey` or `[updater.pubkeys].<key_id>` inside `original` TOML
/// text without disturbing unrelated sections, key ordering, or comments.
///
/// When `use_pubkeys_table` is `true`, any existing legacy `[updater].pubkey` is migrated into
/// `[updater.pubkeys]` under its derived 16-hex-char `key_id` so rotation state is unambiguous.
pub fn update_manifest_updater_pubkey(
    original: &str,
    key_id: &str,
    pubkey_b64: &str,
    use_pubkeys_table: bool,
) -> Result<String, String> {
    let mut out_lines: Vec<String> = original.lines().map(str::to_owned).collect();

    if use_pubkeys_table {
        if let Some(legacy_pubkey) = strip_legacy_updater_pubkey(&mut out_lines) {
            let legacy_key_id = derive_pubkey_key_id(&legacy_pubkey)?;
            if legacy_key_id != key_id {
                upsert_section_key(
                    &mut out_lines,
                    "updater.pubkeys",
                    &legacy_key_id,
                    &legacy_pubkey,
                    true,
                );
            }
        }
        upsert_section_key(&mut out_lines, "updater.pubkeys", key_id, pubkey_b64, true);
    } else {
        upsert_section_key(&mut out_lines, "updater", "pubkey", pubkey_b64, false);
    }

    let mut result = out_lines.join("\n");
    result.push('\n');
    Ok(result)
}
