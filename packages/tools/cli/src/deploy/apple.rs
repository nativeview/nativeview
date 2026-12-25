//! Apple App Store Connect / TestFlight deployment provider (`nv deploy apple`).
//!
//! Supports both iOS `.ipa` (`AscPlatform::Ios` / `"IOS"`) and macOS `.pkg`
//! (`AscPlatform::Macos` / `"MAC_OS"`):
//! 1. Uploads each artifact via `xcrun altool --upload-app --type ios|macos`.
//! 2. Optionally polls build processing and submits for App Store Review via the shared
//!    pure-Rust ES256 + [`HttpTransport`] client in [`crate::build::apple::asc_api`].

use std::env;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use nativeview_cli::manifest::{AppleDeploySection, DeployChannel};
use nativeview_hash::hex_lower;
use ring::rand::{SecureRandom, SystemRandom};

use crate::build::apple::asc_api::{
    mint_asc_jwt, poll_build_until_valid_with_transport, submit_build_with_transport,
    unix_now_secs, AscPlatform, AscSubmitRequest,
};
use crate::build::apple::ios_device::AscAuthKey;
use crate::net::{EnvLookup, HttpTransport, SecretValue};

use super::{
    ends_with_ignore_ascii_case, resolve_secret_env, sanitize_secrets, DeployArtifact,
    DeployOptions, DeployOutcome, DeployPlan, DeployProvider,
};

/// Subprocess runner abstraction for `xcrun altool --upload-app` (mockable in unit tests).
pub(crate) trait AppleUploadRunner {
    /// Uploads an iOS `.ipa` or macOS `.pkg` artifact to App Store Connect.
    fn upload_artifact(
        &self,
        artifact_path: &Path,
        platform: AscPlatform,
        auth: &AscAuthKey,
    ) -> Result<(), String>;
}

/// Builds the exact `xcrun` argument vector for `altool --upload-app`.
#[must_use]
pub(crate) fn build_altool_upload_args(
    artifact_path: &Path,
    platform: AscPlatform,
    auth: &AscAuthKey,
) -> Vec<String> {
    vec![
        "altool".to_owned(),
        "--upload-app".to_owned(),
        "--file".to_owned(),
        artifact_path.display().to_string(),
        "--type".to_owned(),
        platform.altool_type().to_owned(),
        "--apiKey".to_owned(),
        auth.key_id.clone(),
        "--apiIssuer".to_owned(),
        auth.issuer_id.clone(),
    ]
}

pub(crate) struct StagedApiKeyDir {
    pub(crate) dir: PathBuf,
    cleanup: bool,
}

impl StagedApiKeyDir {
    /// Ensures `xcrun altool` can discover `AuthKey_<key_id>.p8` via `API_PRIVATE_KEYS_DIR`
    /// without mutating the user's home directory, using an exclusive `0700` directory and
    /// `0600` key file created before writing any private key bytes.
    pub(crate) fn prepare(auth: &AscAuthKey) -> Result<Self, String> {
        if auth.key_id.is_empty()
            || auth.key_id.contains('/')
            || auth.key_id.contains('\\')
            || auth.key_id.contains("..")
            || auth.key_id.chars().any(char::is_control)
        {
            return Err("invalid App Store Connect key_id for temporary key staging".to_owned());
        }
        let expected_name = format!("AuthKey_{}.p8", auth.key_id);
        if auth.key_path.file_name().and_then(|n| n.to_str()) == Some(expected_name.as_str())
            && let Some(parent) = auth.key_path.parent()
            && !parent.as_os_str().is_empty()
        {
            return Ok(Self { dir: parent.to_path_buf(), cleanup: false });
        }

        let key_bytes = fs::read(&auth.key_path).map_err(|e| {
            format!(
                "failed to read App Store Connect key '{}': {e}",
                auth.key_path.display()
            )
        })?;

        let rng = SystemRandom::new();
        let base_tmp = env::temp_dir();
        let mut stage_dir = None;
        for _ in 0..32 {
            let mut rand_bytes = [0u8; 16];
            rng.fill(&mut rand_bytes)
                .map_err(|_| "failed generating random bytes for temporary key dir".to_owned())?;
            let candidate =
                base_tmp.join(format!("nv-altool-keys-{}-{}", std::process::id(), hex_lower(&rand_bytes)));
            let mut builder = DirBuilder::new();
            builder.recursive(false);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&candidate) {
                Ok(()) => {
                    stage_dir = Some(candidate);
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(format!(
                        "failed to create temporary altool key directory '{}': {e}",
                        candidate.display()
                    ));
                }
            }
        }
        let stage_dir = stage_dir
            .ok_or_else(|| "exhausted attempts creating exclusive temporary altool key directory".to_owned())?;

        let target_key = stage_dir.join(&expected_name);
        let mut open = OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600);
        }
        let write_res = open
            .open(&target_key)
            .and_then(|mut f| f.write_all(&key_bytes).and_then(|()| f.flush()));
        if let Err(e) = write_res {
            let _ = fs::remove_dir_all(&stage_dir);
            return Err(format!(
                "failed to stage App Store Connect key '{}' into '{}': {e}",
                auth.key_path.display(),
                target_key.display()
            ));
        }
        Ok(Self { dir: stage_dir, cleanup: true })
    }
}

impl Drop for StagedApiKeyDir {
    fn drop(&mut self) {
        if self.cleanup {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

/// Production [`AppleUploadRunner`] executing `xcrun altool --upload-app`.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct AltoolUploadRunner;

impl AppleUploadRunner for AltoolUploadRunner {
    fn upload_artifact(
        &self,
        artifact_path: &Path,
        platform: AscPlatform,
        auth: &AscAuthKey,
    ) -> Result<(), String> {
        if !artifact_path.is_file() {
            return Err(format!(
                "Apple deploy artifact not found on disk: '{}'",
                artifact_path.display()
            ));
        }
        if !auth.key_path.is_file() {
            return Err(format!(
                "App Store Connect API key file not found: '{}'",
                auth.key_path.display()
            ));
        }
        let staged = StagedApiKeyDir::prepare(auth)?;
        let args = build_altool_upload_args(artifact_path, platform, auth);
        let output = Command::new("xcrun")
            .args(&args)
            .env("API_PRIVATE_KEYS_DIR", &staged.dir)
            .output()
            .map_err(|e| format!("failed to invoke `xcrun altool`: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let detail = if !stderr.trim().is_empty() { stderr.trim() } else { stdout.trim() };
            return Err(format!(
                "`xcrun altool --upload-app --type {}` failed for '{}': {detail}",
                platform.altool_type(),
                artifact_path.display()
            ));
        }
        Ok(())
    }
}

struct ResolvedAppleConfig {
    key_path: SecretValue,
    key_id: SecretValue,
    issuer_id: SecretValue,
    testflight: bool,
    submit_for_review: bool,
    platforms: Vec<AscPlatform>,
}

impl ResolvedAppleConfig {
    fn auth_key(&self) -> AscAuthKey {
        AscAuthKey {
            key_path: PathBuf::from(self.key_path.expose_secret()),
            key_id: self.key_id.expose_secret().to_owned(),
            issuer_id: self.issuer_id.expose_secret().to_owned(),
        }
    }
}

fn resolve_apple_config(
    opts: &DeployOptions,
    env: &dyn EnvLookup,
) -> Result<ResolvedAppleConfig, String> {
    let cfg: AppleDeploySection = opts.manifest.deploy.apple.clone().unwrap_or_default();

    let key_path = resolve_secret_env(
        env,
        cfg.api_key_path_env.as_deref(),
        &["NV_ASC_KEY_PATH", "APP_STORE_CONNECT_KEY_PATH"],
        "App Store Connect .p8 API key path",
    )?;
    let key_id = resolve_secret_env(
        env,
        cfg.api_key_id_env.as_deref(),
        &["NV_ASC_KEY_ID", "APP_STORE_CONNECT_KEY_ID"],
        "App Store Connect API Key ID",
    )?;
    let issuer_id = resolve_secret_env(
        env,
        cfg.api_issuer_env.as_deref(),
        &["NV_ASC_ISSUER_ID", "APP_STORE_CONNECT_ISSUER_ID"],
        "App Store Connect Issuer ID",
    )?;

    let platforms = if !cfg.platforms.is_empty() {
        cfg.platforms
            .iter()
            .map(|p| AscPlatform::parse(p))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        let mut inferred = Vec::new();
        if find_apple_artifact(&opts.artifacts, AscPlatform::Ios).is_some() {
            inferred.push(AscPlatform::Ios);
        }
        if find_apple_artifact(&opts.artifacts, AscPlatform::Macos).is_some() {
            inferred.push(AscPlatform::Macos);
        }
        if inferred.is_empty() {
            inferred.push(AscPlatform::Ios);
        }
        inferred
    };

    Ok(ResolvedAppleConfig {
        key_path,
        key_id,
        issuer_id,
        testflight: cfg.testflight,
        submit_for_review: cfg.submit_for_review,
        platforms,
    })
}

fn find_apple_artifact(
    artifacts: &[DeployArtifact],
    platform: AscPlatform,
) -> Option<&DeployArtifact> {
    let expected_ext = match platform {
        AscPlatform::Ios => ".ipa",
        AscPlatform::Macos => ".pkg",
    };
    artifacts
        .iter()
        .find(|a| ends_with_ignore_ascii_case(&a.filename, expected_ext))
}

/// Optional runtime overrides for [`deploy_apple`] (used by tests and `nv build -t ios --submit`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct AppleDeployRuntimeOptions {
    /// Poll interval when waiting for App Store Connect build processing.
    pub poll_interval: Duration,
    /// Poll timeout when waiting for App Store Connect build processing.
    pub poll_timeout: Duration,
    /// Also poll `GET /v1/builds` until `VALID` when uploading to TestFlight without submitting.
    pub wait_for_testflight_processing: bool,
    /// Skip `altool` upload (e.g. when `xcodebuild -exportArchive` already uploaded the archive).
    pub skip_upload: bool,
}

impl Default for AppleDeployRuntimeOptions {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_secs(15),
            poll_timeout: Duration::from_secs(20 * 60),
            wait_for_testflight_processing: false,
            skip_upload: false,
        }
    }
}

/// Shared Apple App Store Connect deployment entry point usable by both `nv deploy apple` and
/// `nv build -t ios --upload/--submit`.
pub(crate) fn deploy_apple(
    opts: &DeployOptions,
    env: &dyn EnvLookup,
    transport: &mut dyn HttpTransport,
    upload_runner: &dyn AppleUploadRunner,
    runtime: AppleDeployRuntimeOptions,
) -> Result<DeployOutcome, String> {
    let cfg = resolve_apple_config(opts, env)?;
    let auth = cfg.auth_key();
    let secrets = [&cfg.key_path, &cfg.key_id, &cfg.issuer_id];
    let build_number = opts.build_number.as_deref().unwrap_or(&opts.version).to_owned();

    let mut uploaded = Vec::new();
    let mut notes = Vec::new();
    let mut last_external_id = None;

    for &platform in &cfg.platforms {
        if !runtime.skip_upload {
            let artifact = find_apple_artifact(&opts.artifacts, platform).ok_or_else(|| {
                let ext = match platform {
                    AscPlatform::Ios => ".ipa",
                    AscPlatform::Macos => ".pkg",
                };
                format!(
                    "no Apple {} artifact ({ext}) found for deployment",
                    platform.altool_type()
                )
            })?;
            upload_runner
                .upload_artifact(&artifact.path, platform, &auth)
                .map_err(|e| sanitize_secrets(&e, &secrets))?;
            uploaded.push(format!("{}:{}", platform.altool_type(), artifact.filename));
            notes.push(format!(
                "uploaded '{}' via xcrun altool (--type {})",
                artifact.filename,
                platform.altool_type()
            ));
        }

        let mut req = AscSubmitRequest::for_platform(
            platform,
            opts.app_id.clone(),
            opts.manifest.apple.app_store_id.clone(),
            opts.version.clone(),
            build_number.clone(),
        );
        req.poll_interval = runtime.poll_interval;
        req.poll_timeout = runtime.poll_timeout;

        let sleep_fn = |d: Duration| {
            if !d.is_zero() {
                thread::sleep(d);
            }
        };

        if cfg.submit_for_review {
            let outcome = submit_build_with_transport(
                transport,
                || mint_asc_jwt(&auth, unix_now_secs()),
                sleep_fn,
                &req,
            )
            .map_err(|e| sanitize_secrets(&e, &secrets))?;
            notes.push(format!(
                "submitted {} build {} (app_id={}, version_id={}, submission_id={})",
                platform.asc_api_value(),
                outcome.build_id,
                outcome.app_id,
                outcome.version_id,
                outcome.submission_id
            ));
            last_external_id = Some(outcome.submission_id);
        } else if cfg.testflight && runtime.wait_for_testflight_processing {
            let (app_id, build_id) = poll_build_until_valid_with_transport(
                transport,
                || mint_asc_jwt(&auth, unix_now_secs()),
                sleep_fn,
                &req,
            )
            .map_err(|e| sanitize_secrets(&e, &secrets))?;
            notes.push(format!(
                "verified {} TestFlight build {} is VALID (app_id={})",
                platform.asc_api_value(),
                build_id,
                app_id
            ));
            last_external_id = Some(build_id);
        } else if cfg.testflight {
            notes.push(format!(
                "uploaded {} build {} ({}) to TestFlight",
                platform.asc_api_value(),
                build_number,
                opts.version
            ));
        }
    }

    Ok(DeployOutcome {
        channel: DeployChannel::Apple,
        dry_run: false,
        uploaded,
        release_url: Some("https://appstoreconnect.apple.com".to_owned()),
        external_id: last_external_id,
        notes,
    })
}

/// Apple App Store Connect [`DeployProvider`] implementation.
pub(crate) struct AppleDeployProvider {
    runner: Box<dyn AppleUploadRunner>,
    runtime: AppleDeployRuntimeOptions,
}

impl AppleDeployProvider {
    /// Creates an [`AppleDeployProvider`] backed by `xcrun altool`.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            runner: Box::new(AltoolUploadRunner),
            runtime: AppleDeployRuntimeOptions::default(),
        }
    }

    /// Creates an [`AppleDeployProvider`] with custom upload runner and polling options (for tests).
    #[must_use]
    pub(crate) fn with_runner(
        runner: Box<dyn AppleUploadRunner>,
        runtime: AppleDeployRuntimeOptions,
    ) -> Self {
        Self { runner, runtime }
    }
}

impl DeployProvider for AppleDeployProvider {
    fn channel(&self) -> DeployChannel {
        DeployChannel::Apple
    }

    fn plan(&self, opts: &DeployOptions, env: &dyn EnvLookup) -> Result<DeployPlan, String> {
        let cfg = resolve_apple_config(opts, env)?;
        let build_number = opts.build_number.as_deref().unwrap_or(&opts.version);
        let mut actions = vec![format!(
            "Authenticate App Store Connect (key_path={}, key_id={}, issuer={})",
            cfg.key_path.redacted_placeholder(),
            cfg.key_id.redacted_placeholder(),
            cfg.issuer_id.redacted_placeholder(),
        )];
        for &platform in &cfg.platforms {
            let art_label = find_apple_artifact(&opts.artifacts, platform)
                .map(|a| a.filename.as_str())
                .unwrap_or("<missing artifact>");
            actions.push(format!(
                "Upload '{}' via `xcrun altool --upload-app --type {}`",
                art_label,
                platform.altool_type()
            ));
            if cfg.submit_for_review {
                actions.push(format!(
                    "Poll ASC build {} ({}) and submit {} reviewSubmission",
                    build_number,
                    opts.version,
                    platform.asc_api_value()
                ));
            } else if cfg.testflight {
                actions.push(format!(
                    "Distribute {} build {} ({}) to TestFlight",
                    platform.asc_api_value(),
                    build_number,
                    opts.version
                ));
            }
        }
        Ok(DeployPlan {
            channel: DeployChannel::Apple,
            summary: format!(
                "Apple App Store Connect for '{}' ({} platform(s))",
                opts.app_id,
                cfg.platforms.len()
            ),
            actions,
        })
    }

    fn deploy(
        &self,
        opts: &DeployOptions,
        env: &dyn EnvLookup,
        transport: &mut dyn HttpTransport,
    ) -> Result<DeployOutcome, String> {
        deploy_apple(opts, env, transport, self.runner.as_ref(), self.runtime)
    }
}
