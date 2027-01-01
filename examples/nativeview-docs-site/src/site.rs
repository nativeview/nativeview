//! Embedded build-time `docs/content/` loader, shared `CUSTOM_ROUTES` registry, and official
//! `DocsSiteConfig` for `native-view-engine`.

#[cfg(any(
    not(target_arch = "wasm32"),
    all(not(feature = "web"), feature = "embedded-deflate")
))]
use std::io::Read as _;
use std::sync::{Arc, OnceLock};

use nativeview_docs::{DocsLocaleConfig, DocsNavSection, DocsSiteConfig};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_mdx::{
    CompiledSite, SearchIndex, SiteSource, build_navigation, compile_document,
    route_from_source_path,
};
#[cfg(target_arch = "wasm32")]
use nativeview_mdx::{CompiledSite, NavManifest, SearchIndex};
#[cfg(all(target_arch = "wasm32", any(feature = "web", feature = "embedded-deflate")))]
use nativeview_mdx::CompiledPage;

#[cfg(all(target_arch = "wasm32", not(feature = "web"), feature = "embedded-deflate"))]
include!(concat!(env!("OUT_DIR"), "/embedded_pages.generated.rs"));

include!(concat!(
    env!("OUT_DIR"),
    "/embedded_docs_content.generated.rs"
));

/// Deflated binary `search.nv-idx` generated at compile time by `build.rs`. A browser fetches
/// `/search.nv-idx` at hydration time instead, so its `.wasm` does not carry the index; native
/// hosts and Companion WASM guests inflate it on first site access (~75% smaller in binary).
#[cfg(any(
    not(target_arch = "wasm32"),
    all(not(feature = "web"), feature = "embedded-deflate")
))]
pub const EMBEDDED_SEARCH_INDEX_DEFLATE: &[u8] = include_bytes!(concat!(
    env!("OUT_DIR"),
    "/embedded_search_index.generated.deflate"
));

/// Official repository URL used by navbar links and "Edit this page" links.
pub const GITHUB_REPO_URL: &str = "https://github.com/nativeview/nativeview";

/// Public origin of the deployed docs site (canonical URLs, device-handoff QR codes).
pub const SITE_URL: &str = "https://nativeview.org";

/// Public route prefix where the 30 compiled MDX docs pages are mounted.
pub const DOCS_ROUTE_PREFIX: &str = "/docs";

/// Base URL joined with `page.source_path` for "Edit this page on GitHub".
pub const GITHUB_EDIT_BASE_URL: &str =
    "https://github.com/nativeview/nativeview/edit/main/docs/content";

/// Repository root edit base URL joined with colocated repo paths from `EMBEDDED_DOCS_REPO_PATHS`.
pub const GITHUB_REPO_EDIT_BASE_URL: &str =
    "https://github.com/nativeview/nativeview/edit/main";

/// Single-source metadata for every custom (non-MDX) full-bleed page route in `nativeview-docs-site`.
///
/// Consumed by:
/// - `landing::nv_site_custom_pages()` (`nativeview-view` route registration)
/// - `bin/nativeview_docs_site/build.rs` (static SSR page emission & `sitemap.xml`)
/// - `wasm/chrome.rs` (browser `document.title` sync)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CustomRouteMeta {
    pub route: &'static str,
    pub title: &'static str,
    pub description: &'static str,
}

/// All custom full-bleed routes rendered by `nativeview-docs-site`.
pub const CUSTOM_ROUTES: &[CustomRouteMeta] = &[
    CustomRouteMeta {
        route: "/",
        title: "Native View Engine — Cross-platform UI engine in Rust",
        description: "Build desktop, mobile, and web apps with platform-native controls, GPU canvas, and opt-in OS modules from one Rust codebase.",
    },
    CustomRouteMeta {
        route: "/progress",
        title: "Project progress — Native View Engine",
        description: "Package readiness overview, module platform matrix, and component inventory generated from the repository audit.",
    },
    CustomRouteMeta {
        route: "/benchmarks",
        title: "Benchmarks — Native View Engine",
        description: "Measured runtime, rendering, and web bundle baselines generated from the repository benchmark suite.",
    },
    CustomRouteMeta {
        route: "/examples",
        title: "Examples — Native View Engine",
        description: "Try individual components, theming, routing, vector canvas, and offline sync playgrounds inline.",
    },
    CustomRouteMeta {
        route: "/demos",
        title: "Demos — Native View Engine",
        description: "Interactive cross-platform demos for motion, gestures, shaders, glass, and controls in Rust.",
    },
    CustomRouteMeta {
        route: nativeview_demos::DEMOS[0].route,
        title: "Aligned Flight Search — Demos — Native View Engine",
        description: nativeview_demos::DEMOS[0].tagline,
    },
    CustomRouteMeta {
        route: nativeview_demos::DEMOS[1].route,
        title: "Fluid Sheet & Island — Demos — Native View Engine",
        description: nativeview_demos::DEMOS[1].tagline,
    },
    CustomRouteMeta {
        route: nativeview_demos::DEMOS[2].route,
        title: "Shared-Element Deck — Demos — Native View Engine",
        description: nativeview_demos::DEMOS[2].tagline,
    },
    CustomRouteMeta {
        route: nativeview_demos::DEMOS[3].route,
        title: "Tactile Elastic Dial — Demos — Native View Engine",
        description: nativeview_demos::DEMOS[3].tagline,
    },
    CustomRouteMeta {
        route: nativeview_demos::DEMOS[4].route,
        title: "Interactive Shader Field — Demos — Native View Engine",
        description: nativeview_demos::DEMOS[4].tagline,
    },
    CustomRouteMeta {
        route: nativeview_demos::DEMOS[5].route,
        title: "Rolling OTP Input — Demos — Native View Engine",
        description: nativeview_demos::DEMOS[5].tagline,
    },
    CustomRouteMeta {
        route: nativeview_demos::DEMOS[6].route,
        title: "Tactile Hardware Controls — Demos — Native View Engine",
        description: nativeview_demos::DEMOS[6].tagline,
    },
    CustomRouteMeta {
        route: nativeview_demos::DEMOS[7].route,
        title: "Motion Catalog — Demos — Native View Engine",
        description: nativeview_demos::DEMOS[7].tagline,
    },
    CustomRouteMeta {
        route: nativeview_demos::DEMOS[8].route,
        title: "Double-Tap Like Burst — Demos — Native View Engine",
        description: nativeview_demos::DEMOS[8].tagline,
    },
    CustomRouteMeta {
        route: nativeview_demos::DEMOS[9].route,
        title: "Mobile Craft — Demos — Native View Engine",
        description: nativeview_demos::DEMOS[9].tagline,
    },
    CustomRouteMeta {
        route: nativeview_demos::DEMOS[10].route,
        title: "Small CRM — Demos — Native View Engine",
        description: nativeview_demos::DEMOS[10].tagline,
    },
    CustomRouteMeta {
        route: "/download",
        title: "Download Native View Companion — Native View Engine",
        description: "Install the Native View Companion app for macOS, iOS, Android, Windows, and Linux to open nativeview.org URLs and pair with cargo nv dev --companion.",
    },
];

/// Zero-alloc ASCII case-insensitive substring check used by `/progress` and `/benchmarks` filters.
pub fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let nb = needle.as_bytes();
    if nb.is_empty() {
        return true;
    }
    haystack
        .as_bytes()
        .windows(nb.len())
        .any(|w| w.eq_ignore_ascii_case(nb))
}

/// Lookup metadata for a custom route (normalizing trailing slashes).
pub fn custom_route_meta(route: &str) -> Option<&'static CustomRouteMeta> {
    let norm = if route == "/" {
        "/"
    } else {
        route.trim_end_matches('/')
    };
    CUSTOM_ROUTES.iter().find(|r| r.route == norm)
}

/// Decompresses the `(offset, compressed length, raw length)` entry of an embedded `blob`.
#[cfg(any(
    not(target_arch = "wasm32"),
    all(not(feature = "web"), feature = "embedded-deflate")
))]
fn inflate_entry(blob: &[u8], (offset, comp_len, raw_len): (u32, u32, u32)) -> Option<Vec<u8>> {
    let start = offset as usize;
    let end = start.checked_add(comp_len as usize)?;
    let comp = blob.get(start..end)?;
    let mut out = Vec::with_capacity(raw_len as usize);
    flate2::read::DeflateDecoder::new(comp).read_to_end(&mut out).ok()?;
    Some(out)
}

#[cfg(not(target_arch = "wasm32"))]
#[expect(clippy::expect_used, reason = "`build.rs` has compressed the text and its place")]
fn inflate_doc_entry(offset: u32, comp_len: u32, raw_len: u32) -> String {
    let raw = inflate_entry(EMBEDDED_DOCS_BLOB_DEFLATE, (offset, comp_len, raw_len))
        .expect("decompress embedded doc entry");
    String::from_utf8(raw).expect("embedded doc entry is valid UTF-8")
}

/// Inflates and decodes the build-time embedded search index.
#[cfg(any(
    not(target_arch = "wasm32"),
    all(not(feature = "web"), feature = "embedded-deflate")
))]
fn decode_embedded_search_index() -> SearchIndex {
    let Some(raw) = inflate_entry(
        EMBEDDED_SEARCH_INDEX_DEFLATE,
        (
            0,
            EMBEDDED_SEARCH_INDEX_DEFLATE.len() as u32,
            EMBEDDED_SEARCH_INDEX_RAW_LEN as u32,
        ),
    ) else {
        return SearchIndex::default();
    };
    SearchIndex::decode(&raw).unwrap_or_default()
}

/// The pre-compiled page `build.rs` embedded at index `asset_path` inside its 32-page deflate block.
#[cfg(all(target_arch = "wasm32", not(feature = "web"), feature = "embedded-deflate"))]
fn embedded_page(asset_path: &str) -> Option<CompiledPage> {
    const BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/embedded_pages.generated.deflate"));
    static BLOCK_CACHE: OnceLock<Box<[OnceLock<Option<Vec<u8>>>]>> = OnceLock::new();
    let &(block_idx, in_block_off, raw_len) =
        EMBEDDED_PAGES_INDEX.get(asset_path.parse::<usize>().ok()?)?;
    let cache = BLOCK_CACHE.get_or_init(|| {
        (0..EMBEDDED_PAGE_BLOCKS.len())
            .map(|_| OnceLock::new())
            .collect::<Vec<_>>()
            .into_boxed_slice()
    });
    let &block_spec = EMBEDDED_PAGE_BLOCKS.get(block_idx as usize)?;
    let block = cache
        .get(block_idx as usize)?
        .get_or_init(|| inflate_entry(BLOB, block_spec))
        .as_deref()?;
    let start = in_block_off as usize;
    let end = start.checked_add(raw_len as usize)?;
    let slice = block.get(start..end)?;
    CompiledPage::decode(slice).ok()
}

#[cfg(not(target_arch = "wasm32"))]
fn embedded_doc_cache() -> &'static [OnceLock<String>] {
    static CACHE: OnceLock<Box<[OnceLock<String>]>> = OnceLock::new();
    CACHE.get_or_init(|| {
        (0..EMBEDDED_DOCS_INDEX.len())
            .map(|_| OnceLock::new())
            .collect::<Vec<_>>()
            .into_boxed_slice()
    })
}

/// Returns the decompressed content of a single embedded docs file by virtual path, inflating and
/// caching only that file on first access.
#[cfg(not(target_arch = "wasm32"))]
pub fn embedded_doc(virtual_path: &str) -> Option<&'static str> {
    let idx = EMBEDDED_DOCS_INDEX
        .binary_search_by_key(&virtual_path, |&(p, _, _, _)| p)
        .ok()?;
    let &(_, offset, comp_len, raw_len) = &EMBEDDED_DOCS_INDEX[idx];
    let slot = &embedded_doc_cache()[idx];
    Some(slot.get_or_init(|| inflate_doc_entry(offset, comp_len, raw_len)).as_str())
}

/// Iterates over every embedded `(virtual_path, content)` pair, decompressing and caching each
/// file on demand.
#[cfg(not(target_arch = "wasm32"))]
pub fn embedded_docs_files() -> impl Iterator<Item = (&'static str, &'static str)> {
    let cache = embedded_doc_cache();
    EMBEDDED_DOCS_INDEX
        .iter()
        .enumerate()
        .map(move |(idx, &(path, offset, comp_len, raw_len))| {
            let content = cache[idx]
                .get_or_init(|| inflate_doc_entry(offset, comp_len, raw_len))
                .as_str();
            (path, content)
        })
}

/// Build an in-memory [`SiteSource`] from all build-time embedded `docs/content/` files.
///
/// Performs zero runtime filesystem I/O, working identically on iOS, Android, and desktop.
#[cfg(not(target_arch = "wasm32"))]
pub fn embedded_site_source() -> SiteSource {
    let mut source = SiteSource::new();
    for (rel_path, content) in embedded_docs_files() {
        source.insert(rel_path, content);
    }
    source
}

/// Builds a remote-page [`CompiledSite`] from a decoded SSG `pages/manifest.nv-nav` and optional
/// preloaded initial [`CompiledPage`]s for zero-mismatch browser hydration.
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub fn remote_compiled_site(
    manifest: NavManifest,
    initial_pages: Vec<CompiledPage>,
) -> Arc<CompiledSite> {
    Arc::new(CompiledSite::with_remote_pages(
        manifest,
        initial_pages,
        SearchIndex::default(),
    ))
}

/// Returns the cached, pre-compiled [`CompiledSite`] for the official `docs/content/` tree.
///
/// A WASM guest of a native host decodes embedded pre-compiled pages as they are opened. A browser
/// gets an empty remote-page shell (`hydrate_docs_app` constructs the hydrated site via
/// `remote_compiled_site` from preloaded `pages/manifest.nv-nav` + `pages/*.nv-page`).
pub fn embedded_compiled_site() -> Arc<CompiledSite> {
    static SITE: OnceLock<Arc<CompiledSite>> = OnceLock::new();
    Arc::clone(SITE.get_or_init(|| {
        #[cfg(all(target_arch = "wasm32", not(feature = "web"), feature = "embedded-deflate"))]
        {
            const NAV_DEFLATE: &[u8] = include_bytes!(concat!(
                env!("OUT_DIR"),
                "/embedded_pages.generated.nv-nav.deflate"
            ));
            let nav = inflate_entry(
                NAV_DEFLATE,
                (0, NAV_DEFLATE.len() as u32, EMBEDDED_NAV_RAW_LEN as u32),
            )
            .and_then(|raw| NavManifest::decode(&raw).ok())
            .unwrap_or_default();
            Arc::new(CompiledSite::with_page_loader(
                nav,
                embedded_page,
                decode_embedded_search_index(),
            ))
        }
        #[cfg(all(
            target_arch = "wasm32",
            any(feature = "web", not(feature = "embedded-deflate"))
        ))]
        {
            Arc::new(CompiledSite::with_remote_pages(
                NavManifest::default(),
                Vec::new(),
                SearchIndex::default(),
            ))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let source = embedded_site_source();
            let mut pages = Vec::new();
            for (rel_path, content) in source.doc_files() {
                let route = route_from_source_path(rel_path);
                let page = compile_document(&route, rel_path, content);
                if !page.frontmatter.draft {
                    pages.push(page);
                }
            }
            let (nav, prev_next) = build_navigation(&source, &pages);
            let search_index = decode_embedded_search_index();
            Arc::new(CompiledSite::new(pages, nav, prev_next, search_index))
        }
    }))
}

/// Official Fumadocs × Linear [`DocsSiteConfig`] for `native-view-engine`.
pub fn nv_docs_site_config(base_path: &str) -> DocsSiteConfig {
    nv_docs_site_config_with_theme(base_path, true)
}

/// Official [`DocsSiteConfig`] with explicit initial `default_dark` setting.
pub fn nv_docs_site_config_with_theme(base_path: &str, default_dark: bool) -> DocsSiteConfig {
    DocsSiteConfig::new("Native View Engine")
        .with_tagline(
            "Cross-platform Rust UI across native hosts, Skia, and Web",
        )
        .with_brand_mark("NV")
        .with_github_repo(GITHUB_REPO_URL)
        .with_site_url(SITE_URL)
        .with_companion_download_url("/download")
        .with_native_package("nativeview-docs-site-cdylib")
        .with_edit_base_url(GITHUB_EDIT_BASE_URL)
        .with_edit_repo_paths(
            GITHUB_REPO_EDIT_BASE_URL,
            EMBEDDED_DOCS_REPO_PATHS.iter().copied(),
        )
        .with_base_path(base_path)
        .with_docs_prefix(DOCS_ROUTE_PREFIX)
        .with_locales(
            vec![DocsLocaleConfig::english(), DocsLocaleConfig::german()],
            "en",
        )
        .with_default_dark(default_dark)
        .with_sections(vec![
            DocsNavSection::new("docs", "Docs", "/docs", "/docs"),
            DocsNavSection::new("modules", "Modules", "/docs/modules", "/docs/modules")
                .with_sidebar_root("modules")
                .with_sidebar_filter("Filter modules…")
                .with_collapsed_index_sidebar(true),
            DocsNavSection::new("sdks", "SDKs", "/docs/sdks", "/docs/sdks")
                .with_sidebar_root("sdks"),
            DocsNavSection::new("api", "API", "/docs/api", "/docs/api"),
            DocsNavSection::new("examples", "Examples", "/examples", "/examples"),
            DocsNavSection::new("demos", "Demos", "/demos", "/demos"),
        ])
}
