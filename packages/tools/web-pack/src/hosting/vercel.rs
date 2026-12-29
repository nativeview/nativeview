//! Vercel `vercel.json` HTTP header rule renderer.

use serde_json::{Value, json};

use nativeview_web_delivery::manifest::{
    AssetManifest, contains_header_control_chars, resolve_root_asset_url,
};

use super::{
    HostingConfigOptions, IMMUTABLE_CACHE_CONTROL, REVALIDATE_CACHE_CONTROL,
    SW_MUTABLE_CACHE_CONTROL, VARY_ENCODING_AND_DICTIONARY, VARY_ENCODING_ONLY,
    WEB_MANIFEST_CONTENT_TYPE, boot_plan_for_hosting, effective_html_routes, is_under_subdir,
    manifest_hashed_asset_paths, normalize_route, vary_header,
};

/// Renders a Vercel `vercel.json` configuration document with equivalent `headers` rules.
pub fn render_vercel_json(
    manifest: &AssetManifest,
    opts: &HostingConfigOptions,
) -> Result<String, String> {
    if contains_header_control_chars(&opts.base_path)
        || contains_header_control_chars(&opts.assets_subdir)
    {
        return Err("hosting config base_path/assets_subdir contains control characters".to_owned());
    }
    if opts
        .preconnect_origins
        .iter()
        .any(|o| contains_header_control_chars(&o.origin))
    {
        return Err("hosting config preconnect_origins contains control characters".to_owned());
    }

    let subdir = opts.assets_subdir.trim_matches('/');
    let mut rules: Vec<Value> = Vec::new();
    let wasm_url = manifest
        .wasm
        .as_ref()
        .map(|w| resolve_root_asset_url(&opts.base_path, &w.path));
    let use_as_dict = opts
        .enable_dictionaries
        .then(|| manifest.use_as_dictionary_header(&opts.base_path))
        .flatten();

    if subdir.is_empty() {
        for rel in manifest_hashed_asset_paths(manifest) {
            if contains_header_control_chars(rel) {
                return Err(format!("asset path '{rel}' contains control characters"));
            }
            let url = resolve_root_asset_url(&opts.base_path, rel);
            let source = escape_vercel_source(&url);
            let mut headers = vec![json!({
                "key": "Cache-Control",
                "value": IMMUTABLE_CACHE_CONTROL
            })];
            if wasm_url.as_deref() == Some(url.as_str()) {
                if let Some(ref uad) = use_as_dict {
                    headers.push(json!({ "key": "Use-As-Dictionary", "value": uad }));
                }
                headers.push(json!({ "key": "Vary", "value": vary_header(opts) }));
            } else {
                headers.push(json!({ "key": "Vary", "value": VARY_ENCODING_ONLY }));
            }
            rules.push(json!({ "source": source, "headers": headers }));
        }
    } else {
        let vary = vary_header(opts);
        let assets_prefix = resolve_root_asset_url(&opts.base_path, subdir);
        let assets_source = format!("{}/(.*)", escape_vercel_source(&assets_prefix));
        rules.push(json!({
            "source": assets_source,
            "headers": [
                { "key": "Cache-Control", "value": IMMUTABLE_CACHE_CONTROL },
                { "key": "Vary", "value": vary }
            ]
        }));

        if let (Some(url), Some(uad)) = (wasm_url.as_deref(), use_as_dict.as_deref()) {
            if contains_header_control_chars(url) {
                return Err("wasm asset path contains control characters".to_owned());
            }
            let wasm_under_subdir = manifest
                .wasm
                .as_ref()
                .is_some_and(|w| is_under_subdir(&w.path, subdir));
            let mut headers = Vec::new();
            if !wasm_under_subdir {
                headers.push(json!({ "key": "Cache-Control", "value": IMMUTABLE_CACHE_CONTROL }));
            }
            headers.push(json!({ "key": "Use-As-Dictionary", "value": uad }));
            if !wasm_under_subdir {
                headers.push(json!({ "key": "Vary", "value": VARY_ENCODING_AND_DICTIONARY }));
            }
            rules.push(json!({
                "source": escape_vercel_source(url),
                "headers": headers
            }));
        }
    }

    let early_hints = boot_plan_for_hosting(manifest, opts).early_hints_link_header();
    for route in effective_html_routes(&opts.html_routes) {
        if contains_header_control_chars(&route) {
            return Err("hosting config html_route contains control characters".to_owned());
        }
        let route_path = normalize_route(&opts.base_path, &route);
        let mut headers = vec![json!({
            "key": "Cache-Control",
            "value": REVALIDATE_CACHE_CONTROL
        })];
        if !early_hints.is_empty() {
            headers.push(json!({
                "key": "Link",
                "value": early_hints
            }));
        }
        rules.push(json!({
            "source": escape_vercel_source(&route_path),
            "headers": headers
        }));
    }

    if let Some(ref sw) = opts.sw_path {
        if contains_header_control_chars(sw) {
            return Err("hosting config sw_path contains control characters".to_owned());
        }
        let sw_route = normalize_route(&opts.base_path, sw);
        let mut headers = vec![json!({
            "key": "Cache-Control",
            "value": SW_MUTABLE_CACHE_CONTROL
        })];
        if let Some(ref scope) = opts.sw_scope {
            if contains_header_control_chars(scope) {
                return Err("hosting config sw_scope contains control characters".to_owned());
            }
            if !scope.trim().is_empty() {
                headers.push(json!({
                    "key": "Service-Worker-Allowed",
                    "value": scope.trim()
                }));
            }
        }
        rules.push(json!({
            "source": escape_vercel_source(&sw_route),
            "headers": headers
        }));
    }
    if let Some(ref mf) = opts.manifest_path {
        if contains_header_control_chars(mf) {
            return Err("hosting config manifest_path contains control characters".to_owned());
        }
        let mf_route = normalize_route(&opts.base_path, mf);
        rules.push(json!({
            "source": escape_vercel_source(&mf_route),
            "headers": [
                { "key": "Content-Type", "value": WEB_MANIFEST_CONTENT_TYPE },
                { "key": "Cache-Control", "value": REVALIDATE_CACHE_CONTROL }
            ]
        }));
    }

    let doc = json!({ "headers": rules });
    let mut text = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("failed to serialize vercel.json: {e}"))?;
    text.push('\n');
    Ok(text)
}

fn escape_vercel_source(literal_path: &str) -> String {
    let mut out = String::with_capacity(literal_path.len() + 4);
    for ch in literal_path.chars() {
        if matches!(ch, '.' | '(' | ')' | '+' | '?' | ':' | '{' | '}' | '*' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}
