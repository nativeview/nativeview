//! `/demos` catalog index: editorial gallery with instant search (`/` focus, `Escape` clear),
//! responsive category rail + full applications links, and hybrid hover-to-wake cards.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_demos::{DEMOS, DemoCategory, DemoSpec, search_demos};
use nativeview_docs::shell::icons;
use nativeview_docs::tokens::{
    active_fill, card_radius, control, control_radius, icon, quiet_row, row_radius, surface,
};
use nativeview_docs::{SpanGrid, focusable_mod, use_docs_state};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    AriaCurrent, AriaRole, CursorKind, Display, FlexWrap, PointerEvents, WhiteSpace,
};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{NativeTextInput, accent_indicator, use_theme, with_input_states};
use nativeview_view::{AnyView, AriaProps, Match, Node, Show, Text, View, component};

use crate::demos::card::{DemoGalleryCard, FULL_APP_LINKS, FullAppLink, full_app_card};
use crate::landing::{SiteFooter, typo};

const SEARCH_INPUT_ID: &str = "demos-search-input";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CatalogFilter {
    All,
    Category(DemoCategory),
    FullApps,
}

impl CatalogFilter {
    fn slug(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Category(cat) => cat.slug(),
            Self::FullApps => "full-apps",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Category(cat) => cat.label(),
            Self::FullApps => "Full Apps",
        }
    }
}

const RAIL_FILTERS: &[CatalogFilter] = &[
    CatalogFilter::All,
    CatalogFilter::Category(DemoCategory::Search),
    CatalogFilter::Category(DemoCategory::SheetsAndOverlays),
    CatalogFilter::Category(DemoCategory::CardsAndDeck),
    CatalogFilter::Category(DemoCategory::ControlsAndDials),
    CatalogFilter::Category(DemoCategory::ShadersAndCanvas),
    CatalogFilter::Category(DemoCategory::InputsAndForms),
    CatalogFilter::Category(DemoCategory::Motion),
    CatalogFilter::FullApps,
];

#[cfg(all(target_arch = "wasm32", feature = "web"))]
fn focus_dom_search_input() {
    use wasm_bindgen::JsCast;
    if let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(SEARCH_INPUT_ID))
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
    {
        let _ = el.focus();
    }
}

#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
fn focus_dom_search_input() {}

fn matching_demos(filter: CatalogFilter, query: &str) -> Vec<&'static DemoSpec> {
    if matches!(filter, CatalogFilter::FullApps) {
        return Vec::new();
    }
    let searched = search_demos(query);
    match filter {
        CatalogFilter::All => searched,
        CatalogFilter::Category(cat) => searched
            .into_iter()
            .filter(|spec| spec.category == cat)
            .collect(),
        CatalogFilter::FullApps => Vec::new(),
    }
}

fn matching_full_apps(filter: CatalogFilter, query: &str) -> Vec<&'static FullAppLink> {
    if !matches!(filter, CatalogFilter::All | CatalogFilter::FullApps) {
        return Vec::new();
    }
    let q = query.trim();
    if q.is_empty() {
        return FULL_APP_LINKS.iter().collect();
    }
    FULL_APP_LINKS
        .iter()
        .filter(|app| {
            crate::site::contains_ascii_ci(app.title, q)
                || crate::site::contains_ascii_ci(app.tagline, q)
                || crate::site::contains_ascii_ci(app.id, q)
        })
        .collect()
}

fn catalog_search_field(
    query: LocalSignal<String>,
    focus_search: LocalSignal<bool>,
    search_focused: LocalSignal<bool>,
) -> Node {
    const HEIGHT: f32 = 36.0;
    const ICON_PX: f32 = 14.0;
    const ICON_INSET: f32 = 10.0;
    const TEXT_INSET_START: f32 = ICON_INSET + ICON_PX + 8.0;
    const CLEAR_PX: f32 = 24.0;
    const CLEAR_INSET: f32 = 6.0;

    let input = NativeTextInput::new()
        .id(SEARCH_INPUT_ID)
        .test_id(SEARCH_INPUT_ID)
        .accessibility_role(AriaRole::SearchBox)
        .accessibility_label("Search demos")
        .placeholder("Search demos, primitives, or categories…")
        .value(move || query.get())
        .autofocus(move || focus_search.get())
        .nv_style(move || {
            let theme = use_theme();
            let bg = surface::elevated(&theme);
            Some(with_input_states(
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .height_px(HEIGHT)
                    .padding_left(TEXT_INSET_START)
                    .padding_right(CLEAR_INSET + CLEAR_PX + 4.0)
                    .radius(control_radius(&theme))
                    .border(1.0, theme.border.default)
                    .bg(bg)
                    .color(theme.text.primary)
                    .font_size(theme.typography.ui.size),
                &theme,
                bg,
                false,
                false,
            ))
        })
        .on_change(move |next: String| query.set(next))
        .on_focus(move |()| search_focused.set(true))
        .on_blur(move |()| {
            search_focused.set(false);
            focus_search.set(false);
        })
        .on_key_down(Rc::new(move |cx| {
            if matches!(cx.event().key(), "Escape" | "Esc") && !query.peek().is_empty() {
                cx.stop_propagation();
                query.set(String::new());
            }
        }));

    let glyph_top = (HEIGHT - ICON_PX) * 0.5;
    let clear_top = (HEIGHT - CLEAR_PX) * 0.5;

    Node::new()
        .style(
            TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .max_width_px(360.0)
                .flex_row()
                .align_items(FlexAlign::Center),
        )
        .child(input)
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(ICON_INSET)
                        .inset_top_px(glyph_top)
                        .pointer_events(PointerEvents::None),
                )
                .child(icon(icons::SEARCH, ICON_PX, |t| t.text.tertiary)),
        )
        .child(Show::new(
            move || !query.get().is_empty(),
            move || {
                Node::new()
                    .test_id("demos-search-clear")
                    .aria(AriaProps::new().role(AriaRole::Button).label("Clear search"))
                    .with(focusable_mod())
                    .style(move || {
                        quiet_row(&use_theme())
                            .position_absolute()
                            .inset_right_px(CLEAR_INSET)
                            .inset_top_px(clear_top)
                            .width_px(CLEAR_PX)
                            .height_px(CLEAR_PX)
                            .justify_content(FlexJustify::Center)
                    })
                    .on_press(move |_| query.set(String::new()))
                    .child(icon(icons::X, ICON_PX, |t| t.text.secondary))
            },
        ))
        .child(Show::new(
            move || query.get().is_empty() && !search_focused.get(),
            || {
                Node::new()
                    .style(
                        TypedStyle::new()
                            .position_absolute()
                            .inset_right_px(8.0)
                            .pointer_events(PointerEvents::None),
                    )
                    .child(Text("/").style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .font_weight(500)
                            .color(theme.text.tertiary)
                            .padding_xy(5.0, 1.0)
                            .radius(4.0)
                            .bg(surface::sidebar(&theme))
                            .border(1.0, theme.border.default)
                    }))
            },
        ))
}

fn category_rail_button(
    filter_opt: CatalogFilter,
    active_filter: LocalSignal<CatalogFilter>,
) -> AnyView {
    let is_selected = move || active_filter.get() == filter_opt;
    AnyView::new(
        Node::new()
            .test_id(format!("demos-cat-{}", filter_opt.slug()))
            .aria(
                AriaProps::new()
                    .role(AriaRole::Button)
                    .label(filter_opt.label())
                    .current(move || is_selected().then_some(AriaCurrent::True)),
            )
            .with(focusable_mod())
            .on_press(move |_| active_filter.set(filter_opt))
            .style(move || {
                let theme = use_theme();
                let active = is_selected();
                let mut st = quiet_row(&theme)
                    .width_pct(100.0)
                    .justify_content(FlexJustify::FlexStart)
                    .padding_xy(10.0, 7.0)
                    .gap(8.0)
                    .radius(row_radius(&theme))
                    .cursor(CursorKind::Pointer)
                    .bg(if active {
                        active_fill(&theme)
                    } else {
                        ColorRgba::TRANSPARENT
                    })
                    .at(
                        MediaQuery::max_width(959),
                        RowPatch::new()
                            .width_auto()
                            .padding_xy(10.0, 6.0)
                            .border(
                                1.0,
                                if active {
                                    theme.border.strong
                                } else {
                                    theme.border.default
                                },
                            ),
                    );
                if active {
                    let fill = active_fill(&theme);
                    st = st.on_hover_with(|p| p.bg(fill));
                }
                st
            })
            .child(Show::new(is_selected, || {
                Node::new().style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(0.0)
                        .inset_top_px(6.0)
                        .inset_bottom_px(6.0)
                        .width_px(2.0)
                        .radius(1.0)
                        .bg(accent_indicator(&theme))
                        .at(
                            MediaQuery::max_width(959),
                            RowPatch::new().display(Display::None),
                        )
                })
            }))
            .child(Text(filter_opt.label()).style(move || {
                let theme = use_theme();
                let active = is_selected();
                typo::small(&theme)
                    .font_weight(if active { 600 } else { 400 })
                    .white_space(WhiteSpace::NoWrap)
                    .color(if active {
                        theme.text.primary
                    } else {
                        theme.text.secondary
                    })
            })),
    )
}

/// Full-bleed Demos catalog page rendered at `/demos`.
#[component]
pub fn DemosCatalogPage() -> impl View {
    let state = use_docs_state();
    let base_path = state.config().base_path;

    let query = LocalSignal::new(String::new());
    let active_filter = LocalSignal::new(CatalogFilter::All);
    let focus_search = LocalSignal::new(false);
    let search_focused = LocalSignal::new(false);

    let outer_style = TypedStyle::new()
        .width_pct(100.0)
        .max_width_px(1180.0)
        .flex_col()
        .padding_xy(32.0, 48.0)
        .gap(40.0)
        .at(
            MediaQuery::max_width(959),
            RowPatch::new().padding_xy(16.0, 28.0).gap(28.0),
        );

    let header_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .justify_content(FlexJustify::SpaceBetween)
        .align_items(FlexAlign::FlexEnd)
        .flex_wrap(FlexWrap::Wrap)
        .gap(20.0);

    let split_style = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .flex_row()
        .align_items(FlexAlign::FlexStart)
        .gap(24.0)
        .at(
            MediaQuery::max_width(959),
            RowPatch::new().flex_col().gap(20.0),
        );

    let rail_style = TypedStyle::new()
        .width_px(212.0)
        .flex_shrink(0.0)
        .flex_col()
        .gap(2.0)
        .at(
            MediaQuery::max_width(959),
            RowPatch::new()
                .width_pct(100.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .gap(6.0),
        );

    let rail_buttons: Vec<AnyView> = RAIL_FILTERS
        .iter()
        .copied()
        .map(|f| category_rail_button(f, active_filter))
        .collect();

    let results_key = move || (active_filter.get(), query.get());

    Node::new()
        .test_id("demos-catalog-page")
        .global_key_target(move || state.active_route().as_str() == "/demos")
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.in_text_input() || ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                return;
            }
            if state.with_untracked(|s| s.search_open) {
                return;
            }
            if ev.key() == "/" && !search_focused.peek() {
                cx.prevent_default();
                cx.stop_propagation();
                focus_search.set(true);
                focus_dom_search_input();
            } else if matches!(ev.key(), "Escape" | "Esc") && !query.peek().is_empty() {
                cx.prevent_default();
                cx.stop_propagation();
                query.set(String::new());
            }
        })
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .align_items(FlexAlign::Center)
                .bg(theme.surface.canvas)
                .color(theme.text.primary)
        })
        .child(
            Node::new()
                .style(outer_style)
                .child(
                    Node::new()
                        .test_id("demos-header")
                        .style(header_style)
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_col().gap(10.0).max_width_px(640.0))
                                .child(
                                    Node::new()
                                        .test_id("demos-hero-h1")
                                        .aria(AriaProps::new().role(AriaRole::Heading).level(1))
                                        .child(Text("Demos").style(move || typo::h1(&use_theme()))),
                                )
                                .child(
                                    Text("Interactive cross-platform demos built from Native View primitives. Hover or focus a card to interact inline, or open the studio for viewport, slow-motion, and source inspection.")
                                        .style(move || typo::body(&use_theme())),
                                ),
                        )
                        .child(catalog_search_field(query, focus_search, search_focused)),
                )
                .child(
                    Node::new()
                        .style(split_style)
                        .child(
                            Node::new()
                                .test_id("demos-category-rail")
                                .aria(
                                    AriaProps::new()
                                        .role(AriaRole::Navigation)
                                        .label("Demo categories"),
                                )
                                .style(rail_style)
                                .children(rail_buttons),
                        )
                        .child(
                            Node::new()
                                .test_id("demos-results")
                                .style(
                                    TypedStyle::new()
                                        .flex_grow(1.0)
                                        .min_width_px(0.0)
                                        .width_pct(100.0)
                                        .flex_col()
                                        .gap(32.0),
                                )
                                .child(Match::new(
                                    results_key,
                                    move |(filter, q): &(CatalogFilter, String)| {
                                        let demos = matching_demos(*filter, q);
                                        let apps = matching_full_apps(*filter, q);
                                        let show_apps = !apps.is_empty()
                                            && (matches!(filter, CatalogFilter::FullApps)
                                                || (matches!(filter, CatalogFilter::All)
                                                    && (!q.trim().is_empty() || !DEMOS.is_empty())));

                                        if demos.is_empty() && !show_apps {
                                            return AnyView::new(empty_results_view(
                                                query,
                                                active_filter,
                                            ));
                                        }

                                        let mut sections: Vec<AnyView> = Vec::new();
                                        if !demos.is_empty() {
                                            let cards: Vec<AnyView> = demos
                                                .into_iter()
                                                .map(|spec| AnyView::new(DemoGalleryCard::new(spec)))
                                                .collect();
                                            sections.push(AnyView::new(
                                                Node::new()
                                                    .test_id("demos-grid")
                                                    .style(TypedStyle::new().width_pct(100.0))
                                                    .child(
                                                        SpanGrid::new(2)
                                                            .gap(16.0)
                                                            .collapse_below(767)
                                                            .build(cards),
                                                    ),
                                            ));
                                        }

                                        if show_apps {
                                            let app_cards: Vec<AnyView> = apps
                                                .into_iter()
                                                .map(|app| full_app_card(&base_path, app))
                                                .collect();
                                            sections.push(AnyView::new(
                                                Node::new()
                                                    .test_id("demos-full-apps-section")
                                                    .style(
                                                        TypedStyle::new()
                                                            .width_pct(100.0)
                                                            .flex_col()
                                                            .gap(16.0),
                                                    )
                                                    .child(
                                                        Node::new()
                                                            .aria(
                                                                AriaProps::new()
                                                                    .role(AriaRole::Heading)
                                                                    .level(2),
                                                            )
                                                            .child(Text("Full applications").style(
                                                                move || typo::h2(&use_theme()),
                                                            )),
                                                    )
                                                    .child(
                                                        SpanGrid::new(2)
                                                            .gap(16.0)
                                                            .collapse_below(767)
                                                            .build(app_cards),
                                                    ),
                                            ));
                                        }

                                        AnyView::new(
                                            Node::new()
                                                .style(
                                                    TypedStyle::new()
                                                        .width_pct(100.0)
                                                        .flex_col()
                                                        .gap(32.0),
                                                )
                                                .children(sections),
                                        )
                                    },
                                )),
                        ),
                )
                .child(SiteFooter::new()),
        )
}

fn empty_results_view(
    query: LocalSignal<String>,
    active_filter: LocalSignal<CatalogFilter>,
) -> Node {
    Node::new()
        .test_id("demos-empty-state")
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .gap(12.0)
                .padding_xy(24.0, 48.0)
                .radius(card_radius(&theme))
                .border(1.0, theme.border.default)
                .bg(surface::elevated(&theme))
        })
        .child(Text("No demos match your current filter.").style(move || typo::body(&use_theme())))
        .child(
            Node::new()
                .test_id("demos-clear-filters")
                .aria(AriaProps::new().role(AriaRole::Button).label("Clear filters"))
                .with(focusable_mod())
                .style(move || {
                    let theme = use_theme();
                    control(&theme, surface::sidebar(&theme)).padding_xy(12.0, 6.0)
                })
                .on_press(move |_| {
                    query.set(String::new());
                    active_filter.set(CatalogFilter::All);
                })
                .child(Text("Clear filters").style(move || {
                    let theme = use_theme();
                    typo::small(&theme)
                        .font_weight(500)
                        .color(theme.text.primary)
                })),
        )
}
