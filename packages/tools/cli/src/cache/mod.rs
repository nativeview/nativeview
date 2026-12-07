//! `nv cache status|setup|pull` — remote Cloudflare R2 / S3-compatible `kache` CDN cache management.

mod inspect;
#[cfg(test)]
mod tests;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use clap::{Subcommand, ValueEnum};

use crate::doctor::probe_tool;

pub(crate) use inspect::{format_cache_doctor_lines, resolve_active_remote_state, ActiveRemoteState};
#[cfg(test)]
pub(crate) use inspect::{
    check_toolchain_parity, detect_non_portable_rustflags_in_toml, read_rust_toolchain_channel,
};

/// Single-source pinned Rust toolchain channel matching root `rust-toolchain.toml`.
pub(crate) const PINNED_RUST_CHANNEL: &str = "1.98.1";
pub(crate) const DEFAULT_CACHE_REGION: &str = "auto";
pub(crate) const DEFAULT_CACHE_PREFIX: &str = "nativeview/v1";

pub(crate) const ENV_PINNED_RUST_CHANNEL: &str = "NV_PINNED_RUST_CHANNEL";
pub(crate) const ENV_CACHE_ENDPOINT: &str = "NV_CACHE_ENDPOINT";
pub(crate) const ENV_CACHE_PUBLIC_ENDPOINT: &str = "NV_CACHE_PUBLIC_ENDPOINT";
pub(crate) const ENV_CACHE_BUCKET: &str = "NV_CACHE_BUCKET";
pub(crate) const ENV_CACHE_REGION: &str = "NV_CACHE_REGION";
pub(crate) const ENV_CACHE_PREFIX: &str = "NV_CACHE_PREFIX";
pub(crate) const ENV_CACHE_PUBLIC: &str = "NV_CACHE_PUBLIC";

pub(crate) const PUBLIC_CDN_ACCESS_KEY: &str = "public";
pub(crate) const PUBLIC_CDN_SECRET_KEY: &str = "public";

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CacheScope {
    /// Write the user-level kache `config.toml` (default; applies to both workspace crates and `$CARGO_HOME` third-party deps).
    Global,
    /// Write `.kache.toml` in the current project directory (replaces global settings for workspace crates only; misses `$CARGO_HOME` registry deps).
    Project,
}

#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
pub(crate) enum CacheAction {
    /// Inspect kache version, RUSTC_WRAPPER, toolchain parity, remote config, and cache-busting rustflags.
    Status,
    /// Write a kache S3/R2 remote configuration file (read-only by default, merging into existing config keys).
    Setup {
        /// Target config scope (`global` writes user `config.toml` for workspace + third-party deps; `project` writes `.kache.toml`).
        #[arg(long, value_enum, default_value_t = CacheScope::Global)]
        scope: CacheScope,
        /// S3/R2 endpoint URL (falls back to `NV_CACHE_ENDPOINT`; required).
        #[arg(long)]
        endpoint: Option<String>,
        /// S3/R2 bucket name (falls back to `NV_CACHE_BUCKET`; required).
        #[arg(long)]
        bucket: Option<String>,
        /// S3 region (falls back to `NV_CACHE_REGION`, default `auto`).
        #[arg(long)]
        region: Option<String>,
        /// Key prefix inside the bucket (falls back to `NV_CACHE_PREFIX`, default `nativeview/v1`).
        #[arg(long)]
        prefix: Option<String>,
        /// Enable remote uploads (`remote_readonly = false`); defaults to read-only.
        #[arg(long, default_value_t = false, conflicts_with = "public")]
        read_write: bool,
        /// Configure a zero-secret public read-only Edge CDN Worker endpoint (forces `remote_readonly = true`).
        #[arg(long, default_value_t = false, conflicts_with = "read_write")]
        public: bool,
    },
    /// Pull prebuilt artifacts from the configured remote kache CDN (`kache sync --pull --allow-partial`).
    Pull {
        /// Pull all remote artifacts instead of scoping to the current workspace (`--workspace`).
        #[arg(long, default_value_t = false)]
        all: bool,
        /// Automatically pass dummy public credentials (`AWS_ACCESS_KEY_ID=public` / `AWS_SECRET_ACCESS_KEY=public`) when pulling from a read-only public Edge CDN with no AWS credentials in the environment (also enabled via `NV_CACHE_PUBLIC=1`).
        #[arg(long, default_value_t = false)]
        public: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemoteCacheSpec {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ToolchainParity {
    Match { channel: String, rustc: String },
    Mismatch { expected: String, actual: String },
    RustcMissing { expected: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KacheRemoteSummary {
    pub source: String,
    pub bucket: Option<String>,
    pub endpoint: Option<String>,
    pub region: Option<String>,
    pub prefix: Option<String>,
    pub read_only: Option<bool>,
}

pub(crate) fn cmd_cache(action: CacheAction) {
    let res = match action {
        CacheAction::Status => run_cache_status(),
        CacheAction::Setup {
            scope,
            endpoint,
            bucket,
            region,
            prefix,
            read_write,
            public,
        } => run_cache_setup(
            scope,
            endpoint.as_deref(),
            bucket.as_deref(),
            region.as_deref(),
            prefix.as_deref(),
            read_write,
            public,
        ),
        CacheAction::Pull { all, public } => run_cache_pull(all, public),
    };
    if let Err(err) = res {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

pub(crate) fn resolved_pinned_rust_channel_with(
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> String {
    env_lookup(ENV_PINNED_RUST_CHANNEL)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| PINNED_RUST_CHANNEL.to_owned())
}

pub(crate) fn render_rust_toolchain_toml(channel: &str) -> String {
    format!(
        "# Pinned Rust toolchain matching Native View Engine's remote kache/R2 CDN cache key.\n\
[toolchain]\n\
channel = {quoted}\n\
components = [\"clippy\", \"rustfmt\"]\n\
targets = [\"wasm32-unknown-unknown\"]\n",
        quoted = toml_string_literal(channel)
    )
}

pub(crate) fn trim_non_empty(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

pub(crate) fn is_env_truthy(raw: Option<&str>) -> bool {
    raw.map(str::trim).is_some_and(|v| {
        v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes")
    })
}

pub(crate) fn resolve_remote_cache_spec(
    endpoint: Option<&str>,
    bucket: Option<&str>,
    region: Option<&str>,
    prefix: Option<&str>,
    read_write: bool,
    public: bool,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<RemoteCacheSpec, String> {
    if public && read_write {
        return Err("cannot combine `--public` with `--read-write`; public Edge CDN endpoints are strictly read-only".into());
    }

    let resolved_endpoint = trim_non_empty(endpoint).or_else(|| {
        if public {
            env_lookup(ENV_CACHE_PUBLIC_ENDPOINT)
                .and_then(|v| trim_non_empty(Some(&v)))
                .or_else(|| env_lookup(ENV_CACHE_ENDPOINT).and_then(|v| trim_non_empty(Some(&v))))
        } else {
            env_lookup(ENV_CACHE_ENDPOINT).and_then(|v| trim_non_empty(Some(&v)))
        }
    });
    let resolved_bucket = trim_non_empty(bucket)
        .or_else(|| env_lookup(ENV_CACHE_BUCKET).and_then(|v| trim_non_empty(Some(&v))));

    let mut missing = Vec::new();
    if resolved_endpoint.is_none() {
        if public {
            missing.push(format!(
                "--endpoint <URL> (or {ENV_CACHE_PUBLIC_ENDPOINT} / {ENV_CACHE_ENDPOINT})"
            ));
        } else {
            missing.push(format!("--endpoint <URL> (or {ENV_CACHE_ENDPOINT})"));
        }
    }
    if resolved_bucket.is_none() {
        missing.push(format!("--bucket <NAME> (or {ENV_CACHE_BUCKET})"));
    }
    if !missing.is_empty() {
        return Err(format!(
            "remote cache configuration requires {}; no default endpoint or bucket is hardcoded",
            missing.join(" and ")
        ));
    }

    let endpoint = resolved_endpoint.unwrap_or_default();
    let bucket = resolved_bucket.unwrap_or_default();

    if !(endpoint.starts_with("https://") || endpoint.starts_with("http://")) {
        return Err(format!(
            "invalid cache endpoint '{endpoint}': must start with 'https://' or 'http://'"
        ));
    }
    if bucket.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!(
            "invalid cache bucket '{bucket}': must not contain whitespace or control characters"
        ));
    }

    let region = trim_non_empty(region)
        .or_else(|| env_lookup(ENV_CACHE_REGION).and_then(|v| trim_non_empty(Some(&v))))
        .unwrap_or_else(|| DEFAULT_CACHE_REGION.to_owned());
    let prefix = trim_non_empty(prefix)
        .or_else(|| env_lookup(ENV_CACHE_PREFIX).and_then(|v| trim_non_empty(Some(&v))))
        .unwrap_or_else(|| DEFAULT_CACHE_PREFIX.to_owned());

    Ok(RemoteCacheSpec {
        endpoint,
        bucket,
        region,
        prefix,
        read_only: public || !read_write,
    })
}

pub(crate) fn resolve_pull_public_credentials(
    public_flag: bool,
    remote_state: &ActiveRemoteState,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<(&'static str, &'static str)>, String> {
    let public_requested = public_flag || is_env_truthy(env_lookup(ENV_CACHE_PUBLIC).as_deref());
    if !public_requested {
        return Ok(None);
    }

    let ak = env_lookup("AWS_ACCESS_KEY_ID").and_then(|v| trim_non_empty(Some(&v)));
    let sk = env_lookup("AWS_SECRET_ACCESS_KEY").and_then(|v| trim_non_empty(Some(&v)));
    if ak.is_some() && sk.is_some() {
        return Ok(None);
    }

    match remote_state {
        ActiveRemoteState::Configured(summary) => match summary.read_only {
            Some(true) => Ok(Some((PUBLIC_CDN_ACCESS_KEY, PUBLIC_CDN_SECRET_KEY))),
            Some(false) if public_flag => Err(
                "cannot use `--public` with a read-write remote (`remote_readonly = false`); re-run `nv cache setup --public` first"
                    .into(),
            ),
            _ => Ok(None),
        },
        ActiveRemoteState::DisabledByEmptyEnv | ActiveRemoteState::Unconfigured => Ok(None),
    }
}

fn toml_string_literal(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let code = u32::from(c);
                if code <= 0xFFFF {
                    out.push_str(&format!("\\u{code:04X}"));
                } else {
                    out.push_str(&format!("\\U{code:08X}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn render_kache_config_toml(spec: &RemoteCacheSpec) -> String {
    let mut out = String::from(
        "# Generated by `nv cache setup` — S3/R2 remote kache CDN configuration.\n\
[cache]\n",
    );
    out.push_str(&format!("remote_readonly = {}\n\n", spec.read_only));
    out.push_str("[cache.remote]\n");
    out.push_str("type = \"s3\"\n");
    out.push_str(&format!("bucket = {}\n", toml_string_literal(&spec.bucket)));
    out.push_str(&format!("region = {}\n", toml_string_literal(&spec.region)));
    out.push_str(&format!(
        "endpoint = {}\n",
        toml_string_literal(&spec.endpoint)
    ));
    if !spec.prefix.is_empty() {
        out.push_str(&format!("prefix = {}\n", toml_string_literal(&spec.prefix)));
    }
    out
}

fn merge_kache_config_toml(existing: &str, spec: &RemoteCacheSpec) -> Result<String, String> {
    let mut doc: toml::Table =
        toml::from_str(existing).map_err(|e| format!("invalid existing kache TOML: {e}"))?;

    let cache_val = doc
        .entry("cache".to_owned())
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let cache_tbl = cache_val
        .as_table_mut()
        .ok_or_else(|| "existing `[cache]` entry is not a TOML table".to_owned())?;
    cache_tbl.insert(
        "remote_readonly".to_owned(),
        toml::Value::Boolean(spec.read_only),
    );

    let remote_val = cache_tbl
        .entry("remote".to_owned())
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let remote_tbl = remote_val
        .as_table_mut()
        .ok_or_else(|| "existing `[cache.remote]` entry is not a TOML table".to_owned())?;
    remote_tbl.insert("type".to_owned(), toml::Value::String("s3".to_owned()));
    remote_tbl.insert("bucket".to_owned(), toml::Value::String(spec.bucket.clone()));
    remote_tbl.insert("region".to_owned(), toml::Value::String(spec.region.clone()));
    remote_tbl.insert(
        "endpoint".to_owned(),
        toml::Value::String(spec.endpoint.clone()),
    );
    if spec.prefix.is_empty() {
        remote_tbl.remove("prefix");
    } else {
        remote_tbl.insert("prefix".to_owned(), toml::Value::String(spec.prefix.clone()));
    }

    toml::to_string_pretty(&doc).map_err(|e| format!("failed to serialize kache TOML: {e}"))
}

pub(crate) fn write_kache_config(dest: &Path, spec: &RemoteCacheSpec) -> Result<(), String> {
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    let body = if dest.is_file() {
        let existing = fs::read_to_string(dest)
            .map_err(|e| format!("failed to read '{}': {e}", dest.display()))?;
        merge_kache_config_toml(&existing, spec)
            .map_err(|e| format!("cannot update '{}': {e}", dest.display()))?
    } else {
        render_kache_config_toml(spec)
    };
    fs::write(dest, body).map_err(|e| format!("failed to write '{}': {e}", dest.display()))
}

pub(crate) fn default_user_kache_config_path_for_os(
    is_windows: bool,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> PathBuf {
    if is_windows {
        if let Some(appdata) = env_lookup("APPDATA").and_then(|v| trim_non_empty(Some(&v))) {
            return PathBuf::from(appdata).join("kache").join("config.toml");
        }
        if let Some(profile) = env_lookup("USERPROFILE").and_then(|v| trim_non_empty(Some(&v))) {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Roaming")
                .join("kache")
                .join("config.toml");
        }
    }
    if let Some(xdg) = env_lookup("XDG_CONFIG_HOME").and_then(|v| trim_non_empty(Some(&v))) {
        return PathBuf::from(xdg).join("kache").join("config.toml");
    }
    if let Some(home) = env_lookup("HOME")
        .or_else(|| env_lookup("USERPROFILE"))
        .and_then(|v| trim_non_empty(Some(&v)))
    {
        return PathBuf::from(home).join(".config").join("kache").join("config.toml");
    }
    PathBuf::from(".config").join("kache").join("config.toml")
}

pub(crate) fn default_user_kache_config_path_with(
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> PathBuf {
    default_user_kache_config_path_for_os(cfg!(windows), env_lookup)
}

pub(crate) fn resolve_global_kache_config_path() -> PathBuf {
    if let Some(path) = probe_tool("kache", &["config", "path", "--global"])
        && !path.is_empty()
    {
        return PathBuf::from(path);
    }
    default_user_kache_config_path_with(&|k| env::var(k).ok())
}

pub(crate) fn user_cargo_config_path_with(
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    let cargo_home = env_lookup("CARGO_HOME")
        .and_then(|v| trim_non_empty(Some(&v)))
        .map(PathBuf::from)
        .or_else(|| {
            env_lookup("HOME")
                .or_else(|| env_lookup("USERPROFILE"))
                .and_then(|v| trim_non_empty(Some(&v)))
                .map(|h| PathBuf::from(h).join(".cargo"))
        })?;
    let toml_path = cargo_home.join("config.toml");
    if toml_path.is_file() {
        return Some(toml_path);
    }
    let legacy_path = cargo_home.join("config");
    if legacy_path.is_file() {
        return Some(legacy_path);
    }
    Some(toml_path)
}

pub(crate) fn build_pull_args(all: bool) -> Vec<&'static str> {
    if all {
        vec!["sync", "--pull", "--all", "--allow-partial"]
    } else {
        vec!["sync", "--pull", "--workspace", "--allow-partial"]
    }
}

fn run_cache_status() -> Result<(), String> {
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let env_lookup = |k: &str| env::var(k).ok();
    let cargo_cfg = user_cargo_config_path_with(&env_lookup);
    let user_kache_cfg = resolve_global_kache_config_path();
    let rustc_ver = probe_tool("rustc", &["--version"]);
    let kache_ver = probe_tool("kache", &["--version"]);

    println!("Native View Engine — Remote Cargo Cache Status\n");
    for line in format_cache_doctor_lines(
        &cwd,
        cargo_cfg.as_deref(),
        Some(&user_kache_cfg),
        rustc_ver.as_deref(),
        kache_ver.as_deref(),
        &env_lookup,
    ) {
        println!("{line}");
    }
    Ok(())
}

fn run_cache_setup(
    scope: CacheScope,
    endpoint: Option<&str>,
    bucket: Option<&str>,
    region: Option<&str>,
    prefix: Option<&str>,
    read_write: bool,
    public: bool,
) -> Result<(), String> {
    let env_lookup = |k: &str| env::var(k).ok();
    let spec = resolve_remote_cache_spec(
        endpoint,
        bucket,
        region,
        prefix,
        read_write,
        public,
        &env_lookup,
    )?;
    let dest = match scope {
        CacheScope::Project => env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(".kache.toml"),
        CacheScope::Global => resolve_global_kache_config_path(),
    };
    write_kache_config(&dest, &spec)?;
    let mode = if public {
        "public read-only"
    } else if spec.read_only {
        "read-only"
    } else {
        "read-write"
    };
    println!(
        "Wrote {mode} kache remote config to {} (bucket={}, endpoint={}, region={}, prefix={})",
        dest.display(),
        spec.bucket,
        spec.endpoint,
        spec.region,
        spec.prefix
    );
    if public {
        println!(
            "Zero-secret public Edge CDN usage:\n  export AWS_ACCESS_KEY_ID={PUBLIC_CDN_ACCESS_KEY} AWS_SECRET_ACCESS_KEY={PUBLIC_CDN_SECRET_KEY}\n  # Or pull directly without exporting env vars: `nv cache pull --public` (or `NV_CACHE_PUBLIC=1`)."
        );
    }
    Ok(())
}

fn run_cache_pull(all: bool, public: bool) -> Result<(), String> {
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let env_lookup = |k: &str| env::var(k).ok();
    let user_kache_cfg = resolve_global_kache_config_path();
    let remote_state = resolve_active_remote_state(&cwd, Some(&user_kache_cfg), &env_lookup);
    let public_creds = resolve_pull_public_credentials(public, &remote_state, &env_lookup)?;

    let args = build_pull_args(all);
    let mut cmd = ProcessCommand::new("kache");
    cmd.args(&args);
    if let Some((access_key, secret_key)) = public_creds {
        cmd.env("AWS_ACCESS_KEY_ID", access_key)
            .env("AWS_SECRET_ACCESS_KEY", secret_key);
    }
    let status = cmd.status().map_err(|e| {
        format!(
            "failed to invoke `kache {}`: {e} (is `kache` installed in PATH?)",
            args.join(" ")
        )
    })?;
    if !status.success() {
        return Err(format!(
            "`kache {}` exited with status {}",
            args.join(" "),
            status
                .code()
                .map_or_else(|| "signal".to_owned(), |c| c.to_string())
        ));
    }
    Ok(())
}
