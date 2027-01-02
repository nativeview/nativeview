//! A place of its own for what a Cargo build leaves behind.
//!
//! Cargo puts the finished file of a crate at `target/<triple>/<profile>/<name>`, whatever its
//! features, flags, or toolchain are. So `nv build -t web` beside `nv dev`, or two builds with
//! different `RUSTFLAGS`, can replace each other's file between the end of one build and the moment
//! its file is read. Here every distinct build configuration gets a `--target-dir` of its own
//! under `<target_dir>/nv-artifacts/<key>`, which Cargo fills while holding its lock. Compiled
//! intermediates stay in Cargo's shared `CARGO_BUILD_BUILD_DIR`, so nothing is compiled twice, and
//! stale output directories are pruned once old and beyond the retention cap.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use nativeview_hash::xxh64;

const ARTIFACTS_SUBDIR: &str = "nv-artifacts";
const LAST_USED_MARKER: &str = ".last-used";
const MAX_KEPT_OUTPUT_DIRS: usize = 16;
const MIN_PRUNE_AGE: Duration = Duration::from_secs(30 * 60);

/// Has `cmd` leave its finished files in `<target_dir>/nv-artifacts/<key>` while keeping compiled
/// intermediates in Cargo's shared `CARGO_BUILD_BUILD_DIR`.
///
/// The directory key hashes `cmd`'s program, working directory, arguments, `trailing_args` (such as
/// flags appended after `--`), every effective build-affecting environment variable (both explicit
/// on `cmd` and inherited from the process), and the resolved `rustc -vV` toolchain fingerprint.
///
/// Preserves the caller's `CARGO_TARGET_DIR` (never overwriting it) and changes nothing with Cargo
/// versions before 1.91 that have no separate `build_directory`.
pub fn give_own_output_dir(
    cmd: &mut ProcessCommand,
    working_dir: &Path,
    target_dir: Option<&Path>,
    trailing_args: &[String],
) {
    let inherited: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    let cwd = std::env::current_dir().ok();
    give_own_output_dir_with_env(cmd, working_dir, target_dir, trailing_args, &inherited, cwd.as_deref());
}

fn give_own_output_dir_with_env(
    cmd: &mut ProcessCommand,
    working_dir: &Path,
    target_dir: Option<&Path>,
    trailing_args: &[String],
    inherited_env: &[(OsString, OsString)],
    process_cwd: Option<&Path>,
) {
    let cmd_args: Vec<OsString> = cmd.get_args().map(OsStr::to_os_string).collect();
    let parsed = parse_cargo_cli_context(&cmd_args);
    let (effective_env, explicit_keys) = merge_effective_env(inherited_env, cmd);

    let target_env = resolve_dir_env(
        "CARGO_TARGET_DIR",
        cmd,
        target_dir,
        inherited_env,
        process_cwd,
    );
    let build_target_env =
        resolve_dir_env("CARGO_BUILD_TARGET_DIR", cmd, None, inherited_env, process_cwd);
    let build_dir_env =
        resolve_dir_env("CARGO_BUILD_BUILD_DIR", cmd, None, inherited_env, process_cwd);

    let meta_query = MetadataQuery {
        program: cmd.get_program().to_os_string(),
        working_dir: canonicalize_best_effort(working_dir),
        toolchain_arg: parsed.toolchain_arg.clone(),
        manifest_path: parsed.manifest_path.clone(),
        config_args: parsed.config_args.clone(),
        target_dir: target_env,
        build_target_dir: build_target_env,
        build_dir: build_dir_env,
        cargo_home: effective_env.get(OsStr::new("CARGO_HOME")).cloned(),
        rustup_toolchain: effective_env.get(OsStr::new("RUSTUP_TOOLCHAIN")).cloned(),
        rustc: effective_env.get(OsStr::new("RUSTC")).cloned(),
    };
    let Some((resolved_target_dir, build_dir)) = cargo_directories(&meta_query) else {
        return;
    };

    let rustc_fingerprint = rustc_version_fingerprint(
        &meta_query.working_dir,
        parsed.toolchain_arg.as_deref(),
        &effective_env,
    );
    let key = output_dir_key(
        cmd.get_program(),
        &meta_query.working_dir,
        &cmd_args,
        trailing_args,
        &effective_env,
        &explicit_keys,
        rustc_fingerprint.as_deref(),
    );
    let artifacts_root = resolved_target_dir.join(ARTIFACTS_SUBDIR);
    let own_dir = artifacts_root.join(&key);
    record_use_and_prune(&artifacts_root, &key);

    cmd.env("CARGO_BUILD_BUILD_DIR", build_dir)
        .arg("--target-dir")
        .arg(own_dir);
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum DirEnv {
    Unset,
    Removed,
    Set(PathBuf),
}

impl DirEnv {
    fn apply(&self, cmd: &mut ProcessCommand, var: &str) {
        match self {
            Self::Unset => {}
            Self::Removed => {
                cmd.env_remove(var);
            }
            Self::Set(path) => {
                cmd.env(var, path);
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
struct CargoCliContext {
    toolchain_arg: Option<OsString>,
    manifest_path: Option<PathBuf>,
    config_args: Vec<OsString>,
}

fn parse_cargo_cli_context(args: &[OsString]) -> CargoCliContext {
    let mut ctx = CargoCliContext::default();
    let mut iter = args.iter().enumerate();
    while let Some((idx, arg)) = iter.next() {
        if arg == "--" {
            break;
        }
        if idx == 0 && arg.to_str().is_some_and(|s| s.starts_with('+') && s.len() > 1) {
            ctx.toolchain_arg = Some(arg.clone());
            continue;
        }
        if arg == "--manifest-path" {
            if let Some((_, val)) = iter.next() {
                ctx.manifest_path = Some(PathBuf::from(val));
            }
        } else if let Some(s) = arg.to_str()
            && let Some(val) = s.strip_prefix("--manifest-path=")
        {
            ctx.manifest_path = Some(PathBuf::from(val));
        } else if arg == "--config" {
            if let Some((_, val)) = iter.next() {
                ctx.config_args.push(val.clone());
            }
        } else if let Some(s) = arg.to_str()
            && let Some(val) = s.strip_prefix("--config=")
        {
            ctx.config_args.push(OsString::from(val));
        }
    }
    ctx
}

fn trim_non_empty_path(raw: &OsStr) -> Option<PathBuf> {
    match raw.to_str() {
        Some(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() { None } else { Some(PathBuf::from(trimmed)) }
        }
        None if raw.is_empty() => None,
        None => Some(PathBuf::from(raw)),
    }
}

fn resolve_dir_env(
    var: &str,
    cmd: &ProcessCommand,
    explicit_override: Option<&Path>,
    inherited_env: &[(OsString, OsString)],
    process_cwd: Option<&Path>,
) -> DirEnv {
    let var_os = OsStr::new(var);
    if let Some((_, val_opt)) = cmd.get_envs().find(|(k, _)| *k == var_os) {
        return match val_opt.and_then(trim_non_empty_path) {
            Some(path) => DirEnv::Set(path),
            None => DirEnv::Removed,
        };
    }
    if let Some(override_path) = explicit_override {
        return DirEnv::Set(override_path.to_path_buf());
    }
    if let Some((_, raw)) = inherited_env.iter().rev().find(|(k, _)| k.as_os_str() == var_os)
        && let Some(path) = trim_non_empty_path(raw)
    {
        let resolved = if !path.is_absolute()
            && let Some(cwd) = process_cwd
        {
            cwd.join(path)
        } else {
            path
        };
        return DirEnv::Set(resolved);
    }
    DirEnv::Unset
}

fn merge_effective_env(
    inherited_env: &[(OsString, OsString)],
    cmd: &ProcessCommand,
) -> (BTreeMap<OsString, OsString>, BTreeSet<OsString>) {
    let mut env: BTreeMap<OsString, OsString> = BTreeMap::new();
    for (k, v) in inherited_env {
        env.insert(k.clone(), v.clone());
    }
    let mut explicit = BTreeSet::new();
    for (k, v_opt) in cmd.get_envs() {
        let key = k.to_os_string();
        explicit.insert(key.clone());
        match v_opt {
            Some(v) => {
                env.insert(key, v.to_os_string());
            }
            None => {
                env.remove(&key);
            }
        }
    }
    (env, explicit)
}

fn is_excluded_identity_env(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CARGO_TARGET_DIR" | "CARGO_BUILD_BUILD_DIR" | "CARGO_BUILD_TARGET_DIR" | "CARGO_BUILD_JOBS"
    ) || upper.starts_with("CARGO_TERM_")
        || upper.starts_with("CARGO_HTTP_")
        || upper.starts_with("CARGO_NET_")
        || upper.starts_with("CARGO_LOG")
}

/// Returns `true` for inherited environment variables that can change compiled Cargo/rustc output.
fn is_build_affecting_env_key(key: &str) -> bool {
    if is_excluded_identity_env(key) {
        return false;
    }
    let upper = key.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "RUSTFLAGS"
            | "CARGO_ENCODED_RUSTFLAGS"
            | "RUSTDOCFLAGS"
            | "CARGO_ENCODED_RUSTDOCFLAGS"
            | "RUSTC"
            | "RUSTC_WRAPPER"
            | "RUSTC_WORKSPACE_WRAPPER"
            | "RUSTC_BOOTSTRAP"
            | "RUSTC_LINKER"
            | "RUSTUP_TOOLCHAIN"
            | "CARGO_INCREMENTAL"
            | "CARGO_FEATURE_RESOLVER"
            | "CC"
            | "CXX"
            | "AR"
            | "LD"
            | "RANLIB"
            | "CFLAGS"
            | "CXXFLAGS"
            | "CPPFLAGS"
            | "LDFLAGS"
            | "CRATE_CC_NO_DEFAULTS"
            | "TARGET_CC"
            | "TARGET_CXX"
            | "TARGET_AR"
            | "TARGET_CFLAGS"
            | "TARGET_CXXFLAGS"
            | "HOST_CC"
            | "HOST_CXX"
            | "HOST_CFLAGS"
            | "HOST_CXXFLAGS"
            | "SDKROOT"
            | "MACOSX_DEPLOYMENT_TARGET"
            | "IPHONEOS_DEPLOYMENT_TARGET"
            | "TVOS_DEPLOYMENT_TARGET"
            | "WATCHOS_DEPLOYMENT_TARGET"
            | "ANDROID_NDK_HOME"
            | "ANDROID_NDK_ROOT"
            | "ANDROID_HOME"
            | "ANDROID_SDK_ROOT"
            | "RN_REACT_COMMON_DIR"
            | "OPENSSL_DIR"
            | "OPENSSL_STATIC"
            | "PKG_CONFIG_PATH"
            | "PKG_CONFIG_SYSROOT_DIR"
    ) || upper.starts_with("CARGO_PROFILE_")
        || upper.starts_with("CARGO_TARGET_")
        || upper.starts_with("CARGO_BUILD_")
        || upper.starts_with("CARGO_UNSTABLE_")
        || upper.starts_with("CARGO_CFG_")
        || upper.starts_with("CARGO_FEATURE_")
        || upper.starts_with("CC_")
        || upper.starts_with("CXX_")
        || upper.starts_with("AR_")
        || upper.starts_with("CFLAGS_")
        || upper.starts_with("CXXFLAGS_")
        || upper.starts_with("CPPFLAGS_")
        || upper.starts_with("LDFLAGS_")
        || upper.starts_with("NV_REQUIRE_")
        || upper.starts_with("NV_BUILD_")
        || upper.starts_with("NV_WASM_")
        || upper.starts_with("NV_APP_")
        || upper.starts_with("NV_FEATURE_")
        || upper.starts_with("NV_COMPANION_")
}

fn push_framed(buf: &mut Vec<u8>, tag: &[u8], value: &[u8]) {
    buf.extend_from_slice(tag);
    buf.push(0);
    buf.extend_from_slice(&(value.len() as u64).to_le_bytes());
    buf.extend_from_slice(value);
}

fn output_dir_key(
    program: &OsStr,
    working_dir: &Path,
    cmd_args: &[OsString],
    trailing_args: &[String],
    effective_env: &BTreeMap<OsString, OsString>,
    explicit_keys: &BTreeSet<OsString>,
    rustc_fingerprint: Option<&str>,
) -> String {
    let mut buf = Vec::with_capacity(512);
    push_framed(&mut buf, b"prog", program.as_encoded_bytes());
    push_framed(&mut buf, b"cwd", working_dir.as_os_str().as_encoded_bytes());
    for arg in cmd_args {
        push_framed(&mut buf, b"arg", arg.as_encoded_bytes());
    }
    for arg in trailing_args {
        push_framed(&mut buf, b"trail", arg.as_bytes());
    }
    for (k, v) in effective_env {
        let key_str = k.to_string_lossy();
        if is_excluded_identity_env(&key_str) {
            continue;
        }
        if explicit_keys.contains(k) || is_build_affecting_env_key(&key_str) {
            push_framed(&mut buf, b"env_k", k.as_encoded_bytes());
            push_framed(&mut buf, b"env_v", v.as_encoded_bytes());
        }
    }
    if let Some(fp) = rustc_fingerprint {
        push_framed(&mut buf, b"rustc", fp.as_bytes());
    }
    format!("{:016x}", xxh64(&buf, 0))
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct MetadataQuery {
    program: OsString,
    working_dir: PathBuf,
    toolchain_arg: Option<OsString>,
    manifest_path: Option<PathBuf>,
    config_args: Vec<OsString>,
    target_dir: DirEnv,
    build_target_dir: DirEnv,
    build_dir: DirEnv,
    cargo_home: Option<OsString>,
    rustup_toolchain: Option<OsString>,
    rustc: Option<OsString>,
}

/// Where Cargo places finished outputs and compiled intermediates for `query`.
/// Only successful resolutions are cached so transient or pre-manifest failures retry cleanly.
fn cargo_directories(query: &MetadataQuery) -> Option<(PathBuf, PathBuf)> {
    static KNOWN: Mutex<BTreeMap<MetadataQuery, (PathBuf, PathBuf)>> = Mutex::new(BTreeMap::new());
    if let Some(hit) = KNOWN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(query)
        .cloned()
    {
        return Some(hit);
    }

    let mut cmd = ProcessCommand::new(&query.program);
    if query.working_dir.is_dir() {
        cmd.current_dir(&query.working_dir);
    }
    if let Some(tc) = &query.toolchain_arg {
        cmd.arg(tc);
    }
    cmd.args(["metadata", "--no-deps", "--format-version", "1"]);
    if let Some(mp) = &query.manifest_path {
        cmd.arg("--manifest-path").arg(mp);
    }
    for cfg in &query.config_args {
        cmd.arg("--config").arg(cfg);
    }
    query.target_dir.apply(&mut cmd, "CARGO_TARGET_DIR");
    query.build_target_dir.apply(&mut cmd, "CARGO_BUILD_TARGET_DIR");
    query.build_dir.apply(&mut cmd, "CARGO_BUILD_BUILD_DIR");
    if let Some(ch) = &query.cargo_home {
        cmd.env("CARGO_HOME", ch);
    }
    if let Some(tc) = &query.rustup_toolchain {
        cmd.env("RUSTUP_TOOLCHAIN", tc);
    }
    if let Some(rc) = &query.rustc {
        cmd.env("RUSTC", rc);
    }

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let resolved = cargo_directories_in(&out.stdout)?;
    KNOWN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(query.clone(), resolved.clone());
    Some(resolved)
}

fn cargo_directories_in(metadata: &[u8]) -> Option<(PathBuf, PathBuf)> {
    let metadata: serde_json::Value = serde_json::from_slice(metadata).ok()?;
    let target = metadata["target_directory"].as_str().map(PathBuf::from)?;
    let build = metadata["build_directory"].as_str().map(PathBuf::from)?;
    Some((target, build))
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct RustcQuery {
    working_dir: PathBuf,
    toolchain_arg: Option<OsString>,
    rustup_toolchain: Option<OsString>,
    rustc: Option<OsString>,
    path: Option<OsString>,
}

fn rustc_version_fingerprint(
    working_dir: &Path,
    toolchain_arg: Option<&OsStr>,
    effective_env: &BTreeMap<OsString, OsString>,
) -> Option<String> {
    let query = RustcQuery {
        working_dir: working_dir.to_path_buf(),
        toolchain_arg: toolchain_arg.map(OsStr::to_os_string),
        rustup_toolchain: effective_env.get(OsStr::new("RUSTUP_TOOLCHAIN")).cloned(),
        rustc: effective_env.get(OsStr::new("RUSTC")).cloned(),
        path: effective_env.get(OsStr::new("PATH")).cloned(),
    };
    static KNOWN: Mutex<BTreeMap<RustcQuery, String>> = Mutex::new(BTreeMap::new());
    if let Some(hit) = KNOWN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&query)
        .cloned()
    {
        return Some(hit);
    }

    let mut cmd = match &query.rustc {
        Some(bin) => ProcessCommand::new(bin),
        None => {
            let mut c = ProcessCommand::new("rustc");
            if let Some(tc) = &query.toolchain_arg {
                c.arg(tc);
            }
            c
        }
    };
    if query.working_dir.is_dir() {
        cmd.current_dir(&query.working_dir);
    }
    if let Some(tc) = &query.rustup_toolchain {
        cmd.env("RUSTUP_TOOLCHAIN", tc);
    } else {
        cmd.env_remove("RUSTUP_TOOLCHAIN");
    }
    if let Some(path) = &query.path {
        cmd.env("PATH", path);
    }
    let out = cmd.arg("-vV").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if text.is_empty() {
        return None;
    }
    KNOWN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(query, text.clone());
    Some(text)
}

fn canonicalize_best_effort(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn is_output_key_dir(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn record_use_and_prune(artifacts_root: &Path, keep_key: &str) {
    let active = artifacts_root.join(keep_key);
    if fs::create_dir_all(&active).is_ok() {
        let _ = fs::write(active.join(LAST_USED_MARKER), b"");
    }
    prune_stale_output_dirs(
        artifacts_root,
        keep_key,
        MAX_KEPT_OUTPUT_DIRS,
        MIN_PRUNE_AGE,
        SystemTime::now(),
    );
}

/// Removes stale `<artifacts_root>/<16-hex>` output directories beyond `max_kept`, skipping
/// `keep_key`, non-key entries, and any directory touched within `min_age` so active or concurrent
/// builds never lose their output directory.
fn prune_stale_output_dirs(
    artifacts_root: &Path,
    keep_key: &str,
    max_kept: usize,
    min_age: Duration,
    now: SystemTime,
) {
    let Ok(read_dir) = fs::read_dir(artifacts_root) else {
        return;
    };
    let mut others: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str == keep_key || !is_output_key_dir(name_str) {
            continue;
        }
        let mtime = fs::metadata(path.join(LAST_USED_MARKER))
            .and_then(|m| m.modified())
            .or_else(|_| fs::metadata(&path).and_then(|m| m.modified()))
            .unwrap_or(now);
        others.push((mtime, path));
    }
    let keep_others = max_kept.saturating_sub(1);
    if others.len() <= keep_others {
        return;
    }
    others.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (mtime, path) in others.into_iter().skip(keep_others) {
        if now.duration_since(mtime).unwrap_or(Duration::ZERO) >= min_age {
            let _ = fs::remove_dir_all(path);
        }
    }
}

#[cfg(test)]
mod tests;
