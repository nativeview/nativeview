//! Pure-Rust Google Play Android Publisher API v3 deployment provider (`nv deploy google-play`).
//!
//! Safety & compliance guarantees:
//! 1. Typed [`PlayReleaseStatus`] (`Completed`, `Draft`, `InProgress`, `Halted`) with strict
//!    validation of every `(status, rollout_fraction)` pair — never collapsing `inProgress` or
//!    `halted` into a boolean `draft` flag or silently emitting `"completed"`.
//! 2. Pre-upload inspection of merged `AndroidManifest.xml` inside `.aab` / `.apk` archives
//!    rejecting `android.permission.REQUEST_INSTALL_PACKAGES` BEFORE calling the Google Play API.
//! 3. Transactional Edits supporting both `uploadType=media` and chunked `uploadType=resumable`
//!    sessions (`POST ?uploadType=resumable` -> `Location` -> `PUT` chunks with `Content-Range`
//!    and `308`/`200` `Range` offset handling), deleting uncommitted edits on mid-flight error.

pub(crate) mod inspect;
pub(crate) mod track;
pub(crate) mod upload;

#[cfg(test)]
mod tests;

pub(crate) use track::{
    build_track_release_payload, resolve_play_release_status,
    validate_explicit_halt_version_codes, PlayReleaseStatus,
};

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use serde_json::{json, Value};

use nativeview_cli::manifest::{DeployChannel, GooglePlayDeploySection};

use crate::net::{EnvLookup, HttpMethod, HttpRequest, HttpTransport, SecretValue};
use crate::release::mint_google_service_account_jwt;

use super::{
    ends_with_ignore_ascii_case, resolve_optional_non_secret_env, resolve_optional_secret_env,
    sanitize_secrets, send_deploy_request, url_encode_component, DeployArtifact, DeployOptions,
    DeployOutcome, DeployPlan, DeployProvider,
};

use inspect::{inspect_play_artifact_manifest, PlayArtifactKind};
use upload::{
    upload_play_artifact, DEFAULT_RESUMABLE_CHUNK_BYTES, DEFAULT_RESUMABLE_THRESHOLD_BYTES,
};

const PLAY_OAUTH_SCOPE: &str = "https://www.googleapis.com/auth/androidpublisher";
const DEFAULT_GOOGLE_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";
const DEFAULT_PLAY_API_BASE: &str = "https://androidpublisher.googleapis.com";
const DEFAULT_PLAY_UPLOAD_BASE: &str = "https://androidpublisher.googleapis.com/upload";
const OAUTH_JWT_TTL_SECS: u64 = 3600;

/// Parsed Google Service Account credentials with redacted private key storage.
#[derive(Debug, Clone)]
pub(crate) struct GoogleServiceAccount {
    /// Service account email (`client_email`).
    pub client_email: String,
    /// PEM-encoded RSA private key (`private_key`), redacted in `Debug`/`Display`.
    pub private_key: SecretValue,
    /// OAuth2 token endpoint (`token_uri`, defaults to `https://oauth2.googleapis.com/token`).
    pub token_uri: String,
    /// Source environment variable label for redacted plan display.
    pub source_label: String,
}

/// Parses a Google Service Account JSON payload from raw JSON or base64-encoded JSON.
pub(crate) fn parse_google_service_account(
    raw: &SecretValue,
) -> Result<GoogleServiceAccount, String> {
    let trimmed = raw.expose_secret().trim();
    let json_text = if trimmed.starts_with('{') {
        trimmed.to_owned()
    } else {
        let decoded = STANDARD
            .decode(trimmed)
            .or_else(|_| URL_SAFE_NO_PAD.decode(trimmed))
            .map_err(|_| {
                format!(
                    "invalid Google Play service account in {} (expected raw JSON or base64-encoded JSON)",
                    raw.redacted_placeholder()
                )
            })?;
        String::from_utf8(decoded).map_err(|_| {
            format!(
                "decoded Google Play service account in {} is not valid UTF-8 JSON",
                raw.redacted_placeholder()
            )
        })?
    };

    let parsed: Value = serde_json::from_str(&json_text).map_err(|e| {
        sanitize_secrets(
            &format!("failed to parse Google Play service account JSON: {e}"),
            &[raw],
        )
    })?;

    let client_email = parsed
        .get("client_email")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Google Play service account JSON missing 'client_email'".to_owned())?
        .to_owned();
    let private_key_raw = parsed
        .get("private_key")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Google Play service account JSON missing 'private_key'".to_owned())?;
    let token_uri = parsed
        .get("token_uri")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_GOOGLE_TOKEN_URI)
        .to_owned();

    Ok(GoogleServiceAccount {
        client_email,
        private_key: SecretValue::new(format!("{}.private_key", raw.source_env()), private_key_raw),
        token_uri,
        source_label: raw.redacted_placeholder(),
    })
}

fn resolve_service_account(
    cfg: &GooglePlayDeploySection,
    env: &dyn EnvLookup,
) -> Result<GoogleServiceAccount, String> {
    if let Some(json_secret) = resolve_optional_secret_env(
        env,
        cfg.service_account_json_env.as_deref(),
        &[
            "NV_GOOGLE_PLAY_SERVICE_ACCOUNT_JSON",
            "GOOGLE_PLAY_SERVICE_ACCOUNT_JSON",
        ],
    ) {
        return parse_google_service_account(&json_secret);
    }

    if let Some((var_name, path_str)) = resolve_optional_non_secret_env(
        env,
        cfg.service_account_path_env.as_deref(),
        &[
            "NV_GOOGLE_PLAY_SERVICE_ACCOUNT_PATH",
            "GOOGLE_APPLICATION_CREDENTIALS",
        ],
    ) {
        let content = fs::read_to_string(&path_str).map_err(|e| {
            format!("failed to read Google Play service account file '{path_str}' (from {var_name}): {e}")
        })?;
        let wrapped = SecretValue::new(var_name, content);
        return parse_google_service_account(&wrapped);
    }

    Err(
        "missing Google Play service account credentials: set NV_GOOGLE_PLAY_SERVICE_ACCOUNT_JSON \
         (raw or base64 JSON) or NV_GOOGLE_PLAY_SERVICE_ACCOUNT_PATH / GOOGLE_APPLICATION_CREDENTIALS"
            .to_owned(),
    )
}

fn select_play_artifacts(
    artifacts: &[DeployArtifact],
) -> Result<Vec<(PlayArtifactKind, &DeployArtifact)>, String> {
    let mut aabs: Vec<(PlayArtifactKind, &DeployArtifact)> = artifacts
        .iter()
        .filter(|a| ends_with_ignore_ascii_case(&a.filename, ".aab"))
        .map(|a| (PlayArtifactKind::Bundle, a))
        .collect();
    aabs.sort_by(|a, b| a.1.filename.cmp(&b.1.filename));
    if !aabs.is_empty() {
        return Ok(aabs);
    }
    let mut apks: Vec<(PlayArtifactKind, &DeployArtifact)> = artifacts
        .iter()
        .filter(|a| ends_with_ignore_ascii_case(&a.filename, ".apk"))
        .map(|a| (PlayArtifactKind::Apk, a))
        .collect();
    apks.sort_by(|a, b| a.1.filename.cmp(&b.1.filename));
    if !apks.is_empty() {
        return Ok(apks);
    }
    Err("no Android .aab or .apk artifact found for Google Play deployment".to_owned())
}

pub(crate) fn format_play_error(
    action: &str,
    status: u16,
    body: &[u8],
    secrets: &[&SecretValue],
) -> String {
    let raw = String::from_utf8_lossy(body);
    let msg = if let Ok(v) = serde_json::from_str::<Value>(&raw) {
        let detail = v
            .get("error")
            .and_then(|e| e.get("message").or(Some(e)))
            .and_then(Value::as_str)
            .or_else(|| v.get("error_description").and_then(Value::as_str))
            .unwrap_or(raw.trim());
        format!("Google Play API error during {action} (HTTP {status}): {detail}")
    } else {
        format!("Google Play API error during {action} (HTTP {status}): {}", raw.trim())
    };
    sanitize_secrets(&msg, secrets)
}

pub(crate) fn play_authed_request(
    method: HttpMethod,
    url: &str,
    access_token: &SecretValue,
    opts: &DeployOptions,
) -> HttpRequest {
    let bearer = SecretValue::new(
        access_token.source_env(),
        format!("Bearer {}", access_token.expose_secret()),
    );
    let mut req = HttpRequest::new(method, url)
        .header("Accept", "application/json")
        .secret_header("Authorization", bearer);
    if let Some(t) = opts.timeout {
        req = req.timeout(t);
    }
    req
}

/// Google Play Android Publisher API v3 [`DeployProvider`].
#[derive(Debug, Clone)]
pub(crate) struct GooglePlayDeployProvider {
    /// Optional fixed epoch timestamp for deterministic JWT tests.
    pub now_epoch_override: Option<u64>,
    /// API base URL (defaults to `https://androidpublisher.googleapis.com`).
    pub api_base: String,
    /// Upload base URL (defaults to `https://androidpublisher.googleapis.com/upload`).
    pub upload_base: String,
    /// Size threshold (bytes) above which uploads use `uploadType=resumable` sessions.
    pub resumable_threshold_bytes: u64,
    /// Chunk size (bytes) for resumable upload `PUT` requests.
    pub resumable_chunk_size_bytes: usize,
}

impl GooglePlayDeployProvider {
    /// Creates a [`GooglePlayDeployProvider`] targeting Google Play production endpoints.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            now_epoch_override: None,
            api_base: DEFAULT_PLAY_API_BASE.to_owned(),
            upload_base: DEFAULT_PLAY_UPLOAD_BASE.to_owned(),
            resumable_threshold_bytes: DEFAULT_RESUMABLE_THRESHOLD_BYTES,
            resumable_chunk_size_bytes: DEFAULT_RESUMABLE_CHUNK_BYTES,
        }
    }
}

impl Default for GooglePlayDeployProvider {
    fn default() -> Self {
        Self::new()
    }
}

fn exchange_service_account_token(
    sa: &GoogleServiceAccount,
    now_secs: u64,
    opts: &DeployOptions,
    transport: &mut dyn HttpTransport,
) -> Result<SecretValue, String> {
    let jwt = mint_google_service_account_jwt(
        sa.private_key.expose_secret(),
        &sa.client_email,
        PLAY_OAUTH_SCOPE,
        &sa.token_uri,
        now_secs,
        OAUTH_JWT_TTL_SECS,
    )
    .map_err(|e| {
        sanitize_secrets(
            &format!("failed to mint Google Play RS256 OAuth2 JWT: {e}"),
            &[&sa.private_key],
        )
    })?;
    let jwt_secret = SecretValue::new("GOOGLE_PLAY_OAUTH_JWT", jwt);
    let form_body = format!(
        "grant_type={}&assertion={}",
        url_encode_component("urn:ietf:params:oauth:grant-type:jwt-bearer"),
        url_encode_component(jwt_secret.expose_secret())
    );
    let mut token_req = HttpRequest::new(HttpMethod::Post, &sa.token_uri)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json")
        .body_bytes(form_body.into_bytes());
    if let Some(t) = opts.timeout {
        token_req = token_req.timeout(t);
    }

    let secrets = [&sa.private_key, &jwt_secret];
    let resp = send_deploy_request(transport, &token_req, &opts.retry_policy, &secrets)?;
    if !resp.is_success() {
        return Err(format_play_error("OAuth2 token exchange", resp.status, &resp.body, &secrets));
    }
    let parsed: Value = resp.json().map_err(|e| {
        sanitize_secrets(&format!("invalid Google OAuth2 token response: {e}"), &secrets)
    })?;
    let access_token = parsed
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Google OAuth2 response missing 'access_token'".to_owned())?;
    Ok(SecretValue::new("GOOGLE_PLAY_ACCESS_TOKEN", access_token))
}

fn deploy_google_play_inner(
    provider: &GooglePlayDeployProvider,
    opts: &DeployOptions,
    env: &dyn EnvLookup,
    transport: &mut dyn HttpTransport,
) -> Result<DeployOutcome, String> {
    if opts.app_id.trim().is_empty() {
        return Err("Google Play deploy requires a non-empty Android package name (app_id)".to_owned());
    }
    let cfg: GooglePlayDeploySection = opts.manifest.deploy.google_play.clone().unwrap_or_default();
    let (status, _user_fraction) = resolve_play_release_status(&cfg, opts)?;

    let (artifacts, halt_version_codes) = if status == PlayReleaseStatus::Halted {
        let codes = validate_explicit_halt_version_codes(&opts.play_version_codes)?;
        (Vec::new(), Some(codes))
    } else {
        let selected = select_play_artifacts(&opts.artifacts)?;
        // Inspect every merged APK/AAB manifest BEFORE calling the Google Play API.
        for (kind, art) in &selected {
            inspect_play_artifact_manifest(&art.path, *kind)?;
        }
        (selected, None)
    };

    let sa = resolve_service_account(&cfg, env)?;
    let now_secs = provider.now_epoch_override.unwrap_or_else(|| {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
    });

    let access_token = exchange_service_account_token(&sa, now_secs, opts, transport)?;
    let secrets = [&sa.private_key, &access_token];

    let pkg_enc = url_encode_component(&opts.app_id);
    let edits_base = format!(
        "{}/androidpublisher/v3/applications/{pkg_enc}/edits",
        provider.api_base.trim_end_matches('/')
    );
    let upload_edits_base = format!(
        "{}/androidpublisher/v3/applications/{pkg_enc}/edits",
        provider.upload_base.trim_end_matches('/')
    );

    // 1. Open transactional Edit.
    let create_req = play_authed_request(HttpMethod::Post, &edits_base, &access_token, opts)
        .body_json(&json!({}))
        .map_err(|e| format!("failed to build Play edit request: {e}"))?;
    let create_resp = send_deploy_request(transport, &create_req, &opts.retry_policy, &secrets)?;
    if !create_resp.is_success() {
        return Err(format_play_error("create edit", create_resp.status, &create_resp.body, &secrets));
    }
    let edit_val: Value = create_resp
        .json()
        .map_err(|e| sanitize_secrets(&format!("invalid Play edit JSON: {e}"), &secrets))?;
    let edit_id = edit_val
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Google Play create-edit response missing 'id'".to_owned())?
        .to_owned();
    let edit_enc = url_encode_component(&edit_id);

    let result = (|| -> Result<DeployOutcome, String> {
        let mut version_codes = Vec::new();
        let mut uploaded = Vec::new();

        if let Some(codes) = halt_version_codes {
            version_codes = codes;
        } else {
            // 2. Upload each .aab bundle or .apk via media or chunked resumable upload.
            for (kind, art) in &artifacts {
                let vc = upload_play_artifact(
                    &upload_edits_base,
                    &edit_enc,
                    *kind,
                    art,
                    &access_token,
                    opts,
                    provider.resumable_threshold_bytes,
                    provider.resumable_chunk_size_bytes,
                    transport,
                    &secrets,
                )?;
                version_codes.push(vc.clone());
                uploaded.push(format!("{} (versionCode={vc})", art.filename));
            }
        }

        // 3. Assign version codes to target track with validated typed status.
        let track_url = format!(
            "{edits_base}/{edit_enc}/tracks/{}",
            url_encode_component(&cfg.track)
        );
        let track_payload = build_track_release_payload(&cfg, opts, &version_codes)?;
        let track_req = play_authed_request(HttpMethod::Put, &track_url, &access_token, opts)
            .body_json(&track_payload)
            .map_err(|e| format!("failed to serialize Play track payload: {e}"))?;
        let track_resp = send_deploy_request(transport, &track_req, &opts.retry_policy, &secrets)?;
        if !track_resp.is_success() {
            return Err(format_play_error(
                &format!("update track '{}'", cfg.track),
                track_resp.status,
                &track_resp.body,
                &secrets,
            ));
        }

        // 4. Commit transactional Edit.
        let commit_url = if cfg.changes_not_sent_for_review {
            format!("{edits_base}/{edit_enc}:commit?changesNotSentForReview=true")
        } else {
            format!("{edits_base}/{edit_enc}:commit")
        };
        let commit_req = play_authed_request(HttpMethod::Post, &commit_url, &access_token, opts);
        let commit_resp =
            send_deploy_request(transport, &commit_req, &opts.retry_policy, &secrets)?;
        if !commit_resp.is_success() {
            return Err(format_play_error(
                "commit edit",
                commit_resp.status,
                &commit_resp.body,
                &secrets,
            ));
        }

        Ok(DeployOutcome {
            channel: DeployChannel::GooglePlay,
            dry_run: false,
            uploaded,
            release_url: Some(format!(
                "https://play.google.com/console/developers/app/{pkg_enc}"
            )),
            external_id: Some(edit_id.clone()),
            notes: vec![format!(
                "committed Google Play edit '{edit_id}' to track '{}' (status={}, versionCodes={})",
                cfg.track,
                status.as_api_str(),
                version_codes.join(",")
            )],
        })
    })();

    if result.is_err() {
        let del_url = format!("{edits_base}/{edit_enc}");
        let del_req = play_authed_request(HttpMethod::Delete, &del_url, &access_token, opts);
        let _ = transport.send(&del_req);
    }

    result
}

impl DeployProvider for GooglePlayDeployProvider {
    fn channel(&self) -> DeployChannel {
        DeployChannel::GooglePlay
    }

    fn plan(&self, opts: &DeployOptions, env: &dyn EnvLookup) -> Result<DeployPlan, String> {
        let cfg: GooglePlayDeploySection = opts.manifest.deploy.google_play.clone().unwrap_or_default();
        let (status, user_fraction) = resolve_play_release_status(&cfg, opts)?;
        let sa = resolve_service_account(&cfg, env)?;

        let mut actions = vec![
            format!(
                "Mint RS256 OAuth2 JWT for '{}' via {} and exchange at {}",
                sa.client_email, sa.source_label, sa.token_uri
            ),
            format!("POST Android Publisher edit for package '{}'", opts.app_id),
        ];

        let summary_detail = if status == PlayReleaseStatus::Halted {
            let codes = validate_explicit_halt_version_codes(&opts.play_version_codes)?;
            actions.push(format!(
                "PUT track '{}' (status=halted, versionCodes=[{}]) and commit edit (changesNotSentForReview={})",
                cfg.track,
                codes.join(", "),
                cfg.changes_not_sent_for_review
            ));
            format!("halt versionCodes=[{}]", codes.join(", "))
        } else {
            let artifacts = select_play_artifacts(&opts.artifacts)?;
            for (kind, art) in &artifacts {
                if art.path.is_file() {
                    inspect_play_artifact_manifest(&art.path, *kind)?;
                }
                let endpoint = match kind {
                    PlayArtifactKind::Bundle => "bundles",
                    PlayArtifactKind::Apk => "apks",
                };
                let mode = fs::metadata(&art.path)
                    .map(|m| {
                        if m.len() > self.resumable_threshold_bytes {
                            "resumable"
                        } else {
                            "media"
                        }
                    })
                    .unwrap_or("media");
                actions.push(format!("Upload '{}' to {endpoint}?uploadType={mode}", art.filename));
            }
            actions.push(format!(
                "PUT track '{}' (status={}, userFraction={user_fraction:?}) and commit edit (changesNotSentForReview={})",
                cfg.track,
                status.as_api_str(),
                cfg.changes_not_sent_for_review
            ));
            format!("{} artifact(s), status={}", artifacts.len(), status.as_api_str())
        };

        Ok(DeployPlan {
            channel: DeployChannel::GooglePlay,
            summary: format!(
                "Google Play '{}' track '{}' ({summary_detail})",
                opts.app_id, cfg.track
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
        deploy_google_play_inner(self, opts, env, transport)
    }
}
