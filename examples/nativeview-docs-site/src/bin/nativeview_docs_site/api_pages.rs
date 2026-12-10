//! Optional cached `api.nv-api` loader, `/docs/api/**` static SSR route enumerator, and parallel
//! multi-threaded API SSR emitter with incremental unchanged-index caching.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use nativeview_docs::DocsSiteConfig;
use nativeview_mdx::{API_INDEX_FILE_NAME, ApiIndex};

pub(crate) type LoadedApiIndex = (Arc<ApiIndex>, Vec<u8>);

pub(crate) fn load_optional_api_index(
    target_dir: &Path,
    explicit: Option<&Path>,
) -> Result<Option<LoadedApiIndex>, String> {
    let path = match explicit {
        Some(p) => p.to_path_buf(),
        None => target_dir.join("nv-docs-api").join(API_INDEX_FILE_NAME),
    };
    if !path.is_file() {
        if explicit.is_some() {
            return Err(format!("API index not found at {}", path.display()));
        }
        return Ok(None);
    }
    let bytes =
        fs::read(&path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let idx = ApiIndex::decode(&bytes)
        .map_err(|e| format!("failed to decode {}: {e}", path.display()))?;
    Ok(Some((Arc::new(idx), bytes)))
}

pub(crate) fn collect_api_ssr_routes(
    api_index: Option<&ApiIndex>,
    site_cfg: &DocsSiteConfig,
) -> Vec<(String, String, Option<String>)> {
    let mut routes = vec![(
        site_cfg.docs_route_for_content("/api").as_str().to_owned(),
        "API Reference — Native View Engine".to_owned(),
        Some("Rust API reference for Native View Engine crates.".to_owned()),
    )];
    let Some(idx) = api_index else {
        return routes;
    };
    for krate in &idx.crates {
        let route = site_cfg.docs_route_for_content(&krate.route());
        let desc = (!krate.summary.is_empty()).then(|| krate.summary.clone());
        routes.push((
            route.as_str().to_owned(),
            format!("{} — API Reference — Native View Engine", krate.name),
            desc,
        ));
    }
    for item in &idx.items {
        let krate = &idx.crates[usize::from(item.crate_idx)];
        let route = site_cfg.docs_route_for_content(&item.route(&krate.name));
        let desc = (!item.summary.is_empty()).then(|| item.summary.clone());
        routes.push((
            route.as_str().to_owned(),
            format!(
                "{} in {} — API — Native View Engine",
                item.display_name(),
                krate.lib_name
            ),
            desc,
        ));
    }
    routes
}

/// Returns `true` when `<out>/api.nv-api` and the rendered `/docs/api/**` HTML pages are already
/// up-to-date for this build mode (keeping `cargo nv docs dev` MDX rebuilds sub-second).
pub(crate) fn api_pages_up_to_date(
    out_dir: &Path,
    raw_bytes: &[u8],
    routes: &[(String, String, Option<String>)],
    has_wasm: bool,
) -> bool {
    let Ok(existing) = fs::read(out_dir.join(API_INDEX_FILE_NAME)) else {
        return false;
    };
    if existing != raw_bytes {
        return false;
    }
    let Some((first_route, _, _)) = routes.first() else {
        return false;
    };
    let Some((last_route, _, _)) = routes.last() else {
        return false;
    };
    let first_path = out_dir.join(first_route.trim_matches('/')).join("index.html");
    let last_path = out_dir.join(last_route.trim_matches('/')).join("index.html");
    if !last_path.is_file() {
        return false;
    }
    let Ok(first_html) = fs::read_to_string(&first_path) else {
        return false;
    };
    first_html.contains("hydrate_docs_app") == has_wasm
}

const API_PROGRESS_INTERVAL: usize = 250;

/// Run `emit_one` across all `routes` in parallel using bounded worker threads, initializing one
/// reusable per-worker state via `init_worker` (e.g. a `WebBackend` with all web table systems
/// registered once per worker thread) and reporting live progress every 250 pages.
pub(crate) fn emit_api_routes_parallel<W, I, F>(
    routes: &[(String, String, Option<String>)],
    init_worker: I,
    emit_one: F,
) -> Result<(usize, usize, usize), String>
where
    I: Fn() -> W + Sync,
    F: Fn(&W, &str, &str, Option<&str>) -> Result<(usize, usize), String> + Sync,
{
    let total = routes.len();
    let started = Instant::now();
    let workers = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 8))
        .unwrap_or(4)
        .min(total.max(1));
    if workers <= 1 || total <= 4 {
        let state = init_worker();
        let mut html_bytes = 0usize;
        let mut css_bytes = 0usize;
        for (i, (route, title, desc)) in routes.iter().enumerate() {
            let (h, c) = emit_one(&state, route, title, desc.as_deref())?;
            html_bytes += h;
            css_bytes += c;
            let done = i + 1;
            if done.is_multiple_of(API_PROGRESS_INTERVAL) || done == total {
                println!(
                    "  API SSR: {done}/{total} pages ({:.1}s)",
                    started.elapsed().as_secs_f64()
                );
            }
        }
        return Ok((total, html_bytes, css_bytes));
    }

    let next_idx = AtomicUsize::new(0);
    let completed = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let results: Vec<Result<(usize, usize, usize), String>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            let next_ref = &next_idx;
            let done_ref = &completed;
            let failed_ref = &failed;
            let init_ref = &init_worker;
            let emit_ref = &emit_one;
            handles.push(s.spawn(move || -> Result<(usize, usize, usize), String> {
                let state = init_ref();
                let mut count = 0usize;
                let mut html_bytes = 0usize;
                let mut css_bytes = 0usize;
                loop {
                    if failed_ref.load(Ordering::Relaxed) {
                        break;
                    }
                    let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                    let Some((route, title, desc)) = routes.get(idx) else {
                        break;
                    };
                    match emit_ref(&state, route, title, desc.as_deref()) {
                        Ok((h, c)) => {
                            count += 1;
                            html_bytes += h;
                            css_bytes += c;
                            let done = done_ref.fetch_add(1, Ordering::Relaxed) + 1;
                            if done.is_multiple_of(API_PROGRESS_INTERVAL) || done == total {
                                println!(
                                    "  API SSR: {done}/{total} pages ({:.1}s)",
                                    started.elapsed().as_secs_f64()
                                );
                            }
                        }
                        Err(err) => {
                            failed_ref.store(true, Ordering::Relaxed);
                            return Err(err);
                        }
                    }
                }
                Ok((count, html_bytes, css_bytes))
            }));
        }
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err("API SSR worker thread panicked".to_owned()))
            })
            .collect()
    });

    let mut total_pages = 0usize;
    let mut total_html = 0usize;
    let mut total_css = 0usize;
    for res in results {
        let (p, h, c) = res?;
        total_pages += p;
        total_html += h;
        total_css += c;
    }
    Ok((total_pages, total_html, total_css))
}
