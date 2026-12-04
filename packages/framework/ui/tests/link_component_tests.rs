//! Integration tests for [`nativeview_ui::Link`], [`nativeview_ui::open_external_url`], and
//! [`nativeview_ui::provide_linking_backend`].

mod common;

use std::sync::{Arc, Mutex};

use common::UiHarness;
use dioxus_signals::WritableExt;
use nativeview_abi::{InteractionEvent, TextRunFlags, NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS};
use nativeview_dioxus::prelude::*;
use nativeview_linking::{Link as LinkTable, LinkRel, LinkTarget, LinkingBackend, MemoryLinking};
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction};
use nativeview_ui::{provide_linking_backend, Link, Theme, ThemeProvider};

#[test]
fn link_sets_aria_role_interaction_defaults_and_chains_nv_table_without_wrapper() {
    #[component]
    fn App() -> Element {
        let extra = table_attr::<nativeview_image::Image, _>(
            nativeview_image::ImageRow {
                src: Some(nativeview_image::ImageSrc::Url("https://cdn.example/icon.png".into())),
                alt: "icon".into(),
                ..Default::default()
            },
            nativeview_image::ImageRow::write,
        );
        rsx! {
            ThemeProvider {
                theme: Theme::default(),
                Link {
                    test_id: Some("chained-link".to_owned()),
                    href: "https://example.com/docs",
                    target: LinkTarget::Blank,
                    rel: LinkRel::NOFOLLOW,
                    accessibility_label: Some("Read documentation".to_owned()),
                    accessibility_hint: Some("Opens in browser".to_owned()),
                    nv_table: Some(extra),
                    text { "Docs" }
                }
            }
        }
    }

    let h = UiHarness::new(App);
    let id = h.find("chained-link");
    let store = h.surface.store();

    let a11y = store.try_row::<Accessibility>(id).expect("Accessibility row");
    assert_eq!(a11y.role(), Some(AriaRole::Link));
    assert_eq!(a11y.label(), "Read documentation");
    assert_eq!(a11y.hint(), "Opens in browser");

    let inter = store.try_row::<Interaction>(id).expect("Interaction row");
    assert_eq!(inter.cursor(), CursorKind::Pointer);
    assert!(inter.focusable());
    assert!(
        inter.listeners().contains(InteractionEvent::Press),
        "native external Link must subscribe InteractionEvent::Press"
    );

    let link = store.try_row::<LinkTable>(id).expect("nv.link row");
    assert_eq!(link.href(), "https://example.com/docs");
    assert_eq!(link.target(), LinkTarget::Blank);
    assert_eq!(link.rel(), LinkRel::NOFOLLOW);

    // Chained caller nv_table lands on the exact same node with zero wrapper views.
    let img = store.try_row::<nativeview_image::Image>(id).expect("chained nv.image row on same node");
    assert_eq!(img.alt(), "icon");
}

#[test]
fn link_explicit_onpress_fires_and_overrides_default_external_open() {
    static CLICKS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static BACKEND: Mutex<Option<Arc<MemoryLinking>>> = Mutex::new(None);

    let mem = Arc::new(MemoryLinking::new());
    *BACKEND.lock().unwrap() = Some(Arc::clone(&mem));
    CLICKS.lock().unwrap().clear();

    #[component]
    fn App() -> Element {
        use_hook(|| {
            let b = BACKEND.lock().unwrap().clone().unwrap();
            provide_linking_backend(b as Arc<dyn LinkingBackend>);
        });
        rsx! {
            ThemeProvider {
                theme: Theme::default(),
                Link {
                    test_id: Some("explicit-link".to_owned()),
                    href: "https://example.com/override",
                    onpress: move |_| {
                        CLICKS.lock().unwrap().push("handled".to_owned());
                    },
                    text { "Custom" }
                }
            }
        }
    }

    let mut h = UiHarness::new(App);
    h.press("explicit-link");

    assert_eq!(CLICKS.lock().unwrap().as_slice(), &["handled".to_owned()]);
    assert!(
        mem.opened_urls().is_empty(),
        "explicit onpress must override default URL-open fallback"
    );
}

#[test]
fn link_native_default_onpress_opens_safe_external_urls_and_ignores_unsafe_or_missing_backend() {
    static BACKEND: Mutex<Option<Arc<MemoryLinking>>> = Mutex::new(None);
    let mem = Arc::new(MemoryLinking::new());
    *BACKEND.lock().unwrap() = Some(Arc::clone(&mem));

    #[component]
    fn WithBackendApp() -> Element {
        use_hook(|| {
            let b = BACKEND.lock().unwrap().clone().unwrap();
            provide_linking_backend(b as Arc<dyn LinkingBackend>);
        });
        rsx! {
            ThemeProvider {
                theme: Theme::default(),
                Link {
                    test_id: Some("ext-https".to_owned()),
                    href: "https://nv.dev/guide",
                    text { "Guide" }
                }
                Link {
                    test_id: Some("ext-mailto".to_owned()),
                    href: "mailto:hello@nv.dev",
                    text { "Email" }
                }
                Link {
                    test_id: Some("rel-internal".to_owned()),
                    href: "/docs/intro",
                    text { "Internal" }
                }
                Link {
                    test_id: Some("unsafe-js".to_owned()),
                    href: "javascript:alert(1)",
                    text { "Bad" }
                }
            }
        }
    }

    let mut h = UiHarness::new(WithBackendApp);
    h.press("ext-https");
    h.press("ext-mailto");
    assert_eq!(
        mem.opened_urls(),
        vec!["https://nv.dev/guide".to_owned(), "mailto:hello@nv.dev".to_owned()]
    );

    // Relative and unsafe links without explicit onpress must not subscribe Press or open URLs.
    for tid in ["rel-internal", "unsafe-js"] {
        let id = h.find(tid);
        let inter = h.surface.store().try_row::<Interaction>(id).expect("Interaction");
        assert!(
            !inter.listeners().contains(InteractionEvent::Press),
            "{tid} must not subscribe default external open Press listener"
        );
    }

    // Without any registered LinkingBackend, pressing an external Link no-ops gracefully.
    #[component]
    fn NoBackendApp() -> Element {
        rsx! {
            ThemeProvider {
                theme: Theme::default(),
                Link {
                    test_id: Some("orphan-ext".to_owned()),
                    href: "https://example.com/no-backend",
                    text { "Noop" }
                }
            }
        }
    }
    let mut h_noop = UiHarness::new(NoBackendApp);
    h_noop.press("orphan-ext");
}

#[test]
fn link_rerender_updates_href_target_rel_and_press_subscription() {
    static BACKEND: Mutex<Option<Arc<MemoryLinking>>> = Mutex::new(None);
    let mem = Arc::new(MemoryLinking::new());
    *BACKEND.lock().unwrap() = Some(Arc::clone(&mem));

    #[component]
    fn App() -> Element {
        use_hook(|| {
            let b = BACKEND.lock().unwrap().clone().unwrap();
            provide_linking_backend(b as Arc<dyn LinkingBackend>);
        });
        let mut step = use_signal(|| 0u8);
        let (href, target, rel) = match step() {
            0 => ("/internal", LinkTarget::Default, LinkRel::EMPTY),
            1 => ("https://example.com/v2", LinkTarget::Blank, LinkRel::NOFOLLOW),
            _ => ("https://example.com/v3", LinkTarget::Parent, LinkRel::NOOPENER),
        };
        rsx! {
            ThemeProvider {
                theme: Theme::default(),
                pressable {
                    test_id: "advance",
                    onpress: move |_| step.set(step() + 1),
                    text { "Next" }
                }
                Link {
                    test_id: Some("dyn-link".to_owned()),
                    href: href,
                    target: target,
                    rel: rel,
                    text { "Dynamic" }
                }
            }
        }
    }

    let mut h = UiHarness::new(App);
    let id = h.find("dyn-link");
    {
        let store = h.surface.store();
        let row = store.try_row::<LinkTable>(id).unwrap();
        assert_eq!(row.href(), "/internal");
        assert_eq!(row.target(), LinkTarget::Default);
        assert_eq!(row.rel(), LinkRel::EMPTY);
        assert!(
            !store
                .try_row::<Interaction>(id)
                .unwrap()
                .listeners()
                .contains(InteractionEvent::Press)
        );
    }

    // Step 1: relative -> external Blank + NOFOLLOW.
    h.press("advance");
    {
        let store = h.surface.store();
        let row = store.try_row::<LinkTable>(id).unwrap();
        assert_eq!(row.href(), "https://example.com/v2");
        assert_eq!(row.target(), LinkTarget::Blank);
        assert_eq!(row.rel(), LinkRel::NOFOLLOW);
        assert!(
            store
                .try_row::<Interaction>(id)
                .unwrap()
                .listeners()
                .contains(InteractionEvent::Press)
        );
    }
    h.press("dyn-link");
    assert_eq!(mem.opened_urls(), vec!["https://example.com/v2".to_owned()]);

    // Step 2: updated href/target/rel opens the new URL on press.
    h.press("advance");
    {
        let store = h.surface.store();
        let row = store.try_row::<LinkTable>(id).unwrap();
        assert_eq!(row.href(), "https://example.com/v3");
        assert_eq!(row.target(), LinkTarget::Parent);
        assert_eq!(row.rel(), LinkRel::NOOPENER);
    }
    h.press("dyn-link");
    assert_eq!(
        mem.opened_urls(),
        vec![
            "https://example.com/v2".to_owned(),
            "https://example.com/v3".to_owned(),
        ]
    );
}

#[test]
fn inline_link_inside_text_compiles_interactive_text_run() {
    #[component]
    fn App() -> Element {
        rsx! {
            ThemeProvider {
                theme: Theme::default(),
                text {
                    test_id: "rich-para",
                    "Read the "
                    Link {
                        test_id: Some("inline-link".to_owned()),
                        href: "/docs",
                        nv_style: Some(TypedStyle::new().display(Display::Inline)),
                        "docs"
                    }
                    " now."
                }
            }
        }
    }

    let h = UiHarness::new(App);
    let para_id = h.find("rich-para");
    let link_id = h.find("inline-link");
    let paragraphs = h
        .backend
        .scene()
        .paragraphs()
        .expect("HeadlessBackend scene must have ParagraphStore");

    let span = paragraphs
        .paragraph_of(para_id)
        .expect("rich-para must compile as an inline paragraph");
    assert_ne!(
        span.flags & NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS,
        0,
        "paragraph containing inline Link must set NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS"
    );

    let store = h.surface.store();
    let runs = paragraphs.paragraph_runs_slice(para_id);
    let text_slab = paragraphs.text_slab();
    assert!(
        runs.iter().any(|r| {
            let start = r.text_off.0 as usize;
            let end = start + r.text_len.0 as usize;
            let owned_by_link = r.node_id == link_id || store.parent(r.node_id) == Some(link_id);
            owned_by_link
                && &text_slab[start..end] == b"docs"
                && r.run_flags.contains(TextRunFlags::INTERACTIVE)
        }),
        "inline Link must compile an interactive `docs` NvTextRun under {link_id:?}; got runs={runs:?}"
    );
}
