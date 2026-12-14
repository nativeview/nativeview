//! App Store Connect REST API v1 client for automated iOS App Store Review submission
//! (`nv build -t ios --submit`).
//!
//! Uses an ES256-signed JWT minted from the App Store Connect API `.p8` key (`openssl dgst -sha256
//! -sign`) and `curl` for HTTPS transport, matching the rest of `nativeview-cli`'s zero-extra-dep
//! tooling conventions.

use std::env;
use std::io::Write;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use super::ios_device::AscAuthKey;

const ASC_API_BASE: &str = "https://api.appstoreconnect.apple.com/v1";
const JWT_LIFETIME_SECS: u64 = 900; // 15 minutes (Apple max is 20 minutes)
const JWT_REFRESH_AFTER_SECS: u64 = 600; // Refresh after 10 minutes during long build polls
const DEFAULT_POLL_INTERVAL_SECS: u64 = 15;
const DEFAULT_POLL_TIMEOUT_SECS: u64 = 20 * 60;

/// Inputs required to attach a newly uploaded iOS build and submit it for App Store Review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AscSubmitRequest {
    pub bundle_id: String,
    pub app_store_id: Option<String>,
    pub short_version: String,
    pub build_number: String,
    pub poll_interval: Duration,
    pub poll_timeout: Duration,
}

impl AscSubmitRequest {
    pub(crate) fn new(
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

/// Raw HTTP response returned by an [`AscHttpTransport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AscHttpResponse {
    pub status: u16,
    pub body: String,
}

/// Minimal HTTP transport trait for App Store Connect REST API calls (mockable in unit tests).
pub(crate) trait AscHttpTransport {
    fn request(
        &mut self,
        method: &str,
        url: &str,
        bearer_token: &str,
        json_body: Option<&Value>,
    ) -> Result<AscHttpResponse, String>;
}

/// Production [`AscHttpTransport`] backed by `curl`.
pub(crate) struct CurlAscTransport;

impl AscHttpTransport for CurlAscTransport {
    fn request(
        &mut self,
        method: &str,
        url: &str,
        bearer_token: &str,
        json_body: Option<&Value>,
    ) -> Result<AscHttpResponse, String> {
        let mut cmd = Command::new("curl");
        cmd.args([
            "-sS",
            "-X",
            method,
            "-H",
            &format!("Authorization: Bearer {bearer_token}"),
            "-H",
            "Accept: application/json",
            "-w",
            "\n%{http_code}",
        ]);
        if json_body.is_some() {
            cmd.args(["-H", "Content-Type: application/json", "--data-binary", "@-"]);
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }
        cmd.arg(url);
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to invoke `curl` for App Store Connect API ({method} {url}): {e}"))?;
        if let Some(body) = json_body {
            let serialized = serde_json::to_vec(body)
                .map_err(|e| format!("failed to serialize ASC request body: {e}"))?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin
                    .write_all(&serialized)
                    .map_err(|e| format!("failed to write request body to `curl`: {e}"))?;
            }
        }
        let output = child
            .wait_with_output()
            .map_err(|e| format!("failed waiting for `curl` ({method} {url}): {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "`curl` failed calling App Store Connect API ({method} {url}): {}",
                stderr.trim()
            ));
        }

        let raw = String::from_utf8_lossy(&output.stdout);
        let (body, status_str) = raw.rsplit_once('\n').unwrap_or(("", raw.as_ref()));
        let status = status_str.trim().parse::<u16>().map_err(|_| {
            format!("unexpected HTTP status from `curl` for {method} {url}: '{}'", status_str.trim())
        })?;
        Ok(AscHttpResponse { status, body: body.to_owned() })
    }
}

/// Encodes bytes using RFC 4648 URL-safe Base64 without `=` padding (JWS / JWT format).
pub(crate) fn base64url_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    let mut i = 0;
    while i + 3 <= input.len() {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | (input[i + 2] as u32);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push(TABLE[(n & 0x3F) as usize] as char);
        i += 3;
    }
    match input.len() - i {
        1 => {
            let n = (input[i] as u32) << 16;
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        }
        2 => {
            let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8);
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        }
        _ => {}
    }
    out
}

/// Converts an ASN.1 DER `ECDSA-Sig-Value ::= SEQUENCE { r INTEGER, s INTEGER }` produced by
/// `openssl dgst -sha256 -sign` into the 64-byte IEEE P1363 `r || s` representation required by
/// JWS `ES256` (RFC 7515 §A.3).
pub(crate) fn der_ecdsa_to_raw_rs(der: &[u8]) -> Result<[u8; 64], String> {
    fn read_len(bytes: &[u8], pos: &mut usize) -> Result<usize, String> {
        let first = *bytes.get(*pos).ok_or_else(|| "truncated DER length".to_owned())?;
        *pos += 1;
        if first & 0x80 == 0 {
            return Ok(first as usize);
        }
        let count = (first & 0x7F) as usize;
        if count == 0 || count > 4 {
            return Err(format!("unsupported DER length octets: {count}"));
        }
        let mut len = 0usize;
        for _ in 0..count {
            let b = *bytes.get(*pos).ok_or_else(|| "truncated DER multi-byte length".to_owned())?;
            *pos += 1;
            len = (len << 8) | (b as usize);
        }
        Ok(len)
    }

    fn read_int_32(bytes: &[u8], pos: &mut usize, out: &mut [u8]) -> Result<(), String> {
        let tag = *bytes.get(*pos).ok_or_else(|| "truncated DER integer tag".to_owned())?;
        if tag != 0x02 {
            return Err(format!("expected DER INTEGER tag 0x02, got 0x{tag:02x}"));
        }
        *pos += 1;
        let len = read_len(bytes, pos)?;
        let end = pos.checked_add(len).ok_or_else(|| "DER integer length overflow".to_owned())?;
        let slice = bytes.get(*pos..end).ok_or_else(|| "truncated DER integer payload".to_owned())?;
        *pos = end;

        // Strip leading sign-extension zero bytes.
        let mut trimmed = slice;
        while trimmed.len() > 1 && trimmed[0] == 0x00 {
            trimmed = &trimmed[1..];
        }
        if trimmed.len() > 32 {
            return Err(format!(
                "ECDSA integer component exceeds 32 bytes for P-256 ({} bytes)",
                trimmed.len()
            ));
        }
        out.fill(0);
        out[32 - trimmed.len()..].copy_from_slice(trimmed);
        Ok(())
    }

    let mut pos = 0usize;
    let seq_tag = *der.get(pos).ok_or_else(|| "empty DER signature".to_owned())?;
    if seq_tag != 0x30 {
        return Err(format!("expected DER SEQUENCE tag 0x30, got 0x{seq_tag:02x}"));
    }
    pos += 1;
    let seq_len = read_len(der, &mut pos)?;
    let seq_end = pos.checked_add(seq_len).ok_or_else(|| "DER sequence length overflow".to_owned())?;
    if seq_end > der.len() {
        return Err("truncated DER signature sequence".to_owned());
    }

    let mut raw = [0u8; 64];
    read_int_32(der, &mut pos, &mut raw[..32])?;
    read_int_32(der, &mut pos, &mut raw[32..])?;
    if pos != seq_end {
        return Err("unexpected trailing bytes inside DER ECDSA signature".to_owned());
    }
    Ok(raw)
}

/// Mints an App Store Connect API v1 ES256 JWT signed by `auth.key_path` via `openssl`.
pub(crate) fn mint_asc_jwt(auth: &AscAuthKey, now_epoch_secs: u64) -> Result<String, String> {
    if !auth.key_path.is_file() {
        return Err(format!(
            "App Store Connect API key file not found: '{}'",
            auth.key_path.display()
        ));
    }
    let header = json!({
        "alg": "ES256",
        "kid": auth.key_id,
        "typ": "JWT",
    });
    let payload = json!({
        "iss": auth.issuer_id,
        "iat": now_epoch_secs,
        "exp": now_epoch_secs.saturating_add(JWT_LIFETIME_SECS),
        "aud": "appstoreconnect-v1",
    });
    let signing_input = format!(
        "{}.{}",
        base64url_encode(header.to_string().as_bytes()),
        base64url_encode(payload.to_string().as_bytes()),
    );

    let mut child = Command::new("openssl")
        .args(["dgst", "-sha256", "-sign"])
        .arg(&auth.key_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to invoke `openssl` to sign App Store Connect JWT: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(signing_input.as_bytes())
            .map_err(|e| format!("failed to write JWT signing input to `openssl`: {e}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("failed waiting for `openssl` JWT signing: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "`openssl dgst -sha256 -sign` failed for '{}': {}",
            auth.key_path.display(),
            stderr.trim()
        ));
    }

    let raw_sig = der_ecdsa_to_raw_rs(&output.stdout)?;
    Ok(format!("{signing_input}.{}", base64url_encode(&raw_sig)))
}

fn unix_now_secs() -> u64 {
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

fn asc_json_request(
    transport: &mut dyn AscHttpTransport,
    method: &str,
    path_and_query: &str,
    token: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let url = format!("{ASC_API_BASE}{path_and_query}");
    let resp = transport.request(method, &url, token, body)?;
    if !(200..300).contains(&resp.status) {
        return Err(format_asc_api_error(method, &url, resp.status, &resp.body));
    }
    if resp.body.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&resp.body).map_err(|e| {
        format!("failed to parse App Store Connect JSON response ({method} {url}): {e}")
    })
}

fn url_encode_query_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Production entry point: submits the uploaded build for App Store Review via the App Store
/// Connect REST API v1.
pub(crate) fn submit_ios_build_to_app_store(
    auth: &AscAuthKey,
    req: &AscSubmitRequest,
) -> Result<AscSubmitOutcome, String> {
    let mut transport = CurlAscTransport;
    submit_ios_build_with_transport(
        &mut transport,
        || mint_asc_jwt(auth, unix_now_secs()),
        |d| thread::sleep(d),
        req,
    )
}

/// Testable state machine for App Store Connect submission:
/// 1. Resolve `app_id` (explicit `app_store_id` or `GET /v1/apps?filter[bundleId]=...`).
/// 2. Poll `GET /v1/builds` until `processingState == "VALID"`.
/// 3. Find, update, or create the editable iOS `appStoreVersion` for `short_version`.
/// 4. Attach `build_id` to `version_id`.
/// 5. Create a `reviewSubmission`, add `appStoreVersion` as a `reviewSubmissionItem`, and confirm
///    `submitted = true`.
pub(crate) fn submit_ios_build_with_transport<FToken, FSleep>(
    transport: &mut dyn AscHttpTransport,
    mut mint_token: FToken,
    mut sleep_fn: FSleep,
    req: &AscSubmitRequest,
) -> Result<AscSubmitOutcome, String>
where
    FToken: FnMut() -> Result<String, String>,
    FSleep: FnMut(Duration),
{
    let mut token = mint_token()?;
    let mut token_minted_at = Instant::now();
    let mut ensure_fresh_token = |token: &mut String, minted_at: &mut Instant| -> Result<(), String> {
        if minted_at.elapsed() >= Duration::from_secs(JWT_REFRESH_AFTER_SECS) {
            *token = mint_token()?;
            *minted_at = Instant::now();
        }
        Ok(())
    };

    // 1. Resolve App Store Connect app ID.
    let app_id = if let Some(explicit) = req.app_store_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        explicit.to_owned()
    } else {
        let q = format!("/apps?filter[bundleId]={}&limit=1", url_encode_query_value(&req.bundle_id));
        let resp = asc_json_request(transport, "GET", &q, &token, None)?;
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
            })?
    };

    // 2. Poll until the uploaded build finishes processing.
    println!(
        "==> Waiting for App Store Connect to process build {} ({}) for app {}...",
        req.build_number, req.short_version, app_id
    );
    let build_query = format!(
        "/builds?filter[app]={}&filter[version]={}&filter[preReleaseVersion.version]={}&limit=5",
        url_encode_query_value(&app_id),
        url_encode_query_value(&req.build_number),
        url_encode_query_value(&req.short_version),
    );
    let poll_start = Instant::now();
    let build_id = loop {
        ensure_fresh_token(&mut token, &mut token_minted_at)?;
        let resp = asc_json_request(transport, "GET", &build_query, &token, None)?;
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
                "VALID" if !id.is_empty() => break id.to_owned(),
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
    };

    // 3. Find, update, or create an editable iOS appStoreVersion for short_version.
    ensure_fresh_token(&mut token, &mut token_minted_at)?;
    let versions_query = format!(
        "/apps/{}/appStoreVersions?filter[platform]=IOS&filter[appStoreState]=PREPARE_FOR_SUBMISSION,DEVELOPER_REJECTED,REJECTED,METADATA_REJECTED,INVALID_BINARY",
        url_encode_query_value(&app_id),
    );
    let versions_resp = asc_json_request(transport, "GET", &versions_query, &token, None)?;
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
            "PATCH",
            &format!("/appStoreVersions/{}", url_encode_query_value(&existing_id)),
            &token,
            Some(&patch_body),
        )?;
        existing_id
    } else {
        let create_body = json!({
            "data": {
                "type": "appStoreVersions",
                "attributes": {
                    "platform": "IOS",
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
        let created = asc_json_request(transport, "POST", "/appStoreVersions", &token, Some(&create_body))?;
        created
            .get("data")
            .and_then(|d| d.get("id"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| "App Store Connect POST /appStoreVersions response missing data.id".to_owned())?
    };

    // 4. Attach the processed build to the appStoreVersion.
    println!(
        "==> Attaching build {build_id} to App Store version {} ({version_id})...",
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
        "PATCH",
        &format!("/appStoreVersions/{}/relationships/build", url_encode_query_value(&version_id)),
        &token,
        Some(&attach_body),
    )?;

    // 5. Create a reviewSubmission, add the appStoreVersion item, and submit for review.
    println!("==> Submitting App Store version {version_id} for App Review...");
    let sub_body = json!({
        "data": {
            "type": "reviewSubmissions",
            "attributes": {
                "platform": "IOS"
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
    let sub_created = asc_json_request(transport, "POST", "/reviewSubmissions", &token, Some(&sub_body))?;
    let submission_id = sub_created
        .get("data")
        .and_then(|d| d.get("id"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "App Store Connect POST /reviewSubmissions response missing data.id".to_owned())?;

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
    asc_json_request(transport, "POST", "/reviewSubmissionItems", &token, Some(&item_body))?;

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
        "PATCH",
        &format!("/reviewSubmissions/{}", url_encode_query_value(&submission_id)),
        &token,
        Some(&confirm_body),
    )?;

    Ok(AscSubmitOutcome { app_id, build_id, version_id, submission_id })
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::fs;

    use super::*;

    struct MockTransport {
        calls: Vec<(String, String, Option<Value>)>,
        responses: VecDeque<AscHttpResponse>,
    }

    impl MockTransport {
        fn new(responses: Vec<(u16, Value)>) -> Self {
            Self {
                calls: Vec::new(),
                responses: responses
                    .into_iter()
                    .map(|(status, v)| AscHttpResponse {
                        status,
                        body: if v.is_null() { String::new() } else { v.to_string() },
                    })
                    .collect(),
            }
        }
    }

    impl AscHttpTransport for MockTransport {
        fn request(
            &mut self,
            method: &str,
            url: &str,
            bearer_token: &str,
            json_body: Option<&Value>,
        ) -> Result<AscHttpResponse, String> {
            assert!(!bearer_token.is_empty(), "bearer token must be set");
            self.calls.push((method.to_owned(), url.to_owned(), json_body.cloned()));
            self.responses
                .pop_front()
                .ok_or_else(|| format!("unexpected extra HTTP call: {method} {url}"))
        }
    }

    #[test]
    fn base64url_encodes_without_padding() {
        assert_eq!(base64url_encode(b""), "");
        assert_eq!(base64url_encode(b"f"), "Zg");
        assert_eq!(base64url_encode(b"fo"), "Zm8");
        assert_eq!(base64url_encode(b"foo"), "Zm9v");
        assert_eq!(base64url_encode(&[0xfb, 0xff, 0xfe]), "-__-");
    }

    #[test]
    fn der_ecdsa_to_raw_rs_handles_32_33_and_short_integers() {
        // r = 33 bytes (leading 0x00 + 32 bytes of 0xAA), s = 31 bytes of 0xBB (needs 1 leading 0x00).
        let mut der = vec![0x30, 68]; // SEQUENCE len = (2+33) + (2+31) = 68
        der.push(0x02);
        der.push(33);
        der.push(0x00);
        der.extend(std::iter::repeat_n(0xAA, 32));
        der.push(0x02);
        der.push(31);
        der.extend(std::iter::repeat_n(0xBB, 31));

        let raw = der_ecdsa_to_raw_rs(&der).unwrap();
        assert_eq!(&raw[..32], &[0xAA; 32]);
        assert_eq!(raw[32], 0x00);
        assert_eq!(&raw[33..], &[0xBB; 31]);

        assert!(der_ecdsa_to_raw_rs(&[0x31, 0x00]).is_err());
    }

    #[test]
    fn mint_asc_jwt_signs_valid_es256_jwt_with_ephemeral_p256_key() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = env::temp_dir().join(format!("nv-asc-jwt-test-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let ec_key = dir.join("ec.pem");
        let p8_key = dir.join("AuthKey.p8");

        let st1 = Command::new("openssl")
            .args(["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out"])
            .arg(&ec_key)
            .status();
        let Ok(st1) = st1 else {
            let _ = fs::remove_dir_all(&dir);
            return;
        };
        assert!(st1.success(), "openssl ecparam failed");
        let st2 = Command::new("openssl")
            .args(["pkcs8", "-topk8", "-nocrypt", "-in"])
            .arg(&ec_key)
            .arg("-out")
            .arg(&p8_key)
            .status()
            .unwrap();
        assert!(st2.success(), "openssl pkcs8 failed");

        let auth = AscAuthKey {
            key_path: p8_key,
            key_id: "CP9A4D64H7".to_owned(),
            issuer_id: "4db1ad6e-5448-4a92-9990-b1a66ac43303".to_owned(),
        };
        let jwt = mint_asc_jwt(&auth, 1_700_000_000).unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3, "JWT must have 3 dot-separated segments");
        // 64 raw signature bytes encode to 86 base64url chars without padding.
        assert_eq!(parts[2].len(), 86, "ES256 signature must be 64 raw bytes (86 base64url chars)");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn submit_creates_version_attaches_build_and_submits_review() {
        let mut mock = MockTransport::new(vec![
            // 1. GET /apps?filter[bundleId]=...
            (200, json!({"data": [{"id": "6846677578"}]})),
            // 2a. GET /builds (PROCESSING)
            (200, json!({"data": [{"id": "b-1", "attributes": {"processingState": "PROCESSING"}}]})),
            // 2b. GET /builds (VALID)
            (200, json!({"data": [{"id": "b-1", "attributes": {"processingState": "VALID"}}]})),
            // 3a. GET /apps/.../appStoreVersions (empty)
            (200, json!({"data": []})),
            // 3b. POST /appStoreVersions
            (201, json!({"data": {"id": "ver-1"}})),
            // 4. PATCH /appStoreVersions/ver-1/relationships/build
            (204, Value::Null),
            // 5a. POST /reviewSubmissions
            (201, json!({"data": {"id": "sub-1"}})),
            // 5b. POST /reviewSubmissionItems
            (201, json!({"data": {"id": "item-1"}})),
            // 5c. PATCH /reviewSubmissions/sub-1
            (200, json!({"data": {"id": "sub-1", "attributes": {"state": "WAITING_FOR_REVIEW"}}})),
        ]);

        let req = AscSubmitRequest {
            bundle_id: "com.samuelscheit.portfolio".to_owned(),
            app_store_id: None,
            short_version: "1.0.0".to_owned(),
            build_number: "42".to_owned(),
            poll_interval: Duration::from_millis(1),
            poll_timeout: Duration::from_secs(10),
        };
        let mut sleeps = 0usize;
        let out = submit_ios_build_with_transport(
            &mut mock,
            || Ok("fake-jwt".to_owned()),
            |_| sleeps += 1,
            &req,
        )
        .unwrap();

        assert_eq!(sleeps, 1);
        assert_eq!(out.app_id, "6846677578");
        assert_eq!(out.build_id, "b-1");
        assert_eq!(out.version_id, "ver-1");
        assert_eq!(out.submission_id, "sub-1");
        assert_eq!(mock.calls.len(), 9);
        assert_eq!(mock.calls[8].0, "PATCH");
        assert!(mock.calls[8].1.ends_with("/reviewSubmissions/sub-1"));
        assert_eq!(mock.calls[8].2.as_ref().unwrap()["data"]["attributes"]["submitted"], json!(true));
    }

    #[test]
    fn submit_reuses_existing_version_and_explicit_app_store_id() {
        let mut mock = MockTransport::new(vec![
            // Skips GET /apps because app_store_id is provided.
            (200, json!({"data": [{"id": "b-9", "attributes": {"processingState": "VALID"}}]})),
            (
                200,
                json!({"data": [{"id": "ver-existing", "attributes": {"versionString": "1.2.0"}}]}),
            ),
            (204, Value::Null),
            (201, json!({"data": {"id": "sub-9"}})),
            (201, json!({"data": {"id": "item-9"}})),
            (200, json!({"data": {"id": "sub-9"}})),
        ]);

        let req = AscSubmitRequest {
            bundle_id: "com.samuelscheit.portfolio".to_owned(),
            app_store_id: Some("6846677578".to_owned()),
            short_version: "1.2.0".to_owned(),
            build_number: "9".to_owned(),
            poll_interval: Duration::from_millis(1),
            poll_timeout: Duration::from_secs(10),
        };
        let out = submit_ios_build_with_transport(
            &mut mock,
            || Ok("fake-jwt".to_owned()),
            |_| {},
            &req,
        )
        .unwrap();

        assert_eq!(out.version_id, "ver-existing");
        assert_eq!(mock.calls.len(), 6);
    }

    #[test]
    fn submit_updates_existing_editable_version_string_when_different() {
        let mut mock = MockTransport::new(vec![
            (200, json!({"data": [{"id": "b-2", "attributes": {"processingState": "VALID"}}]})),
            (
                200,
                json!({"data": [{"id": "ver-old", "attributes": {"versionString": "1.0.0"}}]}),
            ),
            (200, json!({"data": {"id": "ver-old"}})), // PATCH versionString -> 1.1.0
            (204, Value::Null),
            (201, json!({"data": {"id": "sub-2"}})),
            (201, json!({"data": {"id": "item-2"}})),
            (200, json!({"data": {"id": "sub-2"}})),
        ]);

        let req = AscSubmitRequest {
            bundle_id: "com.example.app".to_owned(),
            app_store_id: Some("12345".to_owned()),
            short_version: "1.1.0".to_owned(),
            build_number: "2".to_owned(),
            poll_interval: Duration::from_millis(1),
            poll_timeout: Duration::from_secs(10),
        };
        let out = submit_ios_build_with_transport(
            &mut mock,
            || Ok("fake-jwt".to_owned()),
            |_| {},
            &req,
        )
        .unwrap();

        assert_eq!(out.version_id, "ver-old");
        assert_eq!(mock.calls[2].0, "PATCH");
        assert!(mock.calls[2].1.ends_with("/appStoreVersions/ver-old"));
        assert_eq!(
            mock.calls[2].2.as_ref().unwrap()["data"]["attributes"]["versionString"],
            json!("1.1.0")
        );
    }

    #[test]
    fn submit_fails_immediately_on_invalid_build_state() {
        let mut mock = MockTransport::new(vec![(
            200,
            json!({"data": [{"id": "b-bad", "attributes": {"processingState": "INVALID"}}]}),
        )]);
        let req = AscSubmitRequest {
            bundle_id: "com.example.app".to_owned(),
            app_store_id: Some("12345".to_owned()),
            short_version: "1.0.0".to_owned(),
            build_number: "5".to_owned(),
            poll_interval: Duration::from_millis(1),
            poll_timeout: Duration::from_secs(10),
        };
        let err = submit_ios_build_with_transport(
            &mut mock,
            || Ok("fake-jwt".to_owned()),
            |_| panic!("should not sleep on INVALID build"),
            &req,
        )
        .unwrap_err();
        assert!(err.contains("INVALID"), "{err}");
    }

    #[test]
    fn submit_formats_structured_asc_api_errors() {
        let msg = format_asc_api_error(
            "PATCH",
            "https://api.appstoreconnect.apple.com/v1/reviewSubmissions/sub-1",
            409,
            r#"{"errors":[{"status":"409","code":"STATE_ERROR","title":"Cannot submit","detail":"Missing App Store screenshots."}]}"#,
        );
        assert!(msg.contains("409"), "{msg}");
        assert!(msg.contains("STATE_ERROR"), "{msg}");
        assert!(msg.contains("Missing App Store screenshots."), "{msg}");
    }
}
