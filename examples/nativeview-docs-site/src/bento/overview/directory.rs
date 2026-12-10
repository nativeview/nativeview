//! Interactive module directory below the overview grid: category tabs with a spring-sliding
//! active pill (`layout_id`), instant search, and a two-column card grid.
//!
//! Every card is server-rendered with its `<a href>` so all modules stay crawlable; filtering only
//! toggles `display`, which keeps hydration and DOM identity stable.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{navigate_to, try_use_docs_state};
use nativeview_motion::projection::{SharedElementConfig, SharedLayer, layout_id_modifier};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::GridTrack;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    AlignSelf, AriaLive, AriaRole, AriaTriState, Display, FlexWrap, Layout,
};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{TextInput, link_href_modifier, use_theme};
use nativeview_view::{
    AnyView, AriaProps, Node, OptProp, OptTextProp, Show, Text, TextProp, View, component,
};

use crate::bento::BentoPalette;
use crate::bento::overview::ACCENT;
use crate::bento::overview::catalog::ModuleCatalog;
use crate::bento::primitives::line_clamp;

/// Shared `layout_id` of the active category pill.
const TAB_PILL_LAYOUT_ID: &str = "modules-cat-tab";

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

    let cards: Vec<AnyView> = (0..catalog.modules.len())
        .map(|i| module_card(Rc::clone(&catalog), i, filter))
        .collect();
    let empty_catalog = Rc::clone(&catalog);
    let status_catalog = Rc::clone(&catalog);

    let mut single_col = RowPatch::new();
    single_col.set(Layout::DISPLAY, Display::Flex);
    let single_col = single_col.flex_col();

    Node::new()
        .test_id("modules-directory")
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().gap(14.0))
        .child(category_tabs(&catalog, filter))
        .child(search_field(catalog.modules.len(), filter))
        .child(
            Node::new()
                .test_id("modules-directory-status")
                .aria(AriaProps::new().live(AriaLive::Polite))
                .child(Text(move || status_line(&status_catalog, filter)).style(|| {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    TypedStyle::new().font_size(12.5).font_weight(500).color(p.ink_subtle)
                })),
        )
        .child(
            Node::new()
                .test_id("modules-directory-grid")
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .display(Display::Grid)
                        .grid_cols(vec![GridTrack::minmax_zero_fr(1.0); 2])
                        .gap(12.0)
                        .at(MediaQuery::max_width(639), single_col),
                )
                .children(cards),
        )
        .child(Show::new(
            move || filter.count(&empty_catalog) == 0,
            move || {
                Node::new()
                    .test_id("modules-directory-empty")
                    .style(|| {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        TypedStyle::new()
                            .width_pct(100.0)
                            .padding(28.0)
                            .flex_col()
                            .align_items(FlexAlign::Center)
                            .radius(16.0)
                            .border(1.0, p.border_subtle)
                    })
                    .child(Text("No module matches this search. Try a capability such as “camera”, “storage”, or “gesture”.").style(|| {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        TypedStyle::new().font_size(13.5).color(p.ink_muted)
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

/// `All` plus one tab per sidebar category; the active tab hosts the shared sliding pill.
fn category_tabs(catalog: &ModuleCatalog, filter: Filter) -> Node {
    let tabs: Vec<AnyView> = std::iter::once((None, String::from("All"), catalog.modules.len()))
        .chain(
            catalog
                .categories
                .iter()
                .enumerate()
                .map(|(i, label)| (Some(i), label.clone(), catalog.count(Some(i), ""))),
        )
        .map(|(category, label, count)| category_tab(category, label, count, filter))
        .collect();
    Node::new()
        .test_id("modules-directory-tabs")
        .aria(
            AriaProps::new()
                .role(AriaRole::TabList)
                .label("Module categories"),
        )
        .style(|| {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .gap(4.0)
                .padding(4.0)
                .radius(18.0)
                .bg(p.chip_bg)
                .border(1.0, p.border_subtle)
        })
        .children(tabs)
}

fn category_tab(category: Option<usize>, label: String, count: usize, filter: Filter) -> AnyView {
    let test_id = match category {
        None => String::from("modules-directory-tab-all"),
        Some(i) => format!("modules-directory-tab-{i}"),
    };
    let active = move || filter.category.get() == category;
    let pill = Show::new(active, || {
        Node::new()
            .test_id("modules-directory-tab-pill")
            .with(layout_id_modifier(
                TAB_PILL_LAYOUT_ID,
                SharedElementConfig::new().layer(SharedLayer::InPlace),
            ))
            .style(|| {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, ACCENT);
                TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_left_px(0.0)
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .radius(14.0)
                    .bg(p.ink)
            })
    });
    let label_row = Node::new()
        .style(
            TypedStyle::new()
                .position_relative()
                .flex_row()
                .align_items(FlexAlign::Baseline)
                .gap(6.0),
        )
        .child(Text(label.clone()).style(move || {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            TypedStyle::new()
                .font_size(13.0)
                .font_weight(600)
                .color(if active() { p.canvas } else { p.ink_muted })
        }))
        .child(Text(count.to_string()).style(move || {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            TypedStyle::new()
                .font_size(11.0)
                .font_weight(600)
                .font_family(theme.typography.code.family.css())
                .color(if active() { p.canvas } else { p.ink_subtle })
        }));
    AnyView::new(
        Node::new()
            .test_id(test_id)
            .aria(
                AriaProps::new()
                    .role(AriaRole::Tab)
                    .label(label)
                    .selected(move || {
                        if active() {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        }
                    }),
            )
            .style(
                TypedStyle::new()
                    .position_relative()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .padding_xy(12.0, 7.0)
                    .radius(14.0)
                    .on_hover_with(|patch| patch.opacity(0.85)),
            )
            .on_press(move |_| filter.category.set(category))
            .child(pill)
            .child(label_row),
    )
}

fn search_field(total: usize, filter: Filter) -> AnyView {
    let query = filter.query;
    AnyView::new(
        TextInput::builder()
            .test_id("modules-directory-search")
            .input_type(OptTextProp::Static(Some(Cow::Borrowed("search"))))
            .value(TextProp::Derived(Box::new(move || Cow::Owned(query.get()))))
            .placeholder(OptTextProp::Static(Some(Cow::Owned(format!(
                "Search {total} modules by name, crate, or capability…"
            )))))
            .accessibility_label(OptTextProp::Static(Some(Cow::Borrowed("Search modules"))))
            .nv_style(OptProp::Derived(Box::new(|| {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, ACCENT);
                Some(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .height_px(42.0)
                        .padding_xy(16.0, 8.0)
                        .radius(14.0)
                        .bg(p.tile_top)
                        .border(1.0, p.border)
                        .font_size(14.5)
                        .color(p.ink)
                        .on_focus_with(move |patch| patch.border_color(p.accent_border)),
                )
            })))
            .on_change(Callback::new(move |next: String| query.set(next)))
            .build(),
    )
}

fn module_card(catalog: Rc<ModuleCatalog>, index: usize, filter: Filter) -> AnyView {
    let entry = &catalog.modules[index];
    let category_label = catalog.categories[entry.category].clone();
    let (title, crate_name, description) = (
        entry.title.clone(),
        entry.crate_name.clone(),
        entry.description.clone(),
    );
    let content_route = entry.content_route();
    let test_id = format!("modules-directory-card-{}", entry.slug);
    let visible = Rc::clone(&catalog);

    let mut card = Node::new()
        .test_id(test_id)
        .style(move || {
            let theme = use_theme();
            let p = BentoPalette::resolve(&theme, ACCENT);
            let shown = filter.shows(&visible, index);
            TypedStyle::new()
                .min_width_px(0.0)
                .flex_col()
                .gap(7.0)
                .padding_xy(16.0, 14.0)
                .radius(16.0)
                .squircle()
                .bg(p.tile_top)
                .border(1.0, p.border_subtle)
                .transition_colors()
                .duration_ms(160)
                .on_hover_with(move |patch| patch.border_color(p.accent_border))
                .display(if shown { Display::Flex } else { Display::None })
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
                .child(Text(title.clone()).style(|| {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    TypedStyle::new()
                        .font_size(15.0)
                        .font_weight(650)
                        .letter_spacing(-0.2)
                        .color(p.ink)
                }))
                .child(Text(category_label).style(|| {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    TypedStyle::new()
                        .font_size(11.0)
                        .font_weight(500)
                        .color(p.ink_subtle)
                })),
        )
        .child(
            Node::new()
                .style(|| {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    TypedStyle::new()
                        .align_self(AlignSelf::FlexStart)
                        .flex_row()
                        .padding_xy(7.0, 2.0)
                        .radius(6.0)
                        .bg(p.accent_soft)
                })
                .child(Text(crate_name).style(|| {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    TypedStyle::new()
                        .font_size(11.5)
                        .font_family(theme.typography.code.family.css())
                        .color(p.accent)
                })),
        )
        .child(
            Node::new()
                .with(line_clamp(3))
                .child(Text(description).style(|| {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    TypedStyle::new()
                        .font_size(13.0)
                        .line_height_ratio(1.45)
                        .color(p.ink_muted)
                })),
        );

    if let Some(state) = try_use_docs_state() {
        let config = state.config();
        let href = config.resolve_docs_href(&content_route);
        let route = config.docs_route_for_content(&content_route);
        card = card
            .aria(AriaProps::new().role(AriaRole::Link).label(title))
            .with(link_href_modifier(href))
            .on_press(move |_| navigate_to(state, route.clone()));
    }
    AnyView::new(card)
}
