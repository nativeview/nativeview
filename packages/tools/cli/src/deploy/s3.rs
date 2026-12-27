//! S3 / Cloudflare R2 / MinIO deployment provider (`nv deploy s3`) using pure-Rust AWS SigV4
//! signing ([`crate::release::sign_aws_sigv4`]) and constant-memory streaming uploads.
//!
//! **Atomic cutover invariant**: versioned immutable binaries, `.sig`, `.nvdelta`, and
//! `SHA256SUMS.txt` payloads are ALWAYS uploaded FIRST (with `immutable` cache headers), and
//! mutable feed manifests (`latest.json`, `ota-manifest.json`, `appcast.xml`, `*.appinstaller`,
//! `sw-manifest.json`) are ALWAYS uploaded LAST (with `must-revalidate` cache headers). If any
//! immutable upload fails, deployment aborts before any feed manifest is touched.

use std::collections::BTreeSet;
use std::time::SystemTime;

use nativeview_cli::manifest::{DeployChannel, NvManifest, S3DeploySection};

use crate::net::{EnvLookup, HttpMethod, HttpRequest, HttpTransport, SecretValue};
use crate::release::{
    format_amz_date, path_has_channel_segment, sha256_file_hex, sign_aws_sigv4, AwsSigV4Params,
    ReleaseArtifactRole, ReleasePublicationLayout,
};

use super::{
    ends_with_ignore_ascii_case, resolve_non_secret_env, resolve_optional_non_secret_env,
    resolve_optional_secret_env, resolve_secret_env, sanitize_secrets, send_deploy_request,
    url_encode_component, url_encode_path_segments, DeployArtifact, DeployOptions, DeployOutcome,
    DeployPlan, DeployProvider,
};

/// Default `Cache-Control` header for immutable versioned binaries and deltas.
pub(crate) const DEFAULT_IMMUTABLE_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";
/// Default `Cache-Control` header for mutable native release feed manifests.
pub(crate) const DEFAULT_MANIFEST_CACHE_CONTROL: &str = "public, max-age=60, must-revalidate";
/// Default `Cache-Control` header for mutable Web/PWA entrypoints (`index.html`, unhashed
/// `*.js`/`*.wasm`, `sw.js`, `sw-manifest.json`).
pub(crate) const DEFAULT_WEB_MUTABLE_CACHE_CONTROL: &str = "no-cache";

/// S3 / Cloudflare R2 / MinIO deployment provider.
#[derive(Debug, Default, Clone)]
pub(crate) struct S3DeployProvider {
    /// Optional fixed `YYYYMMDDTHHMMSSZ` timestamp for deterministic unit tests.
    pub amz_date_override: Option<String>,
}

impl S3DeployProvider {
    /// Creates an [`S3DeployProvider`] using the live system UTC clock.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self { amz_date_override: None }
    }
}

struct ResolvedS3Config {
    bucket: String,
    endpoint: String,
    region: String,
    prefix: Option<String>,
    access_key_id: SecretValue,
    secret_access_key: SecretValue,
    session_token: Option<SecretValue>,
    path_style: bool,
    immutable_cache_control: String,
    manifest_cache_control: String,
    explicit_manifest_cache_control: bool,
}

fn resolve_s3_config(opts: &DeployOptions, env: &dyn EnvLookup) -> Result<ResolvedS3Config, String> {
    let cfg: S3DeploySection = opts.manifest.deploy.s3.clone().unwrap_or_default();

    let bucket = resolve_non_secret_env(
        env,
        cfg.bucket_env.as_deref(),
        &["NV_S3_BUCKET", "AWS_S3_BUCKET", "R2_BUCKET"],
        "S3/R2 bucket name",
    )?;
    if bucket.contains('/') || bucket.chars().any(char::is_whitespace) {
        return Err(format!("invalid S3 bucket name '{bucket}'"));
    }

    let region = resolve_optional_non_secret_env(
        env,
        cfg.region_env.as_deref(),
        &["NV_S3_REGION", "AWS_REGION", "AWS_DEFAULT_REGION"],
    )
    .map(|(_, v)| v)
    .or_else(|| cfg.region.clone())
    .ok_or_else(|| {
        "missing required S3/R2 region: set [deploy.s3].region or NV_S3_REGION / AWS_REGION"
            .to_owned()
    })?;

    let endpoint = resolve_optional_non_secret_env(
        env,
        cfg.endpoint_env.as_deref(),
        &["NV_S3_ENDPOINT", "AWS_ENDPOINT_URL_S3", "R2_ENDPOINT"],
    )
    .map(|(_, v)| v.trim_end_matches('/').to_owned())
    .unwrap_or_else(|| format!("https://s3.{region}.amazonaws.com"));

    if !(endpoint.starts_with("https://") || endpoint.starts_with("http://")) {
        return Err(format!(
            "invalid S3 endpoint URL '{endpoint}' (expected http:// or https://)"
        ));
    }

    let access_key_id = resolve_secret_env(
        env,
        cfg.access_key_id_env.as_deref(),
        &["NV_S3_ACCESS_KEY_ID", "AWS_ACCESS_KEY_ID", "R2_ACCESS_KEY_ID"],
        "S3/R2 Access Key ID",
    )?;
    let secret_access_key = resolve_secret_env(
        env,
        cfg.secret_access_key_env.as_deref(),
        &["NV_S3_SECRET_ACCESS_KEY", "AWS_SECRET_ACCESS_KEY", "R2_SECRET_ACCESS_KEY"],
        "S3/R2 Secret Access Key",
    )?;
    let session_token = resolve_optional_secret_env(
        env,
        cfg.session_token_env.as_deref(),
        &["NV_S3_SESSION_TOKEN", "AWS_SESSION_TOKEN"],
    );

    let prefix = cfg
        .prefix
        .as_deref()
        .map(|p| p.trim_matches('/').to_owned())
        .filter(|p| !p.is_empty());

    let explicit_manifest_cache_control = cfg.cache_control_manifest.is_some();
    Ok(ResolvedS3Config {
        bucket,
        endpoint,
        region,
        prefix,
        access_key_id,
        secret_access_key,
        session_token,
        path_style: cfg.path_style,
        immutable_cache_control: cfg
            .cache_control_immutable
            .unwrap_or_else(|| DEFAULT_IMMUTABLE_CACHE_CONTROL.to_owned()),
        manifest_cache_control: cfg
            .cache_control_manifest
            .unwrap_or_else(|| DEFAULT_MANIFEST_CACHE_CONTROL.to_owned()),
        explicit_manifest_cache_control,
    })
}

fn is_mutable_web_entrypoint(art: &DeployArtifact) -> bool {
    art.role == ReleaseArtifactRole::PwaAsset
        || art
            .object_key
            .as_deref()
            .is_some_and(|k| k.starts_with("pwa/") || k.contains("/pwa/"))
        || art.filename.eq_ignore_ascii_case("sw.js")
        || art.filename.eq_ignore_ascii_case("sw-manifest.json")
        || art.filename.eq_ignore_ascii_case("index.html")
        || ends_with_ignore_ascii_case(&art.filename, ".html")
        || ends_with_ignore_ascii_case(&art.filename, ".htm")
        || (art.is_mutable_feed
            && (ends_with_ignore_ascii_case(&art.filename, ".js")
                || ends_with_ignore_ascii_case(&art.filename, ".mjs")
                || ends_with_ignore_ascii_case(&art.filename, ".wasm")))
}

fn cache_control_for_mutable<'a>(cfg: &'a ResolvedS3Config, art: &DeployArtifact) -> &'a str {
    if cfg.explicit_manifest_cache_control {
        &cfg.manifest_cache_control
    } else if is_mutable_web_entrypoint(art) {
        DEFAULT_WEB_MUTABLE_CACHE_CONTROL
    } else {
        &cfg.manifest_cache_control
    }
}

/// Returns `true` when S3 object keys must include `<channel>/` below `prefix` so distinct
/// channels (`stable`, `beta`, `canary`) never overwrite each other's mutable feeds.
#[must_use]
pub(crate) fn should_include_channel_segment(
    prefix: Option<&str>,
    channel: &str,
    manifest: &NvManifest,
) -> bool {
    let ch = channel.trim();
    if ch.is_empty() {
        return false;
    }
    if let Some(p) = prefix
        && (p.contains("{{channel}}") || path_has_channel_segment(p, ch))
    {
        return false;
    }
    let endpoints_use_channel = manifest
        .updater
        .endpoints
        .iter()
        .chain(manifest.updater.ota.endpoints.iter())
        .chain(manifest.updater.sparkle_feed_url.iter())
        .any(|u| u.contains("{{channel}}"));
    endpoints_use_channel || !ch.eq_ignore_ascii_case("stable")
}

/// Computes the destination S3 object key for `artifact` via [`ReleasePublicationLayout`],
/// guaranteeing 1:1 parity with `release-plan.json` and URLs emitted by `nv release manifest` /
/// `nv release ota` across both `stable` and non-default channels (`beta`, `canary`, etc.).
///
/// Supports `{{channel}}` and `{{version}}` template expansion inside `prefix`.
pub(crate) fn compute_s3_object_key_with_manifest(
    prefix: Option<&str>,
    channel: &str,
    version: &str,
    manifest: &NvManifest,
    artifact: &DeployArtifact,
) -> Result<String, String> {
    let include_channel = should_include_channel_segment(prefix, channel, manifest);
    let layout = ReleasePublicationLayout::for_s3(prefix, channel, version, include_channel)?;
    if let Some(explicit) = artifact.object_key.as_deref() {
        return Ok(layout.join_prefix(explicit));
    }
    if artifact.is_mutable_feed {
        Ok(layout.feed_object_key(&artifact.filename))
    } else {
        Ok(layout.artifact_object_key(&artifact.filename))
    }
}

/// Computes the destination S3 object key for `artifact` without manifest endpoint context
/// (still separating non-default channels from `stable`).
#[allow(dead_code)]
pub(crate) fn compute_s3_object_key(
    prefix: Option<&str>,
    channel: &str,
    version: &str,
    artifact: &DeployArtifact,
) -> Result<String, String> {
    compute_s3_object_key_with_manifest(prefix, channel, version, &NvManifest::default(), artifact)
}

/// Builds a path-style (`https://endpoint/bucket/key`) or virtual-host style
/// (`https://bucket.endpoint/key`) object URL.
pub(crate) fn build_s3_object_url(
    endpoint: &str,
    bucket: &str,
    object_key: &str,
    path_style: bool,
) -> Result<String, String> {
    let trimmed = endpoint.trim_end_matches('/');
    let encoded_key = url_encode_path_segments(object_key);
    if path_style {
        return Ok(format!(
            "{trimmed}/{}/{encoded_key}",
            url_encode_component(bucket)
        ));
    }

    let (scheme, rest) = trimmed
        .split_once("://")
        .ok_or_else(|| format!("invalid S3 endpoint URL '{endpoint}'"))?;
    let (authority, base_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.is_empty() {
        return Err(format!("S3 endpoint URL missing host: '{endpoint}'"));
    }
    let bucket_prefix = format!("{bucket}.");
    let vhost = if authority.starts_with(&bucket_prefix) {
        authority.to_owned()
    } else {
        format!("{bucket}.{authority}")
    };
    let clean_base = base_path.trim_end_matches('/');
    if clean_base.is_empty() {
        Ok(format!("{scheme}://{vhost}/{encoded_key}"))
    } else {
        Ok(format!("{scheme}://{vhost}{clean_base}/{encoded_key}"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum S3UploadTier {
    /// Tier 1: Immutable versioned binaries, `.sig`, `.nvdelta`, `SHA256SUMS.txt`, content-hashed Web assets.
    Immutable = 0,
    /// Tier 2: Unhashed/mutable Web dependencies (`pwa/*.wasm`, `pwa/*.js`, `pwa/index.html`, etc.).
    MutableDependency = 1,
    /// Tier 3a: Service Worker script (`sw.js`) — uploaded after all Web deps and before manifests.
    ServiceWorker = 2,
    /// Tier 3b: Mutable discovery/update feeds (`sw-manifest.json`, `latest.json`, `ota-manifest.json`, `appcast.xml`, `*.appinstaller`).
    FeedManifest = 3,
}

fn is_discovery_feed_filename(filename: &str) -> bool {
    filename.eq_ignore_ascii_case("latest.json")
        || filename.eq_ignore_ascii_case("ota-manifest.json")
        || filename.eq_ignore_ascii_case("appcast.xml")
        || filename.eq_ignore_ascii_case("sw-manifest.json")
        || ends_with_ignore_ascii_case(filename, ".appinstaller")
}

fn s3_upload_tier(art: &DeployArtifact) -> S3UploadTier {
    if !art.is_mutable_feed {
        S3UploadTier::Immutable
    } else if art.filename.eq_ignore_ascii_case("sw.js") {
        S3UploadTier::ServiceWorker
    } else if is_discovery_feed_filename(&art.filename) {
        S3UploadTier::FeedManifest
    } else {
        S3UploadTier::MutableDependency
    }
}

struct S3UploadBatches<'a> {
    immutable: Vec<&'a DeployArtifact>,
    mutable_deps: Vec<&'a DeployArtifact>,
    sw_and_feeds: Vec<&'a DeployArtifact>,
}

/// Partitions artifacts into strict 3-tier dependency order:
/// 1. Immutable versioned binaries & content-hashed assets,
/// 2. Mutable Web dependencies (`pwa/*.wasm`, `pwa/*.js`, `pwa/*.css`, `pwa/index.html`, ...),
/// 3. Service Worker (`sw.js`) strictly before discovery/update feeds (`sw-manifest.json`,
///    `latest.json`, `ota-manifest.json`, `appcast.xml`, `*.appinstaller`).
fn partition_s3_upload_batches(artifacts: &[DeployArtifact]) -> S3UploadBatches<'_> {
    let cmp_artifacts = |a: &&DeployArtifact, b: &&DeployArtifact| {
        let ka = a.object_key.as_deref().unwrap_or(a.filename.as_str());
        let kb = b.object_key.as_deref().unwrap_or(b.filename.as_str());
        s3_upload_tier(a)
            .cmp(&s3_upload_tier(b))
            .then_with(|| ka.cmp(kb))
            .then_with(|| a.filename.cmp(&b.filename))
            .then_with(|| a.path.cmp(&b.path))
    };
    let mut immutable = Vec::new();
    let mut mutable_deps = Vec::new();
    let mut sw_and_feeds = Vec::new();
    for art in artifacts {
        match s3_upload_tier(art) {
            S3UploadTier::Immutable => immutable.push(art),
            S3UploadTier::MutableDependency => mutable_deps.push(art),
            S3UploadTier::ServiceWorker | S3UploadTier::FeedManifest => sw_and_feeds.push(art),
        }
    }
    immutable.sort_by(cmp_artifacts);
    mutable_deps.sort_by(cmp_artifacts);
    sw_and_feeds.sort_by(cmp_artifacts);
    S3UploadBatches { immutable, mutable_deps, sw_and_feeds }
}

fn validate_unique_s3_keys(
    cfg: &ResolvedS3Config,
    opts: &DeployOptions,
    batches: &S3UploadBatches<'_>,
) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for art in batches
        .immutable
        .iter()
        .chain(batches.mutable_deps.iter())
        .chain(batches.sw_and_feeds.iter())
    {
        let key = compute_s3_object_key_with_manifest(
            cfg.prefix.as_deref(),
            &opts.channel,
            &opts.version,
            &opts.manifest,
            art,
        )?;
        if !seen.insert(key.clone()) {
            return Err(format!(
                "duplicate S3 destination object key '{key}' (refusing to overwrite colliding asset)"
            ));
        }
    }
    Ok(())
}

fn upload_s3_object<FNow>(
    cfg: &ResolvedS3Config,
    opts: &DeployOptions,
    artifact: &DeployArtifact,
    cache_control: &str,
    now_fn: &mut FNow,
    transport: &mut dyn HttpTransport,
    secrets: &[&SecretValue],
) -> Result<(String, String), String>
where
    FNow: FnMut() -> String,
{
    if !artifact.path.is_file() {
        return Err(format!(
            "S3 deploy artifact not found on disk: '{}'",
            artifact.path.display()
        ));
    }
    let object_key = compute_s3_object_key_with_manifest(
        cfg.prefix.as_deref(),
        &opts.channel,
        &opts.version,
        &opts.manifest,
        artifact,
    )?;
    let url = build_s3_object_url(&cfg.endpoint, &cfg.bucket, &object_key, cfg.path_style)?;
    let (content_sha256, _size) = sha256_file_hex(&artifact.path)
        .map_err(|e| format!("failed hashing '{}' for S3 upload: {e}", artifact.path.display()))?;
    let amz_date = now_fn();

    let extra_headers = [
        ("cache-control", cache_control),
        ("content-type", artifact.content_type.as_str()),
    ];
    let sig = sign_aws_sigv4(&AwsSigV4Params {
        method: "PUT",
        url: &url,
        region: &cfg.region,
        service: "s3",
        access_key_id: cfg.access_key_id.expose_secret(),
        secret_access_key: cfg.secret_access_key.expose_secret(),
        session_token: cfg.session_token.as_ref().map(SecretValue::expose_secret),
        amz_date: &amz_date,
        content_sha256: &content_sha256,
        extra_headers: &extra_headers,
    })
    .map_err(|e| sanitize_secrets(&format!("failed signing S3 PUT for '{object_key}': {e}"), secrets))?;

    let mut req = HttpRequest::new(HttpMethod::Put, &url)
        .header("Cache-Control", cache_control)
        .header("Content-Type", &artifact.content_type)
        .header("x-amz-date", &sig.amz_date)
        .header("x-amz-content-sha256", &sig.content_sha256)
        .secret_header(
            "Authorization",
            SecretValue::new("S3_SIGV4_AUTH", sig.authorization),
        )
        .body_file(&artifact.path);

    if let Some(ref tok) = cfg.session_token {
        req = req.secret_header("x-amz-security-token", tok.clone());
    }
    if let Some(t) = opts.timeout {
        req = req.timeout(t);
    }

    let resp = send_deploy_request(transport, &req, &opts.retry_policy, secrets)?;
    if !resp.is_success() {
        let body_snippet = String::from_utf8_lossy(&resp.body);
        let msg = format!(
            "S3 PUT failed for '{object_key}' (HTTP {}): {}",
            resp.status,
            body_snippet.trim()
        );
        return Err(sanitize_secrets(&msg, secrets));
    }

    Ok((object_key, url))
}

/// Executes an S3 / Cloudflare R2 / MinIO deployment with strict immutable-first, manifest-last
/// atomic cutover ordering, computing a fresh SigV4 `x-amz-date` per object.
pub(crate) fn deploy_s3(
    opts: &DeployOptions,
    env: &dyn EnvLookup,
    transport: &mut dyn HttpTransport,
    amz_date_override: Option<&str>,
) -> Result<DeployOutcome, String> {
    deploy_s3_with_clock(opts, env, transport, || {
        amz_date_override
            .map(str::to_owned)
            .unwrap_or_else(|| format_amz_date(SystemTime::now()))
    })
}

/// Executes an S3 deployment using an injectable per-object UTC timestamp provider.
pub(crate) fn deploy_s3_with_clock<FNow>(
    opts: &DeployOptions,
    env: &dyn EnvLookup,
    transport: &mut dyn HttpTransport,
    mut now_fn: FNow,
) -> Result<DeployOutcome, String>
where
    FNow: FnMut() -> String,
{
    let cfg = resolve_s3_config(opts, env)?;
    let mut secret_refs: Vec<&SecretValue> = vec![&cfg.access_key_id, &cfg.secret_access_key];
    if let Some(ref tok) = cfg.session_token {
        secret_refs.push(tok);
    }

    let batches = partition_s3_upload_batches(&opts.artifacts);
    validate_unique_s3_keys(&cfg, opts, &batches)?;

    let mut uploaded = Vec::with_capacity(opts.artifacts.len());
    let mut notes = Vec::new();

    // Tier 1: Upload all immutable payloads (binaries, .sig, .nvdelta, SHA256SUMS.txt, hashed web assets) FIRST.
    for art in &batches.immutable {
        let (key, _url) = upload_s3_object(
            &cfg,
            opts,
            art,
            &cfg.immutable_cache_control,
            &mut now_fn,
            transport,
            &secret_refs,
        )?;
        uploaded.push(key);
    }

    // Tier 2: Upload mutable Web dependencies (unhashed .wasm/.js/.css/index.html) BEFORE sw.js & feeds.
    for art in &batches.mutable_deps {
        let cc = cache_control_for_mutable(&cfg, art);
        let (key, _url) = upload_s3_object(
            &cfg,
            opts,
            art,
            cc,
            &mut now_fn,
            transport,
            &secret_refs,
        )?;
        uploaded.push(key);
    }

    // Tier 3: Upload Service Worker (`sw.js`) strictly before discovery/update feeds LAST for atomic cutover.
    for art in &batches.sw_and_feeds {
        let cc = cache_control_for_mutable(&cfg, art);
        let (key, _url) = upload_s3_object(
            &cfg,
            opts,
            art,
            cc,
            &mut now_fn,
            transport,
            &secret_refs,
        )?;
        uploaded.push(key);
    }

    notes.push(format!(
        "uploaded {} immutable payload(s), {} mutable web dep(s), then {} worker/feed file(s) last to bucket '{}' (region={})",
        batches.immutable.len(),
        batches.mutable_deps.len(),
        batches.sw_and_feeds.len(),
        cfg.bucket,
        cfg.region
    ));

    Ok(DeployOutcome {
        channel: DeployChannel::S3,
        dry_run: false,
        uploaded,
        release_url: None,
        external_id: Some(cfg.bucket),
        notes,
    })
}

impl DeployProvider for S3DeployProvider {
    fn channel(&self) -> DeployChannel {
        DeployChannel::S3
    }

    fn plan(&self, opts: &DeployOptions, env: &dyn EnvLookup) -> Result<DeployPlan, String> {
        let cfg = resolve_s3_config(opts, env)?;
        let batches = partition_s3_upload_batches(&opts.artifacts);
        validate_unique_s3_keys(&cfg, opts, &batches)?;
        let mut actions = vec![format!(
            "Target bucket '{}' at {} (region={}, path_style={}, credentials={}/{})",
            cfg.bucket,
            cfg.endpoint,
            cfg.region,
            cfg.path_style,
            cfg.access_key_id.redacted_placeholder(),
            cfg.secret_access_key.redacted_placeholder(),
        )];
        for art in batches.immutable {
            let key = compute_s3_object_key_with_manifest(
                cfg.prefix.as_deref(),
                &opts.channel,
                &opts.version,
                &opts.manifest,
                art,
            )?;
            actions.push(format!(
                "PUT [immutable] s3://{}/{key} (Cache-Control: {})",
                cfg.bucket, cfg.immutable_cache_control
            ));
        }
        for art in batches.mutable_deps {
            let key = compute_s3_object_key_with_manifest(
                cfg.prefix.as_deref(),
                &opts.channel,
                &opts.version,
                &opts.manifest,
                art,
            )?;
            let cc = cache_control_for_mutable(&cfg, art);
            actions.push(format!(
                "PUT [web-dep] s3://{}/{key} (Cache-Control: {cc})",
                cfg.bucket
            ));
        }
        for art in batches.sw_and_feeds {
            let key = compute_s3_object_key_with_manifest(
                cfg.prefix.as_deref(),
                &opts.channel,
                &opts.version,
                &opts.manifest,
                art,
            )?;
            let cc = cache_control_for_mutable(&cfg, art);
            actions.push(format!(
                "PUT [manifest-last] s3://{}/{key} (Cache-Control: {cc})",
                cfg.bucket
            ));
        }
        Ok(DeployPlan {
            channel: DeployChannel::S3,
            summary: format!(
                "S3/R2 bucket '{}' ({} artifacts, immutable-first atomic cutover)",
                cfg.bucket,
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
        deploy_s3(opts, env, transport, self.amz_date_override.as_deref())
    }
}
