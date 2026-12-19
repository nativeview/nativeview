//! Code-split lazy section boundaries for Kitchen Sink non-initial demo sections.
//!
//! `Overview` remains in the Primary WASM module so Frame 0 / SSR / initial hydration performs
//! zero extra network fetches. Every other gallery section is wrapped behind
//! [`nativeview_view::define_split_view!`] and [`nativeview_view::LazyView::from_split`]:
//! - On native desktop/mobile and SSR (`not(target_arch = "wasm32")`), every section resolves
//!   synchronously on Frame 0 with zero async overhead.
//! - On `wasm32`, `nativeview-web-pack`'s `wasm-split` pass extracts each section's exclusive
//!   call graph into a lazy `chunk_<section>.<hash>.wasm` loaded on demand.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_ui::use_theme;
use nativeview_view::{define_split_view, view, AnyView, IntoAnyView, LazyView, View};

use crate::sections;
use crate::shell::AppHandle;
use crate::state::GallerySection;

define_split_view!(pub(crate) forms_section, "forms", |handle: AppHandle| {
    view! { sections::forms::FormsSection(handle: handle) }
});

define_split_view!(pub(crate) selection_section, "selection", |handle: AppHandle| {
    view! { sections::selection::SelectionSection(handle: handle) }
});

define_split_view!(pub(crate) overlays_section, "overlays", |handle: AppHandle| {
    view! { sections::overlays::OverlaysSection(handle: handle) }
});

define_split_view!(pub(crate) layout_section, "layout", |handle: AppHandle| {
    view! { sections::layout::LayoutSection(handle: handle) }
});

define_split_view!(pub(crate) motion_section, "motion", |handle: AppHandle| {
    view! { sections::motion::MotionSection(handle: handle) }
});

define_split_view!(pub(crate) vector_section, "vector", |handle: AppHandle| {
    view! { sections::vector::VectorSection(handle: handle) }
});

define_split_view!(pub(crate) markdown_section, "markdown", |handle: AppHandle| {
    view! { sections::markdown::MarkdownSection(handle: handle) }
});

define_split_view!(pub(crate) pocket_money_section, "pocket_money", |handle: AppHandle| {
    view! { sections::pocket_money::PocketMoneySection(handle: handle) }
});

fn section_loading_placeholder(label: &'static str) -> impl View {
    view! {
        Node(
            test_id: "ks-section-loading",
            style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .gap(8.0)
                    .padding(32.0)
                    .radius(theme.radius.lg)
                    .bg(theme.surface.subtle)
                    .border(1.0, theme.border.subtle)
            },
        ) {
            Text(
                format!("Loading {label}…"),
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.body.size)
                        .color(theme.text.secondary)
                },
            )
        }
    }
}

/// Returns a [`LazyView`] for any non-initial [`GallerySection`], with a lightweight loading
/// placeholder fallback on `wasm32` and zero-overhead synchronous mounting on native / SSR.
pub(crate) fn lazy_section(section: GallerySection, handle: AppHandle) -> AnyView {
    let label = section.label();
    let chunk = match section {
        GallerySection::Overview => {
            return view! { sections::overview::OverviewSection(handle: handle) }.into_any_view();
        }
        GallerySection::Forms => forms_section(handle),
        GallerySection::Selection => selection_section(handle),
        GallerySection::Overlays => overlays_section(handle),
        GallerySection::Layout => layout_section(handle),
        GallerySection::Motion => motion_section(handle),
        GallerySection::Vector => vector_section(handle),
        GallerySection::Markdown => markdown_section(handle),
        GallerySection::PocketMoney => pocket_money_section(handle),
    };
    LazyView::from_split(chunk)
        .fallback(move || section_loading_placeholder(label))
        .into_any_view()
}
