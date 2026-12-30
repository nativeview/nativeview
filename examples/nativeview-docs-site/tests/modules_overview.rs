//! `/docs/modules`: overview bento tiles and the module directory — SSR links for every module,
//! category tabs with the shared sliding pill, search filtering, and tile / card navigation whose
//! title, crate, and artwork parts fly into the module page's title, crate pill, and stage.

mod support;

use nativeview_abi::{Key64, NodeId};
use nativeview_docs::{DocsViewport, ZOOM_LAYOUT_GROUP};
use nativeview_docs_site::bento::overview::ModuleCatalog;
use nativeview_docs_site::{embedded_compiled_site, render_nv_docs_ssr};
use nativeview_linking::Link;
use nativeview_motion::SharedContentMode;
use nativeview_motion::projection::read_layout_projection;
use nativeview_tables::tables::{Display, Layout};
use support::InteractiveHarness;

/// `(tile test id, zoom source id, destination route)` for the featured visual showcase tiles.
const TILES: [(&str, &str, &str); 3] = [
    (
        "modules-overview-camera",
        "modules-tile-camera",
        "/docs/modules/camera",
    ),
    (
        "modules-overview-motion",
        "modules-tile-motion",
        "/docs/modules/motion",
    ),
    (
        "modules-overview-charts",
        "modules-tile-charts",
        "/docs/modules/charts",
    ),
];

fn catalog() -> ModuleCatalog {
    ModuleCatalog::from_site(&embedded_compiled_site())
}

fn scoped(local: &str) -> Key64 {
    Key64::of(ZOOM_LAYOUT_GROUP).combine(Key64::of(local))
}

fn is_displayed(h: &InteractiveHarness, test_id: &str) -> bool {
    let node = h.find(test_id);
    h.surface
        .store()
        .try_row::<Layout>(node)
        .is_none_or(|row| row.display() != Display::None)
}

/// `TabView` test-id slug of a category label (`Media & Graphics` → `media-graphics`).
fn tab_id(label: &str) -> String {
    let mut slug = String::new();
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    format!("modules-directory-tab-{}", slug.trim_matches('-'))
}

fn pill_parent(h: &InteractiveHarness) -> NodeId {
    let pill = h.find("modules-directory-indicator");
    let store = h.surface.store();
    std::iter::once("All".to_owned())
        .chain(catalog().categories)
        .map(|label| h.find(&tab_id(&label)))
        .find(|&tab| store.children(tab).contains(&pill))
        .expect("indicator mounted inside a tab")
}

#[test]
fn modules_index_ssr_lists_overview_tiles_and_every_module() {
    let ssr = render_nv_docs_ssr("/docs/modules", "", DocsViewport::desktop_default())
        .expect("SSR /docs/modules");
    let html = &ssr.html;
    assert!(
        html.contains("docs-module-bento-overview"),
        "overview bento region"
    );
    assert!(
        html.contains("docs-module-bento-modules-directory"),
        "directory region"
    );
    for (tile, _, route) in TILES {
        assert!(html.contains(tile), "missing tile {tile}");
        assert!(
            html.contains(&format!("href=\"{route}\"")),
            "missing tile link {route}"
        );
    }
    let c = catalog();
    assert!(
        c.modules.len() >= 50,
        "catalog has {} modules",
        c.modules.len()
    );
    for m in &c.modules {
        assert!(
            html.contains(&format!("href=\"/docs/modules/{}\"", m.slug)),
            "module {} is not linked in SSR",
            m.slug
        );
        assert!(
            html.contains(&m.crate_name),
            "crate {} missing",
            m.crate_name
        );
    }
    assert!(
        html.contains(&format!(
            "Search {} modules by name, crate, or capability",
            c.modules.len()
        )),
        "search placeholder carries the live module count"
    );
    assert!(
        html.contains("docs-all-crates-api-link"),
        "Modules Hub header links to All Crates API"
    );
    assert!(
        !html.contains("docs-page-description"),
        "Modules Hub omits duplicated intro subtitle"
    );
    assert!(
        html.contains("data-sidebar-collapsed=\"true\""),
        "Modules Hub collapses desktop sidebar by default"
    );
    assert!(
        html.contains("docs-section-sdks"),
        "SDKs is a top-level nav section"
    );
    assert!(
        !html.contains("<Card"),
        "the old hand-written card wall is gone"
    );
}

#[test]
fn directory_tabs_slide_the_shared_pill_and_filter_cards() {
    let c = catalog();
    let total = c.modules.len();
    let media = c
        .categories
        .iter()
        .position(|n| n == "Media & Graphics")
        .expect("media tab");
    let mut h = InteractiveHarness::mount("/docs/modules");

    assert_eq!(
        h.text_of("modules-directory-status"),
        format!("{total} modules")
    );
    assert_eq!(pill_parent(&h), h.find("modules-directory-tab-all"));
    let pill_key = |h: &InteractiveHarness| {
        read_layout_projection(h.surface.store(), h.find("modules-directory-indicator"))
            .expect("pill carries a layout projection")
            .layout_id
    };
    let initial_key = pill_key(&h);
    assert!(
        c.modules
            .iter()
            .all(|m| is_displayed(&h, &format!("modules-directory-card-{}", m.slug)))
    );

    h.press(&tab_id("Media & Graphics"));
    let in_media = c.count(Some(media), "");
    assert_eq!(
        h.text_of("modules-directory-status"),
        format!("{in_media} modules in Media & Graphics")
    );
    assert_eq!(pill_parent(&h), h.find(&tab_id("Media & Graphics")));
    assert_eq!(
        pill_key(&h),
        initial_key,
        "one shared pill element moves between tabs"
    );
    assert!(is_displayed(&h, "modules-directory-card-camera"));
    assert!(
        !is_displayed(&h, "modules-directory-card-button"),
        "UI controls hidden"
    );
    let shown = c
        .modules
        .iter()
        .filter(|m| is_displayed(&h, &format!("modules-directory-card-{}", m.slug)))
        .count();
    assert_eq!(shown, in_media);
}

#[test]
fn directory_search_matches_tokens_and_shows_empty_state() {
    let c = catalog();
    let mut h = InteractiveHarness::mount("/docs/modules");
    assert!(h.maybe_find("modules-directory-empty").is_none());

    h.type_text("modules-directory-filter-search", "camera");
    let hits = c.count(None, "camera");
    assert!(hits >= 2, "camera and media-picker both mention camera");
    assert_eq!(
        h.text_of("modules-directory-status"),
        format!("{hits} modules matching “camera”")
    );
    assert!(is_displayed(&h, "modules-directory-card-camera"));
    assert!(!is_displayed(&h, "modules-directory-card-storage"));

    h.type_text("modules-directory-filter-search", "NATIVEVIEW-SECURE-STORE");
    assert_eq!(
        h.text_of("modules-directory-status"),
        "1 module matching “NATIVEVIEW-SECURE-STORE”"
    );
    assert!(is_displayed(&h, "modules-directory-card-secure-store"));

    h.type_text("modules-directory-filter-search", "zzzz-no-such-capability");
    assert!(
        h.maybe_find("modules-directory-empty").is_some(),
        "empty state shown"
    );

    h.type_text("modules-directory-filter-search", "");
    assert!(
        h.maybe_find("modules-directory-empty").is_none(),
        "empty state cleared"
    );
    assert_eq!(
        h.text_of("modules-directory-status"),
        format!("{} modules", c.modules.len())
    );
}

/// Scoped layout ids of every projected node in `h`.
fn projected_ids(h: &InteractiveHarness) -> Vec<Key64> {
    let store = h.surface.store();
    store.live_nodes().filter_map(|n| read_layout_projection(store, n).map(|p| p.layout_id)).collect()
}

#[test]
fn tiles_and_cards_zoom_their_semantic_parts_into_the_module_page() {
    let h = InteractiveHarness::mount("/docs/modules");
    let ids = projected_ids(&h);
    for (tile, source, route) in TILES {
        let store = h.surface.store();
        let node = h.find(tile);
        assert!(read_layout_projection(store, node).is_none(), "tile {tile} no longer flies as one flat box");
        let href = store.try_row::<Link>(node).map(|l| l.href().to_owned());
        assert_eq!(href.as_deref(), Some(route), "tile {tile} href");
        for part in ["title", "crate", "stage"] {
            assert!(ids.contains(&scoped(&format!("{source}/{part}"))), "tile {tile} part {part}");
        }
    }
    // Directory cards: title and crate parts, unique per card.
    for m in &catalog().modules {
        for part in ["title", "crate"] {
            let id = scoped(&format!("modules-directory-{}/{part}", m.slug));
            assert_eq!(ids.iter().filter(|k| **k == id).count(), 1, "{} {part}", m.slug);
        }
    }

    // Pressing the camera tile: the page title, crate pill, and live stage adopt its parts.
    let mut h = InteractiveHarness::mount("/docs/modules");
    h.press("modules-overview-camera");
    assert!(h.maybe_find("modules-overview-grid").is_none(), "overview unmounted");
    for (test_id, part) in [("docs-page-title", "title"), ("docs-module-crate", "crate"), ("docs-stage-module-camera", "stage")] {
        let proj = read_layout_projection(h.surface.store(), h.find(test_id))
            .unwrap_or_else(|| panic!("{test_id} adopts the tile's {part}"));
        assert_eq!(proj.layout_id, scoped(&format!("modules-tile-camera/{part}")), "{test_id}");
        assert_eq!(proj.shared.content, SharedContentMode::ClipMorph);
    }

    // A directory card hands over its semantic parts (`title`, `crate`, `stage`) to the destination page.
    let mut h = InteractiveHarness::mount("/docs/modules");
    h.press("modules-directory-card-updater");
    for (test_id, part) in [
        ("docs-page-title", "title"),
        ("docs-module-crate", "crate"),
        ("docs-stage-module-updater", "stage"),
    ] {
        let proj = read_layout_projection(h.surface.store(), h.find(test_id))
            .unwrap_or_else(|| panic!("{test_id} adopts the directory card's {part}"));
        assert_eq!(proj.layout_id, scoped(&format!("modules-directory-updater/{part}")), "{test_id}");
    }

    // Direct visits (and later visits by other means) carry no stale shared element.
    let direct = InteractiveHarness::mount("/docs/modules/camera");
    for id in ["docs-page-title", "docs-module-crate", "docs-stage-module-camera"] {
        assert!(read_layout_projection(direct.surface.store(), direct.find(id)).is_none(), "{id}");
    }
}

#[test]
fn tile_and_card_presses_open_module_pages() {
    let mut h = InteractiveHarness::mount("/docs/modules");
    h.press("modules-overview-motion");
    assert!(h.maybe_find("modules-overview-grid").is_none());
    assert_eq!(h.text_of("docs-page-title"), "Motion");

    let mut h = InteractiveHarness::mount("/docs/modules");
    h.press("modules-directory-card-haptics");
    assert!(h.maybe_find("modules-directory").is_none());
    assert_eq!(h.text_of("docs-page-title"), "Haptics");
}
