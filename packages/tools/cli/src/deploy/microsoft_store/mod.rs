//! Pure-Rust Microsoft Store Partner Center Submission API deployment provider
//! (`nv deploy microsoft-store`).
//!
//! Safety guarantees:
//! 1. Existing pending submissions are **preserved by default** (`opts.replace_pending == false`):
//!    deploy fails cleanly with the pending submission ID unless `--replace-pending` is passed.
//! 2. `applicationPackages` / `flightPackages` replacement is computed **by architecture / bundle
//!    identity** rather than blindly marking every existing package `PendingDelete`.
//! 3. Read-only and credential-bearing fields (`fileUploadUrl`, `status`, `statusDetails`, `id`,
//!    etc.) are stripped via [`payload::WritableStoreSubmission`] before `PUT .../submissions/{id}`.

pub(crate) mod manifest;
pub(crate) mod payload;

#[cfg(test)]
mod tests;

use std::env;
use std::fs::{self, OpenOptions};
use std::path::PathBuf;

use nativeview_cli::manifest::{DeployChannel, MicrosoftStoreDeploySection};
use nativeview_hash::hex_lower;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::Value;

use crate::build::package::zip::{write_zip_entries_to_writer, ZipCompression, ZipEntryInput};
use crate::net::{EnvLookup, HttpMethod, HttpRequest, HttpTransport, SecretValue};

use super::{
    ends_with_ignore_ascii_case, redact_signed_url, resolve_non_secret_env,
    resolve_optional_non_secret_env, resolve_secret_env, sanitize_secrets, send_deploy_request,
    url_encode_component, DeployArtifact, DeployOptions, DeployOutcome, DeployPlan, DeployProvider,
};

use payload::{
    inspect_msix_package, update_submission_packages, validate_incoming_against_app_identity,
    MsixPackageDescriptor, WritableStoreSubmission,
};

const DEFAULT_LOGIN_BASE: &str = "https://login.microsoftonline.com";
const DEFAULT_PARTNER_CENTER_BASE: &str = "https://manage.devcenter.microsoft.com";
const PARTNER_CENTER_SCOPE: &str = "https://manage.devcenter.microsoft.com/.default";

/// Microsoft Store Partner Center Submission API [`DeployProvider`].
#[derive(Debug, Clone)]
pub(crate) struct MicrosoftStoreDeployProvider {
    /// Entra ID login base URL (defaults to `https://login.microsoftonline.com`).
    pub login_base: String,
    /// Partner Center API base URL (defaults to `https://manage.devcenter.microsoft.com`).
    pub api_base: String,
}

impl MicrosoftStoreDeployProvider {
    /// Creates a [`MicrosoftStoreDeployProvider`] targeting production Microsoft endpoints.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            login_base: DEFAULT_LOGIN_BASE.to_owned(),
            api_base: DEFAULT_PARTNER_CENTER_BASE.to_owned(),
        }
    }
}

impl Default for MicrosoftStoreDeployProvider {
    fn default() -> Self {
        Self::new()
    }
}

struct ResolvedMsStoreConfig {
    tenant_id: String,
    client_id: String,
    client_secret: SecretValue,
    app_id: String,
    flight_id: Option<String>,
    commit: bool,
    rollout_bps: Option<u16>,
}

fn resolve_ms_store_config(
    opts: &DeployOptions,
    env: &dyn EnvLookup,
) -> Result<ResolvedMsStoreConfig, String> {
    let cfg: MicrosoftStoreDeploySection =
        opts.manifest.deploy.microsoft_store.clone().unwrap_or_default();

    let tenant_id = resolve_non_secret_env(
        env,
        cfg.tenant_id_env.as_deref(),
        &["NV_MS_STORE_TENANT_ID", "AZURE_TENANT_ID"],
        "Microsoft Entra ID tenant ID",
    )?;
    let client_id = resolve_non_secret_env(
        env,
        cfg.client_id_env.as_deref(),
        &["NV_MS_STORE_CLIENT_ID", "AZURE_CLIENT_ID"],
        "Microsoft Entra ID client ID",
    )?;
    let client_secret = resolve_secret_env(
        env,
        cfg.client_secret_env.as_deref(),
        &["NV_MS_STORE_CLIENT_SECRET", "AZURE_CLIENT_SECRET"],
        "Microsoft Entra ID client secret",
    )?;
    let app_id = resolve_non_secret_env(
        env,
        cfg.app_id_env.as_deref(),
        &["NV_MS_STORE_APP_ID", "MS_STORE_APP_ID"],
        "Microsoft Store Partner Center application ID",
    )?;
    let flight_id = resolve_optional_non_secret_env(
        env,
        cfg.flight_id_env.as_deref(),
        &["NV_MS_STORE_FLIGHT_ID", "MS_STORE_FLIGHT_ID"],
    )
    .map(|(_, v)| v);

    let commit = if opts.no_commit { false } else { cfg.commit };

    Ok(ResolvedMsStoreConfig {
        tenant_id,
        client_id,
        client_secret,
        app_id,
        flight_id,
        commit,
        rollout_bps: cfg.rollout_bps,
    })
}

fn select_msix_artifacts(artifacts: &[DeployArtifact]) -> Result<Vec<&DeployArtifact>, String> {
    let mut selected: Vec<&DeployArtifact> = artifacts
        .iter()
        .filter(|a| {
            ends_with_ignore_ascii_case(&a.filename, ".msix")
                || ends_with_ignore_ascii_case(&a.filename, ".msixbundle")
                || ends_with_ignore_ascii_case(&a.filename, ".appx")
                || ends_with_ignore_ascii_case(&a.filename, ".appxbundle")
        })
        .collect();
    selected.sort_by(|a, b| a.filename.cmp(&b.filename));
    if selected.is_empty() {
        return Err(
            "no Windows .msix/.msixbundle/.appx artifact found for Microsoft Store deployment"
                .to_owned(),
        );
    }
    Ok(selected)
}

pub(crate) struct TempZipGuard(pub(crate) PathBuf);

impl TempZipGuard {
    pub(crate) fn bundle_packages(artifacts: &[&DeployArtifact]) -> Result<Self, String> {
        let mut entries = Vec::with_capacity(artifacts.len());
        for art in artifacts {
            if !art.path.is_file() {
                return Err(format!(
                    "Microsoft Store artifact not found on disk: '{}'",
                    art.path.display()
                ));
            }
            let data = fs::read(&art.path).map_err(|e| {
                format!("failed to read '{}' for submission zip: {e}", art.path.display())
            })?;
            entries.push(ZipEntryInput {
                path: art.filename.clone(),
                data,
                unix_mode: 0o100_644,
                compression: ZipCompression::Store,
            });
        }
        let rng = SystemRandom::new();
        let base_tmp = env::temp_dir();
        for _ in 0..32 {
            let mut rand_bytes = [0u8; 16];
            rng.fill(&mut rand_bytes)
                .map_err(|_| "failed generating random bytes for submission zip".to_owned())?;
            let zip_path = base_tmp.join(format!(
                "nv-ms-store-submission-{}-{}.zip",
                std::process::id(),
                hex_lower(&rand_bytes)
            ));
            let mut open = OpenOptions::new();
            open.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                open.mode(0o600);
            }
            match open.open(&zip_path) {
                Ok(file) => {
                    if let Err(e) = write_zip_entries_to_writer(&entries, file) {
                        let _ = fs::remove_file(&zip_path);
                        return Err(e);
                    }
                    return Ok(Self(zip_path));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(format!(
                        "failed to create exclusive submission zip '{}': {e}",
                        zip_path.display()
                    ));
                }
            }
        }
        Err("exhausted attempts creating exclusive Microsoft Store submission zip".to_owned())
    }
}

impl Drop for TempZipGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn ms_authed_request(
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

fn format_ms_error(
    action: &str,
    status: u16,
    body: &[u8],
    secrets: &[&SecretValue],
) -> String {
    let raw = String::from_utf8_lossy(body);
    let msg = if let Ok(v) = serde_json::from_str::<Value>(&raw) {
        let detail = v
            .get("message")
            .or_else(|| v.get("error_description"))
            .or_else(|| v.get("error"))
            .and_then(Value::as_str)
            .unwrap_or(raw.trim());
        format!("Microsoft Store API error during {action} (HTTP {status}): {detail}")
    } else {
        format!("Microsoft Store API error during {action} (HTTP {status}): {}", raw.trim())
    };
    sanitize_secrets(&msg, secrets)
}

fn fetch_entra_access_token(
    login_base: &str,
    cfg: &ResolvedMsStoreConfig,
    opts: &DeployOptions,
    transport: &mut dyn HttpTransport,
) -> Result<SecretValue, String> {
    let token_url = format!(
        "{}/{}/oauth2/v2.0/token",
        login_base.trim_end_matches('/'),
        url_encode_component(&cfg.tenant_id)
    );
    let encoded_secret = SecretValue::new(
        cfg.client_secret.source_env(),
        url_encode_component(cfg.client_secret.expose_secret()),
    );
    let body = format!(
        "grant_type=client_credentials&client_id={}&client_secret={}&scope={}",
        url_encode_component(&cfg.client_id),
        encoded_secret.expose_secret(),
        url_encode_component(PARTNER_CENTER_SCOPE),
    );
    let mut req = HttpRequest::new(HttpMethod::Post, &token_url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json")
        .body_bytes(body.into_bytes());
    if let Some(t) = opts.timeout {
        req = req.timeout(t);
    }
    let secrets = [&cfg.client_secret, &encoded_secret];
    let resp = send_deploy_request(transport, &req, &opts.retry_policy, &secrets)?;
    if !resp.is_success() {
        return Err(format_ms_error(
            "Entra ID OAuth2 token exchange",
            resp.status,
            &resp.body,
            &secrets,
        ));
    }
    let parsed: Value = resp.json().map_err(|e| {
        sanitize_secrets(&format!("invalid Entra ID OAuth2 response JSON: {e}"), &secrets)
    })?;
    let token = parsed
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Entra ID OAuth2 response missing 'access_token'".to_owned())?;
    Ok(SecretValue::new("MS_STORE_ACCESS_TOKEN", token))
}

fn deploy_microsoft_store_inner(
    provider: &MicrosoftStoreDeployProvider,
    opts: &DeployOptions,
    env: &dyn EnvLookup,
    transport: &mut dyn HttpTransport,
) -> Result<DeployOutcome, String> {
    let cfg = resolve_ms_store_config(opts, env)?;
    let artifacts = select_msix_artifacts(&opts.artifacts)?;
    // Fail closed BEFORE making any Partner Center API call if any package/bundle cannot be
    // inspected for exact identity, architecture, and target device family coverage.
    let mut incoming_descs = Vec::with_capacity(artifacts.len());
    for &art in &artifacts {
        incoming_descs.push((inspect_msix_package(art)?, art));
    }
    let access_token = fetch_entra_access_token(&provider.login_base, &cfg, opts, transport)?;
    let secrets = [&cfg.client_secret, &access_token];

    let api_base = provider.api_base.trim_end_matches('/');
    let app_enc = url_encode_component(&cfg.app_id);
    let (is_flight, resource_url, submissions_base, pending_key) = match cfg.flight_id.as_deref() {
        Some(fid) => {
            let fid_enc = url_encode_component(fid);
            (
                true,
                format!("{api_base}/v1.0/my/applications/{app_enc}/flights/{fid_enc}"),
                format!("{api_base}/v1.0/my/applications/{app_enc}/flights/{fid_enc}/submissions"),
                "pendingFlightSubmission",
            )
        }
        None => (
            false,
            format!("{api_base}/v1.0/my/applications/{app_enc}"),
            format!("{api_base}/v1.0/my/applications/{app_enc}/submissions"),
            "pendingApplicationSubmission",
        ),
    };

    let mut notes = Vec::new();

    // 1. Inspect pending submission: preserve by default; delete only if --replace-pending is set.
    let get_app_req = ms_authed_request(HttpMethod::Get, &resource_url, &access_token, opts);
    let get_app_resp = send_deploy_request(transport, &get_app_req, &opts.retry_policy, &secrets)?;
    if !get_app_resp.is_success() {
        return Err(format_ms_error(
            "fetch Partner Center application/flight",
            get_app_resp.status,
            &get_app_resp.body,
            &secrets,
        ));
    }
    let app_val: Value = get_app_resp.json().map_err(|e| {
        sanitize_secrets(&format!("invalid Partner Center resource JSON: {e}"), &secrets)
    })?;
    let mut app_package_identity_name = app_val
        .get("packageIdentityName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if app_package_identity_name.is_some() {
        let _ = validate_incoming_against_app_identity(
            &incoming_descs,
            app_package_identity_name.as_deref(),
        )?;
    }
    if let Some(pending_id) = app_val
        .get(pending_key)
        .and_then(|p| p.get("id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        if !opts.replace_pending {
            return Err(format!(
                "existing pending Microsoft Store submission '{pending_id}' is preserved by default; \
                 complete or cancel it in Partner Center, or re-run with `--replace-pending` to delete and replace it"
            ));
        }
        let del_url = format!("{submissions_base}/{}", url_encode_component(pending_id));
        let del_req = ms_authed_request(HttpMethod::Delete, &del_url, &access_token, opts);
        let del_resp = send_deploy_request(transport, &del_req, &opts.retry_policy, &secrets)?;
        if !del_resp.is_success() && del_resp.status != 404 {
            return Err(format_ms_error(
                &format!("delete pending submission '{pending_id}'"),
                del_resp.status,
                &del_resp.body,
                &secrets,
            ));
        }
        notes.push(format!(
            "deleted existing pending submission '{pending_id}' (--replace-pending)"
        ));
    }

    // 2. Create/clone a new submission.
    let create_req = ms_authed_request(HttpMethod::Post, &submissions_base, &access_token, opts);
    let create_resp = send_deploy_request(transport, &create_req, &opts.retry_policy, &secrets)?;
    if !create_resp.is_success() {
        return Err(format_ms_error(
            "create submission",
            create_resp.status,
            &create_resp.body,
            &secrets,
        ));
    }
    let mut submission: Value = create_resp.json().map_err(|e| {
        sanitize_secrets(&format!("invalid Partner Center submission JSON: {e}"), &secrets)
    })?;
    let submission_id = submission
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Microsoft Store submission JSON missing 'id'".to_owned())?
        .to_owned();
    let sas_url = submission
        .get("fileUploadUrl")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Microsoft Store submission JSON missing 'fileUploadUrl'".to_owned())?
        .to_owned();
    let sas_secret = SecretValue::new("MS_STORE_SAS_UPLOAD_URL", sas_url);

    // 3. Bundle .msix packages into a temporary .zip via build::package::zip and upload to SAS Blob.
    let zip_guard = TempZipGuard::bundle_packages(&artifacts)?;
    let mut blob_req = HttpRequest::new(HttpMethod::Put, sas_secret.expose_secret())
        .header("x-ms-blob-type", "BlockBlob")
        .header("Content-Type", "application/zip")
        .body_file(&zip_guard.0);
    if let Some(t) = opts.timeout {
        blob_req = blob_req.timeout(t);
    }
    let blob_secrets = [&cfg.client_secret, &access_token, &sas_secret];
    let blob_resp = send_deploy_request(transport, &blob_req, &opts.retry_policy, &blob_secrets)?;
    if !blob_resp.is_success() {
        return Err(format_ms_error(
            &format!("upload submission zip to {}", redact_signed_url(sas_secret.expose_secret())),
            blob_resp.status,
            &blob_resp.body,
            &blob_secrets,
        ));
    }

    // 4. For flights without app identity on the flight resource, fetch the parent application
    //    resource when existing flightPackages exist so packageIdentityName can be inherited.
    if is_flight
        && app_package_identity_name.is_none()
        && submission
            .get("flightPackages")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
    {
        let parent_app_url = format!("{api_base}/v1.0/my/applications/{app_enc}");
        let parent_req = ms_authed_request(HttpMethod::Get, &parent_app_url, &access_token, opts);
        let parent_resp =
            send_deploy_request(transport, &parent_req, &opts.retry_policy, &secrets)?;
        if parent_resp.is_success()
            && let Ok(parent_val) = parent_resp.json::<Value>()
        {
            app_package_identity_name = parent_val
                .get("packageIdentityName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
    }

    // 5. Compute architecture-scoped package diff and strip read-only/SAS fields before PUT.
    let diff = update_submission_packages(
        &mut submission,
        is_flight,
        &artifacts,
        cfg.rollout_bps,
        app_package_identity_name.as_deref(),
    )?;
    notes.push(diff.summary_line());
    let writable_payload = WritableStoreSubmission::from_cloned_submission(&submission)?.into_value();

    let sub_url = format!("{submissions_base}/{}", url_encode_component(&submission_id));
    let mut put_req = ms_authed_request(HttpMethod::Put, &sub_url, &access_token, opts)
        .body_json(&writable_payload)
        .map_err(|e| format!("failed to serialize Partner Center submission update: {e}"))?;
    put_req.idempotent_override = Some(true);
    let put_resp = send_deploy_request(transport, &put_req, &opts.retry_policy, &secrets)?;
    if !put_resp.is_success() {
        return Err(format_ms_error(
            "update submission packages",
            put_resp.status,
            &put_resp.body,
            &secrets,
        ));
    }

    // 5. Commit submission unless --no-commit / commit=false.
    if cfg.commit {
        let commit_url = format!("{sub_url}/commit");
        let commit_req = ms_authed_request(HttpMethod::Post, &commit_url, &access_token, opts);
        let commit_resp =
            send_deploy_request(transport, &commit_req, &opts.retry_policy, &secrets)?;
        if !commit_resp.is_success() {
            return Err(format_ms_error(
                "commit submission",
                commit_resp.status,
                &commit_resp.body,
                &secrets,
            ));
        }
        notes.push(format!("committed Microsoft Store submission '{submission_id}'"));
    } else {
        notes.push(format!(
            "updated Microsoft Store submission '{submission_id}' without committing (--no-commit)"
        ));
    }

    let uploaded = artifacts.iter().map(|a| a.filename.clone()).collect();
    Ok(DeployOutcome {
        channel: DeployChannel::MicrosoftStore,
        dry_run: false,
        uploaded,
        release_url: Some(format!(
            "https://partner.microsoft.com/en-us/dashboard/products/{app_enc}/submissions/{submission_id}"
        )),
        external_id: Some(submission_id),
        notes,
    })
}

impl DeployProvider for MicrosoftStoreDeployProvider {
    fn channel(&self) -> DeployChannel {
        DeployChannel::MicrosoftStore
    }

    fn plan(&self, opts: &DeployOptions, env: &dyn EnvLookup) -> Result<DeployPlan, String> {
        let cfg = resolve_ms_store_config(opts, env)?;
        let artifacts = select_msix_artifacts(&opts.artifacts)?;
        let target_kind = match cfg.flight_id.as_deref() {
            Some(fid) => format!("flight '{fid}'"),
            None => "public submission".to_owned(),
        };
        let pending_policy = if opts.replace_pending {
            "replace existing pending submission (--replace-pending=true)"
        } else {
            "preserve existing pending submission and abort if one exists (--replace-pending=false)"
        };

        let mut incoming: Vec<(MsixPackageDescriptor, &DeployArtifact)> =
            Vec::with_capacity(artifacts.len());
        for &a in &artifacts {
            incoming.push((inspect_msix_package(a)?, a));
        }
        let added_desc: Vec<String> = incoming
            .iter()
            .map(|(desc, a)| format!("{} ({})", a.filename, desc.describe()))
            .collect();
        let mut arches = std::collections::BTreeSet::new();
        for (desc, _) in &incoming {
            for k in desc.arches() {
                arches.insert(k.as_str());
            }
        }
        let arch_list: Vec<&str> = arches.into_iter().collect();
        let replace_scope = format!(
            "replace only existing packages matching compatible identity, target device family, and arch [{}]; keep all other architectures, families, and bundles",
            arch_list.join(", ")
        );

        let mut actions = vec![
            format!(
                "Authenticate Entra ID v2 tenant '{}' client '{}' (secret={})",
                cfg.tenant_id,
                cfg.client_id,
                cfg.client_secret.redacted_placeholder(),
            ),
            format!("Check pending {target_kind} for app '{}': {pending_policy}", cfg.app_id),
            format!(
                "Bundle {} MSIX package(s) into submission .zip and PUT BlockBlob to Azure SAS: added=[{}]",
                artifacts.len(),
                added_desc.join(", ")
            ),
            format!(
                "PUT writable submission (stripping fileUploadUrl/status/statusDetails; {replace_scope}; commit={})",
                cfg.commit
            ),
        ];
        if cfg.commit {
            actions.push("POST submission /commit".to_owned());
        }
        Ok(DeployPlan {
            channel: DeployChannel::MicrosoftStore,
            summary: format!(
                "Microsoft Store app '{}' ({target_kind}, {} package(s), replace_pending={})",
                cfg.app_id,
                artifacts.len(),
                opts.replace_pending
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
        deploy_microsoft_store_inner(self, opts, env, transport)
    }
}
