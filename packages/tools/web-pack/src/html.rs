//! HTML and JS entry rewriting helpers for standalone web apps (`nv build -t web --release`).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::{NoExpand, Regex};

use nativeview_web_delivery::boot_plan::WebBootPlan;
use nativeview_web_delivery::manifest::{AssetManifest, AssetRecord, JsFallbackAssets};

use crate::PackError;
use crate::compress::{
    content_hash_12, hashed_filename, sri_sha384, write_asset_with_sidecars,
};
use crate::pack::join_rel;

static LINK_TAG_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<link\b[^>]*>").ok());
static LINK_HREF_ATTR_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bhref\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))"#).ok()
});
static LINK_REL_ATTR_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?is)\brel\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))"#).ok()
});
static FONT_STYLE_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<style\b[^>]*\bdata-nv-fonts\b").ok());
static INITIAL_CHUNKS_SCRIPT_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*\bdata-nv-chunks\b").ok());
static DUAL_WASM_PRELOAD_SCRIPT_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*\bdata-nv-wasm-preload\b").ok());
static EARLY_START_SCRIPT_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*\bdata-nv-early\b").ok());
static SPECULATION_SCRIPT_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?is)<script\b[^>]*\btype\s*=\s*(?:"speculationrules"|'speculationrules'|speculationrules\b)"#).ok()
});
static ADAPTIVE_BOOT_SCRIPT_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*\bdata-nv-device-tier\b").ok());
static CLOSE_HEAD_RE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?i)</head>").ok());
static OPEN_HEAD_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<head(?:\s[^>]*)?>").ok());
static OPEN_HTML_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<html(?:\s[^>]*)?>").ok());
static DOCTYPE_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<!doctype\b[^>]*>").ok());

/// Renders a compact ES module boot wrapper (`~250–350 B`) that:
/// - In dual mode (`wasm_entry_specifier: Some(...)`): dynamically imports the packed WASM entry
///   when `typeof WebAssembly === "object"` (fetching 0 bytes of fallback JS), and otherwise loads
///   `fallback.shim` then `fallback.app` with SRI and invokes `globalThis.__rt.initWbg()`.
/// - In JS-only mode (`wasm_entry_specifier: None`): skips WebAssembly entirely and loads
///   `fallback.shim` + `fallback.app` with SRI before invoking `globalThis.__rt.initWbg()`.
pub fn render_js_fallback_boot_module(
    wasm_entry_specifier: Option<&str>,
    fallback: &JsFallbackAssets,
) -> String {
    let shim_file = asset_filename(&fallback.shim.path);
    let app_file = asset_filename(&fallback.app.path);
    let is_esm_split = !fallback.chunks.is_empty() || fallback.shared.is_some();
    if is_esm_split {
        let mut chunk_files: BTreeMap<String, String> = BTreeMap::new();
        let mut chunk_sri: BTreeMap<String, String> = BTreeMap::new();
        for (id, rec) in &fallback.chunks {
            chunk_files.insert(id.clone(), format!("./{}", asset_filename(&rec.path)));
            if let Some(ref integrity) = rec.integrity {
                chunk_sri.insert(id.clone(), integrity.clone());
            }
        }
        let loader = crate::js_codegen::render_js_chunk_loader_js(&chunk_files, &chunk_sri);
        let mut preloads = String::new();
        for rec in [&fallback.shim, &fallback.app] {
            if let Some(ref sri) = rec.integrity
                && !sri.is_empty()
            {
                let u = js_string_literal(&format!("./{}", asset_filename(&rec.path)));
                let i = js_string_literal(sri);
                preloads.push_str(&format!("p({u},{i});"));
            }
        }
        let shared_preload = fallback
            .shared
            .as_ref()
            .and_then(|rec| {
                let sri = rec.integrity.as_deref().filter(|s| !s.is_empty())?;
                let u = js_string_literal(&format!("./{}", asset_filename(&rec.path)));
                let i = js_string_literal(sri);
                Some(format!("p({u},{i});"))
            })
            .unwrap_or_default();
        let app_url = js_string_literal(&format!("./{app_file}"));
        let preload_helper = if preloads.is_empty() && shared_preload.is_empty() {
            ""
        } else {
            "const p=(u,i)=>{if(typeof document===\"undefined\")return;const k=document.createElement(\"link\");k.rel=\"modulepreload\";k.href=new URL(u,import.meta.url).href;k.integrity=i;k.crossOrigin=\"anonymous\";document.head.appendChild(k);};"
        };
        // The engine boots once (cleaning up `_bundles` on failure so retries never leak a dead
        // bundle); every `init()` call then loads the chunks still missing from `_initialChunks`.
        let boot_once = format!(
            "let booted;\
             const boot=async()=>{{const {{h,b}}=__nvInstallJsChunks();\
             try{{{preloads}await import({app_url});\
             return{{h,b,exp:globalThis.__rt.initWbg()}};}}\
             catch(e){{h._bundles?.delete(b.id);throw e;}}}};"
        );
        let boot_body = format!(
            "globalThis.__nvWebEngine=\"js\";\
             const {{h,b,exp}}=await(booted??=boot().catch((e)=>{{booted=undefined;throw e;}}));\
             const todo=(h._initialChunks||[]).filter((id)=>b.hasChunk(id)&&!b.isChunkLoaded(id));\
             if(todo.length){{{shared_preload}await Promise.all(todo.map((id)=>h.loadChunk(id,b.id)));}}\
             return exp;"
        );
        return match wasm_entry_specifier {
            Some(wasm_spec) => {
                let escaped_wasm = js_string_literal(wasm_spec);
                format!(
                    "{loader}{preload_helper}{boot_once}export default async function init(a){{if(typeof WebAssembly===\"object\"){{globalThis.__nvWebEngine=\"wasm\";const m=await import({escaped_wasm});await m.default(a);return m;}}{boot_body}}}\n"
                )
            }
            None => format!(
                "{loader}{preload_helper}{boot_once}export default async function init(){{{boot_body}}}\n"
            ),
        };
    }

    let shim_call = format_load_call(&format!("./{shim_file}"), fallback.shim.integrity.as_deref());
    let app_call = format_load_call(&format!("./{app_file}"), fallback.app.integrity.as_deref());
    let loader = "const l=(u,i)=>new Promise((r,j)=>{const s=document.createElement(\"script\");s.src=new URL(u,import.meta.url).href;if(i){s.integrity=i;s.crossOrigin=\"anonymous\";}s.onload=r;s.onerror=j;document.head.appendChild(s);});";
    match wasm_entry_specifier {
        Some(wasm_spec) => {
            let escaped_wasm = js_string_literal(wasm_spec);
            format!(
                "{loader}export default async function init(a){{if(typeof WebAssembly===\"object\"){{globalThis.__nvWebEngine=\"wasm\";const m=await import({escaped_wasm});await m.default(a);return m;}}globalThis.__nvWebEngine=\"js\";if(globalThis.__wbg_exports)return globalThis.__wbg_exports;await {shim_call};await {app_call};return globalThis.__rt.initWbg();}}\n"
            )
        }
        None => format!(
            "{loader}export default async function init(){{globalThis.__nvWebEngine=\"js\";if(globalThis.__wbg_exports)return globalThis.__wbg_exports;await {shim_call};await {app_call};return globalThis.__rt.initWbg();}}\n"
        ),
    }
}

/// Emits the hashed boot wrapper module `<assets_subdir>/<lib_stem>.boot.<12hex>.js` (plus
/// optional `.br`/`.gz` sidecars and `sha384-` SRI) and returns its [`AssetRecord`].
#[allow(clippy::too_many_arguments)]
pub fn emit_js_fallback_boot_module(
    out_dir: &Path,
    assets_subdir: &str,
    lib_stem: &str,
    wasm_entry_specifier: Option<&str>,
    fallback: &JsFallbackAssets,
    precompress: bool,
    emit_sri: bool,
) -> Result<AssetRecord, PackError> {
    let code = render_js_fallback_boot_module(wasm_entry_specifier, fallback);
    let bytes = code.as_bytes();
    let hash = content_hash_12(bytes);
    let filename = hashed_filename(&format!("{lib_stem}.boot"), &hash, "js");
    let rel_path = join_rel(assets_subdir.trim_matches('/'), &filename);
    let out_path = out_dir.join(&rel_path);
    let sizes = write_asset_with_sidecars(&out_path, bytes, precompress)
        .map_err(|e| PackError::Message(format!("failed to write {}: {e}", out_path.display())))?;
    let integrity = emit_sri.then(|| sri_sha384(bytes));
    Ok(AssetRecord {
        path: rel_path,
        hash,
        raw_bytes: sizes.raw_bytes,
        gz_bytes: sizes.gz_bytes,
        br_bytes: sizes.br_bytes,
        integrity,
    })
}

pub(crate) fn asset_filename(rel_path: &str) -> &str {
    rel_path.rsplit('/').next().unwrap_or(rel_path)
}

fn js_string_literal(raw: &str) -> String {
    serde_json::to_string(raw)
        .unwrap_or_else(|_| "\"\"".to_owned())
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

fn format_load_call(rel_url: &str, sri: Option<&str>) -> String {
    let u = js_string_literal(rel_url);
    match sri {
        Some(integrity) if !integrity.is_empty() => format!("l({u},{})", js_string_literal(integrity)),
        _ => format!("l({u})"),
    }
}

/// Rewrites unhashed `pkg/<stem>.js` module specifiers (supporting `./pkg/`, `/pkg/`, `pkg/`,
/// `../pkg/`, `../../pkg/`, etc. and stripping optional `?query`/`#hash` suffixes) to
/// `new_entry_url` inside HTML or JS source text.
pub fn rewrite_pkg_entry_specifiers(
    source: &str,
    legacy_stem: &str,
    new_entry_url: &str,
) -> String {
    rewrite_pkg_quoted_asset(source, &format!("{legacy_stem}.js"), new_entry_url)
}

/// Rewrites a standalone app's `index.html` using a [`WebBootPlan`]:
/// 1. Replaces `...pkg/<legacy_stem>.js` references (including `../pkg/`, `../../pkg/`, `./pkg/`,
///    `/pkg/`, `pkg/`, and optional `?query`/`#hash` suffixes) with the hashed entry URL from
///    `plan.manifest` (when present).
/// 2. Rewrites any existing `...pkg/<legacy_stem>_bg.wasm` preload/URL references to the hashed
///    `.wasm` URL (when present in `plan.manifest`) so stale unhashed preloads never linger.
/// 3. Injects each missing `preconnect` / `modulepreload` / `preload` `<link>` tag and optional
///    `<script type="speculationrules">` block from `plan` individually (idempotently) before
///    `</head>`, or after `<head ...>`, `<html ...>`, or `<!doctype ...>` when `</head>` is
///    absent — never before `<!doctype html>`.
pub fn rewrite_standalone_html_with_plan(
    html: &str,
    legacy_stem: &str,
    plan: &WebBootPlan,
) -> String {
    let mut rewritten = html.to_owned();
    if plan.hydration_mode == nativeview_web_delivery::boot_plan::WebHydrationMode::Full
        && let Some(ref manifest) = plan.manifest
    {
        let entry_url = manifest.entry_url(&plan.base_path);
        rewritten = rewrite_pkg_entry_specifiers(&rewritten, legacy_stem, &entry_url);

        if let Some(wasm_url) = manifest.wasm_url(&plan.base_path) {
            rewritten = rewrite_pkg_quoted_asset(
                &rewritten,
                &format!("{legacy_stem}_bg.wasm"),
                &wasm_url,
            );
        }
    }

    let existing_links = collect_existing_link_rel_hrefs(&rewritten);
    let mut missing_tags: Vec<String> = plan
        .head_link_entries()
        .into_iter()
        .filter(|(raw_href, escaped_href, tag)| {
            if rewritten.contains(tag.as_str()) {
                return false;
            }
            let rels = extract_link_rels(tag);
            if rels.is_empty() {
                return true;
            }
            !rels.into_iter().all(|rel| {
                existing_links.contains(&(rel.clone(), raw_href.clone()))
                    || existing_links.contains(&(rel, escaped_href.clone()))
            })
        })
        .map(|(_, _, tag)| tag)
        .collect();

    let has_font_style = FONT_STYLE_RE
        .as_ref()
        .is_some_and(|re| re.is_match(&rewritten));
    if !has_font_style
        && let Some(ref manifest) = plan.manifest
        && let Some(style_tag) = manifest.font_style_tag(&plan.base_path, None)
    {
        missing_tags.push(style_tag);
    }

    if let Some(wasm_preload_tag) = plan.dual_wasm_preload_script_tag() {
        let has_wasm_preload = DUAL_WASM_PRELOAD_SCRIPT_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&rewritten));
        if !has_wasm_preload {
            missing_tags.push(wasm_preload_tag);
        }
    }

    if let Some(chunks_tag) = plan.initial_chunks_script_tag() {
        let has_chunks = INITIAL_CHUNKS_SCRIPT_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&rewritten));
        if !has_chunks {
            missing_tags.push(chunks_tag);
        }
    }

    if let Some(early_tag) = plan.early_start_script_tag() {
        let has_early = EARLY_START_SCRIPT_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&rewritten));
        if !has_early {
            missing_tags.push(early_tag);
        }
    }

    if let Some(spec_tag) = plan.speculation_script_tag() {
        let has_speculation = SPECULATION_SCRIPT_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&rewritten));
        if !has_speculation {
            missing_tags.push(spec_tag);
        }
    }

    if let Some(adaptive_tag) = plan.adaptive_boot_script_tag(None) {
        let has_adaptive = ADAPTIVE_BOOT_SCRIPT_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&rewritten));
        if !has_adaptive {
            missing_tags.push(adaptive_tag);
        }
    }

    if missing_tags.is_empty() {
        return rewritten;
    }

    let indented = missing_tags
        .iter()
        .map(|line| format!("  {line}\n"))
        .collect::<String>();

    inject_head_links(&rewritten, &indented)
}

/// Rewrites a standalone app's `index.html` for a packed release bundle using the default
/// [`WebBootPlan::from_manifest`] (entry/chunk `modulepreload`, `.wasm` `preload`, and default
/// `ModeratePrefetch` speculation rules).
pub fn rewrite_standalone_html(
    html: &str,
    legacy_stem: &str,
    manifest: &AssetManifest,
    base_prefix: &str,
) -> String {
    let plan = WebBootPlan::from_manifest(manifest, base_prefix);
    rewrite_standalone_html_with_plan(html, legacy_stem, &plan)
}

fn rewrite_pkg_quoted_asset(source: &str, filename: &str, replacement_url: &str) -> String {
    let escaped = regex::escape(filename);
    let dq_pattern = format!(r#""(?:(?:\.\./)+|\./|/)?pkg/{escaped}(?:[?#][^"]*)?""#);
    let sq_pattern = format!(r#"'(?:(?:\.\./)+|\./|/)?pkg/{escaped}(?:[?#][^']*)?'"#);

    let mut out = source.to_owned();
    if let Ok(re) = Regex::new(&dq_pattern) {
        let rep = format!("\"{replacement_url}\"");
        if re.is_match(&out) {
            out = re.replace_all(&out, NoExpand(&rep)).into_owned();
        }
    }
    if let Ok(re) = Regex::new(&sq_pattern) {
        let rep = format!("'{replacement_url}'");
        if re.is_match(&out) {
            out = re.replace_all(&out, NoExpand(&rep)).into_owned();
        }
    }
    out
}

fn extract_attr_value<'a>(re: Option<&Regex>, tag: &'a str) -> Option<&'a str> {
    let caps = re?.captures(tag)?;
    caps.get(1)
        .or_else(|| caps.get(2))
        .or_else(|| caps.get(3))
        .map(|m| m.as_str())
}

fn extract_link_rels(tag: &str) -> Vec<String> {
    extract_attr_value(LINK_REL_ATTR_RE.as_ref(), tag)
        .map(|raw| {
            raw.split_ascii_whitespace()
                .map(|rel| {
                    let mut rel = rel.to_owned();
                    rel.make_ascii_lowercase();
                    rel
                })
                .collect()
        })
        .unwrap_or_default()
}

fn collect_existing_link_rel_hrefs(html: &str) -> HashSet<(String, String)> {
    let mut pairs = HashSet::new();
    let Some(tag_re) = LINK_TAG_RE.as_ref() else {
        return pairs;
    };
    for m in tag_re.find_iter(html) {
        let tag = m.as_str();
        let Some(href) = extract_attr_value(LINK_HREF_ATTR_RE.as_ref(), tag) else {
            continue;
        };
        for rel in extract_link_rels(tag) {
            pairs.insert((rel, href.to_owned()));
        }
    }
    pairs
}

pub(crate) fn inject_head_links(html: &str, indented: &str) -> String {
    if let Some(m) = CLOSE_HEAD_RE.as_ref().and_then(|re| re.find(html)) {
        let pos = m.start();
        let mut out = String::with_capacity(html.len() + indented.len());
        out.push_str(&html[..pos]);
        out.push_str(indented);
        out.push_str(&html[pos..]);
        return out;
    }

    for re in [
        OPEN_HEAD_RE.as_ref(),
        OPEN_HTML_RE.as_ref(),
        DOCTYPE_RE.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(m) = re.find(html) {
            let mut pos = m.end();
            let needs_leading_nl = if html[pos..].starts_with("\r\n") {
                pos += 2;
                false
            } else if html[pos..].starts_with('\n') {
                pos += 1;
                false
            } else {
                true
            };
            let mut out = String::with_capacity(html.len() + indented.len() + 1);
            out.push_str(&html[..pos]);
            if needs_leading_nl {
                out.push('\n');
            }
            out.push_str(indented);
            out.push_str(&html[pos..]);
            return out;
        }
    }

    format!("{indented}{html}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_web_delivery::boot_plan::SpeculationPolicy;

    #[test]
    fn link_idempotency_checks_rel_and_href_pairs_case_insensitively() {
        let plan = WebBootPlan::new("./")
            .with_preconnect_url("https://api.example.com", None)
            .with_preconnect_url("https://cdn.example.com", None)
            .with_speculation(SpeculationPolicy::Disabled);

        // Existing dns-prefetch / canonical for api.example.com must NOT suppress preconnect;
        // existing case-insensitive / multi-token preconnect for cdn.example.com MUST suppress it.
        let html = r#"<!doctype html>
<html>
<head>
  <link rel="dns-prefetch" href="https://api.example.com">
  <link rel="canonical" href="https://api.example.com">
  <link href="https://cdn.example.com" rel="dns-prefetch PRECONNECT">
</head>
<body></body>
</html>
"#;

        let once = rewrite_standalone_html_with_plan(html, "app", &plan);
        assert!(
            once.contains(r#"<link rel="preconnect" href="https://api.example.com" crossorigin>"#),
            "preconnect for api.example.com was wrongly suppressed: {once}"
        );
        assert_eq!(
            once.matches("https://cdn.example.com").count(),
            1,
            "existing multi-token PRECONNECT for cdn.example.com should not be duplicated: {once}"
        );

        // Second pass is strictly idempotent.
        let twice = rewrite_standalone_html_with_plan(&once, "app", &plan);
        assert_eq!(twice, once);
    }

    #[test]
    fn early_start_script_is_injected_idempotently_and_omitted_when_empty() {
        let html = "<!doctype html><html><head><title>App</title></head><body></body></html>";
        let empty = WebBootPlan::new("./").with_speculation(SpeculationPolicy::Disabled);
        let untouched = rewrite_standalone_html_with_plan(html, "app", &empty);
        assert!(!untouched.contains("data-nv-early"));

        let plan = WebBootPlan::new("./")
            .with_early_rpc_query("https://api.example.com", "/rpc", "demo.v1.Items/List", "GCo")
            .with_speculation(SpeculationPolicy::Disabled);
        let once = rewrite_standalone_html_with_plan(html, "app", &plan);
        assert_eq!(once.matches("<script data-nv-early>").count(), 1);
        assert!(once.contains(r#"<link rel="preconnect" href="https://api.example.com" crossorigin>"#));
        assert!(!once.contains("speculationrules"));

        let twice = rewrite_standalone_html_with_plan(&once, "app", &plan);
        assert_eq!(twice, once);
    }

    #[test]
    fn favicon_link_is_injected_idempotently_with_mime_type() {
        let html = "<!doctype html><html><head><title>App</title></head><body></body></html>";
        let plan = WebBootPlan::new("/")
            .with_favicon("assets/favicon.svg")
            .with_speculation(SpeculationPolicy::Disabled);
        let once = rewrite_standalone_html_with_plan(html, "app", &plan);
        assert!(once.contains(r#"<link rel="icon" type="image/svg+xml" href="/assets/favicon.svg">"#));
        let twice = rewrite_standalone_html_with_plan(&once, "app", &plan);
        assert_eq!(twice, once);
    }

    #[test]
    fn emit_js_fallback_boot_module_supports_dual_and_js_only_modes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fb = JsFallbackAssets {
            shim: AssetRecord {
                path: "assets/shim.111111111111.js".to_owned(),
                hash: "111111111111".to_owned(),
                raw_bytes: 100,
                gz_bytes: None,
                br_bytes: None,
                integrity: Some("sha384-shimDigest".to_owned()),
            },
            app: AssetRecord {
                path: "assets/demo.fallback.222222222222.js".to_owned(),
                hash: "222222222222".to_owned(),
                raw_bytes: 200,
                gz_bytes: None,
                br_bytes: None,
                integrity: Some("sha384-appDigest".to_owned()),
            },
            shared: None,
            chunks: BTreeMap::new(),
        };

        let dual = emit_js_fallback_boot_module(
            dir.path(),
            "assets",
            "demo",
            Some("./demo.abcdef123456.js"),
            &fb,
            true,
            true,
        )
        .expect("emit dual boot");
        assert!(dual.path.starts_with("assets/demo.boot."));
        assert!(dual.path.ends_with(".js"));
        assert!(dual.br_bytes.is_some());
        let dual_js = std::fs::read_to_string(dir.path().join(&dual.path)).expect("read dual boot");
        assert!(dual_js.contains("typeof WebAssembly===\"object\""), "{dual_js}");
        assert!(dual_js.contains("import(\"./demo.abcdef123456.js\")"), "{dual_js}");
        assert!(dual_js.contains("l(\"./shim.111111111111.js\",\"sha384-shimDigest\")"), "{dual_js}");
        assert!(dual_js.contains("l(\"./demo.fallback.222222222222.js\",\"sha384-appDigest\")"), "{dual_js}");
        assert!(dual_js.contains("globalThis.__rt.initWbg()"), "{dual_js}");

        let js_only = emit_js_fallback_boot_module(
            dir.path(),
            "assets",
            "demo",
            None,
            &fb,
            false,
            false,
        )
        .expect("emit js-only boot");
        let js_only_src =
            std::fs::read_to_string(dir.path().join(&js_only.path)).expect("read js-only boot");
        assert!(!js_only_src.contains("typeof WebAssembly"), "{js_only_src}");
        assert!(js_only_src.contains("globalThis.__rt.initWbg()"), "{js_only_src}");
    }

    #[test]
    fn emit_js_fallback_boot_module_uses_esm_import_and_load_chunk_when_split() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut chunks = BTreeMap::new();
        chunks.insert(
            "lazy".to_owned(),
            AssetRecord {
                path: "assets/chunk_lazy.333333333333.js".to_owned(),
                hash: "333333333333".to_owned(),
                raw_bytes: 150,
                gz_bytes: None,
                br_bytes: None,
                integrity: Some("sha384-lazyDigest".to_owned()),
            },
        );
        let fb = JsFallbackAssets {
            shim: AssetRecord {
                path: "assets/shim.111111111111.js".to_owned(),
                hash: "111111111111".to_owned(),
                raw_bytes: 100,
                gz_bytes: None,
                br_bytes: None,
                integrity: Some("sha384-shimDigest".to_owned()),
            },
            app: AssetRecord {
                path: "assets/demo.fallback.222222222222.js".to_owned(),
                hash: "222222222222".to_owned(),
                raw_bytes: 200,
                gz_bytes: None,
                br_bytes: None,
                integrity: Some("sha384-appDigest".to_owned()),
            },
            shared: Some(AssetRecord {
                path: "assets/shared.444444444444.js".to_owned(),
                hash: "444444444444".to_owned(),
                raw_bytes: 80,
                gz_bytes: None,
                br_bytes: None,
                integrity: Some("sha384-sharedDigest".to_owned()),
            }),
            chunks,
        };
        let rec = emit_js_fallback_boot_module(
            dir.path(),
            "assets",
            "demo",
            Some("./demo.abcdef123456.js"),
            &fb,
            false,
            true,
        )
        .expect("emit split esm boot");
        let js = std::fs::read_to_string(dir.path().join(&rec.path)).expect("read boot");
        assert!(js.contains("await import(\"./demo.fallback.222222222222.js\")"), "{js}");
        assert!(js.contains("chunk_lazy.333333333333.js"), "{js}");
        assert!(js.contains("sha384-lazyDigest"), "{js}");
        assert!(js.contains("h.loadChunk"), "{js}");
        assert!(js.contains("globalThis.__rt.initWbg()"), "{js}");
        assert!(!js.contains("document.createElement(\"script\")"), "{js}");
    }
}
