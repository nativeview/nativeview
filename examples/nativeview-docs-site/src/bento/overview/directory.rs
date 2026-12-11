//! Module directory below the overview grid: a [`FilterBar`] (search + category [`TabView`]) over
//! a [`SpanGrid`] of [`SurfaceCard`] module cards.
//!
//! Every card is server-rendered with its `<a href>` so all modules stay crawlable; filtering only
//! toggles `display`, which keeps hydration and DOM identity stable.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::tokens::text;
use nativeview_docs::primitives::module::part;
use nativeview_docs::{
    FilterBar, SpanGrid, SurfaceCard, TabItem, TabView, ZoomNodeExt, module_zoom_key, try_use_docs_state,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, Display};
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, AriaProps, Node, Show, Text, View, component};

use crate::bento::overview::catalog::ModuleCatalog;
use crate::bento::primitives::{line_clamp, zoom_part};

/// Selected category (`None` = all) and search text.
#[derive(Clone, Copy)]
struct Filter {
    category: LocalSignal<Option<usize>>,
    query: LocalSignal<String>,
}

impl Filter {
    /// Tracks both signals and applies them to `catalog`.
    fn count(self, catalog: &ModuleCatalog) -> usize {
        let category = self.category.get();
        self.query.with(|q| catalog.count(category, q))
    }

    fn shows(self, catalog: &ModuleCatalog, index: usize) -> bool {
        let category = self.category.get();
        self.query.with(|q| catalog.matches(index, category, q))
    }
}

/// Categorized, searchable directory of every documented module.
#[component]
pub fn ModulesDirectory() -> impl View {
    let catalog = Rc::new(ModuleCatalog::current());
    let filter = Filter {
        category: LocalSignal::new(None),
        query: LocalSignal::new(String::new()),
    };
    let total = catalog.modules.len();

    // Per-category counts live in the sidebar and the status line; the tabs stay one row wide.
    let categories: Vec<TabItem<Option<usize>>> = std::iter::once(TabItem::new(None, "All"))
        .chain(catalog.categories.iter().enumerate().map(|(i, label)| TabItem::new(Some(i), label.clone())))
        .collect();
    let filter_bar = FilterBar::new(
        "modules-directory-filter",
        format!("Search {total} modules by name, crate, or capability…"),
        filter.query,
        TabView::bound("modules-directory", "Module categories", categories, filter.category),
    );

    let cards: Vec<AnyView> = (0..total).map(|i| module_card(Rc::clone(&catalog), i, filter)).collect();
    let (empty_catalog, status_catalog) = (Rc::clone(&catalog), Rc::clone(&catalog));

    Node::new()
        .test_id("modules-directory")
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().gap(14.0))
        .child(filter_bar.build())
        .child(
            Node::new()
                .test_id("modules-directory-status")
                .aria(AriaProps::new().live(AriaLive::Polite))
                .child(Text(move || status_line(&status_catalog, filter)).style(|| {
                    let theme = use_theme();
                    text(theme.typography.label.size, 500, theme.text.tertiary)
                })),
        )
        .child(SpanGrid::new(2).gap(12.0).build(cards).test_id("modules-directory-grid"))
        .child(Show::new(
            move || filter.count(&empty_catalog) == 0,
            move || {
                SurfaceCard::new()
                    .padding(28.0)
                    .node()
                    .test_id("modules-directory-empty")
                    .child(Text("No module matches this search. Try a capability such as “camera”, “storage”, or “gesture”.").style(|| {
                        let theme = use_theme();
                        text(theme.typography.ui.size, 400, theme.text.secondary)
                    }))
            },
        ))
}

fn status_line(catalog: &ModuleCatalog, filter: Filter) -> String {
    let n = filter.count(catalog);
    let noun = if n == 1 { "module" } else { "modules" };
    let scope = filter
        .category
        .get()
        .and_then(|c| catalog.categories.get(c))
        .map(|c| format!(" in {c}"))
        .unwrap_or_default();
    filter.query.with(|q| {
        let q = q.trim();
        if q.is_empty() {
            format!("{n} {noun}{scope}")
        } else {
            format!("{n} {noun}{scope} matching “{q}”")
        }
    })
}

fn module_card(catalog: Rc<ModuleCatalog>, index: usize, filter: Filter) -> AnyView {
    let entry = &catalog.modules[index];
    let category_label = catalog.categories[entry.category].clone();
    let (title, crate_name, description) = (entry.title.clone(), entry.crate_name.clone(), entry.description.clone());
    let content_route = entry.content_route();
    let test_id = format!("modules-directory-card-{}", entry.slug);
    let visible = Rc::clone(&catalog);
    let card = SurfaceCard::new().interactive().padding(14.0);
    let source = format!("modules-directory-{}", entry.slug);
    let dest_key = module_zoom_key(&entry.slug);

    let node = Node::new()
            .test_id(test_id)
            .style(move || {
                let display = if filter.shows(&visible, index) { Display::Flex } else { Display::None };
                card.style(&use_theme()).flex_col().display(display)
            })
            .child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::Baseline)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(10.0),
                    )
                    .child(zoom_part(&source, part::TITLE, false, Text(title.clone()).style(|| {
                        let theme = use_theme();
                        text(theme.typography.ui.size + 1.0, 600, theme.text.primary)
                    })))
                    .child(Text(category_label).style(|| {
                        let theme = use_theme();
                        text(theme.typography.caption.size, 500, theme.text.tertiary).flex_shrink(0.0)
                    })),
            )
            .child(zoom_part(&source, part::CRATE, true, Text(crate_name).style(|| {
                let theme = use_theme();
                text(theme.typography.caption.size, 500, theme.status.accent.text)
                    .font_family(theme.typography.code.family.css())
            })))
            .child(Node::new().with(line_clamp(3)).child(Text(description).style(|| {
                let theme = use_theme();
                text(theme.typography.label.size, 400, theme.text.secondary).line_height_ratio(1.45)
            })));
    AnyView::new(match try_use_docs_state() {
        Some(state) => node.zoom_link(state.config().docs_route_for_content(&content_route), &title, &dest_key, &source),
        None => node,
    })
}
