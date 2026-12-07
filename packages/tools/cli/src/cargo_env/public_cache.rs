//! Automatic default public GHCR OCI `kache` environment wiring for `nv build`, `nv dev`, and `nv run`.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::OnceLock;

use super::sdk::default_cache_root;

/// Official public GitHub Container Registry OCI repository for Native View Engine's
/// zero-auth read-only Cargo build cache.
pub const DEFAULT_PUBLIC_OCI_REPOSITORY: &str = "ghcr.io/nativeview/kache-cache";

/// Default key prefix shared across OCI and S3/R2 remote caches.
pub const DEFAULT_CACHE_PREFIX: &str = "nativeview/v1";

/// Environment opt-out disabling automatic public remote cache activation in `nv`.
pub const ENV_NO_REMOTE_CACHE: &str = "NV_NO_REMOTE_CACHE";

/// Auto-generated public read-only OCI config filename under the user NativeView cache root.
pub const PUBLIC_OCI_CONFIG_FILENAME: &str = "kache-public-oci.toml";

/// OCI credential env vars that must never be exported as empty strings (empty values break kache).
pub const KACHE_OCI_AUTH_ENV_VARS: [&str; 3] = [
    "KACHE_OCI_USERNAME",
    "KACHE_OCI_PASSWORD",
    "KACHE_OCI_TOKEN",
];

/// Computed default public cache environment mutation to apply to a Cargo subprocess.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicCacheEnv {
    /// Path to the materialized read-only OCI `kache` config file.
    pub kache_config: PathBuf,
    /// Whether `RUSTC_WRAPPER=kache` should be exported on the child process.
    pub set_rustc_wrapper: bool,
    /// Empty `KACHE_OCI_*` env vars to strip so kache performs anonymous pulls cleanly.
    pub unset_empty_oci_vars: Vec<&'static str>,
}

/// Returns `true` when an environment variable value is `"1"`, `"true"`, or `"yes"` (ASCII case-insensitive).
pub fn is_env_truthy(raw: Option<&str>) -> bool {
    raw.map(str::trim).is_some_and(|v| {
        v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes")
    })
}

/// Walks `start` and its ancestors for a regular file named `filename`.
pub fn find_ancestor_file(start: &Path, filename: &str) -> Option<PathBuf> {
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

/// Trims an optional string and returns `Some(owned)` only when non-empty.
pub fn trim_non_empty(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

/// Resolves the platform-native default user kache `config.toml` path for `is_windows`.
pub fn default_user_kache_config_path_for_os(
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

/// Resolves the default user kache `config.toml` path for the current target OS.
pub fn default_user_kache_config_path_with(
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> PathBuf {
    default_user_kache_config_path_for_os(cfg!(windows), env_lookup)
}

fn wrapper_is_kache(wrapper: &str) -> bool {
    Path::new(wrapper.trim())
        .file_stem()
        .and_then(OsStr::to_str)
        .is_some_and(|stem| stem.eq_ignore_ascii_case("kache"))
}

struct InheritedCacheSettings {
    has_remote: bool,
    local_max_size: Option<toml::Value>,
    modified_input_guard: Option<toml::Value>,
}

fn inspect_global_kache_config(path: Option<&Path>) -> InheritedCacheSettings {
    let mut settings = InheritedCacheSettings {
        has_remote: false,
        local_max_size: None,
        modified_input_guard: None,
    };
    let Some(cfg_path) = path else {
        return settings;
    };
    let Ok(raw) = fs::read_to_string(cfg_path) else {
        return settings;
    };
    let Ok(doc) = toml::from_str::<toml::Table>(&raw) else {
        return settings;
    };
    let Some(cache) = doc.get("cache").and_then(toml::Value::as_table) else {
        return settings;
    };
    if let Some(remote) = cache.get("remote").and_then(toml::Value::as_table)
        && !remote.is_empty()
    {
        settings.has_remote = true;
        return settings;
    }
    settings.local_max_size = cache.get("local_max_size").cloned();
    settings.modified_input_guard = cache.get("modified_input_guard").cloned();
    settings
}

fn render_public_oci_config_toml(
    local_max_size: Option<&toml::Value>,
    modified_input_guard: Option<&toml::Value>,
) -> String {
    let mut out = String::from(
        "# Auto-generated by `nv` — public read-only GHCR OCI cache (opt out: NV_NO_REMOTE_CACHE=1).\n\
[cache]\n\
remote_readonly = true\n",
    );
    if let Some(v) = local_max_size {
        out.push_str(&format!("local_max_size = {v}\n"));
    }
    if let Some(v) = modified_input_guard {
        out.push_str(&format!("modified_input_guard = {v}\n"));
    }
    out.push_str(&format!(
        "\n[cache.remote]\n\
type = \"oci\"\n\
repository = \"{DEFAULT_PUBLIC_OCI_REPOSITORY}\"\n\
prefix = \"{DEFAULT_CACHE_PREFIX}\"\n"
    ));
    out
}

/// Pure, testable planner for automatic public read-only GHCR OCI `kache` activation.
///
/// Materializes `<cache_root>/kache-public-oci.toml` (inheriting `local_max_size` and
/// `modified_input_guard` from `user_kache_config_path` when present) and returns the
/// environment overrides to apply to a Cargo subprocess, or `None` when opted out,
/// `kache` is unavailable, or a user/project/CI remote is already configured.
pub fn prepare_default_public_cache_env_with(
    working_dir: &Path,
    user_kache_config_path: Option<&Path>,
    cache_root: &Path,
    kache_available: bool,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> Option<PublicCacheEnv> {
    if !kache_available {
        return None;
    }
    if is_env_truthy(env_lookup(ENV_NO_REMOTE_CACHE).as_deref())
        || is_env_truthy(env_lookup("KACHE_DISABLED").as_deref())
    {
        return None;
    }
    if env_lookup("KACHE_CONFIG")
        .as_deref()
        .is_some_and(|v| !v.trim().is_empty())
    {
        return None;
    }
    // Respect both active S3 env overrides and explicitly empty `KACHE_S3_BUCKET=""` disable.
    if env_lookup("KACHE_S3_BUCKET").is_some() {
        return None;
    }
    if env_lookup("KACHE_S3_ENDPOINT")
        .as_deref()
        .is_some_and(|v| !v.trim().is_empty())
    {
        return None;
    }

    let set_rustc_wrapper = match env_lookup("RUSTC_WRAPPER") {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() || !wrapper_is_kache(trimmed) {
                return None;
            }
            false
        }
        None => {
            if let Some(raw) = env_lookup("CARGO_BUILD_RUSTC_WRAPPER") {
                let trimmed = raw.trim();
                if !trimmed.is_empty() && !wrapper_is_kache(trimmed) {
                    return None;
                }
            }
            true
        }
    };

    if find_ancestor_file(working_dir, ".kache.toml").is_some() {
        return None;
    }

    let inherited = inspect_global_kache_config(user_kache_config_path);
    if inherited.has_remote {
        return None;
    }

    let config_path = cache_root.join(PUBLIC_OCI_CONFIG_FILENAME);
    let rendered = render_public_oci_config_toml(
        inherited.local_max_size.as_ref(),
        inherited.modified_input_guard.as_ref(),
    );
    let needs_write = fs::read_to_string(&config_path).ok().as_deref() != Some(rendered.as_str());
    if needs_write {
        if let Some(parent) = config_path.parent()
            && fs::create_dir_all(parent).is_err()
        {
            return None;
        }
        if fs::write(&config_path, &rendered).is_err() {
            return None;
        }
    }

    let unset_empty_oci_vars = KACHE_OCI_AUTH_ENV_VARS
        .into_iter()
        .filter(|var| env_lookup(var).as_deref().is_some_and(|v| v.trim().is_empty()))
        .collect();

    Some(PublicCacheEnv {
        kache_config: config_path,
        set_rustc_wrapper,
        unset_empty_oci_vars,
    })
}

fn kache_in_path() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        ProcessCommand::new("kache")
            .arg("--version")
            .output()
            .is_ok_and(|out| out.status.success())
    })
}

fn resolved_global_kache_config_path() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        if let Ok(out) = ProcessCommand::new("kache")
            .args(["config", "path", "--global"])
            .output()
            && out.status.success()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(line) = text.lines().next().map(str::trim).filter(|s| !s.is_empty()) {
                return PathBuf::from(line);
            }
        }
        default_user_kache_config_path_with(&|k| env::var(k).ok())
    })
}

/// Applies the default public read-only GHCR OCI `kache` configuration to `cmd` when `kache` is
/// installed and no user/project/CI remote or opt-out (`NV_NO_REMOTE_CACHE=1`) is active.
pub fn apply_default_public_cache_env(cmd: &mut ProcessCommand, working_dir: &Path) {
    let env_lookup = |k: &str| env::var(k).ok();
    let cache_root = default_cache_root();
    let user_cfg = resolved_global_kache_config_path();
    let Some(cfg) = prepare_default_public_cache_env_with(
        working_dir,
        Some(user_cfg),
        &cache_root,
        kache_in_path(),
        &env_lookup,
    ) else {
        return;
    };
    cmd.env("KACHE_CONFIG", &cfg.kache_config);
    if cfg.set_rustc_wrapper {
        cmd.env("RUSTC_WRAPPER", "kache");
    }
    for var in cfg.unset_empty_oci_vars {
        cmd.env_remove(var);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(1);

    fn mk_tmp(tag: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "nv-pub-cache-test-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn env_map(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |k: &str| map.get(k).cloned()
    }

    #[test]
    fn enables_default_public_oci_and_inherits_local_global_settings() {
        let tmp = mk_tmp("default");
        let work_dir = tmp.join("app");
        let cache_root = tmp.join("cache");
        let global_cfg = tmp.join("kache-global.toml");
        fs::create_dir_all(&work_dir).unwrap();
        fs::write(
            &global_cfg,
            r#"[cache]
local_max_size = "32GB"
modified_input_guard = true
"#,
        )
        .unwrap();

        let env = prepare_default_public_cache_env_with(
            &work_dir,
            Some(&global_cfg),
            &cache_root,
            true,
            &env_map(&[("KACHE_OCI_PASSWORD", "")]),
        )
        .expect("must enable default public OCI cache");

        assert_eq!(env.kache_config, cache_root.join(PUBLIC_OCI_CONFIG_FILENAME));
        assert!(env.set_rustc_wrapper);
        assert_eq!(env.unset_empty_oci_vars, vec!["KACHE_OCI_PASSWORD"]);

        let body = fs::read_to_string(&env.kache_config).unwrap();
        let parsed: toml::Table = toml::from_str(&body).expect("valid TOML");
        assert_eq!(parsed["cache"]["remote_readonly"].as_bool(), Some(true));
        assert_eq!(parsed["cache"]["local_max_size"].as_str(), Some("32GB"));
        assert_eq!(parsed["cache"]["modified_input_guard"].as_bool(), Some(true));
        assert_eq!(parsed["cache"]["remote"]["type"].as_str(), Some("oci"));
        assert_eq!(
            parsed["cache"]["remote"]["repository"].as_str(),
            Some(DEFAULT_PUBLIC_OCI_REPOSITORY)
        );
        assert_eq!(
            parsed["cache"]["remote"]["prefix"].as_str(),
            Some(DEFAULT_CACHE_PREFIX)
        );

        // When RUSTC_WRAPPER is already kache, keep it without overwriting.
        let already_kache = prepare_default_public_cache_env_with(
            &work_dir,
            Some(&global_cfg),
            &cache_root,
            true,
            &env_map(&[("RUSTC_WRAPPER", "/opt/homebrew/bin/kache")]),
        )
        .expect("must still attach KACHE_CONFIG");
        assert!(!already_kache.set_rustc_wrapper);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn respects_opt_outs_existing_remotes_project_kache_and_custom_wrappers() {
        let tmp = mk_tmp("skip");
        let work_dir = tmp.join("app");
        let cache_root = tmp.join("cache");
        let global_cfg = tmp.join("kache-global.toml");
        fs::create_dir_all(&work_dir).unwrap();

        // Missing kache binary.
        assert!(
            prepare_default_public_cache_env_with(&work_dir, None, &cache_root, false, &env_map(&[]))
                .is_none()
        );
        // Explicit opt-outs and existing env overrides.
        for pair in [
            ("NV_NO_REMOTE_CACHE", "1"),
            ("NV_NO_REMOTE_CACHE", "true"),
            ("KACHE_DISABLED", "1"),
            ("KACHE_CONFIG", "/tmp/ci.toml"),
            ("KACHE_S3_BUCKET", "my-bucket"),
            ("KACHE_S3_BUCKET", ""),
            ("KACHE_S3_ENDPOINT", "https://r2.example.test"),
            ("RUSTC_WRAPPER", ""),
            ("RUSTC_WRAPPER", "sccache"),
            ("CARGO_BUILD_RUSTC_WRAPPER", "sccache"),
        ] {
            assert!(
                prepare_default_public_cache_env_with(
                    &work_dir,
                    None,
                    &cache_root,
                    true,
                    &env_map(&[pair]),
                )
                .is_none(),
                "must skip when {pair:?} is set"
            );
        }

        // User already has a `[cache.remote]` in global config.
        fs::write(
            &global_cfg,
            "[cache]\nremote_readonly = true\n\n[cache.remote]\ntype = \"s3\"\nbucket = \"mine\"\n",
        )
        .unwrap();
        assert!(
            prepare_default_public_cache_env_with(
                &work_dir,
                Some(&global_cfg),
                &cache_root,
                true,
                &env_map(&[]),
            )
            .is_none()
        );

        // Project has `.kache.toml` in cwd or ancestor.
        let nested = work_dir.join("crates").join("sub");
        fs::create_dir_all(&nested).unwrap();
        fs::write(work_dir.join(".kache.toml"), "[cache]\nremote_readonly = true\n").unwrap();
        assert!(
            prepare_default_public_cache_env_with(&nested, None, &cache_root, true, &env_map(&[]))
                .is_none()
        );

        assert!(!cache_root.join(PUBLIC_OCI_CONFIG_FILENAME).exists());
        let _ = fs::remove_dir_all(&tmp);
    }
}
