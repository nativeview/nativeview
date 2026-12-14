//! Cargo build/rustc invocation and `--message-format=json-render-diagnostics` artifact extraction.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Stdio};
use std::sync::Arc;

/// Thread-safe callback receiving `(is_stderr, line)` from subprocess stdout/stderr pipes so
/// background dev rebuilds never leak directly onto an active TUI terminal.
pub type LogLineSink = Arc<dyn Fn(bool, &str) + Send + Sync>;

fn pump_stream_to_sink<R: Read + Send + 'static>(
    pipe: R,
    is_stderr: bool,
    sink: LogLineSink,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(pipe);
        let mut raw = Vec::new();
        loop {
            raw.clear();
            match reader.read_until(b'\n', &mut raw) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&raw);
                    sink(is_stderr, line.trim_end_matches(&['\r', '\n'][..]));
                }
            }
        }
    })
}

/// Executes `cmd`, either inheriting stdio (`log_sink == None`) or piping stdout/stderr line by
/// line into `log_sink` (`log_sink == Some(_)`), returning an error on non-zero exit.
pub fn run_command_output_logged(
    cmd: &mut ProcessCommand,
    description: &str,
    log_sink: Option<&LogLineSink>,
) -> Result<(), String> {
    let Some(sink) = log_sink else {
        let status = cmd
            .status()
            .map_err(|e| format!("failed to run `{description}`: {e}"))?;
        if !status.success() {
            return Err(format!("`{description}` failed with {status}"));
        }
        return Ok(());
    };
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to run `{description}`: {e}"))?;
    let out_handle = child
        .stdout
        .take()
        .map(|p| pump_stream_to_sink(p, false, Arc::clone(sink)));
    let err_handle = child
        .stderr
        .take()
        .map(|p| pump_stream_to_sink(p, true, Arc::clone(sink)));
    let status = child
        .wait()
        .map_err(|e| format!("failed waiting for `{description}`: {e}"))?;
    if let Some(h) = out_handle {
        let _ = h.join();
    }
    if let Some(h) = err_handle {
        let _ = h.join();
    }
    if !status.success() {
        return Err(format!("`{description}` failed with {status}"));
    }
    Ok(())
}

use super::{
    absolutize_path, apply_default_public_cache_env, find_package, load_cargo_metadata,
    preserve_relative_cargo_target_dir, select_cdylib_package, CargoMetadata,
};

/// Result of resolving and building a Cargo package's `cdylib`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltCdylib {
    /// Cargo package name that produced the dynamic library.
    pub package_name: String,
    /// Library crate name (`lib<lib_name>`).
    pub lib_name: String,
    /// Absolute path to the compiled `.dylib` / `.so` / `.dll` artifact.
    pub dylib_path: PathBuf,
}

/// Artifact kind built by [`build_artifact`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactKind {
    /// Dynamic library (`cdylib`).
    Cdylib,
    /// Static archive (`staticlib`).
    Staticlib,
    /// Executable binary (`bin`).
    Bin,
}

/// Cargo build profile for [`BuildArtifactSpec`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum BuildProfile {
    /// Default unoptimized Cargo `dev` profile (`target/<triple>/debug/`).
    #[default]
    Debug,
    /// Standard Cargo `release` profile (`--release`, `target/<triple>/release/`).
    Release,
    /// Size-optimized `nv-size` profile (`--profile nv-size` + `--config` overrides,
    /// writing to `target/<triple>/nv-size/` without invalidating `release/`).
    NvSize,
}

impl BuildProfile {
    /// Maps `(release, size_opt)` to a [`BuildProfile`] (debug builds always stay [`Self::Debug`]).
    #[must_use]
    pub const fn from_release(release: bool, size_opt: bool) -> Self {
        match (release, size_opt) {
            (false, _) => Self::Debug,
            (true, false) => Self::Release,
            (true, true) => Self::NvSize,
        }
    }

    /// Returns `true` for optimized release profiles (`Release` or `NvSize`).
    #[must_use]
    pub const fn is_release(self) -> bool {
        !matches!(self, Self::Debug)
    }

    /// Returns `true` when size-optimized (`NvSize`).
    #[must_use]
    pub const fn is_size_opt(self) -> bool {
        matches!(self, Self::NvSize)
    }

    /// Cargo target output directory segment (`"debug"`, `"release"`, or `"nv-size"`).
    #[must_use]
    pub const fn dir_name(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Release => "release",
            Self::NvSize => "nv-size",
        }
    }
}

/// Declarative specification for building any Cargo `cdylib`, `staticlib`, or `bin` artifact.
#[derive(Debug, Clone)]
pub struct BuildArtifactSpec {
    /// Optional explicit `--manifest-path` override.
    pub manifest_path: Option<PathBuf>,
    /// Working directory in which `cargo` is invoked.
    pub working_dir: PathBuf,
    /// Cargo package name passed to `-p`.
    pub package: String,
    /// Cargo package ID matched against JSON compiler-artifact records.
    pub package_id: String,
    /// Target name (`lib` or `bin`) expected in Cargo's output.
    pub artifact_name: String,
    /// Artifact target kind to build.
    pub kind: ArtifactKind,
    /// Optional `--crate-type` override passed through `cargo rustc`.
    pub crate_type_override: Option<&'static str>,
    /// Optional `--target` triple.
    pub target_triple: Option<String>,
    /// Whether to pass `--no-default-features`.
    pub no_default_features: bool,
    /// Feature names passed via `--features`.
    pub features: Vec<String>,
    /// Cargo build profile (`Debug`, `Release`, or `NvSize`).
    pub profile: BuildProfile,
    /// Optional custom Cargo profile name (used as `--profile <p>` instead of `--release`/`nv-size` when `profile.is_release()`).
    pub custom_profile: Option<String>,
    /// Whether to pass `--locked`.
    pub locked: bool,
    /// Optional `CARGO_TARGET_DIR` override.
    pub target_dir: Option<PathBuf>,
    /// Extra environment variables injected into the `cargo` subprocess.
    pub env: BTreeMap<String, String>,
    /// Expected filename suffix (e.g. `.dylib`, `.so`, `.wasm`, `.exe`).
    pub expected_suffix: String,
}

impl BuildArtifactSpec {
    /// Builds the `cargo` argument list (excluding `cargo` itself and `--message-format=...`).
    pub fn cargo_args(&self) -> Vec<String> {
        self.cargo_base_args(false)
    }

    /// Builds the full `cargo rustc ... -- <rustc_args>` argument list for display or dry-run plans.
    pub fn cargo_args_with_rustc(&self, rustc_args: &[String]) -> Vec<String> {
        let mut args = self.cargo_base_args(!rustc_args.is_empty());
        if !rustc_args.is_empty() {
            args.push("--".to_owned());
            args.extend(rustc_args.iter().cloned());
        }
        args
    }

    /// Returns the Cargo output profile directory name under `target/<triple>/`
    /// (`<custom_profile>` when release and set, `"nv-size"` for `NvSize`, `"release"`, or `"debug"`).
    pub fn output_dir_profile_name(&self) -> &str {
        if self.profile.is_release()
            && let Some(custom) = self.custom_profile.as_deref().filter(|p| !p.is_empty())
        {
            return custom;
        }
        self.profile.dir_name()
    }

    /// Alias for [`Self::output_dir_profile_name`].
    pub fn output_profile_dir(&self) -> &str {
        self.output_dir_profile_name()
    }

    fn cargo_base_args(&self, force_rustc: bool) -> Vec<String> {
        let use_rustc = force_rustc || self.crate_type_override.is_some();
        let mut args = vec![if use_rustc { "rustc" } else { "build" }.to_owned()];
        if let Some(mp) = &self.manifest_path {
            args.push("--manifest-path".to_owned());
            args.push(mp.display().to_string());
        }
        if self.locked {
            args.push("--locked".to_owned());
        }
        let custom_non_nv_size = self
            .custom_profile
            .as_deref()
            .filter(|p| !p.is_empty() && *p != "nv-size");
        let use_nv_size = self.profile == BuildProfile::NvSize
            || (self.profile.is_release() && self.custom_profile.as_deref() == Some("nv-size"));
        if self.profile.is_release()
            && let Some(custom) = custom_non_nv_size
        {
            args.extend(["--profile".to_owned(), custom.to_owned()]);
        } else if use_nv_size {
            let strip = if self.target_triple.as_deref().is_some_and(|t| t.starts_with("wasm32")) {
                "debuginfo"
            } else {
                "symbols"
            };
            args.extend([
                "--profile".to_owned(), "nv-size".to_owned(),
                "--config".to_owned(), "profile.nv-size.inherits=\"release\"".to_owned(),
                "--config".to_owned(), "profile.nv-size.opt-level=\"z\"".to_owned(),
                "--config".to_owned(), "profile.nv-size.lto=\"fat\"".to_owned(),
                "--config".to_owned(), "profile.nv-size.codegen-units=1".to_owned(),
                "--config".to_owned(), "profile.nv-size.panic=\"abort\"".to_owned(),
                "--config".to_owned(), format!("profile.nv-size.strip=\"{strip}\""),
            ]);
        } else if self.profile == BuildProfile::Release {
            args.push("--release".to_owned());
        }
        args.push("-p".to_owned());
        args.push(self.package.clone());
        match self.kind {
            ArtifactKind::Cdylib | ArtifactKind::Staticlib => {
                args.push("--lib".to_owned());
                if let Some(ct) = self.crate_type_override {
                    args.push("--crate-type".to_owned());
                    args.push(ct.to_owned());
                }
            }
            ArtifactKind::Bin => {
                args.push("--bin".to_owned());
                args.push(self.artifact_name.clone());
            }
        }
        if self.no_default_features {
            args.push("--no-default-features".to_owned());
        }
        if !self.features.is_empty() {
            args.push("--features".to_owned());
            args.push(self.features.join(","));
        }
        if let Some(triple) = &self.target_triple {
            args.push("--target".to_owned());
            args.push(triple.clone());
        }
        args
    }
}

fn artifact_matches_package(msg: &serde_json::Value, package_id: &str, target_name: &str) -> bool {
    if !package_id.is_empty() {
        return msg.get("package_id").and_then(serde_json::Value::as_str) == Some(package_id);
    }
    msg.pointer("/target/name")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|n| n.replace('-', "_") == target_name.replace('-', "_"))
}

fn array_contains_str(val: Option<&serde_json::Value>, needle: &str) -> bool {
    val.and_then(serde_json::Value::as_array)
        .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(needle)))
}

/// Extracts the matched library artifact plus all sibling `filenames` from that Cargo JSON message.
pub(crate) fn parse_lib_artifact_with_siblings_from_json(
    stdout: &[u8],
    package_id: &str,
    lib_name: &str,
    crate_type: &str,
    suffix: &str,
) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let mut found: Option<(PathBuf, Vec<PathBuf>)> = None;
    for line in stdout.split(|&b| b == b'\n') {
        if line.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_slice::<serde_json::Value>(line) else { continue };
        if msg.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-artifact") {
            continue;
        }
        if !artifact_matches_package(&msg, package_id, lib_name) {
            continue;
        }
        let matches_type = array_contains_str(msg.pointer("/target/crate_types"), crate_type)
            || array_contains_str(msg.pointer("/target/kind"), crate_type);
        if !matches_type {
            continue;
        }
        if let Some(files) = msg.get("filenames").and_then(serde_json::Value::as_array) {
            let all_files: Vec<PathBuf> =
                files.iter().filter_map(serde_json::Value::as_str).map(PathBuf::from).collect();
            for f in &all_files {
                if f.to_string_lossy().ends_with(suffix) {
                    found = Some((f.clone(), all_files.clone()));
                }
            }
        }
    }
    found.ok_or_else(|| {
        format!("cargo JSON output contained no `{crate_type}` artifact ending with '{suffix}' for '{lib_name}'")
    })
}

/// Extracts the authoritative compiled library artifact (`cdylib` or `staticlib`) from Cargo JSON.
pub(crate) fn parse_lib_artifact_from_json(
    stdout: &[u8],
    package_id: &str,
    lib_name: &str,
    crate_type: &str,
    suffix: &str,
) -> Result<PathBuf, String> {
    parse_lib_artifact_with_siblings_from_json(stdout, package_id, lib_name, crate_type, suffix)
        .map(|(p, _)| p)
}

/// Extracts the authoritative compiled `cdylib` artifact path from Cargo JSON output.
pub fn parse_cdylib_artifact_from_json(
    stdout: &[u8],
    package_id: &str,
    lib_name: &str,
    suffix: &str,
) -> Result<PathBuf, String> {
    parse_lib_artifact_from_json(stdout, package_id, lib_name, "cdylib", suffix)
}

/// Extracts the authoritative compiled binary executable path from Cargo JSON output.
pub fn parse_bin_artifact_from_json(
    stdout: &[u8],
    package_id: &str,
    bin_name: &str,
) -> Result<PathBuf, String> {
    let mut found: Option<PathBuf> = None;
    for line in stdout.split(|&b| b == b'\n') {
        if line.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_slice::<serde_json::Value>(line) else { continue };
        if msg.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-artifact") {
            continue;
        }
        if !package_id.is_empty()
            && msg.get("package_id").and_then(serde_json::Value::as_str) != Some(package_id)
        {
            continue;
        }
        if !array_contains_str(msg.pointer("/target/kind"), "bin") {
            continue;
        }
        if msg.pointer("/target/name").and_then(serde_json::Value::as_str) != Some(bin_name) {
            continue;
        }
        if let Some(exe) = msg
            .get("executable")
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
        {
            found = Some(PathBuf::from(exe));
        }
    }
    found.ok_or_else(|| format!("cargo JSON output contained no `bin` executable artifact for '{bin_name}'"))
}

fn run_command_stdout_with_stderr_sink(
    cmd: &mut ProcessCommand,
    description: &str,
    log_sink: Option<&LogLineSink>,
) -> Result<Vec<u8>, String> {
    cmd.stdout(Stdio::piped());
    let Some(sink) = log_sink else {
        let out = cmd
            .stderr(Stdio::inherit())
            .output()
            .map_err(|e| format!("failed to invoke `{description}`: {e}"))?;
        if !out.status.success() {
            return Err(format!("`{description}` failed with {}", out.status));
        }
        return Ok(out.stdout);
    };
    cmd.stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to invoke `{description}`: {e}"))?;
    let err_handle = child
        .stderr
        .take()
        .map(|p| pump_stream_to_sink(p, true, Arc::clone(sink)));
    let out = child
        .wait_with_output()
        .map_err(|e| format!("failed waiting for `{description}`: {e}"))?;
    if let Some(h) = err_handle {
        let _ = h.join();
    }
    if !out.status.success() {
        return Err(format!("`{description}` failed with {}", out.status));
    }
    Ok(out.stdout)
}

/// Runs a configured Cargo build command with `--message-format=json-render-diagnostics`,
/// routing stderr to `log_sink` when provided (or inheriting stderr when `None`) and returning
/// stdout JSON lines.
pub fn run_cargo_json_command_logged(
    cmd: &mut ProcessCommand,
    description: &str,
    log_sink: Option<&LogLineSink>,
) -> Result<Vec<u8>, String> {
    cmd.arg("--message-format=json-render-diagnostics");
    run_command_stdout_with_stderr_sink(cmd, description, log_sink)
}

/// Runs a configured Cargo build command with `--message-format=json-render-diagnostics`,
/// streaming human-readable diagnostics to stderr and returning stdout JSON lines.
pub fn run_cargo_json_command(
    cmd: &mut ProcessCommand,
    description: &str,
) -> Result<Vec<u8>, String> {
    run_cargo_json_command_logged(cmd, description, None)
}

/// Executes [`BuildArtifactSpec`] with optional trailing `rustc` flags (after `--`) and optional
/// `log_sink` for Cargo stderr, returning the matched artifact plus sibling `filenames`.
pub fn build_artifact_with_siblings_and_rustc_args_logged(
    spec: &BuildArtifactSpec,
    rustc_args: &[String],
    log_sink: Option<&LogLineSink>,
) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let mut cmd = ProcessCommand::new("cargo");
    if spec.working_dir.is_dir() {
        cmd.current_dir(&spec.working_dir);
    }
    if let Some(td) = &spec.target_dir {
        cmd.env("CARGO_TARGET_DIR", td);
    } else {
        preserve_relative_cargo_target_dir(&mut cmd);
    }
    apply_default_public_cache_env(&mut cmd, &spec.working_dir);
    cmd.envs(&spec.env);
    let base_args = spec.cargo_base_args(!rustc_args.is_empty());
    cmd.args(&base_args);
    cmd.arg("--message-format=json-render-diagnostics");
    if !rustc_args.is_empty() {
        cmd.arg("--");
        cmd.args(rustc_args);
    }
    let desc = format!("cargo {}", spec.cargo_args_with_rustc(rustc_args).join(" "));
    let stdout = run_command_stdout_with_stderr_sink(&mut cmd, &desc, log_sink)?;
    let (path, siblings) = match spec.kind {
        ArtifactKind::Cdylib => parse_lib_artifact_with_siblings_from_json(
            &stdout,
            &spec.package_id,
            &spec.artifact_name,
            "cdylib",
            &spec.expected_suffix,
        )?,
        ArtifactKind::Staticlib => parse_lib_artifact_with_siblings_from_json(
            &stdout,
            &spec.package_id,
            &spec.artifact_name,
            "staticlib",
            &spec.expected_suffix,
        )?,
        ArtifactKind::Bin => {
            let p = parse_bin_artifact_from_json(&stdout, &spec.package_id, &spec.artifact_name)?;
            (p.clone(), vec![p])
        }
    };
    if !path.is_file() {
        return Err(format!(
            "built '{}' but Cargo-reported artifact '{}' does not exist",
            spec.package,
            path.display()
        ));
    }
    Ok((path, siblings))
}

/// Executes [`BuildArtifactSpec`] with optional trailing `rustc` flags (after `--`) and returns
/// the matched artifact plus sibling `filenames` from Cargo JSON output.
pub fn build_artifact_with_siblings_and_rustc_args(
    spec: &BuildArtifactSpec,
    rustc_args: &[String],
) -> Result<(PathBuf, Vec<PathBuf>), String> {
    build_artifact_with_siblings_and_rustc_args_logged(spec, rustc_args, None)
}

/// Executes [`BuildArtifactSpec`] routing Cargo stderr into `log_sink` when provided.
pub fn build_artifact_with_log_sink(
    spec: &BuildArtifactSpec,
    log_sink: Option<&LogLineSink>,
) -> Result<PathBuf, String> {
    build_artifact_with_siblings_and_rustc_args_logged(spec, &[], log_sink).map(|(p, _)| p)
}

/// Executes [`BuildArtifactSpec`] and returns the matched artifact plus sibling `filenames` from
/// Cargo JSON output.
pub fn build_artifact_with_siblings(
    spec: &BuildArtifactSpec,
) -> Result<(PathBuf, Vec<PathBuf>), String> {
    build_artifact_with_siblings_and_rustc_args(spec, &[])
}

/// Executes [`BuildArtifactSpec`] with trailing `rustc` flags and returns the authoritative artifact path.
pub fn build_artifact_with_rustc_args(
    spec: &BuildArtifactSpec,
    rustc_args: &[String],
) -> Result<PathBuf, String> {
    build_artifact_with_siblings_and_rustc_args(spec, rustc_args).map(|(p, _)| p)
}

/// Executes [`BuildArtifactSpec`] and returns the authoritative Cargo-reported artifact path.
pub fn build_artifact(spec: &BuildArtifactSpec) -> Result<PathBuf, String> {
    build_artifact_with_siblings(spec).map(|(p, _)| p)
}

/// Builds a package's `cdylib` using already-loaded `CargoMetadata`.
pub fn build_package_cdylib_in(
    meta: &CargoMetadata,
    package: Option<&str>,
    manifest_path: Option<&Path>,
    release: bool,
    locked: bool,
) -> Result<BuiltCdylib, String> {
    let abs_manifest = match manifest_path {
        Some(mp) => {
            let abs = absolutize_path(mp)?;
            if !abs.is_file() {
                return Err(format!("manifest path does not exist: {}", mp.display()));
            }
            Some(abs)
        }
        None => None,
    };
    let pkg = select_cdylib_package(meta, package, abs_manifest.as_deref())?;
    let lib_name = pkg
        .cdylib_name
        .clone()
        .ok_or_else(|| format!("package '{}' has no `cdylib` target", pkg.name))?;
    let working_dir = abs_manifest
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| meta.workspace_root.clone());
    let dylib_path = build_artifact(&BuildArtifactSpec {
        manifest_path: abs_manifest,
        working_dir,
        package: pkg.name.clone(),
        package_id: pkg.id.clone(),
        artifact_name: lib_name.clone(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: None,
        target_triple: None,
        no_default_features: false,
        features: Vec::new(),
        profile: BuildProfile::from_release(release, false),
        custom_profile: None,
        locked: locked && meta.workspace_root.join("Cargo.lock").is_file(),
        target_dir: None,
        env: BTreeMap::new(),
        expected_suffix: std::env::consts::DLL_SUFFIX.to_owned(),
    })?;
    Ok(BuiltCdylib { package_name: pkg.name.clone(), lib_name, dylib_path })
}

/// Resolves and builds a Cargo package's `cdylib` (loads metadata once).
pub fn build_package_cdylib(
    package: Option<&str>,
    manifest_path: Option<&Path>,
    release: bool,
    locked: bool,
) -> Result<BuiltCdylib, String> {
    if let Some(mp) = manifest_path && !mp.is_file() {
        return Err(format!("manifest path does not exist: {}", mp.display()));
    }
    let meta = load_cargo_metadata(manifest_path)?;
    build_package_cdylib_in(&meta, package, manifest_path, release, locked)
}

/// Builds a binary target of a workspace package using already-loaded `CargoMetadata`.
pub fn build_workspace_bin_in(
    meta: &CargoMetadata,
    package: &str,
    bin_name: &str,
) -> Result<PathBuf, String> {
    let pkg = find_package(meta, package)
        .ok_or_else(|| format!("workspace package '{package}' not found in `cargo metadata`"))?;
    if !pkg.bin_names.iter().any(|b| b == bin_name) {
        return Err(format!("package '{package}' does not declare binary target '{bin_name}'"));
    }
    build_artifact(&BuildArtifactSpec {
        manifest_path: None,
        working_dir: meta.workspace_root.clone(),
        package: package.to_owned(),
        package_id: pkg.id.clone(),
        artifact_name: bin_name.to_owned(),
        kind: ArtifactKind::Bin,
        crate_type_override: None,
        target_triple: None,
        no_default_features: false,
        features: Vec::new(),
        profile: BuildProfile::Debug,
        custom_profile: None,
        locked: meta.workspace_root.join("Cargo.lock").is_file(),
        target_dir: None,
        env: BTreeMap::new(),
        expected_suffix: std::env::consts::EXE_SUFFIX.to_owned(),
    })
}
