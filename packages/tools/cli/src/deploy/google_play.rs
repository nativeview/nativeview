//! Pure-Rust Google Play Android Publisher API v3 deployment provider (`nv deploy google-play`).
//!
//! Flow:
//! 1. Parse Google Service Account JSON from raw JSON, base64-encoded JSON, or file path via
//!    [`EnvLookup`] + [`SecretValue`].
//! 2. Mint an `RS256` OAuth2 JWT assertion via [`crate::release::mint_google_service_account_jwt`]
//!    (`scope = "https://www.googleapis.com/auth/androidpublisher"`) and exchange for a Bearer token.
//! 3. Execute a transactional Edit:
//!    - `POST .../edits`
//!    - Upload `.aab` (`.../bundles?uploadType=media`) or `.apk` (`.../apks?uploadType=media`)
//!      via streaming [`crate::net::HttpBody::File`]
//!    - `PUT .../edits/{editId}/tracks/{track}` (with `status`, `versionCodes`, optional
//!      `userFraction` when `inProgress`, and localized `releaseNotes`)
//!    - `POST .../edits/{editId}:commit` (deleting the open edit on mid-flight error).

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlayArtifactKind {
    Bundle,
    Apk,
}

fn select_play_artifacts(artifacts: &[DeployArtifact]) -> Result<Vec<(PlayArtifactKind, &DeployArtifact)>, String> {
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

fn format_play_error(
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

fn play_authed_request(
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
}

impl GooglePlayDeployProvider {
    /// Creates a [`GooglePlayDeployProvider`] targeting Google Play production endpoints.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            now_epoch_override: None,
            api_base: DEFAULT_PLAY_API_BASE.to_owned(),
            upload_base: DEFAULT_PLAY_UPLOAD_BASE.to_owned(),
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

fn build_track_release_payload(
    cfg: &GooglePlayDeploySection,
    opts: &DeployOptions,
    version_codes: &[String],
) -> Value {
    let draft = opts.draft_override.unwrap_or(cfg.draft);
    let rollout_fraction = cfg.rollout_fraction();
    let (status, user_fraction) = if draft {
        ("draft", None)
    } else if let Some(frac) = rollout_fraction
        && frac < 1.0
    {
        ("inProgress", Some(frac))
    } else {
        ("completed", None)
    };

    let mut release = json!({
        "name": opts.version,
        "status": status,
        "versionCodes": version_codes,
    });
    if let Some(obj) = release.as_object_mut() {
        if let Some(frac) = user_fraction {
            obj.insert("userFraction".to_owned(), json!(frac));
        }
        if !opts.localized_release_notes.is_empty() {
            let notes: Vec<Value> = opts
                .localized_release_notes
                .iter()
                .map(|(lang, text)| json!({"language": lang, "text": text}))
                .collect();
            obj.insert("releaseNotes".to_owned(), Value::Array(notes));
        } else if let Some(note) = opts.release_notes.as_deref().filter(|s| !s.trim().is_empty()) {
            obj.insert(
                "releaseNotes".to_owned(),
                json!([{"language": "en-US", "text": note}]),
            );
        }
    }

    json!({
        "track": cfg.track,
        "releases": [release],
    })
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
    let sa = resolve_service_account(&cfg, env)?;
    let artifacts = select_play_artifacts(&opts.artifacts)?;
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
        let mut version_codes = Vec::with_capacity(artifacts.len());
        let mut uploaded = Vec::with_capacity(artifacts.len());

        // 2. Upload each .aab bundle or .apk via streaming HttpBody::File.
        for (kind, art) in &artifacts {
            if !art.path.is_file() {
                return Err(format!(
                    "Google Play deploy artifact not found on disk: '{}'",
                    art.path.display()
                ));
            }
            let (endpoint_suffix, content_type) = match kind {
                PlayArtifactKind::Bundle => ("bundles?uploadType=media", "application/octet-stream"),
                PlayArtifactKind::Apk => {
                    ("apks?uploadType=media", "application/vnd.android.package-archive")
                }
            };
            let upload_url = format!("{upload_edits_base}/{edit_enc}/{endpoint_suffix}");
            let upload_req =
                play_authed_request(HttpMethod::Post, &upload_url, &access_token, opts)
                    .header("Content-Type", content_type)
                    .body_file(&art.path);
            let upload_resp =
                send_deploy_request(transport, &upload_req, &opts.retry_policy, &secrets)?;
            if !upload_resp.is_success() {
                return Err(format_play_error(
                    &format!("upload '{}'", art.filename),
                    upload_resp.status,
                    &upload_resp.body,
                    &secrets,
                ));
            }
            let up_val: Value = upload_resp.json().map_err(|e| {
                sanitize_secrets(&format!("invalid Play upload response JSON: {e}"), &secrets)
            })?;
            let vc = up_val
                .get("versionCode")
                .and_then(|v| {
                    v.as_i64()
                        .map(|n| n.to_string())
                        .or_else(|| v.as_str().map(str::to_owned))
                })
                .ok_or_else(|| {
                    format!(
                        "Google Play upload response for '{}' missing 'versionCode'",
                        art.filename
                    )
                })?;
            version_codes.push(vc.clone());
            uploaded.push(format!("{} (versionCode={vc})", art.filename));
        }

        // 3. Assign uploaded version codes to target track.
        let track_url = format!(
            "{edits_base}/{edit_enc}/tracks/{}",
            url_encode_component(&cfg.track)
        );
        let track_payload = build_track_release_payload(&cfg, opts, &version_codes);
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
                "committed Google Play edit '{edit_id}' to track '{}' (versionCodes={})",
                cfg.track,
                version_codes.join(",")
            )],
        })
    })();

    if result.is_err() {
        // Best-effort cleanup of the uncommitted edit on mid-flight error.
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
        let sa = resolve_service_account(&cfg, env)?;
        let artifacts = select_play_artifacts(&opts.artifacts)?;
        let draft = opts.draft_override.unwrap_or(cfg.draft);
        let mut actions = vec![
            format!(
                "Mint RS256 OAuth2 JWT for '{}' via {} and exchange at {}",
                sa.client_email, sa.source_label, sa.token_uri
            ),
            format!("POST Android Publisher edit for package '{}'", opts.app_id),
        ];
        for (kind, art) in &artifacts {
            let endpoint = match kind {
                PlayArtifactKind::Bundle => "bundles",
                PlayArtifactKind::Apk => "apks",
            };
            actions.push(format!("Upload '{}' to {endpoint}?uploadType=media", art.filename));
        }
        actions.push(format!(
            "PUT track '{}' (draft={}, rollout={:?}) and commit edit (changesNotSentForReview={})",
            cfg.track,
            draft,
            cfg.rollout_fraction(),
            cfg.changes_not_sent_for_review
        ));
        Ok(DeployPlan {
            channel: DeployChannel::GooglePlay,
            summary: format!(
                "Google Play '{}' track '{}' ({} artifact(s))",
                opts.app_id,
                cfg.track,
                artifacts.len()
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
