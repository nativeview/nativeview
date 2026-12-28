//! `nativeview-docs-site build` — emits static Semantic HTML5 + Option 5 CSS pages for every route,
//! binary `search.nv-idx`, `sitemap.xml`, `.nojekyll`, `404.html`, and optional `wasm32`
//! progressive hydration bundle.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nativeview_backend_web::{
    ExternalSsrStylesheet, NV_BASE_RESET_CSS, NV_VIEW_TRANSITION_CSS, SsrDocumentOptions,
    SsrHydrationMode, WebBackend,
};
use nativeview_web_pack::cache::CacheStats;
use nativeview_web_pack::css::StaticCssCollector;
use nativeview_docs::DocsViewport;
use nativeview_mdx::{API_MANIFEST_FILE_NAME, SEARCH_INDEX_FILE_NAME};
use nativeview_web_delivery::manifest::resolve_asset_url;

use crate::api_pages::{
    ApiPageInputs, ApiPagesStamp, CrateShardCache, collect_api_ssr_routes,
    emit_api_routes_parallel, load_optional_api_index, remove_api_pages,
};
use crate::check::validate_content_dir_with_api;
use crate::document::{
    RoutePreloads, build_minimal_favicon_ico, build_sitemap_xml, canonical_url_for,
    docs_chrome_css, docs_head_chrome, hydration_bootstrap_script, island_example_body_scripts,
    island_head_preloads, render_404_page,
};
use crate::examples::{
    ExamplesStageSummary, build_island_frame0, island_slug_for_route, stage_example_apps,
};
use crate::islands::{docs_prose_islands_body_scripts, page_has_interactive_playground};
use crate::machine_readable::{
    DocsCorpus, bento_og_url, emit_machine_readable, markdown_alternate_link,
};
use crate::readme_svgs::emit_readme_svgs;
use crate::ssg_assets::{
    attach_stored_code_refs, emit_ssg_pages_and_datasets, resolve_target_dir, stage_demo_media,
    stage_history_data, stage_web_fonts,
};
use crate::wasm_bundle::{DocsWebEngine, build_wasm_hydration_bundle, wasm_manifest_stamp};

/// Build configuration for `nativeview-docs-site build`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuildOptions {
    pub content: PathBuf,
    pub out: PathBuf,
    pub base_path: String,
    pub site_url: String,
    pub skip_wasm: bool,
    /// Fail when `wasm-opt` is missing instead of publishing a larger bundle.
    pub strict_tools: bool,
    /// The module `cargo docs-wasm` built, instead of compiling it here.
    pub wasm: Option<PathBuf>,
    pub web_engine: DocsWebEngine,
    pub web_shell_dist: Option<PathBuf>,
    pub with_examples: bool,
    pub target_dir: Option<PathBuf>,
    pub api_index: Option<PathBuf>,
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
    let repo_root = env::current_dir()
        .ok()
        .and_then(|cwd| nativeview_cargo::find_workspace_root(&cwd))
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(".."));
    let target_dir = resolve_target_dir(&repo_root, opts.target_dir.as_deref());
    let api_index = load_optional_api_index(&target_dir, opts.api_index.as_deref())?;

    let report = validate_content_dir_with_api(
        &opts.content,
        api_index.as_ref().map(|(idx, _)| idx.as_ref()),
    )?;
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

    let wasm_manifest = if opts.skip_wasm {
        None
    } else {
        let t_wasm = Instant::now();
        let manifest =
            build_wasm_hydration_bundle(&repo_root, &target_dir, opts)?;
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

    // 1. Emit binary full-text search index, SSG-native pages/datasets, and optional API index.
    let search_bytes = site
        .search_index
        .encode()
        .map_err(|e| format!("failed to encode {SEARCH_INDEX_FILE_NAME}: {e}"))?;
    fs::write(opts.out.join(SEARCH_INDEX_FILE_NAME), &search_bytes)
        .map_err(|e| format!("failed to write {SEARCH_INDEX_FILE_NAME}: {e}"))?;

    let api_ref = api_index.as_ref().map(|(idx, _)| idx);
    // Hydrate prose pages symmetrically with the exact slim manifest (`api-manifest.nv-api`) and
    // per-page `StoredCodeRefs` (including stdlib links even without `--api-index`) that the
    // browser receives before Frame 0 hydration.
    let ssr_docs_site = attach_stored_code_refs(&site, api_ref.map(Arc::as_ref));
    let ssg_assets = emit_ssg_pages_and_datasets(&opts.out, &ssr_docs_site)?;
    println!(
        "  SSG data: {} ({:.1} KiB) + {} pages ({:.1} KiB) | progress {:.1} KiB | benchmarks {:.1} KiB",
        ssg_assets.nav_manifest_rel,
        ssg_assets.nav_manifest_bytes as f64 / 1024.0,
        ssg_assets.page_paths.len(),
        ssg_assets.pages_total_bytes as f64 / 1024.0,
        ssg_assets.progress_bytes as f64 / 1024.0,
        ssg_assets.benchmarks_bytes as f64 / 1024.0,
    );

    let api_routes = collect_api_ssr_routes(api_ref.map(Arc::as_ref), &site_cfg);
    let api_stamp = ApiPagesStamp::new(&target_dir, &opts.out);
    let api_inputs = api_index.as_ref().map(|(_, raw)| ApiPageInputs {
        api_bytes: raw,
        base_path: &base_path,
        site_url: &opts.site_url,
        island_srcs: &encoded_island_srcs,
        wasm_assets: wasm_stamp.as_deref(),
        nav: &site.nav,
    });
    let api_cached = api_inputs
        .as_ref()
        .is_some_and(|inputs| api_stamp.is_current(&opts.out, inputs, &api_routes, api_ref.map(Arc::as_ref)));
    let (api_manifest_bytes, api_shards_bytes) = if !api_cached {
        // Re-emitted from scratch: pages of crates and items no longer indexed must not linger.
        api_stamp.invalidate();
        remove_api_pages(&opts.out, &api_routes[0].0)?;
        ApiPagesStamp::emit_index_artifacts(&opts.out, api_ref.map(Arc::as_ref))?
    } else {
        let mb = fs::metadata(opts.out.join(API_MANIFEST_FILE_NAME))
            .map(|m| m.len() as usize)
            .unwrap_or(0);
        (mb, 0)
    };
    if let Some((ref idx, _)) = api_index {
        let shards_summary = if api_cached {
            ", cached".to_owned()
        } else {
            format!(" + {} shards, {:.1} KiB", idx.crates.len(), api_shards_bytes as f64 / 1024.0)
        };
        println!(
            "  API: {API_MANIFEST_FILE_NAME} ({} crates, {} items, {:.1} KiB{shards_summary})",
            idx.crates.len(),
            idx.items.len(),
            api_manifest_bytes as f64 / 1024.0,
        );
    }

    // 2. Emit .nojekyll for GitHub Pages.
    fs::write(opts.out.join(".nojekyll"), b"")
        .map_err(|e| format!("failed to write .nojekyll: {e}"))?;

    // 3. Emit sitemap.xml (Landing, Examples Gallery, Live WASM Examples, /docs/**, and /docs/api/**).
    let sitemap = build_sitemap_xml(&site, &api_routes, &site_cfg, &site_root);
    fs::write(opts.out.join("sitemap.xml"), &sitemap)
        .map_err(|e| format!("failed to write sitemap.xml: {e}"))?;

    // 4. Extract shared base + view-transition + docs chrome CSS into a single content-hashed
    //    static `.css` asset linked via `<link rel="stylesheet">`, then emit static HTML5 pages.
    let mut static_css_collector = StaticCssCollector::new();
    static_css_collector
        .push_base_css(NV_VIEW_TRANSITION_CSS)
        .push_base_css(NV_BASE_RESET_CSS)
        .push_base_css(&docs_chrome_css(&base_path));
    let mut css_cache_stats = CacheStats::default();
    let static_css_asset = static_css_collector
        .emit_asset(&opts.out, "assets", "docs", true, true, None, &mut css_cache_stats)
        .map_err(|e| format!("failed to emit static docs CSS asset: {e}"))?;
    println!(
        "  Static CSS: {} ({:.1} KiB raw, {:.1} KiB br)",
        static_css_asset.record.path,
        static_css_asset.record.raw_bytes as f64 / 1024.0,
        static_css_asset.record.br_bytes.unwrap_or(0) as f64 / 1024.0,
    );
    let external_ssr_css = ExternalSsrStylesheet {
        href: resolve_asset_url(&base_path, &static_css_asset.record.path),
        integrity: static_css_asset.record.integrity.clone(),
        rule_hashes: static_css_asset.rule_hashes.clone(),
        includes_base_css: true,
    };

    let mut total_html_bytes = 0usize;
    let mut total_css_bytes = static_css_asset.record.raw_bytes as usize;
    let mut pages_emitted = 0usize;
    let base_head = docs_head_chrome(&base_path);
    let build_head = |preloads: &RoutePreloads<'_>| match &wasm_manifest {
        Some(m) => format!(
            "{base_head}\n{}",
            crate::document::docs_head_preloads(&base_path, m, preloads)
        ),
        None => base_head.clone(),
    };
    let build_scripts = |preloads: &RoutePreloads<'_>| {
        wasm_manifest.as_ref().map(|m| {
            hydration_bootstrap_script(
                &base_path,
                m,
                &encoded_island_srcs,
                &ssg_assets.encoded_data_srcs,
                preloads,
            )
        })
    };

    let t_docs = Instant::now();
    let custom_backend = nativeview_docs_site::ssr::new_docs_web_backend(Some(island_frame0));
    for meta in nativeview_docs_site::CUSTOM_ROUTES {
        let is_island = island_slug_for_route(meta.route);
        let (needs_progress, needs_benchmarks) = match meta.route {
            "/" => (true, true),
            "/progress" => (true, false),
            "/benchmarks" => (false, true),
            _ => (false, false),
        };
        let (ssr_out, head, mounted_chunks) = nativeview_docs_site::ssr::render_docs_ssr_with_chunks(
            &custom_backend,
            &site,
            None,
            meta.route,
            &base_path,
            DocsViewport::desktop_default(),
        )?;
        let (page_head_chrome, page_body_scripts, hydration_mode) =
            if let Some(slug) = is_island {
                let js_rel = examples
                    .island_srcs
                    .get(slug)
                    .map(String::as_str)
                    .unwrap_or("");
                let wasm_rel = examples.island_wasms.get(slug).map(String::as_str);
                let head_extra = if js_rel.is_empty() {
                    base_head.clone()
                } else {
                    format!("{base_head}\n{}", island_head_preloads(&base_path, js_rel, wasm_rel))
                };
                let body = (!opts.skip_wasm || !js_rel.is_empty())
                    .then(|| island_example_body_scripts(&base_path));
                (head_extra, body, SsrHydrationMode::IslandsOnly)
            } else {
                let preloads = RoutePreloads {
                    initial_chunks: &mounted_chunks,
                    nav_manifest: Some(&ssg_assets.nav_manifest_rel),
                    initial_page: None,
                    progress_data: needs_progress.then_some(ssg_assets.progress_data_rel.as_str()),
                    benchmarks_data: needs_benchmarks
                        .then_some(ssg_assets.benchmarks_data_rel.as_str()),
                    has_api_index: false,
                    api_crate_shard: None,
                };
                let scripts = build_scripts(&preloads);
                let mode = if scripts.is_some() {
                    SsrHydrationMode::Full
                } else {
                    SsrHydrationMode::Static
                };
                (build_head(&preloads), scripts, mode)
            };
        let (html_len, css_len) = write_ssr_document(
            &ssr_out, &head, &opts.out, meta.route, &base_path, &site_root,
            &site_cfg, None, meta.title, Some(meta.description), &page_head_chrome,
            page_body_scripts.as_deref(), hydration_mode, Some(&external_ssr_css),
        )?;
        total_html_bytes += html_len;
        total_css_bytes += css_len;
        pages_emitted += 1;
    }

    let docs_backend = nativeview_docs_site::ssr::new_docs_web_backend(None);
    let slim_api_arc = api_ref.map(|idx| Arc::new(idx.slim_projection()));
    let emitted_docs_routes: std::collections::BTreeSet<String> = ssr_docs_site
        .pages
        .iter()
        .map(|p| site_cfg.docs_route_for_content(&p.route).as_str().to_owned())
        .chain(api_routes.iter().map(|(r, _, _)| r.clone()))
        .collect();
    for page in &ssr_docs_site.pages {
        let public_route = site_cfg.docs_route_for_content(&page.route);
        let page_title = format!("{} — Native View Engine", page.title);
        let desc = (!page.description.is_empty()).then_some(page.description.as_str());
        let (ssr_out, head, mounted_chunks) = nativeview_docs_site::ssr::render_docs_ssr_with_chunks(
            &docs_backend,
            &ssr_docs_site,
            slim_api_arc.as_ref(),
            public_route.as_str(),
            &base_path,
            DocsViewport::desktop_default(),
        )?;
        let has_playground =
            page_has_interactive_playground(page) || !mounted_chunks.is_empty();
        let page_head = format!(
            "{base_head}{}",
            markdown_alternate_link(&site_root, public_route.as_str(), &page.title)
        );
        let page_scripts = docs_prose_islands_body_scripts(
            &base_path,
            wasm_manifest.as_ref(),
            &encoded_island_srcs,
            &ssg_assets.encoded_data_srcs,
            Some(&ssg_assets.nav_manifest_rel),
            ssg_assets.page_paths.get(&page.route).map(String::as_str),
            &mounted_chunks,
            api_ref.is_some(),
            has_playground,
        );
        let (html_len, css_len) = write_ssr_document(
            &ssr_out, &head, &opts.out, public_route.as_str(), &base_path, &site_root,
            &site_cfg, Some(&emitted_docs_routes), &page_title, desc, &page_head,
            Some(page_scripts.as_str()), SsrHydrationMode::IslandsOnly, Some(&external_ssr_css),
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
        let shard_cache = match (slim_api_arc.as_ref(), api_ref) {
            (Some(slim), Some(full)) => Some(CrateShardCache::new(full, Arc::clone(slim))),
            _ => None,
        };
        let (api_count, api_html, api_css) = emit_api_routes_parallel(
            &api_routes,
            || nativeview_docs_site::ssr::new_docs_web_backend(None),
            |worker_backend, public_route, title, desc| {
                let shard_crate = api_ref.and_then(|_| {
                    nativeview_docs::api_crate_for_public_route(&site_cfg, public_route)
                });
                let api_for_route = match (shard_crate, shard_cache.as_ref(), slim_api_arc.as_ref()) {
                    (Some(crate_name), Some(cache), _) => Some(cache.for_crate(crate_name)?),
                    (None, _, Some(slim)) => Some(Arc::clone(slim)),
                    _ => api_ref.cloned(),
                };
                let (ssr_out, head, mounted_chunks) =
                    nativeview_docs_site::ssr::render_docs_ssr_with_chunks(
                        worker_backend, &site, api_for_route.as_ref(),
                        public_route, &base_path, DocsViewport::desktop_default(),
                    )?;
                let preloads = RoutePreloads {
                    initial_chunks: &mounted_chunks,
                    nav_manifest: Some(&ssg_assets.nav_manifest_rel),
                    initial_page: None, progress_data: None, benchmarks_data: None,
                    has_api_index: api_ref.is_some(), api_crate_shard: shard_crate,
                };
                let page_head = build_head(&preloads);
                let page_scripts = build_scripts(&preloads);
                let api_mode = if page_scripts.is_some() {
                    SsrHydrationMode::Full
                } else {
                    SsrHydrationMode::Static
                };
                write_ssr_document(
                    &ssr_out, &head, &opts.out, public_route, &base_path, &site_root,
                    &site_cfg, Some(&emitted_docs_routes), title, desc, &page_head,
                    page_scripts.as_deref(), api_mode, Some(&external_ssr_css),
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
        "  Phase [machine-readable]: {} .md pages, {} modules, {} demos, llms-full.txt {:.1} KiB ({:.1}s)",
        machine.markdown_pages,
        machine.modules,
        machine.demos,
        machine.llms_full_bytes as f64 / 1024.0,
        t_md.elapsed().as_secs_f64()
    );

    // 6. Emit 404.html fallback (hydrates client-side for GitHub Pages SPA routes).
    let fallback_preloads = RoutePreloads {
        initial_chunks: &[],
        nav_manifest: Some(&ssg_assets.nav_manifest_rel),
        initial_page: None,
        progress_data: Some(ssg_assets.progress_data_rel.as_str()),
        benchmarks_data: Some(ssg_assets.benchmarks_data_rel.as_str()),
        has_api_index: false,
        api_crate_shard: None,
    };
    let fallback_scripts = build_scripts(&fallback_preloads);
    let not_found_html = render_404_page(
        &docs_backend,
        &site,
        &base_path,
        &site_root,
        |chunks| {
            build_head(&RoutePreloads {
                initial_chunks: chunks,
                ..fallback_preloads
            })
        },
        fallback_scripts.as_deref(),
        Some(&external_ssr_css),
    )?;
    fs::write(opts.out.join("404.html"), &not_found_html)
        .map_err(|e| format!("failed to write 404.html: {e}"))?;

    // 6b. Emit a valid root /favicon.ico so unconditional browser requests never 404.
    fs::write(opts.out.join("favicon.ico"), build_minimal_favicon_ico())
        .map_err(|e| format!("failed to write favicon.ico: {e}"))?;

    // 6c. Stage self-hosted Inter & JetBrains Mono woff2 subsets and OFL licenses.
    stage_web_fonts(&repo_root, &opts.out)?;
    stage_demo_media(&repo_root, &opts.out)?;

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
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let t_bento = Instant::now();
        let bento_assets = crate::bento_export::emit_bento_assets(&opts.out, None)?;
        for (name, bytes) in &bento_assets {
            let kind = if name.ends_with(".svg") { "SVG" } else { "PNG" };
            println!("  {kind}: assets/{name} ({:.1} KiB)", *bytes as f64 / 1024.0);
        }
        println!(
            "  Phase [bento assets]: {} files ({:.1}s)",
            bento_assets.len(),
            t_bento.elapsed().as_secs_f64()
        );
    }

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

#[allow(clippy::too_many_arguments)]
fn write_ssr_document(
    ssr_out: &nativeview_backend_web::SsrOutput,
    head: &str,
    out_dir: &Path,
    public_route: &str,
    base_path: &str,
    site_root: &str,
    site_cfg: &nativeview_docs::DocsSiteConfig,
    emitted_routes: Option<&std::collections::BTreeSet<String>>,
    title: &str,
    description: Option<&str>,
    head_chrome: &str,
    body_scripts: Option<&str>,
    hydration_mode: SsrHydrationMode,
    external_ssr_css: Option<&ExternalSsrStylesheet>,
) -> Result<(usize, usize), String> {
    let css_bytes = if external_ssr_css.is_some() {
        ssr_out.style_css.len() + head.len()
    } else {
        ssr_out.base_css.len() + ssr_out.style_css.len() + head.len()
    };

    let canonical = canonical_url_for(site_root, public_route);
    let (lang_code, unlocalized) = site_cfg.detect_locale_in_route(public_route);
    let mut hreflang_tags = String::new();
    if let Some(emitted) = emitted_routes
        && site_cfg.content_route_for(public_route).is_some()
    {
        for (hl, href) in site_cfg.hreflang_alternates_for_routes(site_root, &unlocalized, |r| {
            emitted.contains(r)
        }) {
            let esc_hl = escape_html_attr(&hl);
            let esc_href = escape_html_attr(&href);
            hreflang_tags.push_str(&format!(
                "<link rel=\"alternate\" hreflang=\"{esc_hl}\" href=\"{esc_href}\">"
            ));
        }
    }
    let og_image = nativeview_docs_site::bento::og_bento_for_route(public_route)
        .map(|spec| bento_og_url(site_root, spec.id));
    let favicon = resolve_asset_url(base_path, "assets/docs/favicon.svg");
    let doc_html = WebBackend::format_ssr_document(
        ssr_out,
        &SsrDocumentOptions {
            title: title.to_string(),
            description: description.map(str::to_string),
            canonical_url: Some(canonical),
            og_image,
            favicon: Some(favicon),
            lang: Some(lang_code),
            stylesheet_links: Vec::new(),
            external_ssr_css: external_ssr_css.cloned(),
            head_extra: Some(format!("{head}{hreflang_tags}{head_chrome}")),
            body_scripts: body_scripts.map(str::to_string),
            enable_event_replay: body_scripts.is_some(),
            style_nonce: None,
            ..Default::default()
        }
        .with_hydration_mode(hydration_mode),
    );

    let out_file = route_output_path(out_dir, public_route);
    if let Some(parent) = out_file.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    fs::write(&out_file, &doc_html).map_err(|e| format!("failed to write {}: {e}", out_file.display()))?;
    Ok((doc_html.len(), css_bytes))
}

fn print_build_summary(out: &Path, s: &BuildSummary, elapsed: Duration) {
    println!(
        "✓ docs build complete in {:.1}s -> {} ({} pages | examples: studio={}, kitchen-sink={})",
        elapsed.as_secs_f64(), out.display(), s.pages_emitted, s.examples.studio_mode, s.examples.kitchen_sink_mode,
    );
    println!(
        "  HTML: {:.1} KiB | CSS (inlined across pages): {:.1} KiB | {SEARCH_INDEX_FILE_NAME}: {:.1} KiB",
        s.total_html_bytes as f64 / 1024.0, s.total_css_bytes as f64 / 1024.0, s.search_index_bytes as f64 / 1024.0
    );
    if let Some(raw) = s.wasm_raw_bytes {
        let gz = s.wasm_gzip_bytes.map(|b| format!(", {:.1} KiB gzip", b as f64 / 1024.0)).unwrap_or_default();
        let br = s.wasm_brotli_bytes.map(|b| format!(", {:.1} KiB brotli", b as f64 / 1024.0)).unwrap_or_default();
        let js = s.js_brotli_bytes.map(|b| format!(" | JS: {:.1} KiB brotli", b as f64 / 1024.0)).unwrap_or_default();
        println!("  WASM: {} bytes ({:.1} KiB raw{gz}{br}){js}", raw, raw as f64 / 1024.0);
    }
}

fn escape_html_attr(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn route_output_path(out_dir: &Path, route: &str) -> PathBuf {
    let trimmed = route.trim().trim_matches('/');
    if trimmed.is_empty() {
        out_dir.join("index.html")
    } else {
        out_dir.join(trimmed).join("index.html")
    }
}
