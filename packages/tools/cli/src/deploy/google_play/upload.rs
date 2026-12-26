//! Simple (`uploadType=media`) and chunked resumable (`uploadType=resumable`) Google Play
//! Android Publisher API v3 artifact upload helpers.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};

use serde_json::{json, Value};

use crate::net::{
    redact_signed_url, sanitize_secrets, HttpMethod, HttpRequest, HttpTransport, SecretValue,
};

use super::super::{send_deploy_request, DeployArtifact, DeployOptions};
use super::inspect::PlayArtifactKind;
use super::{format_play_error, play_authed_request};

/// Default threshold (5 MiB) above which Google Play uploads switch from `uploadType=media` to
/// `uploadType=resumable` chunked sessions.
pub(crate) const DEFAULT_RESUMABLE_THRESHOLD_BYTES: u64 = 5 * 1024 * 1024;
/// Default resumable chunk size (8 MiB — an exact multiple of Google's 256 KiB granularity).
pub(crate) const DEFAULT_RESUMABLE_CHUNK_BYTES: usize = 8 * 1024 * 1024;

fn parse_uploaded_version_code(
    filename: &str,
    body: &[u8],
    secrets: &[&SecretValue],
) -> Result<String, String> {
    let val: Value = serde_json::from_slice(body).map_err(|e| {
        sanitize_secrets(&format!("invalid Play upload response JSON: {e}"), secrets)
    })?;
    val.get("versionCode")
        .and_then(|v| {
            v.as_i64()
                .map(|n| n.to_string())
                .or_else(|| v.as_str().map(str::to_owned))
        })
        .ok_or_else(|| {
            format!("Google Play upload response for '{filename}' missing 'versionCode'")
        })
}

/// Parses a Google resumable upload `308 Resume Incomplete` `Range: bytes=0-<end>` header into
/// the next byte offset to send (`end + 1`). Returns `Ok(None)` when the header is absent.
pub(crate) fn parse_resumable_next_offset(range_header: Option<&str>) -> Result<Option<u64>, String> {
    let Some(raw) = range_header.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let spec = raw
        .strip_prefix("bytes=")
        .or_else(|| raw.strip_prefix("BYTES="))
        .ok_or_else(|| format!("malformed Google Play resumable Range header '{raw}'"))?;
    let (start_str, end_str) = spec
        .split_once('-')
        .ok_or_else(|| format!("malformed Google Play resumable Range header '{raw}'"))?;
    let start = start_str
        .trim()
        .parse::<u64>()
        .map_err(|_| format!("invalid Range start in '{raw}'"))?;
    let end = end_str
        .trim()
        .parse::<u64>()
        .map_err(|_| format!("invalid Range end in '{raw}'"))?;
    if start != 0 || end < start {
        return Err(format!("unexpected Google Play resumable Range '{raw}'"));
    }
    end.checked_add(1)
        .map(Some)
        .ok_or_else(|| "resumable upload Range offset overflow".to_owned())
}

fn artifact_endpoint_and_mime(kind: PlayArtifactKind) -> (&'static str, &'static str) {
    match kind {
        PlayArtifactKind::Bundle => ("bundles", "application/octet-stream"),
        PlayArtifactKind::Apk => ("apks", "application/vnd.android.package-archive"),
    }
}

/// Uploads a single `.aab` or `.apk` using `uploadType=media` (for small payloads) or
/// `uploadType=resumable` chunked sessions with `Content-Range` and `308`/`200` offset handling.
#[allow(clippy::too_many_arguments)]
pub(crate) fn upload_play_artifact(
    upload_edits_base: &str,
    edit_enc: &str,
    kind: PlayArtifactKind,
    art: &DeployArtifact,
    access_token: &SecretValue,
    opts: &DeployOptions,
    resumable_threshold_bytes: u64,
    chunk_size_bytes: usize,
    transport: &mut dyn HttpTransport,
    secrets: &[&SecretValue],
) -> Result<String, String> {
    let meta = fs::metadata(&art.path).map_err(|e| {
        format!("Google Play deploy artifact not found on disk '{}': {e}", art.path.display())
    })?;
    let total_size = meta.len();
    if total_size == 0 {
        return Err(format!(
            "Google Play deploy artifact '{}' is empty (0 bytes)",
            art.path.display()
        ));
    }

    if total_size > resumable_threshold_bytes {
        upload_play_artifact_resumable(
            upload_edits_base,
            edit_enc,
            kind,
            art,
            total_size,
            chunk_size_bytes.max(1),
            access_token,
            opts,
            transport,
            secrets,
        )
    } else {
        upload_play_artifact_media(
            upload_edits_base,
            edit_enc,
            kind,
            art,
            access_token,
            opts,
            transport,
            secrets,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn upload_play_artifact_media(
    upload_edits_base: &str,
    edit_enc: &str,
    kind: PlayArtifactKind,
    art: &DeployArtifact,
    access_token: &SecretValue,
    opts: &DeployOptions,
    transport: &mut dyn HttpTransport,
    secrets: &[&SecretValue],
) -> Result<String, String> {
    let (endpoint, content_type) = artifact_endpoint_and_mime(kind);
    let upload_url = format!("{upload_edits_base}/{edit_enc}/{endpoint}?uploadType=media");
    let upload_req = play_authed_request(HttpMethod::Post, &upload_url, access_token, opts)
        .header("Content-Type", content_type)
        .body_file(&art.path);
    let upload_resp = send_deploy_request(transport, &upload_req, &opts.retry_policy, secrets)?;
    if !upload_resp.is_success() {
        return Err(format_play_error(
            &format!("upload '{}'", art.filename),
            upload_resp.status,
            &upload_resp.body,
            secrets,
        ));
    }
    parse_uploaded_version_code(&art.filename, &upload_resp.body, secrets)
}

#[allow(clippy::too_many_arguments)]
fn upload_play_artifact_resumable(
    upload_edits_base: &str,
    edit_enc: &str,
    kind: PlayArtifactKind,
    art: &DeployArtifact,
    total_size: u64,
    chunk_size: usize,
    access_token: &SecretValue,
    opts: &DeployOptions,
    transport: &mut dyn HttpTransport,
    base_secrets: &[&SecretValue],
) -> Result<String, String> {
    let (endpoint, content_type) = artifact_endpoint_and_mime(kind);
    let init_url = format!("{upload_edits_base}/{edit_enc}/{endpoint}?uploadType=resumable");
    let init_req = play_authed_request(HttpMethod::Post, &init_url, access_token, opts)
        .header("X-Upload-Content-Type", content_type)
        .header("X-Upload-Content-Length", total_size.to_string())
        .body_json(&json!({}))
        .map_err(|e| format!("failed to build Play resumable upload init request: {e}"))?;

    let init_resp = send_deploy_request(transport, &init_req, &opts.retry_policy, base_secrets)?;
    if !init_resp.is_success() {
        return Err(format_play_error(
            &format!("initiate resumable upload for '{}'", art.filename),
            init_resp.status,
            &init_resp.body,
            base_secrets,
        ));
    }
    let session_uri_raw = init_resp
        .header("location")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            format!(
                "Google Play resumable upload initiation for '{}' did not return a Location header",
                art.filename
            )
        })?
        .to_owned();
    let session_secret = SecretValue::new("GOOGLE_PLAY_RESUMABLE_SESSION_URI", session_uri_raw);
    let mut all_secrets: Vec<&SecretValue> = base_secrets.to_vec();
    all_secrets.push(&session_secret);

    let mut file = File::open(&art.path).map_err(|e| {
        format!("failed to open '{}' for resumable upload: {e}", art.path.display())
    })?;
    let mut offset: u64 = 0;
    let mut stalled_attempts: usize = 0;

    while offset < total_size {
        let remaining = total_size - offset;
        let to_read = usize::try_from(remaining.min(chunk_size as u64)).unwrap_or(chunk_size);
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| format!("failed seeking '{}' to offset {offset}: {e}", art.path.display()))?;
        let mut buf = vec![0u8; to_read];
        file.read_exact(&mut buf)
            .map_err(|e| format!("failed reading chunk of '{}': {e}", art.path.display()))?;

        let end_inclusive = offset + (to_read as u64) - 1;
        let content_range = format!("bytes {offset}-{end_inclusive}/{total_size}");
        let mut chunk_req = HttpRequest::new(HttpMethod::Put, session_secret.expose_secret())
            .header("Accept", "application/json")
            .header("Content-Type", content_type)
            .header("Content-Range", &content_range)
            .body_bytes(buf);
        chunk_req.idempotent_override = Some(true);
        if let Some(t) = opts.timeout {
            chunk_req = chunk_req.timeout(t);
        }

        let resp = send_deploy_request(transport, &chunk_req, &opts.retry_policy, &all_secrets)?;
        if resp.status == 200 || resp.status == 201 {
            return parse_uploaded_version_code(&art.filename, &resp.body, &all_secrets);
        }
        if resp.status == 308 {
            let next_offset = match parse_resumable_next_offset(resp.header("range"))? {
                Some(next) if next > offset && next <= total_size => {
                    stalled_attempts = 0;
                    next
                }
                Some(next) if next <= total_size => {
                    stalled_attempts += 1;
                    if stalled_attempts > 3 {
                        return Err(format!(
                            "Google Play resumable upload for '{}' stalled at offset {next} ({})",
                            art.filename,
                            redact_signed_url(session_secret.expose_secret())
                        ));
                    }
                    next
                }
                Some(bad) => {
                    return Err(format!(
                        "Google Play resumable upload returned out-of-bounds offset {bad} > {total_size}"
                    ));
                }
                None => {
                    stalled_attempts += 1;
                    if stalled_attempts > 3 {
                        return Err(format!(
                            "Google Play resumable upload for '{}' returned 308 without Range header repeatedly",
                            art.filename
                        ));
                    }
                    0
                }
            };
            offset = next_offset;
            continue;
        }
        return Err(format_play_error(
            &format!(
                "resumable chunk upload '{}' ({content_range}) at {}",
                art.filename,
                redact_signed_url(session_secret.expose_secret())
            ),
            resp.status,
            &resp.body,
            &all_secrets,
        ));
    }

    Err(format!(
        "Google Play resumable upload for '{}' reached EOF without receiving a 200/201 completion response",
        art.filename
    ))
}
