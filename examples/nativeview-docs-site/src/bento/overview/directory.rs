//! Compact, scannable 2-column module directory below the featured showcase: a [`FilterBar`]
//! (search + category [`TabView`]) over a hairline-divided [`SpanGrid`] table of every module.
//!
//! Every row is server-rendered with its `<a href>` so all modules stay crawlable; filtering only
//! toggles `display`, which keeps hydration and DOM identity stable.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::primitives::module::part;
use nativeview_docs::tokens::{card_radius, layer_state, press_ms, surface, text};
use nativeview_docs::{
    FilterBar, SpanGrid, SurfaceCard, TabItem, TabView, ZoomNodeExt, module_zoom_key,
    try_use_docs_state,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaLive, CursorKind, Display, Overflow, WhiteSpace};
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

/// Categorized, searchable 2-column directory table of every documented module.
#[component]
pub fn ModulesDirectory() -> impl View {
    let catalog = Rc::new(ModuleCatalog::current());
    let filter = Filter {
        category: LocalSignal::new(None),
        query: LocalSignal::new(String::new()),
    };
    let total = catalog.modules.len();

    let categories: Vec<TabItem<Option<usize>>> = std::iter::once(TabItem::new(None, "All"))
        .chain(
            catalog
                .categories
                .iter()
                .enumerate()
                .map(|(i, label)| TabItem::new(Some(i), label.clone())),
        )
        .collect();
    let filter_bar = FilterBar::new(
        "modules-directory-filter",
        format!("Search {total} modules by name, crate, or capability…"),
        filter.query,
        TabView::bound("modules-directory", "Module categories", categories, filter.category),
    );

    let rows: Vec<AnyView> = (0..total)
        .map(|i| module_row(Rc::clone(&catalog), i, filter))
        .collect();
    let (empty_catalog, status_catalog, table_catalog) =
        (Rc::clone(&catalog), Rc::clone(&catalog), Rc::clone(&catalog));

    Node::new()
        .test_id("modules-directory")
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().gap(12.0))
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
        .child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    let display = if filter.count(&table_catalog) == 0 {
                        Display::None
                    } else {
                        Display::Flex
                    };
                    TypedStyle::new()
                        .display(display)
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_col()
                        .radius(card_radius(&theme))
                        .border(1.0, theme.border.default)
                        .bg(theme.border.subtle)
                        .overflow_mode(Overflow::Hidden)
                })
                .child(
                    SpanGrid::new(2)
                        .gap(1.0)
                        .build(rows)
                        .test_id("modules-directory-grid"),
                ),
        )
        .child(Show::new(
            move || filter.count(&empty_catalog) == 0,
            move || {
                SurfaceCard::new()
                    .padding(24.0)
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

fn module_row(catalog: Rc<ModuleCatalog>, index: usize, filter: Filter) -> AnyView {
    let entry = &catalog.modules[index];
    let category_label = catalog.categories[entry.category].clone();
    let (title, crate_name, description, badge) = (
        entry.title.clone(),
        entry.crate_name.clone(),
        entry.description.clone(),
        entry.badge.clone(),
    );
    let content_route = entry.content_route();
    let test_id = format!("modules-directory-card-{}", entry.slug);
    let visible = Rc::clone(&catalog);
    let source = format!("modules-directory-{}", entry.slug);
    let dest_key = module_zoom_key(&entry.slug);

    let node = Node::new()
        .test_id(test_id)
        .style(move || {
            let theme = use_theme();
            let display = if filter.shows(&visible, index) {
                Display::Flex
            } else {
                Display::None
            };
            let base = surface::elevated(&theme);
            let hover = layer_state(&theme, theme.state.hover, base);
            let active = layer_state(&theme, theme.state.active, base);
            let focus = theme.border.focus;
            TypedStyle::new()
                .display(display)
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .gap(4.0)
                .padding_xy(14.0, 10.0)
                .bg(base)
                .cursor(CursorKind::Pointer)
                .transition_colors()
                .duration_ms(press_ms(&theme))
                .ease_out()
                .on_hover_with(|p| p.bg(hover))
                .on_active_with(|p| p.bg(active))
                .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-2.0))
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_row()
                        .align_items(FlexAlign::Baseline)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .min_width_px(0.0)
                                .flex_row()
                                .align_items(FlexAlign::Baseline)
                                .gap(8.0),
                        )
                        .child(zoom_part(
                            &source,
                            part::TITLE,
                            false,
                            Text(title.clone()).style(|| {
                                let theme = use_theme();
                                text(theme.typography.ui.size, 600, theme.text.primary)
                            }),
                        ))
                        // `hug_start = false`: in this baseline-aligned row a start
                        // `align-self` would pin the crate to the row top, above the title.
                        .child(zoom_part(
                            &source,
                            part::CRATE,
                            false,
                            Text(crate_name).style(|| {
                                let theme = use_theme();
                                text(theme.typography.caption.size, 500, theme.text.tertiary)
                                    .font_family(theme.typography.code.family.css())
                            }),
                        )),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0)
                                .flex_shrink(0.0),
                        )
                        .child(badge.map(|label| {
                            Text(label).style(|| {
                                let theme = use_theme();
                                text(theme.typography.caption.size, 500, theme.status.accent.text)
                                    .padding_xy(6.0, 1.0)
                                    .radius(999.0)
                                    .bg(theme.status.accent.subtle)
                                    .white_space(WhiteSpace::NoWrap)
                                    .flex_shrink(0.0)
                            })
                        }))
                        .child(Text(category_label).style(|| {
                            let theme = use_theme();
                            text(theme.typography.caption.size, 500, theme.text.tertiary)
                                .flex_shrink(0.0)
                        })),
                ),
        )
        .child(Node::new().with(line_clamp(1)).child(Text(description).style(|| {
            let theme = use_theme();
            text(theme.typography.label.size, 400, theme.text.secondary).line_height_ratio(1.4)
        })));
    AnyView::new(match try_use_docs_state() {
        Some(state) => node.zoom_link(
            state.config().docs_route_for_content(&content_route),
            &title,
            &dest_key,
            &source,
        ),
        None => node,
    })
}
