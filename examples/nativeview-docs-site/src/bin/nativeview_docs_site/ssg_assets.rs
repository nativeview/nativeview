//! Emits SSG-native binary page blobs (`pages/<slug>.<h12>.nv-page`), the navigation manifest
//! (`pages/manifest.nv-nav`), and binary progress/benchmarks datasets (`data/progress.<h12>.nv-data`,
//! `data/benchmarks.<h12>.nv-data`), pruning stale content-hashed artifacts on every build.

use std::collections::{BTreeMap, HashSet};
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_hash::xxh64;
use nativeview_mdx::{
    ApiIndex, CompiledPage, CompiledSite, NAV_MANIFEST_FILE_NAME, NavManifest, NavPageMeta,
    page_asset_slug,
};

/// Attaches precomputed `StoredCodeRefs` (including stdlib links when `api_index` is `None`) to
/// every page once so SSR and emitted `.nv-page` blobs hydrate symmetrically.
pub(crate) fn attach_stored_code_refs(
    site: &CompiledSite,
    api_index: Option<&ApiIndex>,
) -> Arc<CompiledSite> {
    let empty_api = ApiIndex::default();
    let ref_index = api_index.unwrap_or(&empty_api);
    Arc::new(CompiledSite::new(
        site.pages
            .iter()
            .map(|page| CompiledPage {
                code_refs: Some(ref_index.stored_page_refs(page)),
                ..page.clone()
            })
            .collect(),
        site.nav.clone(),
        site.prev_next.clone(),
        (*site.search_index).clone(),
    ))
}

/// Content-hashed binary SSG page and dataset artifacts emitted into `<out>/pages/` and `<out>/data/`.
#[derive(Debug, Clone)]
pub(crate) struct SsgDataAssets {
    pub nav_manifest_rel: String,
    pub page_paths: BTreeMap<String, String>,
    pub progress_data_rel: String,
    pub benchmarks_data_rel: String,
    pub encoded_data_srcs: String,
    pub pages_total_bytes: usize,
    pub nav_manifest_bytes: usize,
    pub progress_bytes: usize,
    pub benchmarks_bytes: usize,
}

fn short_hash12(bytes: &[u8]) -> String {
    format!("{:016x}", xxh64(bytes, 0))[..12].to_owned()
}

/// Emits `.nv-page` blobs (reusing `page.code_refs` attached by [`attach_stored_code_refs`], or
/// falling back to stdlib-only refs if absent) together with `manifest.nv-nav` and dataset blobs.
pub(crate) fn emit_ssg_pages_and_datasets(
    out_dir: &Path,
    site: &CompiledSite,
) -> Result<SsgDataAssets, String> {
    let pages_dir = out_dir.join("pages");
    fs::create_dir_all(&pages_dir)
        .map_err(|e| format!("failed to create {}: {e}", pages_dir.display()))?;
    let data_dir = out_dir.join("data");
    fs::create_dir_all(&data_dir)
        .map_err(|e| format!("failed to create {}: {e}", data_dir.display()))?;

    let mut page_paths = BTreeMap::new();
    let mut keep_page_files = HashSet::new();
    let mut nav_pages = Vec::with_capacity(site.pages.len());
    let mut pages_total_bytes = 0usize;

    let empty_api = ApiIndex::default();
    for page in &site.pages {
        let stored = CompiledPage {
            code_refs: Some(
                page.code_refs
                    .clone()
                    .unwrap_or_else(|| empty_api.stored_page_refs(page)),
            ),
            ..page.clone()
        };
        let bytes = stored
            .encode()
            .map_err(|e| format!("failed to encode page '{}': {e}", page.route))?;
        let slug = page_asset_slug(&page.route);
        let hash = short_hash12(&bytes);
        let file_name = format!("{slug}.{hash}.nv-page");
        let asset_rel = format!("pages/{file_name}");
        fs::write(pages_dir.join(&file_name), &bytes)
            .map_err(|e| format!("failed to write {asset_rel}: {e}"))?;
        pages_total_bytes += bytes.len();
        keep_page_files.insert(file_name);
        page_paths.insert(page.route.clone(), asset_rel.clone());
        nav_pages.push(NavPageMeta {
            route: page.route.clone(),
            source_path: page.source_path.clone(),
            title: page.title.clone(),
            description: page.description.clone(),
            frontmatter: page.frontmatter.clone(),
            asset_path: asset_rel,
        });
    }

    let nav_manifest = NavManifest {
        nav: site.nav.clone(),
        prev_next: site.prev_next.clone(),
        pages: nav_pages,
    };
    let nav_bytes = nav_manifest
        .encode()
        .map_err(|e| format!("failed to encode {NAV_MANIFEST_FILE_NAME}: {e}"))?;
    let nav_manifest_bytes = nav_bytes.len();
    fs::write(out_dir.join(NAV_MANIFEST_FILE_NAME), &nav_bytes)
        .map_err(|e| format!("failed to write {NAV_MANIFEST_FILE_NAME}: {e}"))?;
    keep_page_files.insert("manifest.nv-nav".to_owned());

    prune_dir_matching(&pages_dir, &keep_page_files, |name| {
        name.ends_with(".nv-page") || name.ends_with(".nv-nav")
    })?;

    let progress_bytes = nativeview_docs_site::progress::data::progress_dataset()
        .encode()
        .map_err(|e| format!("failed to encode progress dataset: {e}"))?;
    let progress_file = format!("progress.{}.nv-data", short_hash12(&progress_bytes));
    let progress_data_rel = format!("data/{progress_file}");
    fs::write(data_dir.join(&progress_file), &progress_bytes)
        .map_err(|e| format!("failed to write {progress_data_rel}: {e}"))?;

    let benchmarks_bytes = nativeview_docs_site::benchmarks::data::benchmarks_dataset()
        .encode()
        .map_err(|e| format!("failed to encode benchmarks dataset: {e}"))?;
    let benchmarks_file = format!("benchmarks.{}.nv-data", short_hash12(&benchmarks_bytes));
    let benchmarks_data_rel = format!("data/{benchmarks_file}");
    fs::write(data_dir.join(&benchmarks_file), &benchmarks_bytes)
        .map_err(|e| format!("failed to write {benchmarks_data_rel}: {e}"))?;

    let mut keep_data_files = HashSet::new();
    keep_data_files.insert(progress_file);
    keep_data_files.insert(benchmarks_file);
    prune_dir_matching(&data_dir, &keep_data_files, |name| {
        (name.starts_with("progress.") || name.starts_with("benchmarks."))
            && name.ends_with(".nv-data")
    })?;

    let encoded_data_srcs = format!(
        "progress={progress_data_rel};benchmarks={benchmarks_data_rel}"
    );
    Ok(SsgDataAssets {
        nav_manifest_rel: NAV_MANIFEST_FILE_NAME.to_owned(),
        page_paths,
        progress_data_rel,
        benchmarks_data_rel,
        encoded_data_srcs,
        pages_total_bytes,
        nav_manifest_bytes,
        progress_bytes: progress_bytes.len(),
        benchmarks_bytes: benchmarks_bytes.len(),
    })
}

fn prune_dir_matching(
    dir: &Path,
    keep_names: &HashSet<String>,
    predicate: impl Fn(&str) -> bool,
) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("failed to read {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to iterate {}: {e}", dir.display()))?;
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if predicate(name_str) && !keep_names.contains(name_str) && entry.path().is_file() {
            fs::remove_file(entry.path())
                .map_err(|e| format!("failed to remove stale {}: {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// Files of `assets/media/` that demos fetch; the rest is compiled into them.
const DEMO_MEDIA: [&str; 6] = [
    "dunes.jpg",
    "lake.jpg",
    "night.jpg",
    "oauth-signin.html",
    "roastery-menu.json",
    "sunset.mp4",
];

pub(crate) fn stage_web_fonts(repo_root: &Path, out_dir: &Path) -> Result<(), String> {
    let fonts_out = out_dir.join("assets/fonts");
    fs::create_dir_all(&fonts_out)
        .map_err(|e| format!("failed to create {}: {e}", fonts_out.display()))?;
    let sources = [
        (
            repo_root.join("examples/nativeview-docs-site/assets/fonts/inter-latin.woff2"),
            "inter-latin.woff2",
        ),
        (
            repo_root.join("examples/nativeview-docs-site/assets/fonts/jetbrains-mono-latin.woff2"),
            "jetbrains-mono-latin.woff2",
        ),
        (
            repo_root.join("packages/tools/export-fonts/assets/Inter-OFL.txt"),
            "Inter-OFL.txt",
        ),
        (
            repo_root.join("packages/tools/export-fonts/assets/JetBrainsMono-OFL.txt"),
            "JetBrainsMono-OFL.txt",
        ),
    ];
    for (src, name) in sources {
        let dst = fonts_out.join(name);
        fs::copy(&src, &dst).map_err(|e| {
            format!("failed to copy font asset {} -> {}: {e}", src.display(), dst.display())
        })?;
    }
    Ok(())
}

/// Copies the files playgrounds load (`assets/media/`) to `<out>/assets/docs/media/`.
pub(crate) fn stage_demo_media(repo_root: &Path, out_dir: &Path) -> Result<(), String> {
    let worker = out_dir.join(nativeview_notifications_web::DEFAULT_SERVICE_WORKER_PATH.trim_start_matches('/'));
    fs::write(&worker, nativeview_notifications_web::SERVICE_WORKER_JS)
        .map_err(|e| format!("failed to write {}: {e}", worker.display()))?;
    let src_dir = repo_root.join("examples/nativeview-docs-site/assets/media");
    let dst_dir = out_dir.join("assets/docs/media");
    fs::create_dir_all(&dst_dir).map_err(|e| format!("failed to create {}: {e}", dst_dir.display()))?;
    for name in DEMO_MEDIA {
        let (src, dst) = (src_dir.join(name), dst_dir.join(name));
        fs::copy(&src, &dst)
            .map_err(|e| format!("failed to copy {} -> {}: {e}", src.display(), dst.display()))?;
    }
    Ok(())
}

pub(crate) fn stage_history_data(repo_root: &Path, out_dir: &Path) -> Result<(), String> {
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

pub(crate) fn resolve_target_dir(repo_root: &Path, explicit: Option<&Path>) -> PathBuf {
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
            resolve_target_dir_with_env(
                root,
                cwd,
                Some(Path::new("cli-target")),
                Some(OsStr::new("/ignored"))
            ),
            PathBuf::from("/work/sub/cli-target")
        );
    }

    #[test]
    fn emit_ssg_pages_without_api_index_embeds_stdlib_refs_and_handles_plain_pages() {
        let tmp = env::temp_dir().join(format!("nv-ssg-assets-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("mkdir");
        let snippet = "fn load() -> Result<Vec<u8>, Box<str>> { Ok(Vec::new()) }";
        let mut source = nativeview_mdx::SiteSource::new();
        source.insert(
            "index.mdx",
            format!("---\ntitle: Code\n---\n\n```rust\n{snippet}\n```\n"),
        );
        source.insert("plain.mdx", "---\ntitle: Plain\n---\n\nJust prose.\n");
        let raw = nativeview_mdx::compile_site(&source, &nativeview_mdx::CompileOptions::default());

        let prepared = attach_stored_code_refs(&raw, None);
        let assets = emit_ssg_pages_and_datasets(&tmp, &prepared).expect("emit");

        let code_blob = fs::read(tmp.join(&assets.page_paths["/"])).expect("read code page");
        let code_page = CompiledPage::decode(&code_blob).expect("decode code page");
        let refs = code_page.code_refs.expect("stdlib StoredCodeRefs must be present");
        let empty = ApiIndex::default();
        let resolved = refs.code_refs(&empty, nativeview_mdx::ApiLanguage::Rust, snippet);
        assert!(
            resolved.iter().any(|r| matches!(
                r.target,
                nativeview_mdx::CodeRefTarget::Std(url) if url.contains("doc.rust-lang.org/std")
            )),
            "expected stdlib links in StoredCodeRefs without ApiIndex: {resolved:?}"
        );

        let plain_blob = fs::read(tmp.join(&assets.page_paths["/plain"])).expect("read plain page");
        let plain_page = CompiledPage::decode(&plain_blob).expect("decode plain page");
        assert!(plain_page.code_refs.is_some(), "plain pages still carry explicit empty StoredCodeRefs");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn stage_demo_media_writes_notifications_service_worker() {
        let tmp = env::temp_dir().join(format!("nv-ssg-media-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("mkdir");
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("repo root");
        stage_demo_media(repo_root, &tmp).expect("stage demo media");
        let sw = fs::read_to_string(
            tmp.join(nativeview_notifications_web::DEFAULT_SERVICE_WORKER_PATH.trim_start_matches('/')),
        )
        .expect("read staged worker");
        assert_eq!(sw, nativeview_notifications_web::SERVICE_WORKER_JS);
        let _ = fs::remove_dir_all(&tmp);
    }
}
