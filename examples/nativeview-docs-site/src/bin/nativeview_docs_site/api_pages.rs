//! Optional cached `api.nv-api` loader, `/docs/api/**` static SSR route enumerator, and parallel
//! multi-threaded API SSR emitter with incremental caching of unchanged API pages.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Instant, UNIX_EPOCH};

use nativeview_docs::DocsSiteConfig;
use nativeview_hash::{Xxh64Hasher, xxh64};
use nativeview_mdx::{
    API_INDEX_FILE_NAME, API_MANIFEST_FILE_NAME, ApiIndex, NavTree, api_crate_shard_path,
};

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
    let bytes = fs::read(&path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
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
    // Emit each crate overview immediately followed by its own item routes so parallel workers
    // stay localized to a single crate's shard cache entry at a time.
    let mut seen_routes = std::collections::BTreeSet::new();
    for (crate_idx, krate) in idx.crates.iter().enumerate() {
        let crate_route = site_cfg.docs_route_for_content(&krate.route());
        let desc = (!krate.summary.is_empty()).then(|| krate.summary.clone());
        routes.push((
            crate_route.as_str().to_owned(),
            format!("{} — API Reference — Native View Engine", krate.name),
            desc,
        ));
        for item in idx
            .items
            .iter()
            .filter(|it| usize::from(it.crate_idx) == crate_idx)
        {
            let route = site_cfg.docs_route_for_content(&item.route(&krate.name));
            if !seen_routes.insert(route.as_str().to_owned()) {
                continue;
            }
            let item_desc = (!item.summary.is_empty()).then(|| item.summary.clone());
            routes.push((
                route.as_str().to_owned(),
                format!(
                    "{} in {} — API — Native View Engine",
                    item.display_name(),
                    krate.lib_name
                ),
                item_desc,
            ));
        }
    }
    routes
}

/// Everything the `/docs/api/**` HTML bakes in besides the renderer executable.
pub(crate) struct ApiPageInputs<'a> {
    /// Raw `api.nv-api` bytes.
    pub api_bytes: &'a [u8],
    pub base_path: &'a str,
    pub site_url: &'a str,
    /// Encoded content-hashed island module URLs of the hydration bootstrap.
    pub island_srcs: &'a str,
    /// Hashed WASM/JS asset paths baked into `<head>` preloads and bootstrap (`None` when `--skip-wasm`).
    pub wasm_assets: Option<&'a str>,
    /// Sidebar navigation every page renders.
    pub nav: &'a NavTree,
}

impl ApiPageInputs<'_> {
    /// Stamp of these inputs and this executable (relinked whenever the docs, markdown, or web
    /// backend crates change); `None` when the executable is unreadable, so pages rebuild.
    fn stamp(&self) -> Option<String> {
        let exe = std::env::current_exe().and_then(fs::metadata).ok()?;
        let mtime = exe.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        let wasm_hash = self
            .wasm_assets
            .map(|s| format!("{:016x}", xxh64(s.as_bytes(), 0)))
            .unwrap_or_else(|| "none".to_owned());
        Some(format!(
            "exe={}:{}\napi={:016x}\nbase_path={:016x}\nsite_url={:016x}\nislands={:016x}\nwasm={}\nnav={:016x}\n",
            exe.len(),
            mtime.as_nanos(),
            xxh64(self.api_bytes, 0),
            xxh64(self.base_path.as_bytes(), 0),
            xxh64(self.site_url.as_bytes(), 0),
            xxh64(self.island_srcs.as_bytes(), 0),
            wasm_hash,
            xxh64(format!("{:?}", self.nav).as_bytes(), 0),
        ))
    }
}

/// Record of which inputs rendered the `/docs/api/**` pages of one output directory. It lives in
/// the build cache (`<target>/nv-docs-cache/<out-dir hash>/`), never in the deployed site.
pub(crate) struct ApiPagesStamp {
    path: PathBuf,
}

impl ApiPagesStamp {
    /// Stamp of the output directory `out_dir` (keyed by its canonical path) under `target_dir`.
    pub(crate) fn new(target_dir: &Path, out_dir: &Path) -> Self {
        let out = fs::canonicalize(out_dir).unwrap_or_else(|_| out_dir.to_path_buf());
        let mut key = Xxh64Hasher::new(0);
        key.update(out.as_os_str().as_encoded_bytes());
        Self {
            path: target_dir
                .join("nv-docs-cache")
                .join(format!("{:016x}", key.digest()))
                .join("api-pages.stamp"),
        }
    }

    /// Whether the API pages in `out_dir` were rendered from exactly `inputs` by this
    /// executable and still exist (keeping `cargo nv docs dev` MDX rebuilds sub-second).
    pub(crate) fn is_current(
        &self,
        out_dir: &Path,
        inputs: &ApiPageInputs<'_>,
        routes: &[(String, String, Option<String>)],
        api_index: Option<&ApiIndex>,
    ) -> bool {
        let shards_present = api_index.is_none_or(|idx| {
            idx.crate_language_shards().into_iter().all(|(crate_idx, lang)| {
                out_dir
                    .join(api_crate_shard_path(&idx.crates[crate_idx].name, lang))
                    .is_file()
            })
        });
        inputs
            .stamp()
            .is_some_and(|stamp| fs::read_to_string(&self.path).is_ok_and(|s| s == stamp))
            && out_dir.join(API_MANIFEST_FILE_NAME).is_file()
            && shards_present
            && routes.last().is_some_and(|(route, _, _)| {
                out_dir
                    .join(route.trim_matches('/'))
                    .join("index.html")
                    .is_file()
            })
    }

    /// Emits `api-manifest.nv-api` + per-`(crate, language)` `api/<lang>/<crate>.nv-api` shards
    /// (removing any legacy monolithic `api.nv-api`), returning `(manifest_bytes, total_shard_bytes)`.
    pub(crate) fn emit_index_artifacts(
        out_dir: &Path,
        api_index: Option<&ApiIndex>,
    ) -> Result<(usize, usize), String> {
        let legacy_index_file = out_dir.join(API_INDEX_FILE_NAME);
        if let Err(e) = fs::remove_file(&legacy_index_file)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(format!("failed to remove {}: {e}", legacy_index_file.display()));
        }
        let manifest_file = out_dir.join(API_MANIFEST_FILE_NAME);
        let shards_dir = out_dir.join("api");
        if let Err(e) = fs::remove_dir_all(&shards_dir)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(format!("failed to remove {}: {e}", shards_dir.display()));
        }
        let Some(idx) = api_index else {
            if let Err(e) = fs::remove_file(&manifest_file)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(format!("failed to remove {}: {e}", manifest_file.display()));
            }
            return Ok((0, 0));
        };
        let slim_bytes = idx
            .slim_projection()
            .encode()
            .map_err(|e| format!("failed to encode {API_MANIFEST_FILE_NAME}: {e}"))?;
        let manifest_bytes = slim_bytes.len();
        fs::write(&manifest_file, &slim_bytes)
            .map_err(|e| format!("failed to write {API_MANIFEST_FILE_NAME}: {e}"))?;
        fs::create_dir_all(&shards_dir)
            .map_err(|e| format!("failed to create {}: {e}", shards_dir.display()))?;
        let mut shards_bytes = 0usize;
        for (crate_idx, lang) in idx.crate_language_shards() {
            let krate = &idx.crates[crate_idx];
            let Some(mut shard) = idx.crate_shard_in(crate_idx, lang) else {
                continue;
            };
            idx.store_shard_analysis(&mut shard).map_err(|e| {
                format!("failed to analyze API shard {} ({}): {e}", krate.name, lang.as_str())
            })?;
            let shard_bytes = shard.encode().map_err(|e| {
                format!("failed to encode API shard {} ({}): {e}", krate.name, lang.as_str())
            })?;
            shards_bytes += shard_bytes.len();
            let shard_path = out_dir.join(api_crate_shard_path(&krate.name, lang));
            if let Some(parent) = shard_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
            }
            fs::write(&shard_path, &shard_bytes)
                .map_err(|e| format!("failed to write {}: {e}", shard_path.display()))?;
        }
        Ok((manifest_bytes, shards_bytes))
    }

    /// Drops the stamp before the API pages are re-emitted, so an interrupted run never looks
    /// cached.
    pub(crate) fn invalidate(&self) {
        let _ = fs::remove_file(&self.path);
    }

    /// Marks the freshly emitted API pages as rendered from `inputs`.
    pub(crate) fn record(&self, inputs: &ApiPageInputs<'_>) -> Result<(), String> {
        let Some(stamp) = inputs.stamp() else {
            return Ok(());
        };
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)
                .map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
        }
        fs::write(&self.path, stamp)
            .map_err(|e| format!("failed to write {}: {e}", self.path.display()))
    }
}

/// Bounded thread-safe singleflight cache of merged `(slim + analyzed Rust crate shard)`
/// [`ApiIndex`] views.
///
/// Concurrent workers requesting the same uncached crate share a per-crate mutex slot so
/// `store_shard_analysis` runs at most once per crate while keeping at most `MAX_CACHED_CRATES`
/// merged projections resident in memory.
pub(crate) struct CrateShardCache<'a> {
    full: &'a ApiIndex,
    slim: Arc<ApiIndex>,
    state: std::sync::Mutex<ShardCacheState>,
}

struct ShardCacheState {
    recent: std::collections::VecDeque<(String, Arc<ApiIndex>)>,
    in_flight: std::collections::BTreeMap<String, Arc<std::sync::Mutex<Option<Arc<ApiIndex>>>>>,
}

impl<'a> CrateShardCache<'a> {
    const MAX_CACHED_CRATES: usize = 4;

    pub(crate) fn new(full: &'a ApiIndex, slim: Arc<ApiIndex>) -> Self {
        Self {
            full,
            slim,
            state: std::sync::Mutex::new(ShardCacheState {
                recent: std::collections::VecDeque::with_capacity(Self::MAX_CACHED_CRATES),
                in_flight: std::collections::BTreeMap::new(),
            }),
        }
    }

    pub(crate) fn for_crate(&self, crate_name: &str) -> Result<Arc<ApiIndex>, String> {
        let slot = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, cached)) = st.recent.iter().find(|(name, _)| name == crate_name) {
                return Ok(Arc::clone(cached));
            }
            Arc::clone(
                st.in_flight
                    .entry(crate_name.to_owned())
                    .or_insert_with(|| Arc::new(std::sync::Mutex::new(None))),
            )
        };

        let mut slot_guard = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ready) = slot_guard.as_ref() {
            return Ok(Arc::clone(ready));
        }

        let built = match self.full.crate_by_name(crate_name) {
            Some((idx, _)) => match self.full.crate_shard_in(idx, nativeview_mdx::ApiLanguage::Rust)
            {
                Some(mut shard) => {
                    self.full.store_shard_analysis(&mut shard).map_err(|e| {
                        format!("failed to analyze API shard {crate_name} (rust): {e}")
                    })?;
                    Arc::new(self.slim.merge_crate_shard(&shard))
                }
                None => Arc::clone(&self.slim),
            },
            None => Arc::clone(&self.slim),
        };
        *slot_guard = Some(Arc::clone(&built));
        drop(slot_guard);

        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.in_flight.remove(crate_name);
        if !st.recent.iter().any(|(name, _)| name == crate_name) {
            if st.recent.len() >= Self::MAX_CACHED_CRATES {
                st.recent.pop_front();
            }
            st.recent.push_back((crate_name.to_owned(), Arc::clone(&built)));
        }
        Ok(built)
    }
}

/// Removes every rendered page under the API root route `api_root` (`/docs/api`), so crates and
/// items that left the index never linger in the output.
pub(crate) fn remove_api_pages(out_dir: &Path, api_root: &str) -> Result<(), String> {
    let rel = api_root.trim().trim_matches('/');
    if rel.is_empty() {
        return Err(format!(
            "refusing to remove the site root as API root {api_root:?}"
        ));
    }
    let dir = out_dir.join(rel);
    match fs::remove_dir_all(&dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("failed to remove {}: {e}", dir.display()))
        }
        _ => Ok(()),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nv_docs_api_pages_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    #[test]
    fn stamp_covers_every_baked_input_and_lives_outside_the_site() {
        let root = scratch("stamp");
        let (target, out) = (root.join("target"), root.join("site"));
        fs::create_dir_all(out.join("docs/api/nativeview-camera")).expect("out dir");
        let routes = vec![
            ("/docs/api".to_owned(), String::new(), None),
            (
                "/docs/api/nativeview-camera".to_owned(),
                String::new(),
                None,
            ),
        ];
        let nav = NavTree::default();
        let inputs = ApiPageInputs {
            api_bytes: b"index-v1",
            base_path: "/nv",
            site_url: "https://example.org",
            island_srcs: "studio=a.js",
            wasm_assets: Some("assets/app.111111111111.js|assets/app.222222222222.wasm"),
            nav: &nav,
        };
        let stamp = ApiPagesStamp::new(&target, &out);
        assert!(stamp.path.starts_with(&target), "{}", stamp.path.display());
        assert!(!stamp.path.starts_with(&out));
        assert_ne!(
            stamp.path,
            ApiPagesStamp::new(&target, &root.join("other")).path
        );

        assert!(
            !stamp.is_current(&out, &inputs, &routes, None),
            "nothing recorded yet"
        );
        fs::write(out.join(API_MANIFEST_FILE_NAME), inputs.api_bytes).expect("manifest");
        fs::write(out.join("docs/api/nativeview-camera/index.html"), "<html>").expect("page");
        stamp.record(&inputs).expect("record");
        assert!(stamp.is_current(&out, &inputs, &routes, None));
        // The same directory through another spelling shares the stamp.
        let dotted = ApiPagesStamp::new(&target, &out.join("docs/.."));
        assert!(dotted.is_current(&out, &inputs, &routes, None));

        let changed = [
            ApiPageInputs {
                api_bytes: b"index-v2",
                ..inputs
            },
            ApiPageInputs {
                base_path: "/",
                ..inputs
            },
            ApiPageInputs {
                site_url: "https://other.org",
                ..inputs
            },
            ApiPageInputs {
                island_srcs: "studio=b.js",
                ..inputs
            },
            ApiPageInputs {
                wasm_assets: None,
                ..inputs
            },
            ApiPageInputs {
                wasm_assets: Some("assets/app.333333333333.js|assets/app.222222222222.wasm"),
                ..inputs
            },
        ];
        for other in &changed {
            assert!(!stamp.is_current(&out, other, &routes, None));
        }
        let mut nav2 = NavTree::default();
        nav2.items.push(nativeview_mdx::NavNode::Separator {
            title: Some("x".into()),
        });
        assert!(!stamp.is_current(
            &out,
            &ApiPageInputs {
                nav: &nav2,
                ..inputs
            },
            &routes,
            None
        ));

        fs::remove_file(out.join("docs/api/nativeview-camera/index.html")).expect("rm page");
        assert!(
            !stamp.is_current(&out, &inputs, &routes, None),
            "missing page rebuilds"
        );
        stamp.invalidate();
        assert!(!stamp.path.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_api_pages_clears_the_api_tree_only() {
        let out = scratch("remove");
        fs::create_dir_all(out.join("docs/api/gone-crate")).expect("api dir");
        fs::write(out.join("docs/api/gone-crate/index.html"), "<html>").expect("page");
        fs::write(out.join("docs/index.html"), "<html>").expect("docs page");
        remove_api_pages(&out, "/docs/api").expect("remove");
        assert!(!out.join("docs/api").exists());
        assert!(out.join("docs/index.html").is_file());
        remove_api_pages(&out, "/docs/api").expect("missing is fine");
        assert!(remove_api_pages(&out, "/").is_err());
        assert!(out.join("docs/index.html").is_file());
        let _ = fs::remove_dir_all(&out);
    }
}
