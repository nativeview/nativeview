//! `nv cache status|setup|pull` — remote OCI (default: public GHCR) & S3/R2 `kache` build cache management.

mod config;
mod inspect;
#[cfg(test)]
mod tests;

use std::env;
use std::path::PathBuf;
use std::process::Command as ProcessCommand;

use clap::{Subcommand, ValueEnum};

pub(crate) use config::{render_rust_toolchain_toml, write_kache_config};
#[cfg(test)]
pub(crate) use config::render_kache_config_toml;

pub(crate) use crate::cargo_env::{
    default_user_kache_config_path_with, is_env_truthy, DEFAULT_CACHE_PREFIX,
    KACHE_OCI_AUTH_ENV_VARS,
};
#[cfg(test)]
pub(crate) use crate::cargo_env::default_user_kache_config_path_for_os;
use crate::doctor::probe_tool;

pub(crate) use inspect::{
    detect_empty_oci_env_vars, format_cache_doctor_lines, resolve_active_remote_state,
    ActiveRemoteState,
};
#[cfg(test)]
pub(crate) use inspect::{
    check_toolchain_parity, detect_non_portable_rustflags_in_toml, read_rust_toolchain_channel,
};

/// Official public GitHub Container Registry OCI package for Native View Engine's
/// zero-auth read-only Cargo build cache.
pub(crate) const DEFAULT_PUBLIC_OCI_REPOSITORY: &str =
    crate::cargo_env::DEFAULT_PUBLIC_OCI_REPOSITORY;

/// Single-source pinned Rust toolchain channel matching root `rust-toolchain.toml`.
pub(crate) const PINNED_RUST_CHANNEL: &str = "1.98.1";
pub(crate) const DEFAULT_CACHE_REGION: &str = "auto";

pub(crate) const ENV_PINNED_RUST_CHANNEL: &str = "NV_PINNED_RUST_CHANNEL";
pub(crate) const ENV_CACHE_OCI_REPOSITORY: &str = "NV_CACHE_OCI_REPOSITORY";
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
    /// Write a kache remote config (defaults to zero-auth read-only OCI `ghcr.io/nativeview/kache-cache`, or self-hosted S3/R2 when `--endpoint` + `--bucket` are supplied).
    Setup {
        /// Target config scope (`global` writes user `config.toml` for workspace + third-party deps; `project` writes `.kache.toml`).
        #[arg(long, value_enum, default_value_t = CacheScope::Global)]
        scope: CacheScope,
        /// OCI repository (falls back to `NV_CACHE_OCI_REPOSITORY`, default `ghcr.io/nativeview/kache-cache` when no S3 flags/env are given).
        #[arg(long, conflicts_with_all = ["endpoint", "bucket", "region"])]
        oci_repository: Option<String>,
        /// Self-hosted S3/R2 endpoint URL (falls back to `NV_CACHE_ENDPOINT`).
        #[arg(long)]
        endpoint: Option<String>,
        /// Self-hosted S3/R2 bucket name (falls back to `NV_CACHE_BUCKET`).
        #[arg(long)]
        bucket: Option<String>,
        /// Self-hosted S3 region (falls back to `NV_CACHE_REGION`, default `auto`).
        #[arg(long)]
        region: Option<String>,
        /// Key prefix inside the OCI repository or S3 bucket (falls back to `NV_CACHE_PREFIX`, default `nativeview/v1`).
        #[arg(long)]
        prefix: Option<String>,
        /// Enable remote uploads (`remote_readonly = false`); defaults to read-only.
        #[arg(long, default_value_t = false, conflicts_with = "public")]
        read_write: bool,
        /// Configure zero-secret public read-only mode (default for OCI; for S3/R2 Worker Edge CDN, prefers `NV_CACHE_PUBLIC_ENDPOINT`).
        #[arg(long, default_value_t = false, conflicts_with = "read_write")]
        public: bool,
    },
    /// Pull prebuilt artifacts from the configured remote cache (on-demand info for OCI; `kache sync --pull` for S3 or `--all`).
    Pull {
        /// Pull all remote artifacts instead of scoping to the current workspace (`kache sync --pull --all --allow-partial`).
        #[arg(long, default_value_t = false)]
        all: bool,
        /// Automatically pass dummy public credentials (`AWS_ACCESS_KEY_ID=public` / `AWS_SECRET_ACCESS_KEY=public`) when pulling from a read-only S3/Worker Edge CDN with no AWS credentials in the environment (also enabled via `NV_CACHE_PUBLIC=1`).
        #[arg(long, default_value_t = false)]
        public: bool,
    },
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct SetupSpecInput<'a> {
    pub oci_repository: Option<&'a str>,
    pub endpoint: Option<&'a str>,
    pub bucket: Option<&'a str>,
    pub region: Option<&'a str>,
    pub prefix: Option<&'a str>,
    pub read_write: bool,
    pub public: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RemoteCacheBackend {
    Oci {
        repository: String,
    },
    S3 {
        endpoint: String,
        bucket: String,
        region: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemoteCacheSpec {
    pub backend: RemoteCacheBackend,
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
    pub remote_type: Option<String>,
    pub repository: Option<String>,
    pub bucket: Option<String>,
    pub endpoint: Option<String>,
    pub region: Option<String>,
    pub prefix: Option<String>,
    pub read_only: Option<bool>,
}

impl KacheRemoteSummary {
    pub(crate) fn is_oci(&self) -> bool {
        self.remote_type
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("oci"))
            || (self.repository.is_some() && self.bucket.is_none())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CachePullPlan {
    OciOnDemand {
        repository: String,
    },
    InvokeKache {
        args: Vec<&'static str>,
        public_s3_creds: Option<(&'static str, &'static str)>,
    },
}

pub(crate) fn cmd_cache(action: CacheAction) {
    let res = match action {
        CacheAction::Status => run_cache_status(),
        CacheAction::Setup {
            scope,
            oci_repository,
            endpoint,
            bucket,
            region,
            prefix,
            read_write,
            public,
        } => run_cache_setup(
            scope,
            SetupSpecInput {
                oci_repository: oci_repository.as_deref(),
                endpoint: endpoint.as_deref(),
                bucket: bucket.as_deref(),
                region: region.as_deref(),
                prefix: prefix.as_deref(),
                read_write,
                public,
            },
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

pub(crate) fn trim_non_empty(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn validate_oci_repository(repo: &str) -> Result<(), String> {
    if repo.is_empty()
        || repo.contains("://")
        || !repo.contains('/')
        || repo.starts_with('/')
        || repo.ends_with('/')
        || repo.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!(
            "invalid OCI repository '{repo}': expected '<registry>/<owner>/<package>' (e.g. '{DEFAULT_PUBLIC_OCI_REPOSITORY}')"
        ));
    }
    Ok(())
}

pub(crate) fn resolve_remote_cache_spec(
    input: SetupSpecInput<'_>,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<RemoteCacheSpec, String> {
    if input.public && input.read_write {
        return Err("cannot combine `--public` with `--read-write`; public remote caches are strictly read-only".into());
    }

    let cli_oci = trim_non_empty(input.oci_repository);
    let cli_endpoint = trim_non_empty(input.endpoint);
    let cli_bucket = trim_non_empty(input.bucket);
    let cli_region = trim_non_empty(input.region);
    let has_s3_cli = cli_endpoint.is_some() || cli_bucket.is_some() || cli_region.is_some();

    if cli_oci.is_some() && has_s3_cli {
        return Err(
            "cannot combine `--oci-repository` with S3/R2 flags (`--endpoint`, `--bucket`, `--region`)"
                .into(),
        );
    }

    let prefix = trim_non_empty(input.prefix)
        .or_else(|| env_lookup(ENV_CACHE_PREFIX).and_then(|v| trim_non_empty(Some(&v))))
        .unwrap_or_else(|| DEFAULT_CACHE_PREFIX.to_owned());
    let read_only = input.public || !input.read_write;

    let env_oci = env_lookup(ENV_CACHE_OCI_REPOSITORY).and_then(|v| trim_non_empty(Some(&v)));
    let env_s3_endpoint = if input.public {
        env_lookup(ENV_CACHE_PUBLIC_ENDPOINT)
            .and_then(|v| trim_non_empty(Some(&v)))
            .or_else(|| env_lookup(ENV_CACHE_ENDPOINT).and_then(|v| trim_non_empty(Some(&v))))
    } else {
        env_lookup(ENV_CACHE_ENDPOINT).and_then(|v| trim_non_empty(Some(&v)))
    };
    let env_s3_bucket = env_lookup(ENV_CACHE_BUCKET).and_then(|v| trim_non_empty(Some(&v)));

    let use_s3 = cli_oci.is_none()
        && (has_s3_cli || (env_oci.is_none() && (env_s3_endpoint.is_some() || env_s3_bucket.is_some())));

    if !use_s3 {
        let repository = cli_oci
            .or(env_oci)
            .unwrap_or_else(|| DEFAULT_PUBLIC_OCI_REPOSITORY.to_owned());
        validate_oci_repository(&repository)?;
        return Ok(RemoteCacheSpec {
            backend: RemoteCacheBackend::Oci { repository },
            prefix,
            read_only,
        });
    }

    let resolved_endpoint = cli_endpoint.or(env_s3_endpoint);
    let resolved_bucket = cli_bucket.or(env_s3_bucket);

    let mut missing = Vec::new();
    if resolved_endpoint.is_none() {
        if input.public {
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
            "S3/R2 remote cache configuration requires {}; omit S3 flags to use the default public OCI cache ({DEFAULT_PUBLIC_OCI_REPOSITORY})",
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

    let region = cli_region
        .or_else(|| env_lookup(ENV_CACHE_REGION).and_then(|v| trim_non_empty(Some(&v))))
        .unwrap_or_else(|| DEFAULT_CACHE_REGION.to_owned());

    Ok(RemoteCacheSpec {
        backend: RemoteCacheBackend::S3 {
            endpoint,
            bucket,
            region,
        },
        prefix,
        read_only,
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

    if let ActiveRemoteState::Configured(summary) = remote_state
        && summary.is_oci()
    {
        // Public OCI pulls are truly anonymous; never inject S3 dummy credentials.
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

pub(crate) fn plan_cache_pull(
    all: bool,
    public: bool,
    remote_state: &ActiveRemoteState,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<CachePullPlan, String> {
    if let ActiveRemoteState::Configured(summary) = remote_state
        && summary.is_oci()
        && !all
    {
        return Ok(CachePullPlan::OciOnDemand {
            repository: summary
                .repository
                .clone()
                .unwrap_or_else(|| DEFAULT_PUBLIC_OCI_REPOSITORY.to_owned()),
        });
    }
    let public_s3_creds = resolve_pull_public_credentials(public, remote_state, env_lookup)?;
    Ok(CachePullPlan::InvokeKache {
        args: build_pull_args(all),
        public_s3_creds,
    })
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

fn run_cache_setup(scope: CacheScope, input: SetupSpecInput<'_>) -> Result<(), String> {
    let env_lookup = |k: &str| env::var(k).ok();
    let spec = resolve_remote_cache_spec(input, &env_lookup)?;
    let dest = match scope {
        CacheScope::Project => env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(".kache.toml"),
        CacheScope::Global => resolve_global_kache_config_path(),
    };
    write_kache_config(&dest, &spec)?;
    let mode = if input.public {
        "public read-only"
    } else if spec.read_only {
        "read-only"
    } else {
        "read-write"
    };
    match &spec.backend {
        RemoteCacheBackend::Oci { repository } => {
            println!(
                "Wrote {mode} OCI kache remote config to {} (type=oci, repository={repository}, prefix={})",
                dest.display(),
                spec.prefix
            );
            if spec.read_only {
                println!(
                    "Zero-auth public GHCR pulls are active automatically during `cargo build` (leave KACHE_OCI_* unset)."
                );
            }
        }
        RemoteCacheBackend::S3 {
            endpoint,
            bucket,
            region,
        } => {
            println!(
                "Wrote {mode} kache remote config to {} (type=s3, bucket={bucket}, endpoint={endpoint}, region={region}, prefix={})",
                dest.display(),
                spec.prefix
            );
            if input.public {
                println!(
                    "Zero-secret public Edge CDN usage:\n  export AWS_ACCESS_KEY_ID={PUBLIC_CDN_ACCESS_KEY} AWS_SECRET_ACCESS_KEY={PUBLIC_CDN_SECRET_KEY}\n  # Or pull directly without exporting env vars: `nv cache pull --public` (or `NV_CACHE_PUBLIC=1`)."
                );
            }
        }
    }
    Ok(())
}

fn run_cache_pull(all: bool, public: bool) -> Result<(), String> {
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let env_lookup = |k: &str| env::var(k).ok();
    let user_kache_cfg = resolve_global_kache_config_path();
    let remote_state = resolve_active_remote_state(&cwd, Some(&user_kache_cfg), &env_lookup);

    let empty_oci = detect_empty_oci_env_vars(&env_lookup);
    if !empty_oci.is_empty() {
        eprintln!(
            "warning: empty env var(s) {} break kache OCI remotes; unset them for anonymous public pulls",
            empty_oci.join(", ")
        );
    }

    match plan_cache_pull(all, public, &remote_state, &env_lookup)? {
        CachePullPlan::OciOnDemand { repository } => {
            println!(
                "OCI remote ({repository}) fetches exact crate artifacts automatically on demand during `cargo build` (O(1) per crate; OCI has no prefix listing).\nRun `cargo build` / `nv dev` / `nv build` directly, or pass `--all` to explicitly invoke `kache sync --pull --all --allow-partial`."
            );
            Ok(())
        }
        CachePullPlan::InvokeKache {
            args,
            public_s3_creds,
        } => {
            let mut cmd = ProcessCommand::new("kache");
            cmd.args(&args);
            if let Some((access_key, secret_key)) = public_s3_creds {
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
    }
}
