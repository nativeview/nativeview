//! Toolchain parity, kache config parsing, non-portable `rustflags` detection, and status formatting.

use std::fs;
use std::path::{Path, PathBuf};

use crate::cargo_env::find_ancestor_file;

use super::{
    is_env_truthy, resolved_pinned_rust_channel_with, trim_non_empty,
    DEFAULT_PUBLIC_OCI_REPOSITORY, ENV_CACHE_PUBLIC, KACHE_OCI_AUTH_ENV_VARS, KacheRemoteSummary,
    PUBLIC_CDN_ACCESS_KEY, PUBLIC_CDN_SECRET_KEY, ToolchainParity,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ActiveRemoteState {
    DisabledByEmptyEnv,
    Configured(KacheRemoteSummary),
    Unconfigured,
}

pub(crate) fn detect_empty_oci_env_vars(
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> Vec<&'static str> {
    KACHE_OCI_AUTH_ENV_VARS
        .into_iter()
        .filter(|var| env_lookup(var).as_deref().is_some_and(|v| v.trim().is_empty()))
        .collect()
}

pub(crate) fn is_oci_authenticated(env_lookup: &dyn Fn(&str) -> Option<String>) -> bool {
    let has_token = env_lookup("KACHE_OCI_TOKEN")
        .and_then(|v| trim_non_empty(Some(&v)))
        .is_some();
    let has_user = env_lookup("KACHE_OCI_USERNAME")
        .and_then(|v| trim_non_empty(Some(&v)))
        .is_some();
    let has_pass = env_lookup("KACHE_OCI_PASSWORD")
        .and_then(|v| trim_non_empty(Some(&v)))
        .is_some();
    has_token || (has_user && has_pass)
}

pub(crate) fn read_rust_toolchain_channel(dir: &Path) -> Option<(PathBuf, String)> {
    let path = find_ancestor_file(dir, "rust-toolchain.toml")?;
    let raw = fs::read_to_string(&path).ok()?;
    let doc: toml::Table = toml::from_str(&raw).ok()?;
    let channel = doc
        .get("toolchain")?
        .get("channel")?
        .as_str()?
        .trim()
        .to_owned();
    if channel.is_empty() {
        None
    } else {
        Some((path, channel))
    }
}

pub(crate) fn parse_rustc_semver(rustc_version_line: &str) -> Option<&str> {
    let mut parts = rustc_version_line.split_whitespace();
    if parts.next()? != "rustc" {
        return None;
    }
    parts.next()
}

pub(crate) fn check_toolchain_parity(
    expected_channel: &str,
    rustc_version_line: Option<&str>,
) -> ToolchainParity {
    let Some(line) = rustc_version_line else {
        return ToolchainParity::RustcMissing {
            expected: expected_channel.to_owned(),
        };
    };
    let actual = parse_rustc_semver(line).unwrap_or(line.trim());
    if actual == expected_channel
        || actual
            .strip_prefix(expected_channel)
            .is_some_and(|rest| rest.starts_with('-'))
    {
        ToolchainParity::Match {
            channel: expected_channel.to_owned(),
            rustc: line.to_owned(),
        }
    } else {
        ToolchainParity::Mismatch {
            expected: expected_channel.to_owned(),
            actual: actual.to_owned(),
        }
    }
}

pub(crate) fn parse_kache_config_summary(path: &Path) -> Option<KacheRemoteSummary> {
    let raw = fs::read_to_string(path).ok()?;
    let doc: toml::Table = toml::from_str(&raw).ok()?;
    let cache = doc.get("cache")?;
    let read_only = cache.get("remote_readonly").and_then(toml::Value::as_bool);
    let remote = cache.get("remote");
    let remote_type = remote
        .and_then(|r| r.get("type"))
        .and_then(toml::Value::as_str)
        .map(ToOwned::to_owned);
    let repository = remote
        .and_then(|r| r.get("repository"))
        .and_then(toml::Value::as_str)
        .map(ToOwned::to_owned);
    let bucket = remote
        .and_then(|r| r.get("bucket"))
        .and_then(toml::Value::as_str)
        .map(ToOwned::to_owned);
    let endpoint = remote
        .and_then(|r| r.get("endpoint"))
        .and_then(toml::Value::as_str)
        .map(ToOwned::to_owned);
    let region = remote
        .and_then(|r| r.get("region"))
        .and_then(toml::Value::as_str)
        .map(ToOwned::to_owned);
    let prefix = remote
        .and_then(|r| r.get("prefix"))
        .and_then(toml::Value::as_str)
        .map(ToOwned::to_owned);
    if remote_type.is_none()
        && repository.is_none()
        && bucket.is_none()
        && endpoint.is_none()
        && read_only.is_none()
    {
        return None;
    }
    Some(KacheRemoteSummary {
        source: path.display().to_string(),
        remote_type,
        repository,
        bucket,
        endpoint,
        region,
        prefix,
        read_only,
    })
}

fn looks_like_abs_path(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('/') && !trimmed.starts_with("//") {
        return true;
    }
    let bytes = trimmed.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn flag_contains_machine_abs_path(token: &str) -> bool {
    let trimmed = token.trim();
    if looks_like_abs_path(trimmed) {
        return true;
    }
    for part in trimmed.split('=') {
        if looks_like_abs_path(part) {
            return true;
        }
        if let Some(rest) = part.strip_prefix("-L").or_else(|| part.strip_prefix("-I"))
            && looks_like_abs_path(rest)
        {
            return true;
        }
    }
    false
}

fn collect_rustflag_tokens(val: &toml::Value, section: &str, out: &mut Vec<String>) {
    match val {
        toml::Value::String(s) => {
            for tok in s.split_whitespace() {
                if flag_contains_machine_abs_path(tok) {
                    out.push(format!("{section}: '{tok}'"));
                }
            }
        }
        toml::Value::Array(arr) => {
            for item in arr {
                if let Some(tok) = item.as_str()
                    && flag_contains_machine_abs_path(tok)
                {
                    out.push(format!("{section}: '{tok}'"));
                }
            }
        }
        _ => {}
    }
}

/// Detects machine-specific absolute paths in `~/.cargo/config.toml` `rustflags` (or `target.*.linker`)
/// that bust remote kache cache keys across machines and CI runners.
pub(crate) fn detect_non_portable_rustflags_in_toml(toml_text: &str) -> Vec<String> {
    let Ok(doc) = toml::from_str::<toml::Table>(toml_text) else {
        return Vec::new();
    };
    let mut findings = Vec::new();
    if let Some(build) = doc.get("build")
        && let Some(flags) = build.get("rustflags")
    {
        collect_rustflag_tokens(flags, "build.rustflags", &mut findings);
    }
    if let Some(targets) = doc.get("target").and_then(toml::Value::as_table) {
        for (triple, cfg) in targets {
            if let Some(flags) = cfg.get("rustflags") {
                collect_rustflag_tokens(flags, &format!("target.{triple}.rustflags"), &mut findings);
            }
            if let Some(linker) = cfg.get("linker").and_then(toml::Value::as_str)
                && looks_like_abs_path(linker)
            {
                findings.push(format!("target.{triple}.linker: '{linker}'"));
            }
        }
    }
    findings
}

fn read_cargo_rustc_wrapper(cargo_config_path: Option<&Path>) -> Option<String> {
    let path = cargo_config_path?;
    let raw = fs::read_to_string(path).ok()?;
    let doc: toml::Table = toml::from_str(&raw).ok()?;
    doc.get("build")?
        .get("rustc-wrapper")?
        .as_str()
        .and_then(|s| trim_non_empty(Some(s)))
}

pub(crate) fn resolve_active_remote_state(
    cwd: &Path,
    user_kache_config_path: Option<&Path>,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> ActiveRemoteState {
    let env_bucket_raw = env_lookup("KACHE_S3_BUCKET");
    let remote_disabled_by_empty_env = env_bucket_raw
        .as_deref()
        .is_some_and(|v| v.trim().is_empty());
    if remote_disabled_by_empty_env {
        return ActiveRemoteState::DisabledByEmptyEnv;
    }

    let env_bucket = env_bucket_raw.and_then(|v| trim_non_empty(Some(&v)));
    let env_endpoint = env_lookup("KACHE_S3_ENDPOINT").and_then(|v| trim_non_empty(Some(&v)));
    let env_region = env_lookup("KACHE_S3_REGION").and_then(|v| trim_non_empty(Some(&v)));
    let env_prefix = env_lookup("KACHE_S3_PREFIX").and_then(|v| trim_non_empty(Some(&v)));
    let env_ro = env_lookup("KACHE_REMOTE_READONLY")
        .and_then(|v| trim_non_empty(Some(&v)))
        .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"));

    let explicit_kache_cfg = env_lookup("KACHE_CONFIG")
        .and_then(|v| trim_non_empty(Some(&v)))
        .and_then(|p| parse_kache_config_summary(Path::new(&p)));
    let file_cfg = explicit_kache_cfg.or_else(|| {
        let project_cfg =
            find_ancestor_file(cwd, ".kache.toml").and_then(|p| parse_kache_config_summary(&p));
        let user_cfg = user_kache_config_path.and_then(parse_kache_config_summary);
        project_cfg.or(user_cfg)
    });

    let has_s3_env = env_bucket.is_some()
        || env_endpoint.is_some()
        || env_region.is_some()
        || env_prefix.is_some();
    let has_env_override = has_s3_env || env_ro.is_some();
    if env_bucket.is_some() || env_endpoint.is_some() || file_cfg.is_some() {
        let source = match (&file_cfg, has_env_override) {
            (Some(cfg), true) => format!("env + {}", cfg.source),
            (Some(cfg), false) => cfg.source.clone(),
            (None, _) => "env".to_owned(),
        };
        let remote_type = if env_bucket.is_some() || env_endpoint.is_some() {
            Some("s3".to_owned())
        } else {
            file_cfg.as_ref().and_then(|c| c.remote_type.clone())
        };
        ActiveRemoteState::Configured(KacheRemoteSummary {
            source,
            remote_type,
            repository: file_cfg.as_ref().and_then(|c| c.repository.clone()),
            bucket: env_bucket.or_else(|| file_cfg.as_ref().and_then(|c| c.bucket.clone())),
            endpoint: env_endpoint
                .or_else(|| file_cfg.as_ref().and_then(|c| c.endpoint.clone())),
            region: env_region.or_else(|| file_cfg.as_ref().and_then(|c| c.region.clone())),
            prefix: env_prefix.or_else(|| file_cfg.as_ref().and_then(|c| c.prefix.clone())),
            read_only: env_ro.or_else(|| file_cfg.as_ref().and_then(|c| c.read_only)),
        })
    } else {
        ActiveRemoteState::Unconfigured
    }
}

pub(crate) fn is_public_cdn_mode_active(
    summary: &KacheRemoteSummary,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> bool {
    if summary.is_oci() || summary.read_only != Some(true) {
        return false;
    }
    let ak = env_lookup("AWS_ACCESS_KEY_ID").and_then(|v| trim_non_empty(Some(&v)));
    let sk = env_lookup("AWS_SECRET_ACCESS_KEY").and_then(|v| trim_non_empty(Some(&v)));
    let dummy_creds_active = ak.as_deref() == Some(PUBLIC_CDN_ACCESS_KEY)
        && sk.as_deref() == Some(PUBLIC_CDN_SECRET_KEY);
    let public_env_active = is_env_truthy(env_lookup(ENV_CACHE_PUBLIC).as_deref())
        && (ak.is_none() || sk.is_none());
    dummy_creds_active || public_env_active
}

pub(crate) fn format_cache_doctor_lines(
    cwd: &Path,
    cargo_config_path: Option<&Path>,
    user_kache_config_path: Option<&Path>,
    rustc_version: Option<&str>,
    kache_version: Option<&str>,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> Vec<String> {
    let mut lines = Vec::new();

    match kache_version {
        Some(v) => lines.push(format!("  [OK]   kache          {v}")),
        None => lines.push(
            "  [WARN] kache          not found in PATH (install kunobi-ninja/kache v2.5.0)".into(),
        ),
    }

    let wrapper = env_lookup("RUSTC_WRAPPER")
        .or_else(|| env_lookup("CARGO_BUILD_RUSTC_WRAPPER"))
        .and_then(|v| trim_non_empty(Some(&v)))
        .or_else(|| read_cargo_rustc_wrapper(cargo_config_path));
    match wrapper {
        Some(w) => lines.push(format!("  [OK]   RUSTC_WRAPPER  {w}")),
        None => lines.push(
            "  [WARN] RUSTC_WRAPPER  not configured (set RUSTC_WRAPPER=kache or build.rustc-wrapper in ~/.cargo/config.toml)".into(),
        ),
    }

    let (expected_channel, tc_source) = match read_rust_toolchain_channel(cwd) {
        Some((p, ch)) => (ch, p.display().to_string()),
        None => (
            resolved_pinned_rust_channel_with(env_lookup),
            "CLI default".to_owned(),
        ),
    };
    match check_toolchain_parity(&expected_channel, rustc_version) {
        ToolchainParity::Match { channel, rustc } => lines.push(format!(
            "  [OK]   Toolchain      {channel} matches active `{rustc}` ({tc_source})"
        )),
        ToolchainParity::Mismatch { expected, actual } => lines.push(format!(
            "  [WARN] Toolchain      expected {expected} ({tc_source}) but active rustc is {actual} (remote cache keys will miss)"
        )),
        ToolchainParity::RustcMissing { expected } => lines.push(format!(
            "  [WARN] Toolchain      expected {expected} ({tc_source}) but `rustc` was not found in PATH"
        )),
    }

    let empty_oci_vars = detect_empty_oci_env_vars(env_lookup);

    match resolve_active_remote_state(cwd, user_kache_config_path, env_lookup) {
        ActiveRemoteState::DisabledByEmptyEnv => {
            lines.push(
                "  [WARN] Remote Cache   disabled (KACHE_S3_BUCKET is explicitly empty)".into(),
            );
        }
        ActiveRemoteState::Configured(summary) => {
            if summary.is_oci() {
                let repo = summary.repository.as_deref().unwrap_or("<unset>");
                let prefix = summary.prefix.as_deref().unwrap_or("<none>");
                let auth = if is_oci_authenticated(env_lookup) {
                    "authenticated"
                } else {
                    "anonymous"
                };
                let access = match summary.read_only {
                    Some(true) => "read-only",
                    Some(false) => "read-write",
                    None => "default",
                };
                lines.push(format!(
                    "  [OK]   Remote Cache   type=oci repository={repo} prefix={prefix} ({access}, {auth}, source: {})",
                    summary.source
                ));
                if auth == "anonymous" {
                    lines.push(
                        "  [OK]   Cache Auth     anonymous public OCI pull mode (zero credentials required)".into(),
                    );
                } else {
                    lines.push(
                        "  [OK]   Cache Auth     authenticated OCI credentials present in environment".into(),
                    );
                }
            } else {
                let bucket = summary.bucket.as_deref().unwrap_or("<unset>");
                let endpoint = summary.endpoint.as_deref().unwrap_or("<default s3>");
                let public_cdn = is_public_cdn_mode_active(&summary, env_lookup);
                let mode = match (summary.read_only, public_cdn) {
                    (Some(true), true) => "read-only, public CDN",
                    (Some(true), false) => "read-only",
                    (Some(false), _) => "read-write",
                    (None, _) => "default",
                };
                lines.push(format!(
                    "  [OK]   Remote Cache   bucket={bucket} endpoint={endpoint} ({mode}, source: {})",
                    summary.source
                ));
                if public_cdn {
                    lines.push(
                        "  [OK]   Cache Auth     public read-only Edge CDN mode (zero-secret dummy credentials)".into(),
                    );
                }
            }
        }
        ActiveRemoteState::Unconfigured => {
            lines.push(format!(
                "  [WARN] Remote Cache   not configured globally (`nv dev`/`nv build` auto-enable public OCI {DEFAULT_PUBLIC_OCI_REPOSITORY}; run `nv cache setup` to enable for plain `cargo` too)"
            ));
        }
    }

    if !empty_oci_vars.is_empty() {
        lines.push(format!(
            "  [WARN] Cache Auth     empty env var(s) {} break kache OCI remotes (unset them for anonymous public pulls)",
            empty_oci_vars.join(", ")
        ));
    }

    if let Some(cfg_path) = cargo_config_path
        && let Ok(text) = fs::read_to_string(cfg_path)
    {
        let findings = detect_non_portable_rustflags_in_toml(&text);
        if findings.is_empty() {
            lines.push(format!(
                "  [OK]   Cargo Flags    no machine-specific absolute paths in {}",
                cfg_path.display()
            ));
        } else {
            lines.push(format!(
                "  [WARN] Cargo Flags    machine-specific absolute paths in {} bust remote cache keys: {}",
                cfg_path.display(),
                findings.join(", ")
            ));
        }
    } else {
        lines.push("  [OK]   Cargo Flags    no user ~/.cargo/config.toml rustflags overrides".into());
    }

    lines
}
