use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_island::IslandTrigger;
use nativeview_markdown::{
    provide_markdown_host_context, CodeBlockSlots, CodeBlockView, MarkdownHost,
    MarkdownHostContext, MarkdownInput, MarkdownInputMode, MarkdownInputSlots, MarkdownProseSlots,
    MarkdownRecipeTheme, MarkdownThemeProvider, MarkdownView, ResolvedMarkdownImage,
    ResolvedMarkdownLink,
};
use nativeview_mdx::{Block, CodeBlock};
use nativeview_store::{Length, NodeStore};
use nativeview_style::{tw, SemanticRadius};
use nativeview_tables::tables::{DebugId, Layout, Visual};
use nativeview_tables::TestIdExt;
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::{AnyView, Node, Prop, ReactiveSurface, Text};

fn collect_slots(store: &NodeStore) -> Vec<String> {
    let mut out = Vec::new();
    for id in store.live_nodes() {
        if let Some(dbg) = store.try_row::<DebugId>(id) {
            let slot = dbg.slot();
            if !slot.is_empty() {
                out.push(slot.to_owned());
            }
        }
    }
    out
}

fn find_by_slot(store: &NodeStore, slot_name: &str) -> NodeId {
    store
        .live_nodes()
        .find(|&id| {
            store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.slot() == slot_name)
        })
        .unwrap_or_else(|| panic!("expected node with data-slot `{slot_name}`"))
}

#[test]
fn markdown_recipe_theme_and_slot_overrides_emit_md_slots_and_apply_styles() {
    let src = "\
# Heading

Paragraph with `code` and [link](https://example.com).

> Quoted text

- Item one

---

```rust title=\"main.rs\"
fn main() {}
```

:::callout{kind=\"tip\" title=\"Pro Tip\"}
Styled via CalloutRecipe.
:::
";

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        let md_theme = MarkdownRecipeTheme::new()
            .extend_prose(|_, slots| {
                slots.blockquote = core::mem::take(&mut slots.blockquote).merge(tw!("rounded-2xl"));
            })
            .extend_code_block(|_, slots| {
                slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-2xl"));
            })
            .extend_callout(|_, slots| {
                slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-xl"));
            });
        let prose_slots = MarkdownProseSlots {
            paragraph: tw!("p-3"),
            ..Default::default()
        };
        ThemeProvider::new().theme(theme).children(
            MarkdownThemeProvider::new()
                .theme(md_theme)
                .children(
                    MarkdownView::new(src.to_owned())
                        .test_id(Some("themed-md".to_owned()))
                        .class(tw!("p-6"))
                        .slots(prose_slots),
                ),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");

    let store = surface.store();
    let slots = collect_slots(store);
    for expected in [
        "md-root",
        "md-heading",
        "md-paragraph",
        "md-inline-code",
        "md-link",
        "md-blockquote",
        "md-blockquote-accent",
        "md-list",
        "md-list-item",
        "md-list-marker",
        "md-thematic-break",
        "md-code-block",
        "md-code-header",
        "md-code-title",
        "md-code-lang",
        "md-code-copy",
        "md-code-copy-label",
        "md-code-body",
        "md-code-line",
        "md-code-line-marker",
        "md-callout",
        "md-callout-accent",
        "md-callout-header",
        "md-callout-icon",
        "md-callout-title",
        "md-callout-body",
    ] {
        assert!(
            slots.iter().any(|s| s == expected),
            "expected data-slot `{expected}` in {slots:?}"
        );
    }

    // Root `class: tw!("p-6")` applied (24px padding).
    let root_id = store.get_by_test_id("themed-md").expect("root");
    let root_layout = store.try_row::<Layout>(root_id).expect("root layout");
    assert_eq!(root_layout.padding_left(), Length::points(24.0));

    // Consumer `slots.paragraph: tw!("p-3")` applied (12px padding).
    let para_id = find_by_slot(store, "md-paragraph");
    let para_layout = store.try_row::<Layout>(para_id).expect("para layout");
    assert_eq!(para_layout.padding_left(), Length::points(12.0));

    // `MarkdownRecipeTheme::extend_code_block` applied rounded-2xl (overriding default 10px).
    let expected_2xl = ThemeConfig::new(AppBrand::Default)
        .resolve(Appearance::DARK)
        .to_theme_values()
        .radius(SemanticRadius::Xl2);
    let cb_id = find_by_slot(store, "md-code-block");
    let cb_vis = store.try_row::<Visual>(cb_id).expect("cb visual");
    assert_eq!(cb_vis.border_radius(), expected_2xl);
    assert_ne!(cb_vis.border_radius(), 10.0);
}

#[test]
fn code_block_and_markdown_input_accept_class_and_slots_overrides() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        let cb_slots = CodeBlockSlots {
            header: tw!("p-4"),
            ..Default::default()
        };
        let input_slots = MarkdownInputSlots {
            toolbar: tw!("p-4"),
            ..Default::default()
        };
        ThemeProvider::new().theme(theme).children((
            CodeBlockView::new(
                CodeBlock {
                    lang: Some("rust".to_owned()),
                    title: Some("lib.rs".to_owned()),
                    code: "let x = 1;".to_owned(),
                    highlight_lines: Vec::new(),
                    show_line_numbers: true,
                    live: false,
                    meta: String::new(),
                    highlighted: Vec::new(),
                    line: 1,
                },
                "cb-slot".to_owned(),
            )
            .class(tw!("p-2"))
            .slots(cb_slots),
            MarkdownInput::new()
                .initial_value("# Hi".to_owned())
                .initial_mode(MarkdownInputMode::Split)
                .id_prefix("styled-ed".to_owned())
                .class(tw!("p-3"))
                .slots(input_slots),
        ))
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");

    let store = surface.store();
    let cb_header = find_by_slot(store, "md-code-header");
    assert_eq!(
        store.try_row::<Layout>(cb_header).unwrap().padding_left(),
        Length::points(16.0)
    );

    let input_root = store.get_by_test_id("styled-ed-root").expect("input root");
    assert_eq!(
        store.try_row::<Layout>(input_root).unwrap().padding_left(),
        Length::points(12.0)
    );
    let toolbar = find_by_slot(store, "md-input-toolbar");
    assert_eq!(
        store.try_row::<Layout>(toolbar).unwrap().padding_left(),
        Length::points(16.0)
    );
    let slots = collect_slots(store);
    assert!(slots.iter().any(|s| s == "md-input-editor-pane"));
    assert!(slots.iter().any(|s| s == "md-input-preview-pane"));
}

#[test]
fn markdown_host_context_hooks_links_inline_code_copy_and_demo() {
    struct TestHost {
        links: Rc<RefCell<Vec<String>>>,
        copies: Rc<RefCell<Vec<(String, String)>>>,
    }

    impl MarkdownHost for TestHost {
        fn resolve_link(&self, raw_href: &str) -> ResolvedMarkdownLink {
            ResolvedMarkdownLink {
                href: format!("/base{raw_href}"),
                is_hard_nav: false,
                test_id: Some("custom-host-link".to_owned()),
            }
        }

        fn on_link(&self, raw_href: &str) -> bool {
            self.links.borrow_mut().push(raw_href.to_owned());
            true
        }

        fn resolve_image(&self, raw_url: &str) -> ResolvedMarkdownImage {
            ResolvedMarkdownImage::single(format!("/cdn{raw_url}"))
        }

        fn render_inline_code(&self, code: &str, _font_size: Prop<u32>) -> Option<AnyView> {
            (code == "MySymbol").then(|| {
                AnyView::new(
                    Node::new()
                        .test_id("host-inline-symbol")
                        .child(Text(code.to_owned())),
                )
            })
        }

        fn copy_code(&self, key: &str, code: &str) -> bool {
            self.copies
                .borrow_mut()
                .push((key.to_owned(), code.to_owned()));
            true
        }

        fn render_demo(
            &self,
            id: String,
            _hydrate: IslandTrigger,
            _height: Option<u32>,
            _title: Option<String>,
            _code_override: Option<String>,
            _fallback_blocks: Vec<Block>,
            _scope_key: String,
        ) -> Option<AnyView> {
            Some(AnyView::new(
                Node::new()
                    .test_id(format!("host-demo-{id}"))
                    .child(Text(format!("Host demo: {id}"))),
            ))
        }
    }

    let links = Rc::new(RefCell::new(Vec::new()));
    let copies = Rc::new(RefCell::new(Vec::new()));
    let links_c = Rc::clone(&links);
    let copies_c = Rc::clone(&copies);

    let src = "\
Check `MySymbol` and [Guide](/guide).

```rust
let n = 7;
```

<LiveDemo id=\"counter\" />
";

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        provide_markdown_host_context(MarkdownHostContext::new(TestHost {
            links: Rc::clone(&links_c),
            copies: Rc::clone(&copies_c),
        }));
        ThemeProvider::new().theme(theme).children(
            MarkdownView::new(src.to_owned()).scope_prefix("host".to_owned()),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");

    assert!(surface.store().get_by_test_id("host-inline-symbol").is_ok());
    assert!(surface.store().get_by_test_id("host-demo-counter").is_ok());
    let link_id = surface
        .store()
        .get_by_test_id("custom-host-link")
        .expect("host link");
    let copy_id = surface
        .store()
        .get_by_test_id("docs-code-copy-host-1")
        .expect("copy btn");

    let mut batch = EventBatchBuf::with_capacity(2, 0);
    batch.push_press(SurfaceId::ROOT, link_id, TimestampUs(1), 2.0, 2.0);
    batch.push_press(SurfaceId::ROOT, copy_id, TimestampUs(2), 2.0, 2.0);
    surface.dispatch_events(batch.as_validated());

    assert_eq!(links.borrow().as_slice(), &["/guide"]);
    assert_eq!(
        copies.borrow().as_slice(),
        &[("host-1".to_owned(), "let n = 7;".to_owned())]
    );
}
