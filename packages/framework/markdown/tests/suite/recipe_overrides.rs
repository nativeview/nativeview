//! Consumer slot overrides win over component defaults (no inline `.style(...)` clobbering),
//! themed-image / callout-tone variants, and reactive `MarkdownThemeProvider` updates applied in
//! place without remounting.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FrameId, NodeId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_markdown::{
    CalloutView, CodeBlockSlots, CodeBlockView, MarkdownHost, MarkdownHostContext, MarkdownInput,
    MarkdownInputMode, MarkdownProseSlots, MarkdownRecipeTheme, MarkdownThemeProvider,
    MarkdownView, ResolvedMarkdownImage, provide_markdown_host_context,
};
use nativeview_mdx::{CalloutKind, CodeBlock};
use nativeview_reactive::LocalSignal;
use nativeview_store::{Length, NodeStore};
use nativeview_style::{SemanticColor, ThemeValues, tw};
use nativeview_tables::tables::{DebugId, Layout, Visual};
use nativeview_ui::{Skin, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::ReactiveSurface;

use crate::rich_text_support::{dfs, mount, press};

fn by_slot(store: &NodeStore, slot: &str) -> Vec<NodeId> {
    dfs(store)
        .into_iter()
        .filter(|&id| {
            store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.slot() == slot)
        })
        .collect()
}

fn first_slot(store: &NodeStore, slot: &str) -> NodeId {
    *by_slot(store, slot)
        .first()
        .unwrap_or_else(|| panic!("data-slot `{slot}`"))
}

fn tokens() -> ThemeValues {
    ThemeConfig::new(Skin::Precision)
        .resolve(Appearance::LIGHT)
        .to_theme_values()
}

fn bg(store: &NodeStore, id: NodeId) -> ColorRgba {
    ColorRgba::from(store.try_row::<Visual>(id).expect("visual").background())
}

fn border_color(store: &NodeStore, id: NodeId) -> ColorRgba {
    ColorRgba::from(store.try_row::<Visual>(id).expect("visual").border_color())
}

fn padding_top(store: &NodeStore, id: NodeId) -> Length {
    store.try_row::<Layout>(id).expect("layout").padding_top()
}

/// Host resolving `/assets/hero.svg` into an appearance-reactive dark/light pair.
struct ThemedImages;
impl MarkdownHost for ThemedImages {
    fn resolve_image(&self, raw_url: &str) -> ResolvedMarkdownImage {
        if raw_url == "/assets/hero.svg" {
            ResolvedMarkdownImage::themed(
                raw_url.to_owned(),
                "/assets/hero-dark.svg".to_owned(),
                "/assets/hero-light.svg".to_owned(),
            )
        } else {
            ResolvedMarkdownImage::single(raw_url.to_owned())
        }
    }
}

const PROSE: &str = "# Major\n\n### Minor\n\n---\n\n![plain](/p.png) ![hero](/assets/hero.svg)\n";

#[test]
fn prose_defaults_and_slot_overrides_apply_to_headings_rules_and_images() {
    let (surface, _backend) = mount(720.0, || {
        provide_markdown_host_context(MarkdownHostContext::new(ThemedImages));
        MarkdownView::new(PROSE.to_owned())
    });
    let store = surface.store();
    let headings = by_slot(store, "md-heading");
    assert_eq!(
        padding_top(store, headings[0]),
        Length::points(10.0),
        "H1 py-2.5"
    );
    assert_eq!(
        padding_top(store, headings[1]),
        Length::points(4.0),
        "H3 py-1"
    );
    let rule = first_slot(store, "md-thematic-break");
    assert_eq!(
        store.try_row::<Layout>(rule).unwrap().margin_top(),
        Length::points(6.0)
    );
    let images = by_slot(store, "md-image");
    assert_eq!(images.len(), 2);
    let plain = store.try_row::<Visual>(images[0]).unwrap();
    assert_eq!(plain.border_width(), 1.0, "bordered raster image");
    let themed = store.try_row::<Visual>(images[1]).unwrap();
    assert_eq!(themed.border_width(), 0.0, "themed SVGs stay borderless");
    assert_eq!(themed.border_radius(), 0.0);

    let (surface, _backend) = mount(720.0, || {
        provide_markdown_host_context(MarkdownHostContext::new(ThemedImages));
        MarkdownView::new(PROSE.to_owned()).slots(MarkdownProseSlots {
            heading: tw!("py-8"),
            thematic_break: tw!("my-8"),
            image: tw!("p-2 border-2"),
            ..Default::default()
        })
    });
    let store = surface.store();
    for h in by_slot(store, "md-heading") {
        assert_eq!(
            padding_top(store, h),
            Length::points(32.0),
            "slot beats level default"
        );
    }
    let rule = first_slot(store, "md-thematic-break");
    assert_eq!(
        store.try_row::<Layout>(rule).unwrap().margin_top(),
        Length::points(32.0)
    );
    for img in by_slot(store, "md-image") {
        assert_eq!(padding_top(store, img), Length::points(8.0));
        assert_eq!(store.try_row::<Visual>(img).unwrap().border_width(), 2.0);
    }
}

fn code_block(highlight_lines: Vec<usize>) -> CodeBlock {
    CodeBlock {
        lang: Some("rust".to_owned()),
        title: None,
        code: "let a = 1;\nlet b = 2;".to_owned(),
        highlight_lines,
        show_line_numbers: true,
        live: false,
        meta: String::new(),
        highlighted: nativeview_mdx::HighlightedCode::new(),
        line: 1,
    }
}

#[test]
fn code_block_state_variants_and_slot_overrides_win_over_defaults() {
    let tv = tokens();
    let (mut surface, mut backend) = mount(720.0, || {
        CodeBlockView::new(code_block(vec![2]), "d".into())
    });
    let store = surface.store();
    let copy = first_slot(store, "md-code-copy");
    assert_eq!(bg(store, copy), tv.color(SemanticColor::Surface));
    assert_eq!(border_color(store, copy), tv.color(SemanticColor::Border));
    let markers = by_slot(store, "md-code-line-marker");
    assert_eq!(
        bg(store, markers[0]).a,
        0,
        "plain line marker is transparent"
    );
    assert_eq!(
        bg(store, markers[1]),
        tv.color(SemanticColor::AccentForeground)
    );
    let lines = by_slot(store, "md-code-line");
    assert_eq!(bg(store, lines[1]), tv.color(SemanticColor::Accent));
    press(&mut surface, copy);
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit copied");
    let store = surface.store();
    assert_eq!(
        bg(store, copy),
        tv.color(SemanticColor::Accent),
        "copied fill"
    );
    assert_eq!(
        border_color(store, copy),
        tv.color(SemanticColor::AccentBorder)
    );

    let (mut surface, mut backend) = mount(720.0, || {
        CodeBlockView::new(code_block(vec![2]), "o".into()).slots(CodeBlockSlots {
            copy_button: tw!("bg-primary border-destructive"),
            line_marker: tw!("bg-destructive"),
            ..Default::default()
        })
    });
    let store = surface.store();
    let copy = first_slot(store, "md-code-copy");
    assert_eq!(bg(store, copy), tv.color(SemanticColor::Primary));
    assert_eq!(
        border_color(store, copy),
        tv.color(SemanticColor::Destructive)
    );
    for m in by_slot(store, "md-code-line-marker") {
        assert_eq!(bg(store, m), tv.color(SemanticColor::Destructive));
    }
    press(&mut surface, copy);
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit copied");
    let store = surface.store();
    assert_eq!(
        bg(store, copy),
        tv.color(SemanticColor::Primary),
        "override wins when copied"
    );
}

#[test]
fn note_callout_uses_accent_border_tokens() {
    let tv = tokens();
    let (surface, _backend) = mount(720.0, || {
        CalloutView::new(CalloutKind::Note, None, Vec::new(), "n".into())
    });
    let store = surface.store();
    let root = first_slot(store, "md-callout");
    assert_eq!(bg(store, root), tv.color(SemanticColor::Accent));
    assert_eq!(
        border_color(store, root),
        tv.color(SemanticColor::AccentBorder)
    );
    let accent = first_slot(store, "md-callout-accent");
    assert_eq!(bg(store, accent), tv.color(SemanticColor::AccentBorder));
    let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::LIGHT);
    assert_eq!(
        tv.color(SemanticColor::AccentBorder),
        theme.status.accent.border,
        "accent-border token bridges `status.accent.border`"
    );
}

#[test]
fn theme_provider_signal_updates_restyle_every_component_in_place() {
    let holder: Rc<RefCell<Option<LocalSignal<MarkdownRecipeTheme>>>> = Rc::default();
    let holder_in = Rc::clone(&holder);
    let src = "Para\n\n```rust\nlet x = 1;\n```\n\n:::callout{kind=\"tip\"}\nBody\n:::\n";
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let md_theme = LocalSignal::new(MarkdownRecipeTheme::new());
        *holder_in.borrow_mut() = Some(md_theme);
        let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::LIGHT);
        ThemeProvider::new().theme(theme).children(
            MarkdownThemeProvider::new()
                .theme(move || md_theme.get())
                .children((
                    MarkdownView::new(src.to_owned()),
                    MarkdownInput::new()
                        .initial_mode(MarkdownInputMode::Write)
                        .id_prefix("ed".to_owned()),
                )),
        )
    });
    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("frame 1");
    let slots = [
        "md-paragraph",
        "md-code-block",
        "md-callout",
        "md-input-toolbar",
    ];
    let before: Vec<NodeId> = slots
        .iter()
        .map(|s| first_slot(surface.store(), s))
        .collect();
    for &id in &before {
        assert_ne!(padding_top(surface.store(), id), Length::points(28.0));
    }

    let md_theme = holder.borrow().expect("theme signal");
    surface.in_root_scope(|| {
        md_theme.set(
            MarkdownRecipeTheme::new()
                .extend_prose(|_, s| {
                    s.paragraph = core::mem::take(&mut s.paragraph).merge(tw!("pt-7"))
                })
                .extend_code_block(|_, s| s.root = core::mem::take(&mut s.root).merge(tw!("pt-7")))
                .extend_callout(|_, s| s.root = core::mem::take(&mut s.root).merge(tw!("pt-7")))
                .extend_input(|_, s| {
                    s.toolbar = core::mem::take(&mut s.toolbar).merge(tw!("pt-7"))
                }),
        );
    });
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("frame 2");
    let after: Vec<NodeId> = slots
        .iter()
        .map(|s| first_slot(surface.store(), s))
        .collect();
    assert_eq!(before, after, "restyled in place, never remounted");
    for (slot, &id) in slots.iter().zip(&after) {
        assert_eq!(
            padding_top(surface.store(), id),
            Length::points(28.0),
            "{slot}"
        );
    }
}
