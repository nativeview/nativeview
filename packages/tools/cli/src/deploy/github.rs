//! Idempotent GitHub Releases REST API deployment provider (`nv deploy github`).
//!
//! Flow:
//! 1. `GET /repos/{owner}/{repo}/releases/tags/{tag}` — reuse existing release when present, or
//!    `POST /repos/{owner}/{repo}/releases` as a `draft: true` release first.
//! 2. Upload every artifact (binaries, `.sig`, `.nvdelta`, `SHA256SUMS.txt`, and mutable feeds
//!    like `latest.json`, `appcast.xml`, `.appinstaller`) via constant-memory [`HttpBody::File`]
//!    to `uploads.github.com`, deleting colliding existing asset IDs first when `clobber = true`.
//! 3. `PATCH /repos/{owner}/{repo}/releases/{id}` to publish (`draft: false`) unless `--draft` is
//!    requested, respecting SemVer prerelease auto-detection (`1.2.3-beta.1` -> `prerelease: true`).

use serde_json::{json, Value};

use nativeview_cli::manifest::{DeployChannel, GithubDeploySection};

use crate::net::{EnvLookup, HttpMethod, HttpRequest, HttpTransport, SecretValue};

use super::{
    resolve_non_secret_env, resolve_optional_non_secret_env, resolve_secret_env, sanitize_secrets,
    send_deploy_request, url_encode_component, DeployArtifact, DeployOptions, DeployOutcome,
    DeployPlan, DeployProvider,
};

const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";
const DEFAULT_GITHUB_UPLOADS_BASE: &str = "https://uploads.github.com";
const GITHUB_API_VERSION: &str = "2022-11-28";

/// GitHub Releases deployment provider.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct GithubDeployProvider;

struct ResolvedGithubConfig {
    owner: String,
    repo: String,
    token: SecretValue,
    api_base: String,
    tag: String,
    draft: bool,
    prerelease: bool,
    generate_release_notes: bool,
}

#[derive(Debug, Clone)]
struct GithubAsset {
    id: u64,
    name: String,
}

#[derive(Debug, Clone)]
struct GithubRelease {
    id: u64,
    html_url: Option<String>,
    upload_base: String,
    assets: Vec<GithubAsset>,
}

/// Returns `true` when `version` contains a SemVer prerelease identifier (e.g. `1.2.3-rc.1`).
#[must_use]
pub(crate) fn is_semver_prerelease(version: &str) -> bool {
    let trimmed = version.trim().trim_start_matches('v');
    semver::Version::parse(trimmed).is_ok_and(|v| !v.pre.is_empty())
}

fn tag_contains_channel_token_ci(tag: &str, channel: &str) -> bool {
    let tb = tag.as_bytes();
    let cb = channel.as_bytes();
    if cb.is_empty() || tb.len() < cb.len() {
        return false;
    }
    let is_sep = |b: u8| matches!(b, b'-' | b'.' | b'/' | b'_');
    for start in 0..=tb.len() - cb.len() {
        if !tb[start..start + cb.len()].eq_ignore_ascii_case(cb) {
            continue;
        }
        let left_ok = start == 0 || is_sep(tb[start - 1]);
        let right_ok = start + cb.len() == tb.len() || is_sep(tb[start + cb.len()]);
        if left_ok && right_ok {
            return true;
        }
    }
    false
}

/// Derives a channel-isolated GitHub release tag so `stable` and non-default channels (`beta`,
/// `canary`, etc.) for the same SemVer never collide on a single GitHub tag.
///
/// - For `stable` (or empty channel): `<tag_prefix><version>`.
/// - For non-default channels: `<tag_prefix><version>-<channel>`, unless `<tag_prefix><version>`
///   already encodes `<channel>` as a delimited token (e.g. `v2.0.0-beta.1` or `beta-v2.0.0`).
#[must_use]
pub(crate) fn derive_github_release_tag(tag_prefix: &str, version: &str, channel: &str) -> String {
    let ver = version.trim();
    let ch = channel.trim();
    let base = format!("{tag_prefix}{ver}");
    if ch.is_empty() || ch.eq_ignore_ascii_case("stable") || tag_contains_channel_token_ci(&base, ch) {
        base
    } else {
        format!("{base}-{ch}")
    }
}

fn parse_owner_repo(slug: &str) -> Result<(String, String), String> {
    let trimmed = slug.trim();
    let Some((owner, repo)) = trimmed.split_once('/') else {
        return Err(format!(
            "invalid GitHub repository '{trimmed}' (expected 'owner/repo')"
        ));
    };
    let valid = |s: &str| {
        !s.is_empty()
            && !s.contains('/')
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if !valid(owner) || !valid(repo) {
        return Err(format!(
            "invalid GitHub repository '{trimmed}' (expected valid 'owner/repo' slug)"
        ));
    }
    Ok((owner.to_owned(), repo.to_owned()))
}

fn resolve_github_config(
    opts: &DeployOptions,
    env: &dyn EnvLookup,
) -> Result<ResolvedGithubConfig, String> {
    let cfg: GithubDeploySection = opts.manifest.deploy.github.clone().unwrap_or_default();
    let repo_slug = if let Some(explicit) = cfg.repo.as_deref() {
        explicit.to_owned()
    } else {
        resolve_non_secret_env(
            env,
            cfg.repo_env.as_deref(),
            &["GITHUB_REPOSITORY", "NV_GITHUB_REPO"],
            "GitHub repository ([deploy.github].repo or GITHUB_REPOSITORY)",
        )?
    };
    let (owner, repo) = parse_owner_repo(&repo_slug)?;

    let token = resolve_secret_env(
        env,
        cfg.token_env.as_deref(),
        &["GITHUB_TOKEN", "GH_TOKEN"],
        "GitHub Releases API token",
    )?;

    let api_base = resolve_optional_non_secret_env(
        env,
        cfg.api_base_url_env.as_deref(),
        &["GITHUB_API_URL"],
    )
    .map(|(_, v)| v.trim_end_matches('/').to_owned())
    .unwrap_or_else(|| DEFAULT_GITHUB_API_BASE.to_owned());

    if !(api_base.starts_with("https://") || api_base.starts_with("http://")) {
        return Err(format!("invalid GitHub API base URL '{api_base}' (expected http:// or https://)"));
    }

    let tag = derive_github_release_tag(&cfg.tag_prefix, &opts.version, &opts.channel);
    let draft = opts.draft_override.unwrap_or(cfg.draft);
    let prerelease = cfg.prerelease
        || is_semver_prerelease(&opts.version)
        || is_semver_prerelease(&tag);

    Ok(ResolvedGithubConfig {
        owner,
        repo,
        token,
        api_base,
        tag,
        draft,
        prerelease,
        generate_release_notes: cfg.generate_release_notes,
    })
}

fn github_request(
    method: HttpMethod,
    url: &str,
    token: &SecretValue,
    opts: &DeployOptions,
) -> HttpRequest {
    let bearer = SecretValue::new(
        token.source_env(),
        format!("Bearer {}", token.expose_secret()),
    );
    let mut req = HttpRequest::new(method, url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", GITHUB_API_VERSION)
        .header("User-Agent", "nativeview-cli")
        .secret_header("Authorization", bearer);
    if let Some(t) = opts.timeout {
        req = req.timeout(t);
    }
    req
}

fn parse_upload_base(
    upload_url_template: Option<&str>,
    cfg: &ResolvedGithubConfig,
    release_id: u64,
) -> String {
    if let Some(raw) = upload_url_template.map(str::trim).filter(|s| !s.is_empty()) {
        let stripped = raw.split('{').next().unwrap_or(raw).trim_end_matches('/');
        if !stripped.is_empty() {
            return stripped.to_owned();
        }
    }
    format!(
        "{DEFAULT_GITHUB_UPLOADS_BASE}/repos/{}/{}/releases/{release_id}/assets",
        cfg.owner, cfg.repo
    )
}

fn parse_github_release(
    val: &Value,
    cfg: &ResolvedGithubConfig,
) -> Result<GithubRelease, String> {
    let id = val
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| "GitHub release JSON missing numeric 'id'".to_owned())?;
    let html_url = val.get("html_url").and_then(Value::as_str).map(str::to_owned);
    let upload_base = parse_upload_base(val.get("upload_url").and_then(Value::as_str), cfg, id);
    let assets = val
        .get("assets")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let asset_id = item.get("id").and_then(Value::as_u64)?;
                    let name = item.get("name").and_then(Value::as_str)?.to_owned();
                    Some(GithubAsset { id: asset_id, name })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(GithubRelease { id, html_url, upload_base, assets })
}

fn format_github_error(
    action: &str,
    status: u16,
    body: &[u8],
    secrets: &[&SecretValue],
) -> String {
    let raw = String::from_utf8_lossy(body);
    let msg = if let Ok(v) = serde_json::from_str::<Value>(&raw) {
        let base = v.get("message").and_then(Value::as_str).unwrap_or(raw.trim());
        let extra = v
            .get("errors")
            .and_then(Value::as_array)
            .map(|errs| {
                errs.iter()
                    .filter_map(|e| {
                        e.get("message")
                            .or_else(|| e.get("code"))
                            .and_then(Value::as_str)
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|s| !s.is_empty());
        match extra {
            Some(ex) => format!("GitHub API error during {action} (HTTP {status}): {base} ({ex})"),
            None => format!("GitHub API error during {action} (HTTP {status}): {base}"),
        }
    } else {
        format!("GitHub API error during {action} (HTTP {status}): {}", raw.trim())
    };
    sanitize_secrets(&msg, secrets)
}

fn ordered_github_artifacts(artifacts: &[DeployArtifact]) -> Result<Vec<&DeployArtifact>, String> {
    let mut seen = std::collections::BTreeSet::new();
    for a in artifacts {
        if !seen.insert(a.filename.as_str()) {
            return Err(format!(
                "duplicate GitHub release asset filename '{}' (GitHub Releases uses a flat asset namespace; deploy nested asset trees to S3/R2)",
                a.filename
            ));
        }
    }
    let mut immutable: Vec<&DeployArtifact> =
        artifacts.iter().filter(|a| !a.is_mutable_feed).collect();
    let mut mutable: Vec<&DeployArtifact> =
        artifacts.iter().filter(|a| a.is_mutable_feed).collect();
    immutable.sort_by(|a, b| a.filename.cmp(&b.filename));
    mutable.sort_by(|a, b| a.filename.cmp(&b.filename));
    immutable.extend(mutable);
    Ok(immutable)
}

/// Executes a GitHub Releases deployment over `transport`.
pub(crate) fn deploy_github(
    opts: &DeployOptions,
    env: &dyn EnvLookup,
    transport: &mut dyn HttpTransport,
) -> Result<DeployOutcome, String> {
    let cfg = resolve_github_config(opts, env)?;
    let secrets = [&cfg.token];

    // 1. Lookup existing release by tag, or create a new draft release.
    let tag_url = format!(
        "{}/repos/{}/{}/releases/tags/{}",
        cfg.api_base,
        cfg.owner,
        cfg.repo,
        url_encode_component(&cfg.tag)
    );
    let get_req = github_request(HttpMethod::Get, &tag_url, &cfg.token, opts);
    let get_resp = send_deploy_request(transport, &get_req, &opts.retry_policy, &secrets)?;

    let mut notes = Vec::new();
    let release = if get_resp.is_success() {
        let json_val: Value = get_resp
            .json()
            .map_err(|e| sanitize_secrets(&format!("invalid GitHub release JSON: {e}"), &secrets))?;
        notes.push(format!("reused existing GitHub release for tag '{}'", cfg.tag));
        parse_github_release(&json_val, &cfg)?
    } else if get_resp.status == 404 {
        // GitHub's `/releases/tags/{tag}` returns 404 for draft releases; inspect recent
        // releases to reuse an existing draft matching `tag_name` before creating a new one.
        let list_url = format!(
            "{}/repos/{}/{}/releases?per_page=100",
            cfg.api_base, cfg.owner, cfg.repo
        );
        let list_req = github_request(HttpMethod::Get, &list_url, &cfg.token, opts);
        let list_resp = send_deploy_request(transport, &list_req, &opts.retry_policy, &secrets)?;
        if !list_resp.is_success() {
            return Err(format_github_error(
                "list releases for draft lookup",
                list_resp.status,
                &list_resp.body,
                &secrets,
            ));
        }
        let list_val: Value = list_resp
            .json()
            .map_err(|e| sanitize_secrets(&format!("invalid GitHub releases list JSON: {e}"), &secrets))?;
        let existing_draft = list_val.as_array().and_then(|arr| {
            arr.iter().find(|item| {
                item.get("tag_name").and_then(Value::as_str) == Some(cfg.tag.as_str())
                    && item.get("draft").and_then(Value::as_bool) == Some(true)
            })
        });

        if let Some(draft_val) = existing_draft {
            notes.push(format!("reused existing draft GitHub release for tag '{}'", cfg.tag));
            parse_github_release(draft_val, &cfg)?
        } else {
            let create_url = format!("{}/repos/{}/{}/releases", cfg.api_base, cfg.owner, cfg.repo);
            let mut payload = json!({
                "tag_name": cfg.tag,
                "name": format!("{} {}", opts.app_name, cfg.tag),
                "draft": true,
                "prerelease": cfg.prerelease,
                "generate_release_notes": cfg.generate_release_notes,
            });
            if let Some(body) = opts.release_notes.as_deref()
                && let Some(obj) = payload.as_object_mut()
            {
                obj.insert("body".to_owned(), Value::String(body.to_owned()));
            }
            let create_req = github_request(HttpMethod::Post, &create_url, &cfg.token, opts)
                .body_json(&payload)
                .map_err(|e| format!("failed to serialize GitHub release payload: {e}"))?;
            let create_resp =
                send_deploy_request(transport, &create_req, &opts.retry_policy, &secrets)?;
            if !create_resp.is_success() {
                return Err(format_github_error(
                    "create release",
                    create_resp.status,
                    &create_resp.body,
                    &secrets,
                ));
            }
            let json_val: Value = create_resp
                .json()
                .map_err(|e| sanitize_secrets(&format!("invalid created release JSON: {e}"), &secrets))?;
            notes.push(format!("created draft GitHub release for tag '{}'", cfg.tag));
            parse_github_release(&json_val, &cfg)?
        }
    } else {
        return Err(format_github_error(
            "lookup release by tag",
            get_resp.status,
            &get_resp.body,
            &secrets,
        ));
    };

    let ordered_artifacts = ordered_github_artifacts(&opts.artifacts)?;
    // 2. Upload each artifact (deleting colliding existing asset IDs first if clobbering).
    let mut uploaded = Vec::new();
    for artifact in ordered_artifacts {
        if !artifact.path.is_file() {
            return Err(format!(
                "GitHub deploy artifact not found on disk: '{}'",
                artifact.path.display()
            ));
        }
        if let Some(existing) = release.assets.iter().find(|a| a.name == artifact.filename) {
            if opts.clobber {
                let del_url = format!(
                    "{}/repos/{}/{}/releases/assets/{}",
                    cfg.api_base, cfg.owner, cfg.repo, existing.id
                );
                let del_req = github_request(HttpMethod::Delete, &del_url, &cfg.token, opts);
                let del_resp =
                    send_deploy_request(transport, &del_req, &opts.retry_policy, &secrets)?;
                if !del_resp.is_success() && del_resp.status != 404 {
                    return Err(format_github_error(
                        &format!("delete colliding asset '{}'", artifact.filename),
                        del_resp.status,
                        &del_resp.body,
                        &secrets,
                    ));
                }
                notes.push(format!("deleted colliding asset '{}' (id={})", artifact.filename, existing.id));
            } else {
                notes.push(format!("skipped existing asset '{}' (clobber=false)", artifact.filename));
                continue;
            }
        }

        let upload_url = format!(
            "{}?name={}",
            release.upload_base,
            url_encode_component(&artifact.filename)
        );
        let upload_req = github_request(HttpMethod::Post, &upload_url, &cfg.token, opts)
            .header("Content-Type", &artifact.content_type)
            .body_file(&artifact.path);
        let upload_resp =
            send_deploy_request(transport, &upload_req, &opts.retry_policy, &secrets)?;
        if !upload_resp.is_success() {
            return Err(format_github_error(
                &format!("upload asset '{}'", artifact.filename),
                upload_resp.status,
                &upload_resp.body,
                &secrets,
            ));
        }
        let download_url = upload_resp
            .json::<Value>()
            .ok()
            .and_then(|v| v.get("browser_download_url").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_else(|| artifact.filename.clone());
        uploaded.push(download_url);
    }

    // 3. Publish release unless --draft requested.
    let mut release_url = release.html_url;
    if !cfg.draft {
        let patch_url = format!(
            "{}/repos/{}/{}/releases/{}",
            cfg.api_base, cfg.owner, cfg.repo, release.id
        );
        let patch_payload = json!({
            "draft": false,
            "prerelease": cfg.prerelease,
        });
        let mut patch_req = github_request(HttpMethod::Patch, &patch_url, &cfg.token, opts)
            .body_json(&patch_payload)
            .map_err(|e| format!("failed to serialize publish payload: {e}"))?;
        patch_req.idempotent_override = Some(true);
        let patch_resp =
            send_deploy_request(transport, &patch_req, &opts.retry_policy, &secrets)?;
        if !patch_resp.is_success() {
            return Err(format_github_error(
                "publish release",
                patch_resp.status,
                &patch_resp.body,
                &secrets,
            ));
        }
        if let Ok(val) = patch_resp.json::<Value>()
            && let Some(url) = val.get("html_url").and_then(Value::as_str)
        {
            release_url = Some(url.to_owned());
        }
        notes.push(format!("published GitHub release '{}' (prerelease={})", cfg.tag, cfg.prerelease));
    } else {
        notes.push(format!("kept GitHub release '{}' in draft state", cfg.tag));
    }

    Ok(DeployOutcome {
        channel: DeployChannel::Github,
        dry_run: false,
        uploaded,
        release_url,
        external_id: Some(release.id.to_string()),
        notes,
    })
}

impl DeployProvider for GithubDeployProvider {
    fn channel(&self) -> DeployChannel {
        DeployChannel::Github
    }

    fn plan(&self, opts: &DeployOptions, env: &dyn EnvLookup) -> Result<DeployPlan, String> {
        let cfg = resolve_github_config(opts, env)?;
        let mut actions = vec![format!(
            "GET {}/repos/{}/{}/releases/tags/{} (auth={})",
            cfg.api_base,
            cfg.owner,
            cfg.repo,
            cfg.tag,
            cfg.token.redacted_placeholder(),
        )];
        actions.push(format!(
            "Create or reuse release '{}' (draft={}, prerelease={})",
            cfg.tag, cfg.draft, cfg.prerelease
        ));
        for art in ordered_github_artifacts(&opts.artifacts)? {
            actions.push(format!(
                "Upload asset '{}' ({}, clobber={})",
                art.filename, art.content_type, opts.clobber
            ));
        }
        if !cfg.draft {
            actions.push(format!("PATCH release '{}' to publish (draft=false)", cfg.tag));
        }
        Ok(DeployPlan {
            channel: DeployChannel::Github,
            summary: format!(
                "GitHub Releases {}/{} tag '{}' ({} artifacts)",
                cfg.owner,
                cfg.repo,
                cfg.tag,
                opts.artifacts.len()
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
        deploy_github(opts, env, transport)
    }
}
