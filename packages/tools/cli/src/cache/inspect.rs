//! Toolchain parity, kache config parsing, non-portable `rustflags` detection, and status formatting.

use std::fs;
use std::path::{Path, PathBuf};

use super::{
    resolved_pinned_rust_channel_with, trim_non_empty, KacheRemoteSummary, ToolchainParity,
};

pub(crate) fn find_ancestor_file(start: &Path, filename: &str) -> Option<PathBuf> {
    let mut cur = Some(start);
    while let Some(dir) = cur {
        let candidate = dir.join(filename);
        if candidate.is_file() {
            return Some(candidate);
        }
        cur = dir.parent();
    }
    None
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
    if bucket.is_none() && endpoint.is_none() && read_only.is_none() {
        return None;
    }
    Some(KacheRemoteSummary {
        source: path.display().to_string(),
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

    let env_bucket_raw = env_lookup("KACHE_S3_BUCKET");
    let remote_disabled_by_empty_env = env_bucket_raw
        .as_deref()
        .is_some_and(|v| v.trim().is_empty());
    let env_bucket = env_bucket_raw.and_then(|v| trim_non_empty(Some(&v)));
    let env_endpoint = env_lookup("KACHE_S3_ENDPOINT").and_then(|v| trim_non_empty(Some(&v)));
    let env_region = env_lookup("KACHE_S3_REGION").and_then(|v| trim_non_empty(Some(&v)));
    let env_prefix = env_lookup("KACHE_S3_PREFIX").and_then(|v| trim_non_empty(Some(&v)));
    let env_ro = env_lookup("KACHE_REMOTE_READONLY")
        .and_then(|v| trim_non_empty(Some(&v)))
        .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"));
    let project_cfg = find_ancestor_file(cwd, ".kache.toml")
        .and_then(|p| parse_kache_config_summary(&p));
    let user_cfg = user_kache_config_path.and_then(parse_kache_config_summary);
    let file_cfg = project_cfg.or(user_cfg);

    let active_remote = if remote_disabled_by_empty_env {
        None
    } else {
        let has_env_override = env_bucket.is_some()
            || env_endpoint.is_some()
            || env_region.is_some()
            || env_prefix.is_some()
            || env_ro.is_some();
        if env_bucket.is_some() || env_endpoint.is_some() || file_cfg.is_some() {
            let source = match (&file_cfg, has_env_override) {
                (Some(cfg), true) => format!("env + {}", cfg.source),
                (Some(cfg), false) => cfg.source.clone(),
                (None, _) => "env".to_owned(),
            };
            Some(KacheRemoteSummary {
                source,
                bucket: env_bucket.or_else(|| file_cfg.as_ref().and_then(|c| c.bucket.clone())),
                endpoint: env_endpoint
                    .or_else(|| file_cfg.as_ref().and_then(|c| c.endpoint.clone())),
                region: env_region.or_else(|| file_cfg.as_ref().and_then(|c| c.region.clone())),
                prefix: env_prefix.or_else(|| file_cfg.as_ref().and_then(|c| c.prefix.clone())),
                read_only: env_ro.or_else(|| file_cfg.as_ref().and_then(|c| c.read_only)),
            })
        } else {
            None
        }
    };

    if remote_disabled_by_empty_env {
        lines.push(
            "  [WARN] Remote Cache   disabled (KACHE_S3_BUCKET is explicitly empty)".into(),
        );
    } else {
        match active_remote {
            Some(summary) => {
                let bucket = summary.bucket.as_deref().unwrap_or("<unset>");
                let endpoint = summary.endpoint.as_deref().unwrap_or("<default s3>");
                let mode = match summary.read_only {
                    Some(true) => "read-only",
                    Some(false) => "read-write",
                    None => "default",
                };
                lines.push(format!(
                    "  [OK]   Remote Cache   bucket={bucket} endpoint={endpoint} ({mode}, source: {})",
                    summary.source
                ));
            }
            None => lines.push(
                "  [WARN] Remote Cache   not configured (run `nv cache setup --endpoint <URL> --bucket <NAME>` or set NV_CACHE_ENDPOINT + NV_CACHE_BUCKET)".into(),
            ),
        }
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
