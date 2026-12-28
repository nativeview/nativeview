//! `nativeview-web-pack` integration for standalone web PWA and MV3 extension builds
//! (`nv build -t web --release` and fast dev flattening for `nv dev --web`).

use std::fs;
use std::path::Path;

use nativeview_cli::manifest::{WebExtensionSection, WebSection};
use nativeview_web_delivery::boot_plan::{PreconnectOrigin, SpeculationPolicy, WebBootPlan};
use nativeview_web_pack::font::FontAssetSpec;
use nativeview_web_pack::hosting::{HostingAdapter, HostingConfigOptions};
use nativeview_web_pack::html::{
    rewrite_pkg_entry_specifiers, rewrite_standalone_html_with_plan,
};
use nativeview_web_pack::js_bundle::{JsBundleOptions, bundle_esm_entry};
use nativeview_web_delivery::manifest::{ASSET_MANIFEST_FILENAME, AssetManifest};
use nativeview_web_pack::bindgen::Bindings;
use nativeview_web_pack::{PackOptions, pack_web_bundle};

use crate::cargo_env::LogLineSink;

use super::{copy_file_ensuring_parent, emit_web_info};

/// Packs the generated glue pair (`bindings`) into `pwa_stage` for a release build:
/// - Flattens all `./snippets/` and minifies JS via `oxc` (zero `snippets/` shipped).
/// - Optimizes `.wasm` with WAT function size-sorting + compression-tuned `wasm-opt`.
/// - Emits independent per-file `xxh64`-hashed assets under `pwa_stage/assets/` with `.br` (q11)
///   and `.gz` (level 9) sidecars plus `pwa_stage/assets.manifest.json`.
/// - Rewrites `pwa_stage/<index_rel>` to import the hashed JS entry and preload JS + WASM.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pack_release_web_pwa(
    bindings: &Bindings,
    pwa_stage: &Path,
    lib_name: &str,
    web: &WebSection,
    font_search_roots: &[&Path],
    state_root: Option<&Path>,
    log_sink: Option<&LogLineSink>,
    rewrite_html: bool,
) -> Result<AssetManifest, String> {
    emit_web_info(
        log_sink,
        "==> Packing release web bundle (oxc flatten/minify + wasm-opt + brotli/gzip)...",
    );
    let mut input = bindings.bundle_input();
    for font in &web.fonts {
        let source_path = font_search_roots
            .iter()
            .map(|root| root.join(&font.path))
            .find(|p| p.is_file())
            .ok_or_else(|| {
                format!(
                    "declared web font '{}' not found under configured web/crate roots",
                    font.path
                )
            })?;
        input.fonts.push(FontAssetSpec {
            family: font.family.clone(),
            source_path,
            weight: font.weight.clone(),
            style: font.style.clone(),
            critical: font.critical,
            display: font.display,
            unicode_range: font.unicode_range.clone(),
        });
    }
    let mut opts = PackOptions::release(pwa_stage.to_path_buf());
    opts.wasm_opt.debug_info = web.wasm_debug.clone();
    opts.brotli_budget_bytes = web.brotli_budget_bytes;
    opts.strict_budget = web.strict_budget;
    opts.inline_font_max_bytes = web.inline_font_max_bytes;
    let preconnect_origins: Vec<PreconnectOrigin> = web
        .preconnect
        .iter()
        .filter_map(|url| PreconnectOrigin::from_url(url, None))
        .collect();
    if let Some(root) = state_root {
        opts.cache_dir = Some(root.join("nv-web-cache"));
        if web.dictionaries {
            opts.dictionary_history_dir = Some(root.join("nv-web-dict-history").join(lib_name));
            opts.dictionary_history_limit = web.dictionary_history;
        }
    } else if web.dictionaries
        && let Some(parent) = pwa_stage.parent()
    {
        opts.dictionary_history_dir = Some(parent.join(".nv-web-dict-history").join(lib_name));
        opts.dictionary_history_limit = web.dictionary_history;
    }
    if web.adapter != HostingAdapter::Static {
        opts.hosting_adapter = Some(web.adapter);
        let mut routes = vec!["/".to_owned()];
        let idx_route = format!("/{}", web.index.trim_start_matches('/'));
        if !routes.contains(&idx_route) {
            routes.push(idx_route);
        }
        opts.hosting_options = HostingConfigOptions {
            base_path: "/".to_owned(),
            assets_subdir: opts.assets_subdir.clone(),
            html_routes: routes,
            enable_dictionaries: web.dictionaries,
            preconnect_origins: preconnect_origins.clone(),
        };
    }

    let packed = pack_web_bundle(&input, &opts).map_err(|e| format!("web-pack failed: {e}"))?;

    for warning in &packed.warnings {
        emit_web_info(log_sink, &format!("==> Warning: {warning}"));
    }
    if let Some(note) = packed.hosting.as_ref().and_then(|h| h.note.as_deref()) {
        emit_web_info(log_sink, &format!("==> Info: {note}"));
    }
    for line in packed.format_size_table(web.brotli_budget_bytes).lines() {
        emit_web_info(log_sink, &format!("    {line}"));
    }

    if rewrite_html {
        let index_path = pwa_stage.join(&web.index);
        if index_path.is_file() {
            let html = fs::read_to_string(&index_path).map_err(|e| {
                format!("failed to read staged web index '{}': {e}", index_path.display())
            })?;
            let base_prefix = relative_base_prefix(&web.index);
            let mut boot_plan = WebBootPlan::from_manifest(&packed.manifest, &base_prefix);
            for origin in &preconnect_origins {
                boot_plan.add_preconnect_origin(origin.clone());
            }
            let rewritten = rewrite_standalone_html_with_plan(&html, lib_name, &boot_plan);
            if rewritten != html {
                fs::write(&index_path, rewritten).map_err(|e| {
                    format!(
                        "failed to write packed web index '{}': {e}",
                        index_path.display()
                    )
                })?;
            }
        }
    }

    Ok(packed.manifest)
}

/// Fast dev path for `nv dev --web` / debug `nv build -t web`: skips `wasm-opt`, minification,
/// and `.br`/`.gz`, while flattening `pkg/snippets/` into `pkg/<lib_name>.js` when present so
/// dev sessions stay fast with zero snippet waterfall and unchanged `./pkg/<lib_name>.js` paths.
pub(crate) fn flatten_dev_web_pkg(bindings: &Bindings) -> Result<(), String> {
    let entry_js = &bindings.entry_js;
    let snippets_dir = entry_js.with_file_name("snippets");
    if !snippets_dir.is_dir() {
        return Ok(());
    }
    let bundled = bundle_esm_entry(
        entry_js,
        &JsBundleOptions {
            minify: false,
            wasm_rewrite: None,
            ..Default::default()
        },
    )
    .map_err(|e| format!("failed to flatten dev JS snippets in '{}': {e}", entry_js.display()))?;
    fs::write(entry_js, bundled.code)
        .map_err(|e| format!("failed to write flattened '{}': {e}", entry_js.display()))?;
    fs::remove_dir_all(&snippets_dir)
        .map_err(|e| format!("failed to remove '{}': {e}", snippets_dir.display()))?;
    Ok(())
}

/// Copies packed release JS/WASM assets (without `.br`/`.gz` server sidecars) and
/// `assets.manifest.json` into an MV3 browser extension stage and rewrites `./pkg/<lib>.js`
/// references in extension HTML/JS files.
pub(crate) fn stage_release_extension_assets(
    pwa_stage: &Path,
    ext_stage: &Path,
    manifest: &AssetManifest,
    lib_name: &str,
    ext: &WebExtensionSection,
) -> Result<(), String> {
    for (_, rec) in manifest.code_records() {
        copy_file_ensuring_parent(&pwa_stage.join(&rec.path), &ext_stage.join(&rec.path))?;
    }
    if let Some(fb) = &manifest.js_fallback {
        copy_file_ensuring_parent(&pwa_stage.join(&fb.shim.path), &ext_stage.join(&fb.shim.path))?;
        copy_file_ensuring_parent(&pwa_stage.join(&fb.app.path), &ext_stage.join(&fb.app.path))?;
    }
    for rec in manifest.external_font_assets() {
        copy_file_ensuring_parent(&pwa_stage.join(&rec.path), &ext_stage.join(&rec.path))?;
    }
    let manifest_src = pwa_stage.join(ASSET_MANIFEST_FILENAME);
    if manifest_src.is_file() {
        copy_file_ensuring_parent(&manifest_src, &ext_stage.join(ASSET_MANIFEST_FILENAME))?;
    }

    let popup_path = ext_stage.join(&ext.popup);
    if popup_path.is_file() {
        let html = fs::read_to_string(&popup_path)
            .map_err(|e| format!("failed to read extension popup '{}': {e}", popup_path.display()))?;
        let base_prefix = relative_base_prefix(&ext.popup);
        let boot_plan = WebBootPlan::from_manifest(manifest, &base_prefix)
            .with_speculation(SpeculationPolicy::Disabled);
        let rewritten = rewrite_standalone_html_with_plan(&html, lib_name, &boot_plan);
        if rewritten != html {
            fs::write(&popup_path, rewritten).map_err(|e| {
                format!("failed to write extension popup '{}': {e}", popup_path.display())
            })?;
        }
    }

    for rel in std::iter::once(&ext.service_worker).chain(ext.assets.iter()) {
        let path = ext_stage.join(rel);
        if !path.is_file() || !is_text_script_or_html(&path) {
            continue;
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read extension asset '{}': {e}", path.display()))?;
        let base_prefix = relative_base_prefix(rel);
        let entry_url = manifest.entry_url(&base_prefix);
        let rewritten = rewrite_pkg_entry_specifiers(&raw, lib_name, &entry_url);
        if rewritten != raw {
            fs::write(&path, rewritten)
                .map_err(|e| format!("failed to write extension asset '{}': {e}", path.display()))?;
        }
    }

    Ok(())
}

pub(super) fn relative_base_prefix(rel_file: &str) -> String {
    let depth = Path::new(rel_file).components().count().saturating_sub(1);
    if depth == 0 {
        "./".to_owned()
    } else {
        "../".repeat(depth)
    }
}

fn is_text_script_or_html(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("js")
                || ext.eq_ignore_ascii_case("mjs")
                || ext.eq_ignore_ascii_case("html")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The glue pair `bindgen_web` writes for `stem` into `dir`.
    fn glue(dir: &Path, stem: &str) -> Bindings {
        Bindings { entry_js: dir.join(format!("{stem}.js")), wasm: dir.join(format!("{stem}_bg.wasm")) }
    }

    const MINIMAL_WASM: &[u8] = &[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];

    fn write_fake_bindgen(dir: &Path, lib_name: &str) {
        let sn = dir.join("snippets/nv-mod-1234");
        fs::create_dir_all(&sn).expect("mkdir snippets");
        fs::write(sn.join("inline0.js"), "export function helper() { return 42; }\n")
            .expect("write snippet");
        fs::write(
            dir.join(format!("{lib_name}.js")),
            format!(
                r#"import {{ helper }} from "./snippets/nv-mod-1234/inline0.js";
export default async function init(url) {{
  if (!url) url = new URL("{lib_name}_bg.wasm", import.meta.url);
  return {{ url, v: helper() }};
}}
"#
            ),
        )
        .expect("write entry js");
        fs::write(dir.join(format!("{lib_name}_bg.wasm")), MINIMAL_WASM).expect("write wasm");
    }

    #[test]
    fn release_web_pack_emits_hashed_single_js_wasm_sidecars_manifest_and_preloaded_html() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let raw_dir = tmp.path().join("raw-bindgen");
        let pwa_dir = tmp.path().join("pwa");
        let ext_dir = tmp.path().join("ext");
        fs::create_dir_all(&pwa_dir).expect("pwa");
        fs::create_dir_all(&ext_dir).expect("ext");
        write_fake_bindgen(&raw_dir, "demo_app");

        fs::write(
            pwa_dir.join("index.html"),
            r#"<!doctype html>
<html>
<head>
  <title>Demo</title>
</head>
<body>
  <script type="module">
    import init from "./pkg/demo_app.js";
    init();
  </script>
</body>
</html>
"#,
        )
        .expect("write index.html");

        let web_cfg = WebSection {
            dictionaries: true,
            ..WebSection::default()
        };
        let manifest =
            pack_release_web_pwa(&glue(&raw_dir, "demo_app"), &pwa_dir, "demo_app", &web_cfg, &[], None, None, true)
                .expect("pack release pwa");

        // Zero snippets/ and zero unhashed pkg/ in release PWA output.
        assert!(!pwa_dir.join("pkg").exists());
        assert!(!pwa_dir.join("assets/snippets").exists());
        assert!(pwa_dir.join("assets.manifest.json").is_file());

        let js_file = pwa_dir.join(&manifest.entry.path);
        let wasm_rec = manifest.wasm.as_ref().expect("wasm record");
        let wasm_file = pwa_dir.join(&wasm_rec.path);
        assert!(js_file.is_file());
        assert!(pwa_dir.join(format!("{}.br", manifest.entry.path)).is_file());
        assert!(pwa_dir.join(format!("{}.gz", manifest.entry.path)).is_file());
        assert!(wasm_file.is_file());
        assert!(pwa_dir.join(format!("{}.br", wasm_rec.path)).is_file());
        assert!(pwa_dir.join(format!("{}.gz", wasm_rec.path)).is_file());

        let js_code = fs::read_to_string(&js_file).expect("read packed js");
        assert!(!js_code.contains("./snippets/"));
        let hashed_wasm_name = Path::new(&wasm_rec.path)
            .file_name()
            .and_then(|n| n.to_str())
            .expect("wasm filename");
        assert!(js_code.contains(hashed_wasm_name), "missing rewritten wasm url in: {js_code}");

        let index_html = fs::read_to_string(pwa_dir.join("index.html")).expect("read index.html");
        let entry_url = manifest.entry_url("./");
        assert!(index_html.contains(&format!("import init from \"{entry_url}\";")));
        assert!(index_html.contains(&format!("<link rel=\"modulepreload\" href=\"{entry_url}\"")));
        assert!(index_html.contains(&format!(
            "<link rel=\"preload\" href=\"{}\" as=\"fetch\"",
            manifest.wasm_url("./").expect("wasm url")
        )));
        assert!(index_html.contains("<script type=\"speculationrules\">"));

        // MV3 extension receives raw packed JS/WASM (no .br/.gz) and rewritten popup/script URLs.
        fs::write(
            ext_dir.join("popup.html"),
            "<!doctype html><html><head></head><body><script type=\"module\" src=\"./popup.js\"></script></body></html>",
        )
        .expect("write popup.html");
        fs::write(
            ext_dir.join("popup.js"),
            "import init from \"./pkg/demo_app.js\";\ninit();\n",
        )
        .expect("write popup.js");
        fs::write(ext_dir.join("background.js"), "console.log('sw');\n").expect("write sw");

        let ext_cfg = WebExtensionSection {
            name: Some("Demo".into()),
            popup: "popup.html".into(),
            service_worker: "background.js".into(),
            assets: vec!["popup.js".into()],
        };
        stage_release_extension_assets(&pwa_dir, &ext_dir, &manifest, "demo_app", &ext_cfg)
            .expect("stage release ext");

        assert!(ext_dir.join(&manifest.entry.path).is_file());
        assert!(ext_dir.join(&wasm_rec.path).is_file());
        assert!(!ext_dir.join(format!("{}.br", manifest.entry.path)).exists());
        let popup_js = fs::read_to_string(ext_dir.join("popup.js")).expect("read popup.js");
        assert!(popup_js.contains(&entry_url), "popup.js not rewritten: {popup_js}");
        let popup_html = fs::read_to_string(ext_dir.join("popup.html")).expect("read popup.html");
        assert!(popup_html.contains("rel=\"modulepreload\""));
        assert!(
            !popup_html.contains("speculationrules"),
            "MV3 extension popup must not receive inline speculationrules script: {popup_html}"
        );
    }

    #[test]
    fn dev_web_pkg_flattens_snippets_fast_without_compression_or_hashing() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let pkg_dir = tmp.path().join("pkg");
        write_fake_bindgen(&pkg_dir, "dev_app");

        flatten_dev_web_pkg(&glue(&pkg_dir, "dev_app")).expect("flatten dev pkg");
        assert!(!pkg_dir.join("snippets").exists());
        let js = fs::read_to_string(pkg_dir.join("dev_app.js")).expect("read dev js");
        assert!(!js.contains("./snippets/"));
        assert!(js.contains("dev_app_bg.wasm"));
        assert!(!pkg_dir.join("dev_app.js.br").exists());
        assert!(!pkg_dir.join("dev_app.js.gz").exists());
    }

    #[test]
    fn dictionary_history_is_namespaced_per_app_lib_name() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let state_root = tmp.path().join("state");
        let raw_a = tmp.path().join("raw-a");
        let raw_b = tmp.path().join("raw-b");
        let pwa_a = tmp.path().join("pwa-a");
        let pwa_b = tmp.path().join("pwa-b");
        fs::create_dir_all(&pwa_a).expect("pwa_a");
        fs::create_dir_all(&pwa_b).expect("pwa_b");
        write_fake_bindgen(&raw_a, "app_alpha");
        write_fake_bindgen(&raw_b, "app_beta");
        // Valid distinct wasm (1-page exported memory) so cross-contamination would emit a `.dcb`.
        fs::write(
            raw_b.join("app_beta_bg.wasm"),
            [
                0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // wasm header
                0x05, 0x03, 0x01, 0x00, 0x01, // memory section: 1 memory, min 1 page
                0x07, 0x05, 0x01, 0x01, b'm', 0x02, 0x00, // export section: export "m" (memory 0)
            ],
        )
        .expect("write beta wasm");

        let web_cfg = WebSection {
            dictionaries: true,
            ..WebSection::default()
        };
        let m_a = pack_release_web_pwa(
            &glue(&raw_a, "app_alpha"),
            &pwa_a,
            "app_alpha",
            &web_cfg,
            &[],
            Some(&state_root),
            None,
            true,
        )
        .expect("pack alpha");
        let m_b = pack_release_web_pwa(
            &glue(&raw_b, "app_beta"),
            &pwa_b,
            "app_beta",
            &web_cfg,
            &[],
            Some(&state_root),
            None,
            true,
        )
        .expect("pack beta");

        assert!(m_a.dictionaries.is_empty());
        assert!(
            m_b.dictionaries.is_empty(),
            "app_beta must not generate deltas against app_alpha's history"
        );
        assert!(state_root.join("nv-web-dict-history/app_alpha").is_dir());
        assert!(state_root.join("nv-web-dict-history/app_beta").is_dir());
    }

    #[test]
    fn release_web_pack_wires_declared_web_fonts_into_manifest_html_and_headers() {
        use nativeview_cli::manifest::WebFontSpec;
        use nativeview_web_delivery::font::DEFAULT_INLINE_FONT_MAX_BYTES;

        let tmp = tempfile::tempdir().expect("tempdir");
        let raw_dir = tmp.path().join("raw-bindgen");
        let web_src = tmp.path().join("web");
        let pwa_dir = tmp.path().join("pwa");
        fs::create_dir_all(web_src.join("fonts")).expect("fonts dir");
        fs::create_dir_all(&pwa_dir).expect("pwa dir");
        write_fake_bindgen(&raw_dir, "font_app");

        fs::write(web_src.join("fonts/geist.woff2"), b"wOF2-small").expect("small font");
        let mut large_font = b"wOF2".to_vec();
        large_font.resize(DEFAULT_INLINE_FONT_MAX_BYTES + 64, 0x55);
        fs::write(web_src.join("fonts/display.woff2"), &large_font).expect("large font");

        fs::write(
            pwa_dir.join("index.html"),
            "<!doctype html><html><head><title>Fonts</title></head><body><script type=\"module\" src=\"./pkg/font_app.js\"></script></body></html>",
        )
        .expect("index.html");

        let web_cfg = WebSection {
            adapter: HostingAdapter::Cloudflare,
            fonts: vec![
                WebFontSpec {
                    family: "Geist".to_owned(),
                    path: "fonts/geist.woff2".to_owned(),
                    weight: "100 900".to_owned(),
                    style: "normal".to_owned(),
                    critical: true,
                    display: None,
                    unicode_range: None,
                },
                WebFontSpec {
                    family: "Display".to_owned(),
                    path: "fonts/display.woff2".to_owned(),
                    weight: "700".to_owned(),
                    style: "normal".to_owned(),
                    critical: true,
                    display: None,
                    unicode_range: None,
                },
            ],
            ..WebSection::default()
        };

        let manifest = pack_release_web_pwa(
            &glue(&raw_dir, "font_app"),
            &pwa_dir,
            "font_app",
            &web_cfg,
            &[web_src.as_path()],
            None,
            None,
            true,
        )
        .expect("pack release pwa with fonts");

        assert_eq!(manifest.fonts.len(), 2);
        assert!(manifest.fonts[0].is_inlined());
        let ext_display = manifest.fonts[1].external_asset().expect("external display");
        assert!(pwa_dir.join(&ext_display.path).is_file());

        let html = fs::read_to_string(pwa_dir.join("index.html")).expect("read index.html");
        // Packed HTML must stay subpath-portable (no hardcoded `<base href="/">` breaking `/preview/`).
        assert!(!html.contains("<base "), "packed HTML should keep portable relative base: {html}");
        assert!(html.contains("<style data-nv-fonts>"), "{html}");
        assert!(html.contains("data:font/woff2;base64,"), "{html}");
        assert!(
            html.contains(&format!(
                "<link rel=\"preload\" href=\"./{}\" as=\"font\" type=\"font/woff2\" crossorigin fetchpriority=\"high\">",
                ext_display.path
            )),
            "{html}"
        );

        let headers = fs::read_to_string(pwa_dir.join("_headers")).expect("read _headers");
        assert!(headers.contains("rel=preload; as=font; type=font/woff2; crossorigin; fetchpriority=high"));
    }
}
