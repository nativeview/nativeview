//! Deterministic Companion Shell static publishing helper (`cargo xtask docs-site well-known`).
//!
//! Reads per-guest `wasm-guest-meta.json` files produced by `nv build -t wasm-guest --release`,
//! stages `.wasm` (+ `.wasm.br`) files into `<out>/companion/`, and emits:
//! - `<out>/.well-known/nativeview.json` (validated via `nativeview_guest_wasm::manifest::parse_manifest_json`)
//! - `<out>/.well-known/apple-app-site-association` (Apple Universal Links)
//! - `<out>/.well-known/assetlinks.json` (Android App Links)

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use base64::Engine as _;
use nativeview_guest_wasm::manifest::{
    NormalizedTargetUrl, canonical_signature_message, parse_manifest_json, sha256_hex,
    verify_ed25519_signature,
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};

pub(crate) const DEFAULT_SITE_URL: &str = "https://nativeview.org";
pub(crate) const DEFAULT_APP_ID: &str = "org.nativeview.docs";
pub(crate) const DEFAULT_APP_NAME: &str = "Native View Docs & Showcase";
pub(crate) const COMPANION_APP_ID: &str = "org.nativeview.companion";
pub(crate) const PLACEHOLDER_APPLE_TEAM_ID: &str = "TEAMID0000";
pub(crate) const PLACEHOLDER_ANDROID_SHA256: &str =
    "00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00";

const WASM_GUEST_META_FILENAME: &str = "wasm-guest-meta.json";
const COMPANION_DIR_NAME: &str = "companion";
const UNIVERSAL_LINK_PATHS: &[&str] = &["/docs/*", "/examples/*", "/open"];
const DEFAULT_REQUIRED_MODULES: &[&str] = &["image", "svg", "canvas", "motion", "camera", "haptics"];
const DEFAULT_OPTIONAL_MODULES: &[&str] = &["clipboard", "share", "notifications"];
const CAMERA_PERMISSION_REASON: &str =
    "Preview live native camera capture in the Camera module playground.";

/// One `--route <prefix>=<staging_dir>[:<public_stem>]` input specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RouteStagingInput {
    pub prefix: String,
    pub staging_dir: PathBuf,
    pub public_stem: Option<String>,
}

/// Options for [`emit_well_known`].
#[derive(Debug, Clone)]
pub(crate) struct WellKnownOptions {
    pub out_dir: PathBuf,
    pub site_url: String,
    pub app_id: String,
    pub name: String,
    pub routes: Vec<RouteStagingInput>,
    pub apple_team_id: Option<String>,
    pub android_sha256: Option<String>,
    pub ed25519_signing_key: Option<String>,
}

/// Result summary emitted by [`emit_well_known`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WellKnownSummary {
    pub well_known_dir: PathBuf,
    pub companion_dir: PathBuf,
    pub routes_emitted: usize,
    pub signed: bool,
    pub apple_team_id: String,
    pub android_fingerprints: usize,
}

/// Subset of `wasm-guest-meta.json` emitted by `nv build -t wasm-guest`.
#[derive(Debug, Deserialize)]
struct WasmGuestMetaFile {
    schema_version: u32,
    guest_abi_version: u32,
    table_schema_hash: String,
    wasm: String,
    sha256: String,
    size_bytes: u64,
    #[serde(default)]
    wasm_br: Option<String>,
    #[serde(default)]
    required_modules: Vec<String>,
}

#[derive(Debug, Serialize)]
struct EmittedManifest {
    schema_version: u32,
    app_id: String,
    name: String,
    guest_abi_version: u32,
    table_schema_hash: String,
    asset_base: String,
    routes: Vec<EmittedRoute>,
    required_modules: Vec<String>,
    optional_modules: Vec<String>,
    permissions: EmittedPermissions,
}

#[derive(Debug, Serialize)]
struct EmittedRoute {
    prefix: String,
    wasm: EmittedWasmAsset,
}

#[derive(Debug, Serialize)]
struct EmittedWasmAsset {
    url: String,
    sha256: String,
    size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    ed25519_sig: Option<String>,
}

#[derive(Debug, Serialize)]
struct EmittedPermissions {
    camera: String,
    http: Vec<String>,
}

#[derive(Debug, Serialize)]
struct AppleAppSiteAssociation {
    applinks: AppleApplinks,
}

#[derive(Debug, Serialize)]
struct AppleApplinks {
    apps: Vec<String>,
    details: Vec<AppleApplinkDetail>,
}

#[derive(Debug, Serialize)]
struct AppleApplinkDetail {
    #[serde(rename = "appID")]
    app_id: String,
    #[serde(rename = "appIDs")]
    app_ids: Vec<String>,
    paths: Vec<String>,
    components: Vec<BTreeMap<String, String>>,
}

#[derive(Debug, Serialize)]
struct AndroidAssetLink {
    relation: Vec<String>,
    target: AndroidAssetTarget,
}

#[derive(Debug, Serialize)]
struct AndroidAssetTarget {
    namespace: String,
    package_name: String,
    sha256_cert_fingerprints: Vec<String>,
}

/// Parses `<prefix>=<staging_dir>[:<public_stem>]`.
pub(crate) fn parse_route_arg(raw: &str) -> Result<RouteStagingInput, String> {
    let (prefix_raw, rhs) = raw.split_once('=').ok_or_else(|| {
        format!("invalid --route `{raw}`: expected `<prefix>=<staging_dir>[:<public_stem>]`")
    })?;
    let prefix = prefix_raw.trim();
    if !prefix.starts_with('/') {
        return Err(format!("invalid route prefix `{prefix}`: must start with `/`"));
    }
    let rhs = rhs.trim();
    if rhs.is_empty() {
        return Err(format!("invalid --route `{raw}`: missing staging directory"));
    }
    // Split optional `:<public_stem>` from the right while tolerating Windows drive prefixes (`C:\...`).
    let (dir_part, stem_opt) = match rhs.rsplit_once(':') {
        Some((dir, _)) if dir.len() == 1 && dir.as_bytes()[0].is_ascii_alphabetic() => (rhs, None),
        Some((dir, stem)) if !dir.is_empty() => (dir, Some(stem.trim().to_owned())),
        Some(_) => {
            return Err(format!("invalid --route `{raw}`: missing staging directory before `:`"));
        }
        None => (rhs, None),
    };
    if let Some(ref stem) = stem_opt {
        validate_filename_component(stem, "public_stem")?;
    }
    Ok(RouteStagingInput {
        prefix: prefix.to_owned(),
        staging_dir: PathBuf::from(dir_part),
        public_stem: stem_opt,
    })
}

/// Stages guest `.wasm` (+ `.wasm.br`) files into `<out>/companion/` and emits all three
/// `/.well-known/*` JSON manifests, validating `nativeview.json` through `nativeview-guest-wasm`.
pub(crate) fn emit_well_known(opts: &WellKnownOptions) -> Result<WellKnownSummary, String> {
    if opts.routes.is_empty() {
        return Err("at least one --route mapping is required".into());
    }
    if opts.app_id.trim().is_empty() {
        return Err("app_id must not be empty".into());
    }
    if opts.name.trim().is_empty() {
        return Err("name must not be empty".into());
    }

    let parsed_origin = NormalizedTargetUrl::parse(&opts.site_url, false)
        .map_err(|e| format!("invalid --site-url `{}`: {e}", opts.site_url))?;
    let canonical_origin = parsed_origin.canonical_origin;
    let asset_base = format!("{canonical_origin}/");

    let keypair = parse_optional_ed25519_keypair(opts.ed25519_signing_key.as_deref())?;
    let apple_team_id = normalize_apple_team_id(opts.apple_team_id.as_deref())?;
    let android_fps = normalize_android_fingerprints(opts.android_sha256.as_deref())?;

    let companion_dir = opts.out_dir.join(COMPANION_DIR_NAME);
    let well_known_dir = opts.out_dir.join(".well-known");
    fs::create_dir_all(&companion_dir)
        .map_err(|e| format!("failed to create '{}': {e}", companion_dir.display()))?;
    fs::create_dir_all(&well_known_dir)
        .map_err(|e| format!("failed to create '{}': {e}", well_known_dir.display()))?;

    let mut guest_abi_version: Option<u32> = None;
    let mut table_schema_hash: Option<String> = None;
    let mut emitted_routes = Vec::with_capacity(opts.routes.len());
    let mut seen_prefixes = BTreeSet::new();
    let mut seen_stems = BTreeSet::new();
    let mut required_modules: Vec<String> = DEFAULT_REQUIRED_MODULES
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let mut required_set: BTreeSet<String> = required_modules.iter().cloned().collect();

    for route in &opts.routes {
        if !route.prefix.starts_with('/') {
            return Err(format!("route prefix `{}` must start with `/`", route.prefix));
        }
        if !seen_prefixes.insert(route.prefix.clone()) {
            return Err(format!("duplicate route prefix `{}`", route.prefix));
        }

        let meta_path = route.staging_dir.join(WASM_GUEST_META_FILENAME);
        let meta_raw = fs::read_to_string(&meta_path)
            .map_err(|e| format!("failed to read '{}': {e}", meta_path.display()))?;
        let meta: WasmGuestMetaFile = serde_json::from_str(&meta_raw)
            .map_err(|e| format!("failed to parse '{}': {e}", meta_path.display()))?;
        if meta.schema_version != 1 {
            return Err(format!(
                "unsupported wasm-guest-meta schema_version {} in '{}'",
                meta.schema_version,
                meta_path.display()
            ));
        }
        validate_filename_component(&meta.wasm, "wasm")?;

        match guest_abi_version {
            None => guest_abi_version = Some(meta.guest_abi_version),
            Some(prev) if prev != meta.guest_abi_version => {
                return Err(format!(
                    "mismatched guest_abi_version across guests: {prev} vs {} ('{}')",
                    meta.guest_abi_version,
                    meta_path.display()
                ));
            }
            _ => {}
        }
        match &table_schema_hash {
            None => table_schema_hash = Some(meta.table_schema_hash.clone()),
            Some(prev) if prev != &meta.table_schema_hash => {
                return Err(format!(
                    "mismatched table_schema_hash across guests: {prev} vs {} ('{}')",
                    meta.table_schema_hash,
                    meta_path.display()
                ));
            }
            _ => {}
        }

        let wasm_src = route.staging_dir.join(&meta.wasm);
        let wasm_bytes = fs::read(&wasm_src)
            .map_err(|e| format!("failed to read guest wasm '{}': {e}", wasm_src.display()))?;
        if wasm_bytes.len() as u64 != meta.size_bytes {
            return Err(format!(
                "size_bytes mismatch for '{}': metadata declares {}, actual file is {} bytes",
                wasm_src.display(),
                meta.size_bytes,
                wasm_bytes.len()
            ));
        }
        let actual_sha = sha256_hex(&wasm_bytes);
        if !actual_sha.eq_ignore_ascii_case(&meta.sha256) {
            return Err(format!(
                "sha256 mismatch for '{}': metadata declares {}, actual is {}",
                wasm_src.display(),
                meta.sha256,
                actual_sha
            ));
        }

        let public_stem = match &route.public_stem {
            Some(s) => s.clone(),
            None => meta
                .wasm
                .strip_suffix(".wasm")
                .unwrap_or(&meta.wasm)
                .to_owned(),
        };
        validate_filename_component(&public_stem, "public_stem")?;
        if !seen_stems.insert(public_stem.clone()) {
            return Err(format!("duplicate staged companion bundle stem `{public_stem}`"));
        }

        let dst_wasm_name = format!("{public_stem}.wasm");
        let dst_wasm = companion_dir.join(&dst_wasm_name);
        fs::write(&dst_wasm, &wasm_bytes)
            .map_err(|e| format!("failed to write '{}': {e}", dst_wasm.display()))?;

        if let Some(ref br_name) = meta.wasm_br {
            validate_filename_component(br_name, "wasm_br")?;
            let br_src = route.staging_dir.join(br_name);
            if br_src.is_file() {
                let dst_br = companion_dir.join(format!("{dst_wasm_name}.br"));
                fs::copy(&br_src, &dst_br).map_err(|e| {
                    format!("failed to copy '{}' -> '{}': {e}", br_src.display(), dst_br.display())
                })?;
            }
        }

        for m in meta.required_modules {
            let clean = m.trim();
            if !clean.is_empty() && required_set.insert(clean.to_owned()) {
                required_modules.push(clean.to_owned());
            }
        }

        let ed25519_sig = keypair.as_ref().map(|kp| {
            let msg = canonical_signature_message(
                &opts.app_id,
                &canonical_origin,
                &route.prefix,
                &actual_sha,
            );
            let sig = kp.sign(&msg);
            base64::engine::general_purpose::STANDARD.encode(sig.as_ref())
        });

        emitted_routes.push(EmittedRoute {
            prefix: route.prefix.clone(),
            wasm: EmittedWasmAsset {
                url: format!("/{COMPANION_DIR_NAME}/{dst_wasm_name}"),
                sha256: actual_sha,
                size_bytes: meta.size_bytes,
                ed25519_sig,
            },
        });
    }

    let optional_modules: Vec<String> = DEFAULT_OPTIONAL_MODULES
        .iter()
        .filter(|m| !required_set.contains(**m))
        .map(|s| (*s).to_owned())
        .collect();

    let manifest = EmittedManifest {
        schema_version: 1,
        app_id: opts.app_id.clone(),
        name: opts.name.clone(),
        guest_abi_version: guest_abi_version.unwrap_or(1),
        table_schema_hash: table_schema_hash.ok_or_else(|| "missing table_schema_hash".to_owned())?,
        asset_base,
        routes: emitted_routes,
        required_modules,
        optional_modules,
        permissions: EmittedPermissions {
            camera: CAMERA_PERMISSION_REASON.to_owned(),
            http: vec![canonical_origin.clone()],
        },
    };

    let manifest_json = to_pretty_json(&manifest)?;
    // Self-validate with `nativeview-guest-wasm`'s strict `JsonScanner` parser (and Ed25519 verifier).
    let parsed = parse_manifest_json(manifest_json.as_bytes())
        .map_err(|e| format!("generated nativeview.json failed guest-wasm validation: {e}"))?;
    if let Some(ref kp) = keypair {
        for r in &parsed.routes {
            let sig = r.wasm.ed25519_sig.as_deref().ok_or_else(|| {
                format!("internal error: missing ed25519_sig on route `{}`", r.prefix)
            })?;
            verify_ed25519_signature(
                kp.public_key().as_ref(),
                sig,
                &parsed.app_id,
                &canonical_origin,
                &r.prefix,
                &r.wasm.sha256,
            )
            .map_err(|e| format!("generated Ed25519 signature failed self-check: {e}"))?;
        }
    }

    let aasa = build_apple_aasa(&apple_team_id);
    let aasa_json = to_pretty_json(&aasa)?;

    let assetlinks = build_android_assetlinks(&android_fps);
    let assetlinks_json = to_pretty_json(&assetlinks)?;

    write_file(&well_known_dir.join("nativeview.json"), manifest_json.as_bytes())?;
    write_file(&well_known_dir.join("apple-app-site-association"), aasa_json.as_bytes())?;
    write_file(&well_known_dir.join("assetlinks.json"), assetlinks_json.as_bytes())?;

    Ok(WellKnownSummary {
        well_known_dir,
        companion_dir,
        routes_emitted: parsed.routes.len(),
        signed: keypair.is_some(),
        apple_team_id,
        android_fingerprints: android_fps.len(),
    })
}

fn build_apple_aasa(team_id: &str) -> AppleAppSiteAssociation {
    let qualified = format!("{team_id}.{COMPANION_APP_ID}");
    let paths: Vec<String> = UNIVERSAL_LINK_PATHS.iter().map(|s| (*s).to_owned()).collect();
    let components = UNIVERSAL_LINK_PATHS
        .iter()
        .map(|p| {
            let mut m = BTreeMap::new();
            m.insert("/".to_owned(), (*p).to_owned());
            m
        })
        .collect();
    AppleAppSiteAssociation {
        applinks: AppleApplinks {
            apps: Vec::new(),
            details: vec![AppleApplinkDetail {
                app_id: qualified.clone(),
                app_ids: vec![qualified],
                paths,
                components,
            }],
        },
    }
}

fn build_android_assetlinks(fingerprints: &[String]) -> Vec<AndroidAssetLink> {
    vec![AndroidAssetLink {
        relation: vec!["delegate_permission/common.handle_all_urls".to_owned()],
        target: AndroidAssetTarget {
            namespace: "android_app".to_owned(),
            package_name: COMPANION_APP_ID.to_owned(),
            sha256_cert_fingerprints: fingerprints.to_vec(),
        },
    }]
}

fn normalize_apple_team_id(raw: Option<&str>) -> Result<String, String> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(PLACEHOLDER_APPLE_TEAM_ID.to_owned());
    };
    if trimmed.len() != 10 || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(format!(
            "invalid APPLE_TEAM_ID `{trimmed}`: expected 10 ASCII alphanumeric characters"
        ));
    }
    Ok(trimmed.to_ascii_uppercase())
}

fn normalize_android_fingerprints(raw: Option<&str>) -> Result<Vec<String>, String> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(vec![PLACEHOLDER_ANDROID_SHA256.to_owned()]);
    };
    let mut out = Vec::new();
    for entry in trimmed.split([',', ';', '\n']) {
        let fp = entry.trim();
        if fp.is_empty() {
            continue;
        }
        let parts: Vec<&str> = fp.split(':').collect();
        let valid = parts.len() == 32
            && parts
                .iter()
                .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()));
        if !valid {
            return Err(format!(
                "invalid ANDROID_APP_LINK_SHA256 entry `{fp}`: expected 32 colon-separated hex byte pairs"
            ));
        }
        out.push(fp.to_ascii_uppercase());
    }
    if out.is_empty() {
        return Ok(vec![PLACEHOLDER_ANDROID_SHA256.to_owned()]);
    }
    Ok(out)
}

fn parse_optional_ed25519_keypair(raw: Option<&str>) -> Result<Option<Ed25519KeyPair>, String> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    // Support 64-char hex raw 32-byte seed.
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut seed = [0u8; 32];
        for (i, slot) in seed.iter_mut().enumerate() {
            *slot = u8::from_str_radix(&trimmed[i * 2..i * 2 + 2], 16)
                .map_err(|_| "invalid hex Ed25519 signing seed".to_owned())?;
        }
        let kp = Ed25519KeyPair::from_seed_unchecked(&seed)
            .map_err(|_| "failed to construct Ed25519 keypair from 32-byte hex seed".to_owned())?;
        return Ok(Some(kp));
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .map_err(|e| format!("invalid base64 COMPANION_MANIFEST_ED25519_KEY: {e}"))?;
    if decoded.len() == 32 {
        let kp = Ed25519KeyPair::from_seed_unchecked(&decoded)
            .map_err(|_| "failed to construct Ed25519 keypair from 32-byte seed".to_owned())?;
        return Ok(Some(kp));
    }
    let kp = Ed25519KeyPair::from_pkcs8_maybe_unchecked(&decoded)
        .map_err(|_| "COMPANION_MANIFEST_ED25519_KEY must be base64 PKCS#8 or a 32-byte seed".to_owned())?;
    Ok(Some(kp))
}

fn validate_filename_component(name: &str, field: &str) -> Result<(), String> {
    let invalid = name.is_empty()
        || name == "."
        || name.contains("..")
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
        || {
            let mut comps = Path::new(name).components();
            !matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None))
        };
    if invalid {
        return Err(format!("invalid {field} `{name}`: expected single safe filename component"));
    }
    Ok(())
}

fn to_pretty_json<T: Serialize>(value: &T) -> Result<String, String> {
    let mut s =
        serde_json::to_string_pretty(value).map_err(|e| format!("JSON serialization failed: {e}"))?;
    s.push('\n');
    Ok(s)
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| format!("failed to write '{}': {e}", path.display()))
}
