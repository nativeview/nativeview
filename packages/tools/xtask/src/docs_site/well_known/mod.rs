//! Deterministic Companion Shell static publishing helper (`cargo xtask docs-site well-known`).
//!
//! Reads per-guest `wasm-guest-meta.json` files produced by `nv build -t wasm-guest --release`,
//! stages `.wasm` (+ `.wasm.br`) files into `<out>/companion/`, and emits:
//! - `<out>/.well-known/nativeview.json` (validated via `nativeview_guest_wasm::manifest::parse_manifest_json`)
//! - `<out>/.well-known/apple-app-site-association` (Apple Universal Links)
//! - `<out>/.well-known/assetlinks.json` (Android App Links)

mod config;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use base64::Engine as _;
use nativeview_abi::MAX_GUEST_WASM_BYTES;
use nativeview_guest_wasm::manifest::{
    NormalizedTargetUrl, canonical_signature_message,
    parse_manifest_json, sha256_hex, verify_ed25519_signature,
};
use ring::signature::KeyPair;
use serde::{Deserialize, Serialize};

#[cfg(test)]
pub(crate) use config::{PLACEHOLDER_ANDROID_SHA256, PLACEHOLDER_APPLE_TEAM_ID};
pub(crate) use config::{RouteStagingInput, parse_route_arg};
use config::{
    normalize_android_fingerprints, normalize_apple_team_id, normalize_route_prefix,
    parse_optional_ed25519_keypair, read_contained_regular_file, remove_if_exists, to_pretty_json,
    validate_filename_component, validate_public_stem, write_file,
};

pub(crate) const DEFAULT_SITE_URL: &str = "https://nativeview.org";
pub(crate) const DEFAULT_APP_ID: &str = "org.nativeview.docs";
pub(crate) const DEFAULT_APP_NAME: &str = "Native View Docs & Showcase";
pub(crate) const COMPANION_APP_ID: &str = "org.nativeview.companion";

const WASM_GUEST_META_FILENAME: &str = "wasm-guest-meta.json";
const COMPANION_DIR_NAME: &str = "companion";
const UNIVERSAL_LINK_PATHS: &[&str] = &[
    "/docs",
    "/docs/*",
    "/examples",
    "/examples/*",
    "/demos",
    "/demos/*",
    "/open",
];
const DEFAULT_REQUIRED_MODULES: &[&str] = &["image", "svg", "canvas", "motion", "camera", "haptics"];
const DEFAULT_OPTIONAL_MODULES: &[&str] = &["clipboard", "share", "notifications"];
const CAMERA_PERMISSION_REASON: &str =
    "Preview live native camera capture in the Camera module playground.";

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
    details: Vec<AppleApplinkDetail>,
}

#[derive(Debug, Serialize)]
struct AppleApplinkDetail {
    #[serde(rename = "appIDs")]
    app_ids: Vec<String>,
    components: Vec<BTreeMap<String, String>>,
}

struct StagedBundle {
    dst_wasm_name: String,
    wasm_bytes: Vec<u8>,
    br_bytes: Option<Vec<u8>>,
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

/// Stages guest `.wasm` (+ `.wasm.br`) files into `<out>/companion/` and emits all three
/// `/.well-known/*` JSON manifests, validating `nativeview.json` through `nativeview-guest-wasm`.
pub(crate) fn emit_well_known(opts: &WellKnownOptions) -> Result<WellKnownSummary, String> {
    if opts.routes.is_empty() {
        return Err("at least one --route mapping is required".into());
    }
    let app_id = opts.app_id.trim();
    if app_id.is_empty() {
        return Err("app_id must not be empty".into());
    }
    let name = opts.name.trim();
    if name.is_empty() {
        return Err("name must not be empty".into());
    }

    let parsed_origin = NormalizedTargetUrl::parse(&opts.site_url, false)
        .map_err(|e| format!("invalid --site-url `{}`: {e}", opts.site_url))?;
    let canonical_origin = parsed_origin.canonical_origin;
    let asset_base = format!("{canonical_origin}/");

    let keypair = parse_optional_ed25519_keypair(opts.ed25519_signing_key.as_deref())?;
    let apple_team_id = normalize_apple_team_id(opts.apple_team_id.as_deref())?;
    let android_fps = normalize_android_fingerprints(opts.android_sha256.as_deref())?;

    let mut guest_abi_version: Option<u32> = None;
    let mut table_schema_hash: Option<String> = None;
    let mut emitted_routes = Vec::with_capacity(opts.routes.len());
    let mut staged_bundles = Vec::with_capacity(opts.routes.len());
    let mut seen_prefixes = BTreeSet::new();
    let mut seen_stems = BTreeSet::new();
    let mut required_modules: Vec<String> = DEFAULT_REQUIRED_MODULES
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let mut required_set: BTreeSet<String> = required_modules.iter().cloned().collect();

    for route in &opts.routes {
        let prefix = normalize_route_prefix(&route.prefix)?;
        if !seen_prefixes.insert(prefix.clone()) {
            return Err(format!("duplicate route prefix `{prefix}`"));
        }

        let canon_stage = fs::canonicalize(&route.staging_dir)
            .map_err(|e| format!("failed to resolve staging dir '{}': {e}", route.staging_dir.display()))?;
        let meta_bytes = read_contained_regular_file(
            &route.staging_dir, &canon_stage, WASM_GUEST_META_FILENAME, "wasm-guest-meta", None,
        )?;
        let meta_path = route.staging_dir.join(WASM_GUEST_META_FILENAME);
        let meta_raw = String::from_utf8(meta_bytes)
            .map_err(|e| format!("invalid UTF-8 in '{}': {e}", meta_path.display()))?;
        let meta: WasmGuestMetaFile = serde_json::from_str(&meta_raw)
            .map_err(|e| format!("failed to parse '{}': {e}", meta_path.display()))?;
        if meta.schema_version != 1 {
            return Err(format!("unsupported wasm-guest-meta schema_version {} in '{}'", meta.schema_version, meta_path.display()));
        }
        validate_filename_component(&meta.wasm, "wasm")?;

        match guest_abi_version {
            None => guest_abi_version = Some(meta.guest_abi_version),
            Some(prev) if prev != meta.guest_abi_version => {
                return Err(format!("mismatched guest_abi_version across guests: {prev} vs {} ('{}')", meta.guest_abi_version, meta_path.display()));
            }
            _ => {}
        }
        match &table_schema_hash {
            None => table_schema_hash = Some(meta.table_schema_hash.clone()),
            Some(prev) if prev != &meta.table_schema_hash => {
                return Err(format!("mismatched table_schema_hash across guests: {prev} vs {} ('{}')", meta.table_schema_hash, meta_path.display()));
            }
            _ => {}
        }

        let wasm_src = route.staging_dir.join(&meta.wasm);
        if meta.size_bytes > MAX_GUEST_WASM_BYTES as u64 {
            return Err(format!(
                "guest wasm '{}' declares {} bytes, exceeding maximum {MAX_GUEST_WASM_BYTES} bytes",
                wasm_src.display(), meta.size_bytes
            ));
        }
        let wasm_bytes = read_contained_regular_file(
            &route.staging_dir, &canon_stage, &meta.wasm, "wasm", Some(MAX_GUEST_WASM_BYTES),
        )?;
        if wasm_bytes.len() as u64 != meta.size_bytes {
            return Err(format!(
                "size_bytes mismatch for '{}': metadata declares {}, actual file is {} bytes",
                wasm_src.display(), meta.size_bytes, wasm_bytes.len()
            ));
        }
        let actual_sha = sha256_hex(&wasm_bytes);
        if !actual_sha.eq_ignore_ascii_case(&meta.sha256) {
            return Err(format!(
                "sha256 mismatch for '{}': metadata declares {}, actual is {actual_sha}",
                wasm_src.display(), meta.sha256
            ));
        }

        nativeview_guest_wasm::validate_guest_artifact(&wasm_bytes).map_err(|error| {
            format!("cannot publish guest wasm '{}': {error}", wasm_src.display())
        })?;

        let public_stem = route
            .public_stem
            .clone()
            .unwrap_or_else(|| meta.wasm.strip_suffix(".wasm").unwrap_or(&meta.wasm).to_owned());
        validate_public_stem(&public_stem)?;
        if !seen_stems.insert(public_stem.clone()) {
            return Err(format!("duplicate staged companion bundle stem `{public_stem}`"));
        }

        let br_bytes = match &meta.wasm_br {
            Some(br_name) => {
                validate_filename_component(br_name, "wasm_br")?;
                Some(read_contained_regular_file(
                    &route.staging_dir, &canon_stage, br_name, "wasm_br", Some(MAX_GUEST_WASM_BYTES),
                )?)
            }
            None => None,
        };

        let dst_wasm_name = format!("{public_stem}.wasm");
        staged_bundles.push(StagedBundle {
            dst_wasm_name: dst_wasm_name.clone(),
            wasm_bytes,
            br_bytes,
        });

        for m in meta.required_modules {
            let clean = m.trim();
            if !clean.is_empty() && required_set.insert(clean.to_owned()) {
                required_modules.push(clean.to_owned());
            }
        }

        let ed25519_sig = keypair.as_ref().map(|kp| {
            let msg = canonical_signature_message(app_id, &canonical_origin, &prefix, &actual_sha);
            let sig = kp.sign(&msg);
            base64::engine::general_purpose::STANDARD.encode(sig.as_ref())
        });

        emitted_routes.push(EmittedRoute {
            prefix,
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
        app_id: app_id.to_owned(),
        name: name.to_owned(),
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
    // Self-validate with `nativeview-guest-wasm`'s strict `JsonScanner` parser (and Ed25519 verifier)
    // before touching any files in `<out>/companion/` or `<out>/.well-known/`.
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

    let companion_dir = opts.out_dir.join(COMPANION_DIR_NAME);
    let well_known_dir = opts.out_dir.join(".well-known");
    fs::create_dir_all(&companion_dir)
        .map_err(|e| format!("failed to create '{}': {e}", companion_dir.display()))?;
    fs::create_dir_all(&well_known_dir)
        .map_err(|e| format!("failed to create '{}': {e}", well_known_dir.display()))?;

    for bundle in &staged_bundles {
        let dst_wasm = companion_dir.join(&bundle.dst_wasm_name);
        write_file(&dst_wasm, &bundle.wasm_bytes)?;
        let dst_br = companion_dir.join(format!("{}.br", bundle.dst_wasm_name));
        match &bundle.br_bytes {
            Some(bytes) => write_file(&dst_br, bytes)?,
            None => remove_if_exists(&dst_br)?,
        }
    }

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
            details: vec![AppleApplinkDetail {
                app_ids: vec![qualified],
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
