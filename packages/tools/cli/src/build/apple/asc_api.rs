//! App Store Connect REST API v1 client for automated iOS & macOS App Store submission
//! (`nv build -t ios --submit` and `nv deploy apple`).
//!
//! Mints pure-Rust `ES256` JWTs from the App Store Connect API `.p8` key via
//! [`crate::release::mint_asc_es256_jwt`] (zero `openssl` CLI dependency) and executes HTTPS
//! requests over [`crate::net::HttpTransport`] (keeping `Authorization` headers strictly off
//! process `argv`).

use std::env;
use std::fs;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::net::{
    sanitize_secrets, send_with_retry, url_encode_component, CurlHttpTransport, HttpMethod,
    HttpRequest, HttpTransport, RetryPolicy, SecretValue,
};
use crate::release::mint_asc_es256_jwt;

use super::ios_device::AscAuthKey;

const ASC_API_BASE: &str = "https://api.appstoreconnect.apple.com/v1";
const JWT_LIFETIME_SECS: u64 = 900; // 15 minutes (Apple max is 20 minutes)
const JWT_REFRESH_AFTER_SECS: u64 = 600; // Refresh after 10 minutes during long build polls
const DEFAULT_POLL_INTERVAL_SECS: u64 = 15;
const DEFAULT_POLL_TIMEOUT_SECS: u64 = 20 * 60;

/// Target App Store Connect platform (`IOS` or `MAC_OS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AscPlatform {
    /// iOS / iPadOS (`.ipa`).
    Ios,
    /// macOS App Store (`.pkg`).
    Macos,
}

impl AscPlatform {
    /// App Store Connect REST API v1 `platform` enum string.
    #[must_use]
    pub(crate) const fn asc_api_value(self) -> &'static str {
        match self {
            Self::Ios => "IOS",
            Self::Macos => "MAC_OS",
        }
    }

    /// `xcrun altool --type` platform flag value.
    #[must_use]
    pub(crate) const fn altool_type(self) -> &'static str {
        match self {
            Self::Ios => "ios",
            Self::Macos => "macos",
        }
    }

    /// Parses a platform string (`ios`, `macos`, `mac_os`, `osx`).
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("ios") {
            Ok(Self::Ios)
        } else if trimmed.eq_ignore_ascii_case("macos")
            || trimmed.eq_ignore_ascii_case("mac_os")
            || trimmed.eq_ignore_ascii_case("osx")
        {
            Ok(Self::Macos)
        } else {
            Err(format!(
                "unsupported App Store Connect platform '{raw}' (expected 'ios' or 'macos')"
            ))
        }
    }
}

/// Inputs required to attach a newly uploaded Apple build and submit it for App Store Review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AscSubmitRequest {
    pub platform: AscPlatform,
    pub bundle_id: String,
    pub app_store_id: Option<String>,
    pub short_version: String,
    pub build_number: String,
    pub poll_interval: Duration,
    pub poll_timeout: Duration,
}

impl AscSubmitRequest {
    /// Creates an iOS [`AscSubmitRequest`] with default polling timeouts.
    pub(crate) fn new(
        bundle_id: String,
        app_store_id: Option<String>,
        short_version: String,
        build_number: String,
    ) -> Self {
        Self::for_platform(AscPlatform::Ios, bundle_id, app_store_id, short_version, build_number)
    }

    /// Creates an [`AscSubmitRequest`] for either [`AscPlatform::Ios`] or [`AscPlatform::Macos`].
    pub(crate) fn for_platform(
        platform: AscPlatform,
        bundle_id: String,
        app_store_id: Option<String>,
        short_version: String,
        build_number: String,
    ) -> Self {
        let timeout_secs = env::var("NV_ASC_POLL_TIMEOUT_SECS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&s| s > 0)
            .unwrap_or(DEFAULT_POLL_TIMEOUT_SECS);
        Self {
            platform,
            bundle_id,
            app_store_id,
            short_version,
            build_number,
            poll_interval: Duration::from_secs(DEFAULT_POLL_INTERVAL_SECS),
            poll_timeout: Duration::from_secs(timeout_secs),
        }
    }
}

/// Identifiers returned after a successful App Store Review submission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AscSubmitOutcome {
    pub app_id: String,
    pub build_id: String,
    pub version_id: String,
    pub submission_id: String,
}

/// Mints an App Store Connect API v1 ES256 JWT signed by `auth.key_path` using pure-Rust `ring`.
pub(crate) fn mint_asc_jwt(auth: &AscAuthKey, now_epoch_secs: u64) -> Result<String, String> {
    if !auth.key_path.is_file() {
        return Err(format!(
            "App Store Connect API key file not found: '{}'",
            auth.key_path.display()
        ));
    }
    let pem = fs::read_to_string(&auth.key_path).map_err(|e| {
        format!("failed to read App Store Connect API key '{}': {e}", auth.key_path.display())
    })?;
    mint_asc_es256_jwt(&pem, &auth.key_id, &auth.issuer_id, now_epoch_secs, JWT_LIFETIME_SECS)
        .map_err(|e| format!("failed to mint App Store Connect ES256 JWT: {e}"))
}

pub(crate) fn unix_now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Formats an App Store Connect JSON API error payload into a readable message.
pub(crate) fn format_asc_api_error(method: &str, url: &str, status: u16, body: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<Value>(body)
        && let Some(errors) = parsed.get("errors").and_then(Value::as_array)
        && !errors.is_empty()
    {
        let details: Vec<String> = errors
            .iter()
            .map(|e| {
                let title = e.get("title").and_then(Value::as_str).unwrap_or("Error");
                let detail = e.get("detail").and_then(Value::as_str).unwrap_or("");
                let code = e.get("code").and_then(Value::as_str).unwrap_or("");
                match (code.is_empty(), detail.is_empty()) {
                    (false, false) => format!("{title} [{code}]: {detail}"),
                    (true, false) => format!("{title}: {detail}"),
                    (false, true) => format!("{title} [{code}]"),
                    (true, true) => title.to_owned(),
                }
            })
            .collect();
        return format!(
            "App Store Connect API error ({status} on {method} {url}): {}",
            details.join("; ")
        );
    }
    let snippet = body.trim();
    if snippet.is_empty() {
        format!("App Store Connect API error ({status} on {method} {url})")
    } else {
        format!("App Store Connect API error ({status} on {method} {url}): {snippet}")
    }
}

fn asc_json_request<FSleep>(
    transport: &mut dyn HttpTransport,
    method: HttpMethod,
    path_and_query: &str,
    token: &SecretValue,
    body: Option<&Value>,
    sleep_fn: &mut FSleep,
) -> Result<Value, String>
where
    FSleep: FnMut(Duration),
{
    let url = format!("{ASC_API_BASE}{path_and_query}");
    let bearer = SecretValue::new("ASC_JWT", format!("Bearer {}", token.expose_secret()));
    let secrets = [token, &bearer];
    let mut req = HttpRequest::new(method, &url)
        .header("Accept", "application/json")
        .secret_header("Authorization", bearer.clone());
    if let Some(payload) = body {
        req = req.body_json(payload).map_err(|e| {
            sanitize_secrets(
                &format!("failed to build ASC JSON request ({method:?} {url}): {e}"),
                &secrets,
            )
        })?;
    }
    let policy = RetryPolicy::default();
    let resp = send_with_retry(transport, &req, &policy, sleep_fn).map_err(|e| {
        sanitize_secrets(
            &format!("App Store Connect request failed ({} {url}): {e}", method.as_str()),
            &secrets,
        )
    })?;
    let body_text = String::from_utf8_lossy(&resp.body);
    if !resp.is_success() {
        return Err(sanitize_secrets(
            &format_asc_api_error(method.as_str(), &url, resp.status, &body_text),
            &secrets,
        ));
    }
    if body_text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&body_text).map_err(|e| {
        sanitize_secrets(
            &format!(
                "failed to parse App Store Connect JSON response ({} {url}): {e}",
                method.as_str()
            ),
            &secrets,
        )
    })
}

/// Production entry point: submits an uploaded iOS or macOS build for App Store Review via the
/// App Store Connect REST API v1.
pub(crate) fn submit_build_to_app_store(
    auth: &AscAuthKey,
    req: &AscSubmitRequest,
) -> Result<AscSubmitOutcome, String> {
    let mut transport = CurlHttpTransport::new();
    submit_build_with_transport(
        &mut transport,
        || mint_asc_jwt(auth, unix_now_secs()),
        thread::sleep,
        req,
    )
}

/// Convenience wrapper for iOS builds (`nv build -t ios --submit`).
pub(crate) fn submit_ios_build_to_app_store(
    auth: &AscAuthKey,
    req: &AscSubmitRequest,
) -> Result<AscSubmitOutcome, String> {
    submit_build_to_app_store(auth, req)
}

/// Resolves the App Store Connect numeric `app_id` and polls `GET /v1/builds` until the uploaded
/// build reaches `processingState == "VALID"`.
pub(crate) fn poll_build_until_valid_with_transport<FToken, FSleep>(
    transport: &mut dyn HttpTransport,
    mut mint_token: FToken,
    mut sleep_fn: FSleep,
    req: &AscSubmitRequest,
) -> Result<(String, String), String>
where
    FToken: FnMut() -> Result<String, String>,
    FSleep: FnMut(Duration),
{
    let mut token = SecretValue::new("ASC_JWT", mint_token()?);
    let mut token_minted_at = Instant::now();
    let app_id = resolve_app_id(transport, &token, req, &mut sleep_fn)?;
    let build_id = poll_build_loop(
        transport,
        &app_id,
        req,
        &mut token,
        &mut token_minted_at,
        &mut mint_token,
        &mut sleep_fn,
    )?;
    Ok((app_id, build_id))
}

fn resolve_app_id<FSleep>(
    transport: &mut dyn HttpTransport,
    token: &SecretValue,
    req: &AscSubmitRequest,
    sleep_fn: &mut FSleep,
) -> Result<String, String>
where
    FSleep: FnMut(Duration),
{
    if let Some(explicit) = req.app_store_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(explicit.to_owned());
    }
    let q = format!("/apps?filter[bundleId]={}&limit=1", url_encode_component(&req.bundle_id));
    let resp = asc_json_request(transport, HttpMethod::Get, &q, token, None, sleep_fn)?;
    resp.get("data")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("id"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            format!(
                "no App Store Connect app found for bundleId '{}'; create the app in App Store Connect or set [apple].app_store_id in nativeview.toml",
                req.bundle_id
            )
        })
}

fn refresh_token_if_needed<FToken>(
    token: &mut SecretValue,
    minted_at: &mut Instant,
    mint_token: &mut FToken,
) -> Result<(), String>
where
    FToken: FnMut() -> Result<String, String>,
{
    if minted_at.elapsed() >= Duration::from_secs(JWT_REFRESH_AFTER_SECS) {
        *token = SecretValue::new("ASC_JWT", mint_token()?);
        *minted_at = Instant::now();
    }
    Ok(())
}

fn poll_build_loop<FToken, FSleep>(
    transport: &mut dyn HttpTransport,
    app_id: &str,
    req: &AscSubmitRequest,
    token: &mut SecretValue,
    token_minted_at: &mut Instant,
    mint_token: &mut FToken,
    sleep_fn: &mut FSleep,
) -> Result<String, String>
where
    FToken: FnMut() -> Result<String, String>,
    FSleep: FnMut(Duration),
{
    println!(
        "==> Waiting for App Store Connect to process {} build {} ({}) for app {}...",
        req.platform.asc_api_value(),
        req.build_number,
        req.short_version,
        app_id
    );
    let build_query = format!(
        "/builds?filter[app]={}&filter[version]={}&filter[preReleaseVersion.version]={}&filter[preReleaseVersion.platform]={}&limit=5",
        url_encode_component(app_id),
        url_encode_component(&req.build_number),
        url_encode_component(&req.short_version),
        url_encode_component(req.platform.asc_api_value()),
    );
    let poll_start = Instant::now();
    loop {
        refresh_token_if_needed(token, token_minted_at, mint_token)?;
        let resp =
            asc_json_request(transport, HttpMethod::Get, &build_query, token, None, sleep_fn)?;
        if let Some(builds) = resp.get("data").and_then(Value::as_array)
            && let Some(first) = builds.first()
        {
            let id = first.get("id").and_then(Value::as_str).unwrap_or_default();
            let state = first
                .get("attributes")
                .and_then(|a| a.get("processingState"))
                .and_then(Value::as_str)
                .unwrap_or("PROCESSING");
            match state {
                "VALID" if !id.is_empty() => return Ok(id.to_owned()),
                "FAILED" | "INVALID" => {
                    return Err(format!(
                        "App Store Connect rejected build {} ({}) with processingState='{state}' (build id: {id})",
                        req.build_number, req.short_version
                    ));
                }
                _ => {}
            }
        }
        if poll_start.elapsed() >= req.poll_timeout {
            return Err(format!(
                "timed out after {}s waiting for build {} ({}) to reach processingState=VALID in App Store Connect (set NV_ASC_POLL_TIMEOUT_SECS to wait longer)",
                req.poll_timeout.as_secs(),
                req.build_number,
                req.short_version
            ));
        }
        sleep_fn(req.poll_interval);
    }
}

/// Testable state machine for App Store Connect submission (supports both iOS and macOS):
/// 1. Resolve `app_id` (explicit `app_store_id` or `GET /v1/apps?filter[bundleId]=...`).
/// 2. Poll `GET /v1/builds` until `processingState == "VALID"`.
/// 3. Find, update, or create the editable `appStoreVersion` for `req.platform` and `short_version`.
/// 4. Attach `build_id` to `version_id`.
/// 5. Create a `reviewSubmission` for `req.platform`, add `appStoreVersion` as a
///    `reviewSubmissionItem`, and confirm `submitted = true`.
pub(crate) fn submit_build_with_transport<FToken, FSleep>(
    transport: &mut dyn HttpTransport,
    mut mint_token: FToken,
    mut sleep_fn: FSleep,
    req: &AscSubmitRequest,
) -> Result<AscSubmitOutcome, String>
where
    FToken: FnMut() -> Result<String, String>,
    FSleep: FnMut(Duration),
{
    let mut token = SecretValue::new("ASC_JWT", mint_token()?);
    let mut token_minted_at = Instant::now();
    let platform_str = req.platform.asc_api_value();

    // 1. Resolve App Store Connect app ID.
    let app_id = resolve_app_id(transport, &token, req, &mut sleep_fn)?;

    // 2. Poll until the uploaded build finishes processing.
    let build_id = poll_build_loop(
        transport,
        &app_id,
        req,
        &mut token,
        &mut token_minted_at,
        &mut mint_token,
        &mut sleep_fn,
    )?;

    // 3. Find, update, or create an editable appStoreVersion for platform + short_version.
    refresh_token_if_needed(&mut token, &mut token_minted_at, &mut mint_token)?;
    let versions_query = format!(
        "/apps/{}/appStoreVersions?filter[platform]={}&filter[appStoreState]=PREPARE_FOR_SUBMISSION,DEVELOPER_REJECTED,REJECTED,METADATA_REJECTED,INVALID_BINARY",
        url_encode_component(&app_id),
        url_encode_component(platform_str),
    );
    let versions_resp =
        asc_json_request(transport, HttpMethod::Get, &versions_query, &token, None, &mut sleep_fn)?;
    let editable_versions = versions_resp
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let version_id = if let Some(exact) = editable_versions.iter().find(|v| {
        v.get("attributes")
            .and_then(|a| a.get("versionString"))
            .and_then(Value::as_str)
            == Some(req.short_version.as_str())
    }) {
        exact
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "App Store Connect returned appStoreVersion without an id".to_owned())?
            .to_owned()
    } else if let Some(existing) = editable_versions.first() {
        let existing_id = existing
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "App Store Connect returned appStoreVersion without an id".to_owned())?
            .to_owned();
        let patch_body = json!({
            "data": {
                "type": "appStoreVersions",
                "id": existing_id,
                "attributes": {
                    "versionString": req.short_version
                }
            }
        });
        asc_json_request(
            transport,
            HttpMethod::Patch,
            &format!("/appStoreVersions/{}", url_encode_component(&existing_id)),
            &token,
            Some(&patch_body),
            &mut sleep_fn,
        )?;
        existing_id
    } else {
        let create_body = json!({
            "data": {
                "type": "appStoreVersions",
                "attributes": {
                    "platform": platform_str,
                    "versionString": req.short_version
                },
                "relationships": {
                    "app": {
                        "data": {
                            "type": "apps",
                            "id": app_id
                        }
                    }
                }
            }
        });
        let created = asc_json_request(
            transport,
            HttpMethod::Post,
            "/appStoreVersions",
            &token,
            Some(&create_body),
            &mut sleep_fn,
        )?;
        created
            .get("data")
            .and_then(|d| d.get("id"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| {
                "App Store Connect POST /appStoreVersions response missing data.id".to_owned()
            })?
    };

    // 4. Attach the processed build to the appStoreVersion.
    println!(
        "==> Attaching build {build_id} to {platform_str} App Store version {} ({version_id})...",
        req.short_version
    );
    let attach_body = json!({
        "data": {
            "type": "builds",
            "id": build_id
        }
    });
    asc_json_request(
        transport,
        HttpMethod::Patch,
        &format!("/appStoreVersions/{}/relationships/build", url_encode_component(&version_id)),
        &token,
        Some(&attach_body),
        &mut sleep_fn,
    )?;

    // 5. Create a reviewSubmission, add the appStoreVersion item, and submit for review.
    println!("==> Submitting {platform_str} App Store version {version_id} for App Review...");
    let sub_body = json!({
        "data": {
            "type": "reviewSubmissions",
            "attributes": {
                "platform": platform_str
            },
            "relationships": {
                "app": {
                    "data": {
                        "type": "apps",
                        "id": app_id
                    }
                }
            }
        }
    });
    let sub_created = asc_json_request(
        transport,
        HttpMethod::Post,
        "/reviewSubmissions",
        &token,
        Some(&sub_body),
        &mut sleep_fn,
    )?;
    let submission_id = sub_created
        .get("data")
        .and_then(|d| d.get("id"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            "App Store Connect POST /reviewSubmissions response missing data.id".to_owned()
        })?;

    let item_body = json!({
        "data": {
            "type": "reviewSubmissionItems",
            "relationships": {
                "reviewSubmission": {
                    "data": {
                        "type": "reviewSubmissions",
                        "id": submission_id
                    }
                },
                "appStoreVersion": {
                    "data": {
                        "type": "appStoreVersions",
                        "id": version_id
                    }
                }
            }
        }
    });
    asc_json_request(
        transport,
        HttpMethod::Post,
        "/reviewSubmissionItems",
        &token,
        Some(&item_body),
        &mut sleep_fn,
    )?;

    let confirm_body = json!({
        "data": {
            "type": "reviewSubmissions",
            "id": submission_id,
            "attributes": {
                "submitted": true
            }
        }
    });
    asc_json_request(
        transport,
        HttpMethod::Patch,
        &format!("/reviewSubmissions/{}", url_encode_component(&submission_id)),
        &token,
        Some(&confirm_body),
        &mut sleep_fn,
    )?;

    Ok(AscSubmitOutcome { app_id, build_id, version_id, submission_id })
}

#[cfg(test)]
#[path = "asc_api_tests.rs"]
mod tests;
