//! `nativeview-docs-site build` — emits static Semantic HTML5 + Option 5 CSS pages for every route,
//! binary `search.nv-idx`, `sitemap.xml`, `.nojekyll`, `404.html`, and optional `wasm32`
//! progressive hydration bundle.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(feature = "island-frame0")]
use nativeview_abi::{EventBatchBuf, FrameId, ROOT_NODE_ID, SurfaceId, TimestampUs};
#[cfg(feature = "island-frame0")]
use nativeview_backend_web::{ReplayScope, pre_hydration_replay_script_tag};
use nativeview_backend_web::{SsrDocumentOptions, WebBackend};
use nativeview_docs::{DemoManifest, DocsViewport};
#[cfg(feature = "island-frame0")]
use nativeview_engine::{NvApp, StoreBackend, Viewport};
use nativeview_island_web::IslandFrame0;
use nativeview_mdx::{API_INDEX_FILE_NAME, ApiIndex, CompiledSite, SEARCH_INDEX_FILE_NAME};
use nativeview_web_pack::manifest::resolve_asset_url;

use crate::api_pages::{
    ApiPageInputs, ApiPagesStamp, collect_api_ssr_routes, emit_api_routes_parallel,
    load_optional_api_index, remove_api_pages,
};
use crate::check::validate_content_dir;
use crate::demos::stage_demos;
use crate::document::{
    build_minimal_favicon_ico, build_sitemap_xml, canonical_url_for, docs_head_chrome,
    hydration_bootstrap_script, island_example_body_scripts, island_head_preloads,
    render_404_page,
};
use crate::examples::{ExamplesStageSummary, stage_example_apps};
use crate::machine_readable::{
    DocsCorpus, bento_og_url, emit_machine_readable, markdown_alternate_link,
};
use crate::readme_svgs::emit_readme_svgs;
use crate::wasm_bundle::{build_wasm_hydration_bundle, wasm_manifest_stamp};

/// Build configuration for `nativeview-docs-site build`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuildOptions {
    pub content: PathBuf,
    pub out: PathBuf,
    pub base_path: String,
    pub site_url: String,
    pub skip_wasm: bool,
    pub web_shell_dist: Option<PathBuf>,
    pub with_examples: bool,
    pub target_dir: Option<PathBuf>,
    pub api_index: Option<PathBuf>,
    pub demos_dir: Option<PathBuf>,
}

/// Metrics returned after a successful static + optional WASM build.
#[derive(Debug, Clone)]
pub(crate) struct BuildSummary {
    pub pages_emitted: usize,
    pub total_html_bytes: usize,
    pub total_css_bytes: usize,
    pub search_index_bytes: usize,
    pub wasm_raw_bytes: Option<u64>,
    pub wasm_gzip_bytes: Option<u64>,
    pub wasm_brotli_bytes: Option<u64>,
    pub js_brotli_bytes: Option<u64>,
    pub examples: ExamplesStageSummary,
}

/// Execute the full static documentation site build pipeline.
pub(crate) fn run_build(opts: &BuildOptions) -> Result<BuildSummary, String> {
    let build_started = Instant::now();
    let report = validate_content_dir(&opts.content)?;
    if !report.diagnostics.is_empty() {
        for diag in &report.diagnostics {
            eprintln!("  [error] {diag}");
        }
        return Err(format!(
            "docs build aborted: {} validation error(s)",
            report.diagnostics.len()
        ));
    }

    let base_path = nativeview_docs::normalize_base_path(&opts.base_path);
    // Absolute URLs (canonical, sitemap, OpenGraph, Markdown twins) = origin + base path.
    let site_root = format!(
        "{}{base_path}",
        opts.site_url.trim().trim_end_matches('/')
    );
    let repo_root = find_workspace_root();
    let target_dir = resolve_target_dir(&repo_root, opts.target_dir.as_deref());

    fs::create_dir_all(&opts.out)
        .map_err(|e| format!("failed to create output dir {}: {e}", opts.out.display()))?;

    // 0. Stage lazy-loaded content-hashed WASM island bundles FIRST so SSR pages and the browser
    // hydration bootstrap share the exact hashed module URLs.
    let examples = stage_example_apps(
        &repo_root,
        &target_dir,
        &opts.out,
        opts.web_shell_dist.as_deref(),
        opts.with_examples,
        opts.skip_wasm,
    )?;
    nativeview_docs_site::set_island_module_srcs(examples.island_srcs.clone());
    let encoded_island_srcs = nativeview_docs_site::encode_island_srcs(&examples.island_srcs);

    // 0b. Stage optional per-platform demo captures (`--demos-dir`) and emit `manifest.json`
    // before SSR so pages and `window.__NV_DEMOS_MANIFEST__` stay in lockstep.
    let (demo_manifest, demo_files_copied) = stage_demos(opts.demos_dir.as_deref(), &opts.out)?;
    if demo_files_copied > 0 {
        println!(
            "  Demos: {} file(s) across {} demo(s) -> assets/docs/demos/",
            demo_files_copied,
            demo_manifest.len()
        );
    }
    let demos_manifest_json = demo_manifest.to_json();
    let demo_manifest_arc = (!demo_manifest.is_empty()).then(|| Arc::new(demo_manifest));
    let demo_manifest_ref = demo_manifest_arc.as_ref();

    let wasm_manifest = if opts.skip_wasm {
        None
    } else {
        let t_wasm = Instant::now();
        let manifest = build_wasm_hydration_bundle(&repo_root, &target_dir, &opts.out)?;
        println!("  Phase [wasm bundle]: {:.1}s", t_wasm.elapsed().as_secs_f64());
        Some(manifest)
    };
    let wasm_raw_bytes = wasm_manifest.as_ref().and_then(|m| m.wasm.as_ref()).map(|w| w.raw_bytes);
    let wasm_gzip_bytes = wasm_manifest.as_ref().and_then(|m| m.wasm.as_ref()).and_then(|w| w.gz_bytes);
    let wasm_brotli_bytes = wasm_manifest.as_ref().and_then(|m| m.wasm.as_ref()).and_then(|w| w.br_bytes);
    let js_brotli_bytes = wasm_manifest.as_ref().and_then(|m| m.entry.br_bytes);
    let wasm_stamp = wasm_manifest.as_ref().map(wasm_manifest_stamp);

    let site = Arc::new(report.site);
    let site_cfg = nativeview_docs_site::nv_docs_site_config(&base_path);
    let has_wasm = wasm_manifest.is_some();
    let island_frame0 = build_island_frame0(has_wasm || !examples.island_srcs.is_empty());

    // 1. Emit binary full-text search index + optional cached API reference index (`api.nv-api`).
    let search_bytes = site
        .search_index
        .encode()
        .map_err(|e| format!("failed to encode {SEARCH_INDEX_FILE_NAME}: {e}"))?;
    fs::write(opts.out.join(SEARCH_INDEX_FILE_NAME), &search_bytes)
        .map_err(|e| format!("failed to write {SEARCH_INDEX_FILE_NAME}: {e}"))?;

    let api_index = load_optional_api_index(&target_dir, opts.api_index.as_deref())?;
    let api_ref = api_index.as_ref().map(|(idx, _)| idx);
    let api_routes = collect_api_ssr_routes(api_ref.map(Arc::as_ref), &site_cfg);
    let api_stamp = ApiPagesStamp::new(&target_dir, &opts.out);
    let api_inputs = api_index.as_ref().map(|(_, raw)| ApiPageInputs {
        api_bytes: raw,
        base_path: &base_path,
        site_url: &opts.site_url,
        island_srcs: &encoded_island_srcs,
        demos_manifest: &demos_manifest_json,
        wasm_assets: wasm_stamp.as_deref(),
        nav: &site.nav,
    });
    let api_cached = api_inputs
        .as_ref()
        .is_some_and(|inputs| api_stamp.is_current(&opts.out, inputs, &api_routes));
    if !api_cached {
        // Re-emitted from scratch: pages of crates and items no longer indexed must not linger.
        api_stamp.invalidate();
        remove_api_pages(&opts.out, &api_routes[0].0)?;
        let index_file = opts.out.join(API_INDEX_FILE_NAME);
        match &api_index {
            Some((_, raw_bytes)) => fs::write(&index_file, raw_bytes)
                .map_err(|e| format!("failed to write {API_INDEX_FILE_NAME}: {e}"))?,
            None => match fs::remove_file(&index_file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("failed to remove {}: {e}", index_file.display()));
                }
                _ => {}
            },
        }
    }
    if let Some((ref idx, ref raw_bytes)) = api_index {
        println!(
            "  API: {API_INDEX_FILE_NAME} ({} crates, {} items, {:.1} KiB{})",
            idx.crates.len(),
            idx.items.len(),
            raw_bytes.len() as f64 / 1024.0,
            if api_cached { ", cached" } else { "" }
        );
    }

    // 2. Emit .nojekyll for GitHub Pages.
    fs::write(opts.out.join(".nojekyll"), b"")
        .map_err(|e| format!("failed to write .nojekyll: {e}"))?;

    // 3. Emit sitemap.xml (Landing, Examples Gallery, Live WASM Examples, /docs/**, and /docs/api/**).
    let sitemap = build_sitemap_xml(&site, &api_routes, &site_cfg, &site_root);
    fs::write(opts.out.join("sitemap.xml"), &sitemap)
        .map_err(|e| format!("failed to write sitemap.xml: {e}"))?;

    // 4. Emit static semantic HTML5 + Option 5 CSS pages.
    let mut total_html_bytes = 0usize;
    let mut total_css_bytes = 0usize;
    let mut pages_emitted = 0usize;
    let base_head = docs_head_chrome();
    let build_head = |with_api: bool| match &wasm_manifest {
        Some(m) => format!("{base_head}\n{}", crate::document::docs_head_preloads(&base_path, m, with_api)),
        None => base_head.clone(),
    };
    let build_scripts = |with_api: bool| {
        wasm_manifest.as_ref().map(|m| {
            hydration_bootstrap_script(&base_path, m, &encoded_island_srcs, &demos_manifest_json, with_api)
        })
    };
    let (custom_head_chrome, docs_head_chrome_str) = (build_head(false), build_head(api_ref.is_some()));
    let (custom_body_scripts, docs_body_scripts) = (build_scripts(false), build_scripts(api_ref.is_some()));

    let t_docs = Instant::now();
    let custom_backend = nativeview_docs_site::ssr::new_docs_web_backend(Some(island_frame0));
    for meta in nativeview_docs_site::CUSTOM_ROUTES {
        let (page_head_chrome, page_body_scripts, enable_parent_replay) =
            if let Some(slug) = island_slug_for_route(meta.route) {
                let js_rel = examples
                    .island_srcs
                    .get(slug)
                    .map(String::as_str)
                    .unwrap_or("");
                let wasm_rel = examples.island_wasms.get(slug).map(String::as_str);
                let head = if js_rel.is_empty() {
                    base_head.clone()
                } else {
                    format!("{base_head}\n{}", island_head_preloads(&base_path, js_rel, wasm_rel))
                };
                let body = (!opts.skip_wasm || !js_rel.is_empty())
                    .then(|| island_example_body_scripts(&base_path));
                (head, body, false)
            } else {
                (
                    custom_head_chrome.clone(),
                    custom_body_scripts.clone(),
                    custom_body_scripts.is_some(),
                )
            };
        let (html_len, css_len) = emit_ssr_page(
            &custom_backend,
            &site,
            None,
            demo_manifest_ref,
            &opts.out,
            meta.route,
            &base_path,
            &site_root,
            meta.title,
            Some(meta.description),
            &page_head_chrome,
            page_body_scripts.as_deref(),
            enable_parent_replay,
        )?;
        total_html_bytes += html_len;
        total_css_bytes += css_len;
        pages_emitted += 1;
    }

    let docs_backend = nativeview_docs_site::ssr::new_docs_web_backend(None);
    for page in &site.pages {
        let public_route = site_cfg.docs_route_for_content(&page.route);
        let page_title = format!("{} — Native View Engine", page.title);
        let desc = (!page.description.is_empty()).then_some(page.description.as_str());
        let page_head = format!(
            "{docs_head_chrome_str}{}",
            markdown_alternate_link(&site_root, public_route.as_str(), &page.title)
        );
        let (html_len, css_len) = emit_ssr_page(
            &docs_backend,
            &site,
            api_ref,
            demo_manifest_ref,
            &opts.out,
            public_route.as_str(),
            &base_path,
            &site_root,
            &page_title,
            desc,
            &page_head,
            docs_body_scripts.as_deref(),
            docs_body_scripts.is_some(),
        )?;
        total_html_bytes += html_len;
        total_css_bytes += css_len;
        pages_emitted += 1;
    }
    println!(
        "  Phase [custom+docs SSR]: {} pages ({:.1}s)",
        pages_emitted,
        t_docs.elapsed().as_secs_f64()
    );

    if !api_cached {
        let t_api = Instant::now();
        let (api_count, api_html, api_css) = emit_api_routes_parallel(
            &api_routes,
            || nativeview_docs_site::ssr::new_docs_web_backend(None),
            |worker_backend, public_route, title, desc| {
                emit_ssr_page(
                    worker_backend,
                    &site,
                    api_ref,
                    demo_manifest_ref,
                    &opts.out,
                    public_route,
                    &base_path,
                    &site_root,
                    title,
                    desc,
                    &docs_head_chrome_str,
                    docs_body_scripts.as_deref(),
                    docs_body_scripts.is_some(),
                )
            },
        )?;
        if let Some(inputs) = &api_inputs {
            api_stamp.record(inputs)?;
        }
        total_html_bytes += api_html;
        total_css_bytes += api_css;
        pages_emitted += api_count;
        println!(
            "  Phase [API SSR]: {} pages ({:.1}s)",
            api_count,
            t_api.elapsed().as_secs_f64()
        );
    }

    // 5. Emit Markdown twins of every docs page, `llms.txt`, `llms-full.txt`, and JSON catalogs.
    let t_md = Instant::now();
    let corpus = DocsCorpus::new(&site, &site_cfg, &site_root, api_ref.map(Arc::as_ref));
    let machine = emit_machine_readable(&opts.out, &corpus)?;
    println!(
        "  Phase [machine-readable]: {} .md pages, {} modules, llms-full.txt {:.1} KiB ({:.1}s)",
        machine.markdown_pages,
        machine.modules,
        machine.llms_full_bytes as f64 / 1024.0,
        t_md.elapsed().as_secs_f64()
    );

    // 6. Emit 404.html fallback (hydrates client-side for GitHub Pages SPA routes).
    let not_found_html = render_404_page(
        &docs_backend,
        &site,
        demo_manifest_ref,
        &base_path,
        &site_root,
        &custom_head_chrome,
        custom_body_scripts.as_deref(),
    )?;
    fs::write(opts.out.join("404.html"), &not_found_html)
        .map_err(|e| format!("failed to write 404.html: {e}"))?;

    // 6b. Emit a valid root /favicon.ico so unconditional browser requests never 404.
    fs::write(opts.out.join("favicon.ico"), build_minimal_favicon_ico())
        .map_err(|e| format!("failed to write favicon.ico: {e}"))?;

    // 7. Stage full history JSONL files into `<out>/data/` for lazy full-history access.
    stage_history_data(&repo_root, &opts.out)?;

    // 8. Emit Option 1A Dark/Light GitHub Pages README SVGs into `<out>/assets/` and branded
    // documentation visuals into `<out>/assets/docs/`.
    let t_svgs = Instant::now();
    let svgs = emit_readme_svgs(&opts.out)?;
    for (name, bytes) in &svgs {
        println!("  SVG: assets/{name} ({:.1} KiB)", *bytes as f64 / 1024.0);
    }
    let doc_svgs = crate::crate_svgs::emit_docs_svgs(&opts.out)?;
    for (name, bytes) in &doc_svgs {
        println!("  SVG: assets/{name} ({:.1} KiB)", *bytes as f64 / 1024.0);
    }
    println!(
        "  Phase [SVGs]: {} files ({:.1}s)",
        svgs.len() + doc_svgs.len(),
        t_svgs.elapsed().as_secs_f64()
    );
    let t_bento = Instant::now();
    let bento_pngs = crate::bento_export::emit_bento_pngs(&opts.out, None)?;
    for (name, bytes) in &bento_pngs {
        println!("  PNG: assets/{name} ({:.1} KiB)", *bytes as f64 / 1024.0);
    }
    println!(
        "  Phase [bento PNGs]: {} files ({:.1}s)",
        bento_pngs.len(),
        t_bento.elapsed().as_secs_f64()
    );

    let summary = BuildSummary {
        pages_emitted,
        total_html_bytes,
        total_css_bytes,
        search_index_bytes: search_bytes.len(),
        wasm_raw_bytes,
        wasm_gzip_bytes,
        wasm_brotli_bytes,
        js_brotli_bytes,
        examples,
    };

    print_build_summary(&opts.out, &summary, build_started.elapsed());
    Ok(summary)
}

#[cfg(feature = "island-frame0")]
fn build_island_frame0(enable_replay: bool) -> IslandFrame0 {
    Arc::new(move |app: &str, instance: &str| {
        let vp = Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 1.0,
        };
        let mut backend = WebBackend::new().with_id_scope(instance);
        let ssr = match app {
            "studio" => {
                let services = Arc::new(nativeview_studio_workspace_app::StudioHostServices::new());
                let mut module = nativeview_studio_workspace_app::StudioWorkspaceModule::with_services(
                    SurfaceId::ROOT,
                    services,
                );
                let mut layout_ev = EventBatchBuf::with_capacity(1, 0);
                layout_ev.push_layout(nativeview_abi::LayoutEventInput { surface: SurfaceId::ROOT, node: ROOT_NODE_ID, timestamp: TimestampUs::ZERO, x: 0.0, y: 0.0, width: vp.width, height: vp.height });
                let _ = module.dispatch_events(layout_ev.as_validated());
                nativeview_studio_workspace_app::register_web_systems(backend.table_registry_mut());
                backend.set_viewport(SurfaceId::ROOT, vp);
                module.commit_to_timed(FrameId(1), &mut backend).ok()?;
                backend.render_ssr(module.surface().store())
            }
            "kitchen-sink" => {
                let mut module =
                    nativeview_example_kitchen_sink_app::KitchenSinkModule::create(SurfaceId::ROOT);
                nativeview_example_kitchen_sink_app::register_web_systems(backend.table_registry_mut());
                backend.set_viewport(SurfaceId::ROOT, vp);
                module.commit_to_timed(FrameId(1), &mut backend).ok()?;
                backend.render_ssr(module.surface().store())
            }
            _ => return None,
        };
        let mut out = String::with_capacity(ssr.style_css.len() + ssr.html.len() + 512);
        out.push_str(&ssr.style_tag(None));
        out.push_str(&ssr.html);
        if enable_replay {
            out.push_str(&pre_hydration_replay_script_tag(
                instance,
                ReplayScope::Island,
            ));
        }
        Some(out)
    })
}

#[cfg(not(feature = "island-frame0"))]
fn build_island_frame0(_enable_replay: bool) -> IslandFrame0 {
    Arc::new(|_app: &str, _instance: &str| None)
}

fn island_slug_for_route(route: &str) -> Option<&'static str> {
    match route.trim_end_matches('/') {
        "/examples/studio" => Some("studio"),
        "/examples/kitchen-sink" => Some("kitchen-sink"),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_ssr_page(
    backend: &WebBackend,
    site: &Arc<CompiledSite>,
    api_index: Option<&Arc<ApiIndex>>,
    demo_manifest: Option<&Arc<DemoManifest>>,
    out_dir: &Path,
    public_route: &str,
    base_path: &str,
    site_root: &str,
    title: &str,
    description: Option<&str>,
    head_chrome: &str,
    body_scripts: Option<&str>,
    enable_parent_replay: bool,
) -> Result<(usize, usize), String> {
    let (ssr_out, head) = nativeview_docs_site::ssr::render_docs_ssr_with_backend(
        backend,
        site,
        api_index,
        demo_manifest,
        public_route,
        base_path,
        DocsViewport::desktop_default(),
    )?;
    let css_bytes = ssr_out.base_css.len() + ssr_out.style_css.len() + head.len();

    let canonical = canonical_url_for(site_root, public_route);
    let og_image = nativeview_docs_site::bento::og_bento_for_route(public_route)
        .map(|spec| bento_og_url(site_root, spec.id));
    let favicon = resolve_asset_url(base_path, "assets/docs/favicon.svg");
    let doc_html = WebBackend::format_ssr_document(
        &ssr_out,
        &SsrDocumentOptions {
            title: title.to_string(),
            description: description.map(str::to_string),
            canonical_url: Some(canonical),
            og_image,
            favicon: Some(favicon),
            lang: Some("en".to_string()),
            stylesheet_links: Vec::new(),
            head_extra: Some(format!("{head}{head_chrome}")),
            body_scripts: body_scripts.map(str::to_string),
            enable_event_replay: enable_parent_replay,
            style_nonce: None,
            ..Default::default()
        },
    );

    let out_file = route_output_path(out_dir, public_route);
    if let Some(parent) = out_file.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    fs::write(&out_file, &doc_html)
        .map_err(|e| format!("failed to write {}: {e}", out_file.display()))?;
    Ok((doc_html.len(), css_bytes))
}

fn print_build_summary(out: &Path, s: &BuildSummary, elapsed: Duration) {
    println!(
        "✓ docs build complete in {:.1}s -> {} ({} pages | examples: studio={}, kitchen-sink={})",
        elapsed.as_secs_f64(),
        out.display(),
        s.pages_emitted,
        s.examples.studio_mode,
        s.examples.kitchen_sink_mode,
    );
    println!(
        "  HTML: {:.1} KiB | CSS (inlined across pages): {:.1} KiB | {SEARCH_INDEX_FILE_NAME}: {:.1} KiB",
        s.total_html_bytes as f64 / 1024.0,
        s.total_css_bytes as f64 / 1024.0,
        s.search_index_bytes as f64 / 1024.0
    );
    if let Some(raw) = s.wasm_raw_bytes {
        let gz = s
            .wasm_gzip_bytes
            .map(|b| format!(", {:.1} KiB gzip", b as f64 / 1024.0))
            .unwrap_or_default();
        let br = s
            .wasm_brotli_bytes
            .map(|b| format!(", {:.1} KiB brotli", b as f64 / 1024.0))
            .unwrap_or_default();
        let js = s
            .js_brotli_bytes
            .map(|b| format!(" | JS: {:.1} KiB brotli", b as f64 / 1024.0))
            .unwrap_or_default();
        println!(
            "  WASM: {} bytes ({:.1} KiB raw{gz}{br}){js}",
            raw,
            raw as f64 / 1024.0,
        );
    }
}

fn route_output_path(out_dir: &Path, route: &str) -> PathBuf {
    let trimmed = route.trim().trim_matches('/');
    if trimmed.is_empty() {
        out_dir.join("index.html")
    } else {
        out_dir.join(trimmed).join("index.html")
    }
}

fn stage_history_data(repo_root: &Path, out_dir: &Path) -> Result<(), String> {
    let data_dir = out_dir.join("data");
    fs::create_dir_all(&data_dir)
        .map_err(|e| format!("failed to create {}: {e}", data_dir.display()))?;
    for (src_rel, dst_name) in [
        ("docs/progress-history.jsonl", "progress-history.jsonl"),
        ("benchmarks/history.jsonl", "bench-history.jsonl"),
    ] {
        let src = repo_root.join(src_rel);
        if src.is_file() {
            let dst = data_dir.join(dst_name);
            fs::copy(&src, &dst).map_err(|e| {
                format!("failed to copy {} -> {}: {e}", src.display(), dst.display())
            })?;
        }
    }
    Ok(())
}

fn find_workspace_root() -> PathBuf {
    if let Ok(mut cur) = env::current_dir() {
        loop {
            let candidate = cur.join("Cargo.toml");
            if candidate.is_file()
                && fs::read_to_string(&candidate)
                    .map(|s| s.contains("[workspace]"))
                    .unwrap_or(false)
            {
                return cur;
            }
            if !cur.pop() {
                break;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn resolve_target_dir_with_env(
    repo_root: &Path,
    cwd: &Path,
    explicit: Option<&Path>,
    env_target_dir: Option<&OsStr>,
) -> PathBuf {
    if let Some(dir) = explicit {
        return if dir.is_absolute() {
            dir.to_path_buf()
        } else {
            cwd.join(dir)
        };
    }
    if let Some(raw) = env_target_dir {
        if let Some(trimmed) = raw.to_str().map(str::trim) {
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                return if p.is_absolute() { p } else { cwd.join(p) };
            }
        } else if !raw.is_empty() {
            let p = PathBuf::from(raw);
            return if p.is_absolute() { p } else { cwd.join(p) };
        }
    }
    repo_root.join("target")
}

fn resolve_target_dir(repo_root: &Path, explicit: Option<&Path>) -> PathBuf {
    let cwd = env::current_dir().unwrap_or_else(|_| repo_root.to_path_buf());
    let env_target = env::var_os("CARGO_TARGET_DIR");
    resolve_target_dir_with_env(repo_root, &cwd, explicit, env_target.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_target_dir_resolves_relative_cargo_target_dir_against_cwd() {
        let root = Path::new("/repo");
        let cwd = Path::new("/work/sub");
        assert_eq!(
            resolve_target_dir_with_env(root, cwd, None, None),
            PathBuf::from("/repo/target")
        );
        assert_eq!(
            resolve_target_dir_with_env(root, cwd, None, Some(OsStr::new("rel-target"))),
            PathBuf::from("/work/sub/rel-target")
        );
        assert_eq!(
            resolve_target_dir_with_env(root, cwd, Some(Path::new("cli-target")), Some(OsStr::new("/ignored"))),
            PathBuf::from("/work/sub/cli-target")
        );
    }
}
