//! `cargo nv docs dev` — builds the site binary once, runs static docs (+ optional WASM),
//! serves over a lightweight stdlib HTTP server, and watches `docs/content/` via `notify` for
//! lock-free staged rebuilds + atomic directory swaps without re-invoking Cargo on edits.

use std::env;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use crossbeam_channel::unbounded;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

use crate::cargo_env;
use crate::docs::build::{
    BuildOptions, SitePackageBin, resolve_site_package_bin, run_build_with_bin,
};
use crate::static_http;

static DOCS_SWAP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Start the local static docs server and incremental `docs/content/` file watcher.
pub(crate) fn run_dev(
    content_dir: &Path,
    port: u16,
    skip_wasm: bool,
    site_package: Option<String>,
) -> Result<(), String> {
    let meta = cargo_env::load_cargo_metadata(None).ok();
    let Some(site_bin) = resolve_site_package_bin(meta.as_ref(), site_package.as_deref())? else {
        return Err(
            "no docs site package found in workspace; pass `--site-package <cargo-pkg>`".to_owned(),
        );
    };

    let out_dir = env::temp_dir().join(format!("nv-docs-dev-{}", std::process::id()));
    let initial_opts = BuildOptions {
        content: content_dir.to_path_buf(),
        out: out_dir.clone(),
        base_path: String::new(),
        site_url: format!("http://127.0.0.1:{port}"),
        skip_wasm,
        web_engine: "wasm".to_owned(),
        web_shell_dist: None,
        with_examples: false,
        site_package,
    };

    run_build_with_bin(&site_bin, &initial_opts)?;

    let rebuild_lock = Arc::new(RwLock::new(()));
    let watch_content = content_dir.to_path_buf();
    let watch_out = out_dir.clone();
    let watch_lock = Arc::clone(&rebuild_lock);
    let site_url = format!("http://127.0.0.1:{port}");

    thread::spawn(move || {
        watch_and_rebuild(watch_content, watch_out, site_url, site_bin, watch_lock);
    });

    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("failed to bind 127.0.0.1:{port}: {e}"))?;
    println!(
        "==> Serving NV docs at http://127.0.0.1:{port}/ (watching {})",
        content_dir.display()
    );
    println!("    Press Ctrl+C to stop.");

    static_http::serve(listener, out_dir, rebuild_lock, None);
    Ok(())
}

/// Atomically swaps a freshly staged static docs output directory into `out_dir`, holding
/// `rebuild_lock.write()` strictly across the filesystem renames and preserving `assets/`
/// (WASM hydration artifacts built on startup) with zero byte copies.
pub(crate) fn swap_staged_docs_dir(
    stage_dir: &Path,
    out_dir: &Path,
    rebuild_lock: &RwLock<()>,
) -> Result<(), String> {
    let parent = out_dir.parent().unwrap_or_else(|| Path::new("."));
    let seq = DOCS_SWAP_SEQ.fetch_add(1, Ordering::Relaxed);
    let prev_dir = parent.join(format!(
        ".nv-docs-prev-{}-{seq}",
        std::process::id()
    ));
    if prev_dir.exists() {
        let _ = fs::remove_dir_all(&prev_dir);
    }

    let swap_res: Result<(), String> = (|| {
        let _guard = rebuild_lock.write();
        let old_assets = out_dir.join("assets");
        let staged_assets = stage_dir.join("assets");
        let mut moved_assets = false;
        if old_assets.is_dir() && !staged_assets.exists() {
            fs::rename(&old_assets, &staged_assets).map_err(|e| {
                format!(
                    "failed to preserve assets '{}' -> '{}': {e}",
                    old_assets.display(),
                    staged_assets.display()
                )
            })?;
            moved_assets = true;
        }
        if out_dir.exists()
            && let Err(e) = fs::rename(out_dir, &prev_dir)
        {
            if moved_assets {
                let _ = fs::rename(&staged_assets, &old_assets);
            }
            return Err(format!(
                "failed to rotate live docs dir '{}' -> '{}': {e}",
                out_dir.display(),
                prev_dir.display()
            ));
        }
        if let Err(e) = fs::rename(stage_dir, out_dir) {
            if prev_dir.exists() {
                let _ = fs::rename(&prev_dir, out_dir);
                if moved_assets {
                    let _ = fs::rename(&staged_assets, &old_assets);
                }
            }
            return Err(format!(
                "failed to swap staged docs dir '{}' -> '{}': {e}",
                stage_dir.display(),
                out_dir.display()
            ));
        }
        Ok(())
    })();

    if prev_dir.exists() {
        let _ = fs::remove_dir_all(&prev_dir);
    }
    swap_res
}

fn watch_and_rebuild(
    content_dir: PathBuf,
    out_dir: PathBuf,
    site_url: String,
    site_bin: SitePackageBin,
    rebuild_lock: Arc<RwLock<()>>,
) {
    let (tx, rx) = unbounded::<notify::Result<Event>>();
    let Ok(mut watcher) = RecommendedWatcher::new(
        move |res| {
            let _ = tx.send(res);
        },
        notify::Config::default(),
    ) else {
        eprintln!("[docs dev] warning: could not initialize file watcher");
        return;
    };

    if let Err(err) = watcher.watch(&content_dir, RecursiveMode::Recursive) {
        eprintln!("[docs dev] warning: watch failed: {err}");
        return;
    }
    if let Some(repo_root) = content_dir
        .canonicalize()
        .ok()
        .and_then(|p| p.parent().and_then(Path::parent).map(Path::to_path_buf))
    {
        let crates = nativeview_mdx::colocated_crates(&repo_root).unwrap_or_else(|err| {
            eprintln!("[docs dev] warning: {err}");
            Vec::new()
        });
        for krate in crates.iter().filter(|c| c.has_docs) {
            let _ = watcher.watch(&repo_root.join(krate.docs_rel()), RecursiveMode::Recursive);
        }
    }

    let parent = out_dir.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
    while let Ok(evt_res) = rx.recv() {
        if evt_res.is_err() {
            continue;
        }
        while rx.recv_timeout(Duration::from_millis(150)).is_ok() {}

        println!("[docs dev] change detected -> rebuilding static pages...");
        let seq = DOCS_SWAP_SEQ.fetch_add(1, Ordering::Relaxed);
        let stage_dir = parent.join(format!(".nv-docs-stage-{}-{seq}", std::process::id()));
        if stage_dir.exists() {
            let _ = fs::remove_dir_all(&stage_dir);
        }

        // Run the pre-built site binary directly into `stage_dir` WITHOUT holding `rebuild_lock`.
        let opts = BuildOptions {
            content: content_dir.clone(),
            out: stage_dir.clone(),
            base_path: String::new(),
            site_url: site_url.clone(),
            skip_wasm: true,
            web_engine: "wasm".to_owned(),
            web_shell_dist: None,
            with_examples: false,
            site_package: Some(site_bin.package.clone()),
        };
        match run_build_with_bin(&site_bin, &opts) {
            Ok(()) => {
                if let Err(err) = swap_staged_docs_dir(&stage_dir, &out_dir, &rebuild_lock) {
                    eprintln!("[docs dev] swap error: {err}");
                    let _ = fs::remove_dir_all(&stage_dir);
                }
            }
            Err(err) => {
                eprintln!("[docs dev] rebuild error: {err}");
                let _ = fs::remove_dir_all(&stage_dir);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swap_staged_docs_dir_replaces_html_and_preserves_assets_atomically() {
        let root = std::env::temp_dir().join(format!(
            "nv-docs-dev-swap-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let out_dir = root.join("live");
        let stage_dir = root.join(".stage");
        fs::create_dir_all(out_dir.join("assets")).unwrap();
        fs::write(out_dir.join("index.html"), "<h1>v1</h1>").unwrap();
        fs::write(out_dir.join("assets/nv_docs_site_bg.wasm"), b"\0asm").unwrap();

        fs::create_dir_all(&stage_dir).unwrap();
        fs::write(stage_dir.join("index.html"), "<h1>v2</h1>").unwrap();

        let lock = RwLock::new(());
        swap_staged_docs_dir(&stage_dir, &out_dir, &lock).expect("swap docs dir");
        assert!(!stage_dir.exists(), "stage dir moved into live");
        assert_eq!(fs::read_to_string(out_dir.join("index.html")).unwrap(), "<h1>v2</h1>");
        assert_eq!(
            fs::read(out_dir.join("assets/nv_docs_site_bg.wasm")).unwrap(),
            b"\0asm"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
