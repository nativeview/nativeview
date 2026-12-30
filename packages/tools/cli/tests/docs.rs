//! Integration tests for `cargo nv docs check` and `cargo nv docs build`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_mdx::{SEARCH_INDEX_FILE_NAME, SEARCH_INDEX_MAGIC, SearchIndex};

fn nv_bin() -> &'static str {
    env!("CARGO_BIN_EXE_nv")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv-docs-cli-test-{tag}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn docs_check_passes_on_official_docs_content() {
    let output = Command::new(nv_bin())
        .current_dir(repo_root())
        .args(["docs", "check", "--content", "docs/content"])
        .output()
        .expect("run nv docs check");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "docs check failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("pages") && stdout.contains("live demos"),
        "unexpected docs check summary: {stdout}"
    );
}

#[test]
fn docs_check_fails_non_zero_on_broken_link_and_unknown_demo() {
    let dir = temp_test_dir("broken");
    fs::write(
        dir.join("_meta.toml"),
        "index = \"Home\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("index.mdx"),
        "---\ntitle: Broken Test\n---\n\nSee [Missing](/does/not/exist) and <LiveDemo id=\"unknown-demo-xyz\" />\n",
    )
    .unwrap();

    let output = Command::new(nv_bin())
        .args(["docs", "check", "--content"])
        .arg(&dir)
        .output()
        .expect("run nv docs check on broken content");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "expected non-zero exit code for broken link + unknown demo"
    );
    assert!(
        stderr.contains("Broken internal link") && stderr.contains("unknown-demo-xyz"),
        "expected both broken link and unknown LiveDemo diagnostics, got:\n{stderr}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn docs_check_generic_validates_standalone_external_mdx_without_site_package() {
    let dir = temp_test_dir("generic-mdx");
    fs::write(dir.join("_meta.toml"), "index = \"Home\"\n").unwrap();
    fs::write(
        dir.join("index.mdx"),
        "---\ntitle: External Docs\n---\n\n# External Docs\n\nStandalone MDX check.\n",
    )
    .unwrap();

    let output = Command::new(nv_bin())
        .args(["docs", "check", "--generic", "--content"])
        .arg(&dir)
        .output()
        .expect("run nv docs check --generic");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "docs check --generic failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("1 pages"), "unexpected stdout: {stdout}");

    let _ = fs::remove_dir_all(&dir);
}

const SITE_ORIGIN: &str = "https://nativeview.github.io";
const SITE_ROOT: &str = "https://nativeview.github.io/nativeview";

/// The official site's non-MDX routes (`nativeview_docs_site::CUSTOM_ROUTES`, without slashes);
/// every other route is a `/docs/**` page (MDX content, colocated module docs, or `/docs/api`).
const CUSTOM_ROUTES: [&str; 17] = [
    "",
    "progress",
    "benchmarks",
    "examples",
    "demos",
    "demos/flight-search",
    "demos/fluid-sheet",
    "demos/shared-deck",
    "demos/tactile-dial",
    "demos/shader-field",
    "demos/rolling-otp",
    "demos/tactile-controls",
    "demos/motion-catalog",
    "demos/like-burst",
    "demos/mobile-craft",
    "demos/crm",
    "download",
];

/// `nv docs build --content docs/content --skip-wasm <extra…> --out <out>`.
fn docs_build(extra: &[&std::ffi::OsStr], out: &Path) -> std::process::Output {
    Command::new(nv_bin())
        .current_dir(repo_root())
        .args(["docs", "build", "--content", "docs/content", "--skip-wasm"])
        .args(extra)
        .arg("--out")
        .arg(out)
        .output()
        .expect("run nv docs build")
}

fn assert_success(output: &std::process::Output) {
    assert!(
        output.status.success(),
        "docs build failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Route (relative dir, no slashes) of every `index.html` under `dir`.
fn emitted_routes(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
    for entry in fs::read_dir(dir).expect("read out dir").flatten() {
        let p = entry.path();
        if p.is_dir() {
            emitted_routes(root, &p, out);
        } else if p.file_name().is_some_and(|n| n == "index.html") {
            let rel = p
                .parent()
                .and_then(|d| d.strip_prefix(root).ok())
                .expect("index.html lies under the output root");
            out.insert(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn count_files_with_ext(dir: &Path, ext: &str) -> usize {
    fs::read_dir(dir)
        .expect("read dir")
        .flatten()
        .map(|e| e.path())
        .map(|p| {
            if p.is_dir() {
                count_files_with_ext(&p, ext)
            } else {
                usize::from(p.extension().is_some_and(|e| e == ext))
            }
        })
        .sum()
}

#[test]
fn docs_build_skip_wasm_emits_one_page_per_sitemap_route_plus_search_index() {
    let out_dir = temp_test_dir("build-base");
    let output = docs_build(
        &["--base-path".as_ref(), "/nativeview".as_ref(), "--site-url".as_ref(), SITE_ORIGIN.as_ref()],
        &out_dir,
    );
    assert_success(&output);

    // Top-level static artifacts.
    assert!(out_dir.join(".nojekyll").is_file());
    assert!(out_dir.join("404.html").is_file());
    assert!(out_dir.join("sitemap.xml").is_file());
    assert!(out_dir.join(SEARCH_INDEX_FILE_NAME).is_file());

    // The binary search index decodes and answers queries.
    let idx_bytes = fs::read(out_dir.join(SEARCH_INDEX_FILE_NAME)).expect("read search.nv-idx");
    assert_eq!(&idx_bytes[..SEARCH_INDEX_MAGIC.len()], SEARCH_INDEX_MAGIC);
    let index = SearchIndex::decode(&idx_bytes).expect("decode search index");
    assert!(!index.query("VirtualList", 5).is_empty(), "expected search hits for VirtualList");

    // Every sitemap `<loc>` is a canonical, slash-terminated URL under the site URL, listed once.
    let sitemap = fs::read_to_string(out_dir.join("sitemap.xml")).expect("read sitemap.xml");
    let mut sitemap_routes = BTreeSet::new();
    for loc in sitemap.split("<loc>").skip(1) {
        let url = loc.split_once("</loc>").expect("closed <loc>").0;
        let route = url
            .strip_prefix(SITE_ROOT)
            .and_then(|r| r.strip_prefix('/'))
            .and_then(|r| r.strip_suffix('/').or((r.is_empty()).then_some(r)))
            .unwrap_or_else(|| panic!("non-canonical sitemap loc {url}"));
        assert!(sitemap_routes.insert(route.to_string()), "duplicate sitemap loc {url}");
    }

    // Pages: exactly one `<route>/index.html` per sitemap route, plus `404.html` (excluding static
    // demo assets under `assets/`, such as `assets/docs/media/oauth-signin.html`).
    let mut emitted = BTreeSet::new();
    emitted_routes(&out_dir, &out_dir, &mut emitted);
    assert_eq!(emitted, sitemap_routes, "emitted index.html routes differ from sitemap routes");
    let assets_dir = out_dir.join("assets");
    let asset_html_count = if assets_dir.is_dir() {
        count_files_with_ext(&assets_dir, "html")
    } else {
        0
    };
    assert_eq!(
        count_files_with_ext(&out_dir, "html") - asset_html_count,
        sitemap_routes.len() + 1,
        "unexpected non-asset .html files outside sitemap routes + 404.html"
    );

    // Routes: every custom route, and `/docs/**` routes (MDX content, colocated module docs, `/docs/api`).
    for route in CUSTOM_ROUTES {
        assert!(sitemap_routes.contains(route), "missing custom route `/{route}`");
    }
    assert!(
        !sitemap_routes.contains("examples/studio") && !sitemap_routes.contains("examples/kitchen-sink"),
        "removed Studio / Kitchen Sink routes must not appear in sitemap or output"
    );
    let docs_routes: Vec<_> =
        sitemap_routes.iter().filter(|r| !CUSTOM_ROUTES.contains(&r.as_str())).collect();
    assert!(docs_routes.iter().all(|r| *r == "docs" || r.starts_with("docs/")), "{docs_routes:?}");
    assert!(
        docs_routes.len() >= count_files_with_ext(&repo_root().join("docs/content"), "mdx"),
        "expected at least all docs/content MDX pages, got {}",
        docs_routes.len()
    );

    // `--skip-wasm` ships no WASM, no hydration bundle, and zero Studio/Kitchen Sink artifacts.
    assert!(!out_dir.join("examples/_islands").exists());
    assert!(!out_dir.join("examples/_runtime").exists());
    assert!(!out_dir.join("examples/studio").exists());
    assert!(!out_dir.join("examples/kitchen-sink").exists());
    assert!(!out_dir.join("assets/nativeview_docs_site_bg.wasm").exists());

    // Landing: SSR document with base-path-prefixed CTAs and no web-shell references.
    let root_html = fs::read_to_string(out_dir.join("index.html")).expect("read root index.html");
    assert!(root_html.contains("<!doctype html>"));
    assert!(root_html.contains("<link rel=\"stylesheet\" href=\"/nativeview/assets/docs."));
    assert!(root_html.contains("<style data-nv-ssr-chunk"));
    assert!(root_html.contains("<h1"));
    assert!(root_html.contains("Real native views."));
    assert!(!root_html.contains("<script type=\"module\""), "--skip-wasm must not bootstrap hydration");
    assert!(!root_html.contains("nativeview_web_shell"));
    assert!(root_html.contains("href=\"/nativeview/docs/getting-started/quickstart\""));
    assert!(root_html.contains("href=\"/nativeview/demos\""));
    assert!(!root_html.contains("/examples/studio") && !root_html.contains("/examples/kitchen-sink"));

    // Docs pages: semantic HTML5 with `/docs`-prefixed internal links.
    let docs_root_html = fs::read_to_string(out_dir.join("docs/index.html")).expect("read docs/index.html");
    assert!(docs_root_html.contains("<nav") && docs_root_html.contains("<main") && docs_root_html.contains("<article"));
    assert!(docs_root_html.contains("href=\"/nativeview/docs/getting-started/quickstart\""));
    let guide_html = fs::read_to_string(out_dir.join("docs/guides/ui-components/index.html"))
        .expect("read docs/guides/ui-components/index.html");
    assert!(guide_html.contains("<h1") && guide_html.contains("data-nv-island=\"ui-components\""));

    let _ = fs::remove_dir_all(&out_dir);
}
