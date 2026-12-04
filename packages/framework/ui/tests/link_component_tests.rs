//! Integration tests for [`nativeview_ui::Link`], [`nativeview_ui::open_external_url`], and
//! [`nativeview_ui::provide_linking_backend`].

mod common;

use std::sync::{Arc, Mutex};

use common::UiHarness;
use nativeview_abi::{InteractionEvent, TextRunFlags, NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS};
use nativeview_linking::{Link as LinkTable, LinkRel, LinkTarget, LinkingBackend, MemoryLinking};
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{Accessibility, AriaRole, Display, Interaction};
use nativeview_ui::{provide_linking_backend, Link, ModifierList, Theme, ThemeProvider};
use nativeview_view::{component, table_fn, view, Node, Text, View};

#[test]
fn link_sets_aria_role_interaction_defaults_and_chains_modifier_without_wrapper() {
    #[component]
    fn App() -> impl View {
        let extra = ModifierList::new().with(table_fn(|tx, node| {
            let row = nativeview_image::ImageRow {
                src: Some(nativeview_image::ImageSrc::Url(
                    "https://cdn.example/icon.png".into(),
                )),
                alt: "icon".into(),
                ..Default::default()
            };
            nativeview_image::ImageRow::write(tx, node, &row);
        }));
        view! {
            ThemeProvider(theme: Theme::default()) {
                Link(
                    test_id: "chained-link",
                    href: "https://example.com/docs",
                    target: LinkTarget::Blank,
                    rel: LinkRel::NOFOLLOW,
                    accessibility_label: "Read documentation",
                    accessibility_hint: "Opens in browser",
                    with: extra,
                ) {
                    "Docs"
                }
            }
        }
    }

    let h = UiHarness::new(|| App::builder().build());
    let id = h.find("chained-link");
    let store = h.surface.store();

    let a11y = store
        .try_row::<Accessibility>(id)
        .expect("Accessibility row");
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

    // Chained caller modifier lands on the exact same node with zero wrapper views.
    let img = store
        .try_row::<nativeview_image::Image>(id)
        .expect("chained nv.image row on same node");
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
    fn App() -> impl View {
        let b = BACKEND.lock().unwrap().clone().unwrap();
        provide_linking_backend(b as Arc<dyn LinkingBackend>);
        view! {
            ThemeProvider(theme: Theme::default()) {
                Link(
                    test_id: "explicit-link",
                    href: "https://example.com/override",
                    on_press: move |()| {
                        CLICKS.lock().unwrap().push("handled".to_owned());
                    },
                ) {
                    "Custom"
                }
            }
        }
    }

    let mut h = UiHarness::new(|| App::builder().build());
    h.press("explicit-link");

    assert_eq!(CLICKS.lock().unwrap().as_slice(), &["handled".to_owned()]);
    assert!(
        mem.opened_urls().is_empty(),
        "explicit on_press must override default URL-open fallback"
    );
}

#[test]
fn link_native_default_onpress_opens_safe_external_urls_and_ignores_unsafe_or_missing_backend() {
    static BACKEND: Mutex<Option<Arc<MemoryLinking>>> = Mutex::new(None);
    let mem = Arc::new(MemoryLinking::new());
    *BACKEND.lock().unwrap() = Some(Arc::clone(&mem));

    #[component]
    fn WithBackendApp() -> impl View {
        let b = BACKEND.lock().unwrap().clone().unwrap();
        provide_linking_backend(b as Arc<dyn LinkingBackend>);
        view! {
            ThemeProvider(theme: Theme::default()) {
                Link(test_id: "ext-https", href: "https://nv.dev/guide") { "Guide" }
                Link(test_id: "ext-mailto", href: "mailto:hello@nv.dev") { "Email" }
                Link(test_id: "rel-internal", href: "/docs/intro") { "Internal" }
                Link(test_id: "unsafe-js", href: "javascript:alert(1)") { "Bad" }
            }
        }
    }

    let mut h = UiHarness::new(|| WithBackendApp::builder().build());
    h.press("ext-https");
    h.press("ext-mailto");
    assert_eq!(
        mem.opened_urls(),
        vec![
            "https://nv.dev/guide".to_owned(),
            "mailto:hello@nv.dev".to_owned()
        ]
    );

    // Relative and unsafe links without explicit on_press must not subscribe Press or open URLs.
    for tid in ["rel-internal", "unsafe-js"] {
        let id = h.find(tid);
        let inter = h
            .surface
            .store()
            .try_row::<Interaction>(id)
            .expect("Interaction");
        assert!(
            !inter.listeners().contains(InteractionEvent::Press),
            "{tid} must not subscribe default external open Press listener"
        );
    }

    // Without any registered LinkingBackend, pressing an external Link no-ops gracefully.
    #[component]
    fn NoBackendApp() -> impl View {
        view! {
            ThemeProvider(theme: Theme::default()) {
                Link(test_id: "orphan-ext", href: "https://example.com/no-backend") { "Noop" }
            }
        }
    }
    let mut h_noop = UiHarness::new(|| NoBackendApp::builder().build());
    h_noop.press("orphan-ext");
}

#[test]
fn link_rerender_updates_href_target_rel_and_press_subscription() {
    static BACKEND: Mutex<Option<Arc<MemoryLinking>>> = Mutex::new(None);
    let mem = Arc::new(MemoryLinking::new());
    *BACKEND.lock().unwrap() = Some(Arc::clone(&mem));

    #[component]
    fn App() -> impl View {
        let b = BACKEND.lock().unwrap().clone().unwrap();
        provide_linking_backend(b as Arc<dyn LinkingBackend>);
        let step = Signal::new(0u8);
        let advance = Node::new()
            .test_id("advance")
            .on_press(move |_| step.update(|v| *v += 1))
            .child(Text("Next"));
        view! {
            ThemeProvider(theme: Theme::default()) {
                {advance}
                Link(
                    test_id: "dyn-link",
                    href: move || match step.get() {
                        0 => "/internal",
                        1 => "https://example.com/v2",
                        _ => "https://example.com/v3",
                    },
                    target: move || match step.get() {
                        0 => LinkTarget::Default,
                        1 => LinkTarget::Blank,
                        _ => LinkTarget::Parent,
                    },
                    rel: move || match step.get() {
                        0 => LinkRel::EMPTY,
                        1 => LinkRel::NOFOLLOW,
                        _ => LinkRel::NOOPENER,
                    },
                ) {
                    "Dynamic"
                }
            }
        }
    }

    let mut h = UiHarness::new(|| App::builder().build());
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
    fn App() -> impl View {
        let para = Node::new()
            .test_id("rich-para")
            .with(table_fn(|tx, n| {
                let _ = tx.edit::<nativeview_tables::tables::TextContent>(n);
            }))
            .child((
            Text("Read the "),
            Link::builder()
                .test_id("inline-link")
                .href("/docs")
                .nv_style(TypedStyle::new().display(Display::Inline))
                .children(Text("docs"))
                .build(),
            Text(" now."),
        ));
        view! {
            ThemeProvider(theme: Theme::default()) {
                {para}
            }
        }
    }

    let h = UiHarness::new(|| App::builder().build());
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
