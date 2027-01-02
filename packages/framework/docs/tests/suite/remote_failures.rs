//! What a reader sees while a page or the search index is on its way, when it does not arrive, and
//! how it is loaded again.

use std::collections::BTreeMap;
use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_docs::locale::DocsLocaleConfig;
use nativeview_docs::{
    DocsHostServices, DocsRoute, DocsSiteConfig, DocsStateHandle, DocsViewport, PlaygroundRegistry,
    RemoteLoad, RemoteLoadError, SearchIndexSource, create_docs_surface_at_route,
};
use nativeview_mdx::{
    CompileOptions, CompiledPage, CompiledSite, NavManifest, NavNode, NavPageMeta, NavTree, SearchIndex,
    SiteSource, compile_site,
};

use crate::common::{DocsHarness, is_in_hidden_subtree};

const GUIDE: &str = "pages/guide.nv-page";
const INTRO: &str = "pages/intro.nv-page";

/// A site whose pages and search index the host loads.
struct Remote {
    h: DocsHarness,
    docs: DocsStateHandle,
    pages: Vec<CompiledPage>,
    index: Arc<SearchIndex>,
}

fn compiled() -> CompiledSite {
    let mut src = SiteSource::new();
    src.insert("intro.mdx", "---\ntitle: Intro\n---\n\n# Intro\n\nThe beginning.");
    src.insert("guide.mdx", "---\ntitle: Guide\n---\n\n# Guide\n\nThe way.");
    compile_site(&src, &CompileOptions::default())
}

impl Remote {
    fn open(route: &str) -> Self {
        Self::open_with(route, DocsSiteConfig::new("Docs").with_docs_prefix("/docs"))
    }

    fn open_with(route: &str, config: DocsSiteConfig) -> Self {
        let full = compiled();
        let meta = |page: &CompiledPage| NavPageMeta {
            route: page.route.clone(),
            source_path: page.source_path.clone(),
            title: page.title.clone(),
            description: String::new(),
            frontmatter: page.frontmatter.clone(),
            asset_path: format!("pages{}.nv-page", page.route),
        };
        let nav = |page: &CompiledPage| NavNode::Page {
            title: page.title.clone(),
            route: page.route.clone(),
            badge: None,
            icon: None,
        };
        let pages: Vec<CompiledPage> = full.pages.clone();
        let manifest = NavManifest {
            nav: NavTree { items: pages.iter().map(nav).collect() },
            prev_next: BTreeMap::new(),
            pages: pages.iter().map(meta).collect(),
        };
        let docs = DocsStateHandle::new();
        let surface = create_docs_surface_at_route(
            SurfaceId::ROOT,
            route,
            config.with_state_handle(docs.clone()),
            Arc::new(CompiledSite::with_remote_pages(manifest, vec![], SearchIndex::default())),
            Arc::new(PlaygroundRegistry::new()),
            DocsHostServices::new(),
        );
        let h = DocsHarness::mount_surface(surface, DocsViewport::desktop_default());
        Self { h, docs, pages, index: Arc::clone(&full.search_index) }
    }

    fn fail(&mut self, asset: &str, error: RemoteLoadError) {
        self.docs.write_with(|s| s.fail_remote_page(asset, error));
        self.h.render();
    }

    fn arrive(&mut self, route: &str) {
        let page = self.pages.iter().find(|p| p.route == route).unwrap().clone();
        assert!(self.docs.install_remote_page(page));
        self.h.render();
    }

    fn go(&mut self, route: &str) {
        self.docs.navigate(DocsRoute::new(route));
        self.h.render();
    }

    fn page(&self) -> RemoteLoad {
        self.docs.read_with(|s| s.page_load()).unwrap()
    }

    fn search(&self) -> RemoteLoad {
        self.docs.read_with(|s| s.search_load()).unwrap()
    }

    fn with_search(&mut self, f: impl FnOnce(&mut nativeview_docs::DocsAppState)) {
        self.docs.write_with(f);
        self.h.render();
    }

    fn sees(&self, test_id: &str) -> bool {
        self.h.maybe_find(test_id).is_some_and(|id| !is_in_hidden_subtree(self.h.surface.store(), id))
    }
}

#[test]
fn a_page_that_does_not_arrive_says_so_and_can_be_loaded_again() {
    let mut r = Remote::open("/docs/guide");
    assert!(r.sees("docs-page-loading"));
    assert_eq!(r.page(), RemoteLoad::Idle);
    assert!(r.page().is_wanted());

    r.fail(GUIDE, RemoteLoadError::Unreachable);
    assert!(!r.sees("docs-page-loading"), "it is not on its way any more");
    assert!(!r.page().is_wanted(), "the host does not ask again by itself");
    let said = r.h.text_of("docs-page-unavailable");
    assert!(said.contains("Guide"), "the reader knows which page it is: {said}");
    assert!(said.contains("This page could not be loaded"), "{said}");
    assert!(said.contains("Check your connection and try again."), "{said}");
    assert_eq!(r.h.raw_str(r.h.find("docs-page-failed"), "accessibilityRole").as_deref(), Some("alert"));
    assert!(!r.sees("docs-page-failed-reload"));

    r.h.press("docs-page-failed-retry");
    assert_eq!(r.page(), RemoteLoad::Retrying(RemoteLoadError::Unreachable));
    assert!(r.page().is_wanted());

    r.arrive("/guide");
    assert_eq!(r.page(), RemoteLoad::Idle);
    assert!(!r.sees("docs-page-failed"));
    assert!(r.h.text_of("docs-article").contains("The way."));
}

#[test]
fn the_button_stays_where_it_is_while_the_page_is_tried_again() {
    let mut r = Remote::open("/docs/guide");
    r.fail(GUIDE, RemoteLoadError::Unreachable);
    let button = r.h.find("docs-page-failed-retry");
    r.h.press_id(button);
    assert_eq!(r.h.find("docs-page-failed-retry"), button, "the focus would be lost");

    r.fail(GUIDE, RemoteLoadError::Status(503));
    assert_eq!(r.h.find("docs-page-failed-retry"), button);
    let said = r.h.text_of("docs-page-failed");
    assert!(said.contains("The server did not answer as expected."), "{said}");
    r.h.press_id(button);
    assert_eq!(r.page(), RemoteLoad::Retrying(RemoteLoadError::Status(503)));
}

#[test]
fn a_second_press_during_the_next_attempt_changes_nothing() {
    let mut r = Remote::open("/docs/guide");
    r.fail(GUIDE, RemoteLoadError::Unreadable);
    assert_eq!(r.docs.write_with(|s| s.retry_failed_loads()), Some(true));
    let rev = r.docs.read_with(|s| s.page_rev);
    assert_eq!(r.docs.write_with(|s| s.retry_failed_loads()), Some(false));
    assert_eq!(r.docs.read_with(|s| s.page_rev), rev);
}

#[test]
fn a_page_of_an_older_deployment_asks_for_a_reload() {
    for status in [404, 410] {
        let mut r = Remote::open_with(
            "/docs/guide",
            DocsSiteConfig::new("Docs").with_docs_prefix("/docs").with_base_path("/engine"),
        );
        r.fail(GUIDE, RemoteLoadError::Status(status));
        let said = r.h.text_of("docs-page-failed");
        assert!(said.contains("The documentation has changed since you opened it."), "{said}");
        assert!(!r.sees("docs-page-failed-retry"), "the old file never comes back");
        let link = r.h.find("docs-page-failed-reload");
        assert_eq!(r.h.raw_str(link, "href").as_deref(), Some("/engine/docs/guide"));
        assert_eq!(r.h.raw_str(link, "data-nv-hard-nav").as_deref(), Some("true"), "a router would stay in the old site");
    }
}

#[test]
fn a_page_is_loaded_again_on_the_next_visit() {
    let mut r = Remote::open("/docs/guide");
    r.fail(GUIDE, RemoteLoadError::Unreachable);
    r.go("/docs/intro");
    assert!(r.sees("docs-page-loading"), "the failure belongs to the other page");
    assert_eq!(r.page(), RemoteLoad::Idle);
    r.go("/docs/guide");
    assert!(r.page().is_wanted());
}

#[test]
fn the_failure_of_a_page_the_reader_has_left_is_not_shown() {
    let mut r = Remote::open("/docs/guide");
    r.go("/docs/intro");
    r.fail(GUIDE, RemoteLoadError::Unreachable);
    assert_eq!(r.page(), RemoteLoad::Idle);
    assert!(r.sees("docs-page-loading"));
    r.fail(INTRO, RemoteLoadError::Unreachable);
    assert!(r.sees("docs-page-failed"));
}

#[test]
fn going_to_the_same_page_keeps_its_failure() {
    let mut r = Remote::open("/docs/guide");
    r.fail(GUIDE, RemoteLoadError::Unreachable);
    r.docs.navigate_to_anchor("somewhere".to_owned());
    r.h.render();
    assert!(r.sees("docs-page-failed"));
}

#[test]
fn a_page_that_is_there_cannot_fail_any_more() {
    let mut r = Remote::open("/docs/guide");
    r.fail(GUIDE, RemoteLoadError::Unreachable);
    r.arrive("/guide");
    r.go("/docs/intro");
    r.arrive("/intro");
    r.go("/docs/guide");
    assert!(r.sees("docs-article"));
    assert_eq!(r.page(), RemoteLoad::Idle);
}

#[test]
fn search_says_when_its_index_is_on_its_way_and_when_it_does_not_arrive() {
    let mut r = Remote::open("/docs/guide");
    r.with_search(|s| {
        s.open_search();
        s.begin_search_index_load();
        s.set_search_query("way".to_owned());
    });
    assert!(r.sees("docs-search-loading"));
    assert!(!r.sees("docs-search-empty"), "nobody has searched yet");

    r.with_search(|s| s.fail_search_index(RemoteLoadError::Unreachable));
    let said = r.h.text_of("docs-search-failed");
    assert!(said.contains("Search could not be loaded"), "{said}");
    assert!(said.contains("Check your connection"), "{said}");
    assert!(!r.sees("docs-search-loading"));
    assert!(!r.sees("docs-search-empty"));
    assert!(!r.search().is_wanted());

    r.h.press("docs-search-failed-retry");
    assert_eq!(r.search(), RemoteLoad::Retrying(RemoteLoadError::Unreachable));
    let index = Arc::clone(&r.index);
    r.with_search(move |s| s.replace_search_index(index, SearchIndexSource::BinaryFetched));
    assert_eq!(r.search(), RemoteLoad::Idle);
    assert!(!r.sees("docs-search-failed"));
    assert!(r.sees("docs-search-hit-0"));
}

#[test]
fn search_is_loaded_again_when_it_is_opened_again() {
    let mut r = Remote::open("/docs/guide");
    r.with_search(|s| {
        s.open_search();
        s.begin_search_index_load();
        s.fail_search_index(RemoteLoadError::Status(500));
    });
    r.with_search(|s| s.close_search());
    assert!(!r.search().is_wanted(), "a closed search needs no index");
    r.with_search(|s| s.open_search());
    assert_eq!(r.search(), RemoteLoad::Idle);
    assert!(!r.sees("docs-search-failed"));
}

#[test]
fn a_returning_network_asks_for_the_page_and_the_search_again() {
    let mut r = Remote::open("/docs/guide");
    r.with_search(|s| {
        s.fail_remote_page(GUIDE, RemoteLoadError::Unreachable);
        s.fail_search_index(RemoteLoadError::Unreachable);
    });
    assert_eq!(r.docs.write_with(|s| s.retry_failed_loads()), Some(true));
    assert!(r.page().is_wanted() && r.search().is_wanted());
    let mut fresh = Remote::open("/docs/guide");
    assert_eq!(fresh.docs.write_with(|s| s.retry_failed_loads()), Some(false), "nothing had failed");
    fresh.h.render();
    assert!(fresh.sees("docs-page-loading"));
}

#[test]
fn the_reader_is_told_in_the_language_of_the_site() {
    let config = DocsSiteConfig::new("Docs")
        .with_docs_prefix("/docs")
        .with_locales(vec![DocsLocaleConfig::german()], "de");
    let mut r = Remote::open_with("/docs/guide", config);
    assert!(r.h.text_of("docs-page-loading").contains("Seite wird geladen"));
    r.fail(GUIDE, RemoteLoadError::Unreachable);
    let said = r.h.text_of("docs-page-failed");
    assert!(said.contains("Diese Seite konnte nicht geladen werden"), "{said}");
    assert!(said.contains("Erneut versuchen"), "{said}");
}
