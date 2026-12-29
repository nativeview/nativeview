//! `⌘K` command palette built on `nativeview_ui::Dialog` and `nativeview_mdx::SearchIndex`:
//! a borderless query field, results grouped under their page, instant keyboard selection, and
//! a key-hint footer.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_mdx::SearchHit;
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, Display, FlexWrap, OverflowWrap};
use nativeview_tables::StylePatchExt;
use nativeview_ui::{
    use_is_apple_platform, use_shortcut, use_theme, Dialog, ModFlags, PhysicalKeyCode, Separator,
    NativeTextInput, ShortcutSpec,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Prop, Show, Text, View};

use crate::render::{focusable_mod, html_data_attrs_static, scroll_y};
use crate::route::DocsRoute;
use crate::search_helpers::search_match_segments;
use crate::search_provider::DocsSearchEntity;
use crate::shell::icons;
use crate::state::{DocsLanguage, DocsState, SearchIndexSource, navigate_to_target, use_docs_state};
use crate::tokens::{
    control_radius, count_badge, eyebrow, icon, kbd, quiet_row, surface, text, COMPACT_MAX_PX,
};

const MAX_SEARCH_HITS: usize = 10;

/// Unified search result row rendered in [`SearchModal`] (pluggable entity/intent hit OR compiled
/// docs/API search hit).
#[derive(Clone, PartialEq)]
enum SearchRow {
    Entity(DocsSearchEntity),
    Doc(SearchHit),
}

fn open_row(state: DocsState, row: &SearchRow) {
    match row {
        SearchRow::Doc(hit) => open_hit(state, hit),
        SearchRow::Entity(entity) => {
            if let Some(cb) = &entity.on_select {
                cb();
            }
            if let Some(raw_route) = &entity.route {
                let route = state.with_untracked(|s| {
                    if s.custom_pages.contains(raw_route) {
                        DocsRoute::new(raw_route)
                    } else {
                        s.localized_route_for_content(raw_route)
                    }
                });
                navigate_to_target(state, Some(route), entity.anchor.clone());
            } else {
                state.close_search();
            }
        }
    }
}

fn entity_row(
    state: DocsState,
    idx: usize,
    count: usize,
    entity: DocsSearchEntity,
    query: &str,
) -> AnyView {
    let is_sel = move || idx == state.search_selected().min(count - 1);
    let tid = format!("docs-search-hit-{idx}");
    let a11y_label = match &entity.subtitle {
        Some(sub) => format!("{} — {sub}", entity.title),
        None => entity.title.clone(),
    };
    let subtitle = entity.subtitle.clone().map(|sub| {
        HighlightedSearchText::new(
            sub,
            query.to_owned(),
            move || use_theme().typography.label.size,
            400,
            move || use_theme().text.secondary,
        )
    });
    let badge = entity.badge.clone().map(count_badge);
    let title = entity.title.clone();
    let row_for_press = SearchRow::Entity(entity);
    AnyView::new(
        Node::new()
            .debug_id(tid.clone())
            .test_id(tid)
            .aria(AriaProps::new().role(AriaRole::Option).label(a11y_label).selected(move || {
                Some(if is_sel() { AriaTriState::True } else { AriaTriState::False })
            }))
            .with(focusable_mod())
            .style(move || {
                let theme = use_theme();
                let (bg, border) = if is_sel() {
                    (theme.status.accent.subtle, theme.status.accent.border)
                } else {
                    (ColorRgba::TRANSPARENT, ColorRgba::TRANSPARENT)
                };
                let hover = theme.state.hover;
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .align_items(FlexAlign::FlexStart)
                    .gap(10.0)
                    .padding_xy(10.0, 8.0)
                    .radius(control_radius(&theme))
                    .bg(bg)
                    .border(1.0, border)
                    .cursor(CursorKind::Pointer)
                    .on_hover_with(|p| if is_sel() { p } else { p.bg(hover) })
            })
            .on_press(move |_| open_row(state, &row_for_press))
            .child(
                Node::new()
                    .style(TypedStyle::new().padding_top(2.0))
                    .child(icon(icons::SEARCH, 15.0, |t| t.text.secondary)),
            )
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0).flex_col().gap(2.0))
                    .child(
                        Node::new()
                            .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0))
                            .child(HighlightedSearchText::new(
                                title,
                                query.to_owned(),
                                move || use_theme().typography.ui.size,
                                500,
                                move || use_theme().text.primary,
                            ))
                            .child(badge),
                    )
                    .child(subtitle),
            )
            .child(Show::new(is_sel, || {
                Node::new()
                    .style(TypedStyle::new().flex_shrink(0.0).padding_top(2.0))
                    .child(icon(icons::ENTER, 14.0, |t| t.text.secondary))
            })),
    )
}

#[component]
fn SearchModalShortcuts() -> impl View {
    let state = use_docs_state();
    let alt_mod = if use_is_apple_platform() { ModFlags::CTRL } else { ModFlags::META };
    for modifier in [ModFlags::PRIMARY, alt_mod] {
        use_shortcut(
            ShortcutSpec::physical(modifier, PhysicalKeyCode::KeyK).allow_in_text_input(),
            move || state.close_search(),
        );
    }
}

/// A hit on a heading section, as opposed to the page itself.
fn is_heading_hit(hit: &SearchHit) -> bool {
    !hit.anchor.is_empty() && hit.section != hit.title
}

/// Orders hits so every page's hits are contiguous (pages in order of their best hit), the page
/// hit first, then heading hits in relevance order. Selection indices follow this display order.
fn group_by_page(hits: Vec<SearchHit>) -> Vec<SearchHit> {
    let mut pages: Vec<(String, Vec<SearchHit>)> = Vec::new();
    for hit in hits {
        match pages.iter_mut().find(|(route, _)| *route == hit.route) {
            Some((_, group)) => group.push(hit),
            None => pages.push((hit.route.clone(), vec![hit])),
        }
    }
    pages
        .into_iter()
        .flat_map(|(_, mut group)| {
            group.sort_by_key(is_heading_hit);
            group
        })
        .collect()
}

/// Renders `text` with case-insensitive query match highlights via [`search_match_segments`].
#[component]
fn HighlightedSearchText(
    text_value: String,
    query: String,
    font_size: Prop<f32>,
    font_weight: u16,
    base_color: Prop<ColorRgba>,
) -> impl View {
    let font_size = font_size.into_copy();
    let base_color = base_color.into_copy();
    let mut raw = Vec::with_capacity(8);
    search_match_segments(&text_value, &query, &mut raw);
    let children: Vec<AnyView> = raw
        .into_iter()
        .map(|(seg, is_match)| {
            let seg = seg.to_owned();
            if is_match {
                AnyView::new(
                    Text(seg)
                        .with(html_data_attrs_static(&[("search-match", "true")]))
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .display(Display::Inline)
                                .font_size(font_size.get())
                                .font_weight(600)
                                .color(theme.text.primary)
                                .bg(theme.status.accent.subtle)
                                .radius(3.0)
                        }),
                )
            } else {
                AnyView::new(Text(seg).style(move || {
                    TypedStyle::new()
                        .display(Display::Inline)
                        .font_size(font_size.get())
                        .font_weight(font_weight)
                        .color(base_color.get())
                }))
            }
        })
        .collect();
    Node::new()
        .style(
            TypedStyle::new()
                .display(Display::Block)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .min_width_px(0.0)
                .overflow_wrap(OverflowWrap::BreakWord),
        )
        .children(children)
}

fn open_hit(state: DocsState, hit: &SearchHit) {
    let route = state.with_untracked(|s| s.localized_route_for_content(&hit.route));
    let anchor = (!hit.anchor.is_empty()).then(|| hit.anchor.clone());
    navigate_to_target(state, Some(route), anchor);
}

/// One result row (`docs-search-hit-<idx>`): page or heading icon, highlighted label, excerpt,
/// and an `↵` hint while selected. Selection repaints instantly (no transition).
fn hit_row(state: DocsState, idx: usize, count: usize, hit: SearchHit, query: &str) -> AnyView {
    let is_sel = move || idx == state.search_selected().min(count - 1);
    let is_heading = is_heading_hit(&hit);
    let label = if is_heading { hit.section.clone() } else { hit.title.clone() };
    let excerpt = (!hit.excerpt.is_empty()).then(|| {
        HighlightedSearchText::new(
            hit.excerpt.clone(),
            query.to_owned(),
            move || use_theme().typography.label.size,
            400,
            move || use_theme().text.secondary,
        )
    });
    let tid = format!("docs-search-hit-{idx}");
    let a11y_label = if is_heading { format!("{label} — {}", hit.title) } else { hit.title.clone() };
    AnyView::new(
        Node::new()
            .debug_id(tid.clone())
            .test_id(tid)
            .aria(AriaProps::new().role(AriaRole::Option).label(a11y_label).selected(move || {
                Some(if is_sel() { AriaTriState::True } else { AriaTriState::False })
            }))
            .with(focusable_mod())
            .style(move || {
                let theme = use_theme();
                let (bg, border) = if is_sel() {
                    (theme.status.accent.subtle, theme.status.accent.border)
                } else {
                    (ColorRgba::TRANSPARENT, ColorRgba::TRANSPARENT)
                };
                let hover = theme.state.hover;
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .align_items(FlexAlign::FlexStart)
                    .gap(10.0)
                    .padding_xy(10.0, 8.0)
                    .radius(control_radius(&theme))
                    .bg(bg)
                    .border(1.0, border)
                    .cursor(CursorKind::Pointer)
                    .on_hover_with(|p| if is_sel() { p } else { p.bg(hover) })
            })
            .on_press(move |_| open_hit(state, &hit))
            .child(
                Node::new()
                    .style(TypedStyle::new().padding_top(2.0))
                    .child(icon(if is_heading { icons::HASH } else { icons::PAGE }, 15.0, |t| t.text.secondary)),
            )
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0).flex_col().gap(2.0))
                    .child(HighlightedSearchText::new(
                        label,
                        query.to_owned(),
                        move || use_theme().typography.ui.size,
                        500,
                        move || use_theme().text.primary,
                    ))
                    .child(excerpt),
            )
            .child(Show::new(is_sel, || {
                Node::new()
                    .style(TypedStyle::new().flex_shrink(0.0).padding_top(2.0))
                    .child(icon(icons::ENTER, 14.0, |t| t.text.secondary))
            })),
    )
}

fn status_placeholder(test_id: &'static str, role: Option<AriaRole>, msg: String) -> AnyView {
    let mut node = Node::new().test_id(test_id).style(
        TypedStyle::new()
            .width_pct(100.0)
            .flex_col()
            .align_items(FlexAlign::Center)
            .gap(4.0)
            .padding_xy(16.0, 36.0),
    );
    if let Some(r) = role {
        node = node.aria(AriaProps::new().role(r).label(msg.clone()));
    }
    AnyView::new(node.child(Text(msg).style(move || {
        let theme = use_theme();
        text(theme.typography.ui.size, 500, theme.text.secondary)
    })))
}

fn error_banner(message: String) -> AnyView {
    AnyView::new(
        Node::new()
            .test_id("docs-search-error")
            .aria(AriaProps::new().role(AriaRole::Status).label(message.clone()))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .padding_xy(10.0, 8.0)
                    .margin_bottom(6.0)
                    .radius(control_radius(&theme))
                    .bg(theme.status.danger.subtle)
                    .border(1.0, theme.status.danger.border)
            })
            .child(Text(message).style(move || {
                let theme = use_theme();
                text(theme.typography.label.size, 500, theme.status.danger.text)
            })),
    )
}

fn results_list(
    state: DocsState,
    rows: Vec<SearchRow>,
    query: &str,
    loading: bool,
    error: Option<&str>,
) -> AnyView {
    let count = rows.len();
    if count == 0 {
        let mut children = Vec::with_capacity(2);
        if let Some(err) = error {
            children.push(error_banner(err.to_owned()));
        }
        children.push(if loading {
            status_placeholder("docs-search-loading", Some(AriaRole::Status), "Searching\u{2026}".into())
        } else {
            let prefix = state.ui_strings().search_empty_prefix;
            status_placeholder("docs-search-empty", None, format!("{prefix} \u{201c}{}\u{201d}", query.trim()))
        });
        return AnyView::new(children);
    }
    let mut views = Vec::with_capacity(count * 2 + 1);
    if let Some(err) = error {
        views.push(error_banner(err.to_owned()));
    }
    let mut last_group: Option<String> = None;
    let mut last_route: Option<String> = None;
    for (idx, row) in rows.into_iter().enumerate() {
        match row {
            SearchRow::Entity(entity) => {
                last_route = None;
                if last_group.as_deref() != Some(entity.group.as_str()) {
                    last_group = Some(entity.group.clone());
                    let heading = entity.group.clone();
                    views.push(AnyView::new(Text(heading).style(move || {
                        eyebrow(&use_theme())
                            .padding_left(10.0)
                            .padding_top(if idx == 0 { 4.0 } else { 12.0 })
                            .padding_bottom(4.0)
                    })));
                }
                views.push(entity_row(state, idx, count, entity, query));
            }
            SearchRow::Doc(hit) => {
                last_group = None;
                if last_route.as_deref() != Some(hit.route.as_str()) {
                    last_route = Some(hit.route.clone());
                    if is_heading_hit(&hit) {
                        let heading = hit.title.clone();
                        views.push(AnyView::new(Text(heading).style(move || {
                            eyebrow(&use_theme())
                                .padding_left(10.0)
                                .padding_top(if idx == 0 { 4.0 } else { 12.0 })
                                .padding_bottom(4.0)
                        })));
                    } else if idx > 0 {
                        views.push(AnyView::new(
                            Node::new().style(TypedStyle::new().height_px(8.0).flex_shrink(0.0)),
                        ));
                    }
                }
                views.push(hit_row(state, idx, count, hit, query));
            }
        }
    }
    AnyView::new(views)
}

/// Modal `⌘K` search palette backed by the compiled binary inverted + trigram search index
/// plus pluggable [`crate::AsyncSearchProvider`] / [`crate::IntentSynonymIndex`] entity hits.
#[component]
pub fn SearchModal() -> impl View {
    let state = use_docs_state();
    let rows_memo = Memo::new(move || {
        if !state.search_open() {
            return Vec::new();
        }
        let entities = state.entity_search_hits(MAX_SEARCH_HITS);
        let docs = group_by_page(state.search_hits(MAX_SEARCH_HITS));
        let mut combined = Vec::with_capacity(entities.len() + docs.len());
        combined.extend(entities.into_iter().map(SearchRow::Entity));
        combined.extend(docs.into_iter().map(SearchRow::Doc));
        combined
    });

    Dialog::new(move || state.search_open())
        .accessibility_label("Search documentation")
        .previous_focus("docs-search-trigger")
        .close_on_escape(true)
        .close_on_backdrop(true)
        .test_id("docs-search-dialog")
        .nv_style(move || {
            state.search_open().then(|| {
                TypedStyle::new()
                    .min_width_px(0.0)
                    .width_px(640.0)
                    .max_width_pct(92.0)
                    .padding(0.0)
                    .gap(0.0)
                    .radius(use_theme().radius.xl)
            })
        })
        .on_close(move |()| state.close_search())
        .children(move || {
            let results_body = Match::new(
                move || {
                    (
                        state.search_query(), state.search_index_source(),
                        state.signals.api_index_rev().get(), state.signals.entity_search_rev().get(),
                        state.entity_search_loading(), state.entity_search_error(),
                        state.language(), state.locale(),
                    )
                },
                move |(query, _, _, _, loading, error, _, _): &(
                    String, SearchIndexSource, u64, u64, bool, Option<String>, DocsLanguage, String,
                )| results_list(state, rows_memo.get(), query, *loading, error.as_deref()),
            );

            (
                SearchModalShortcuts::new(),
                Node::new()
                    .test_id("docs-search-body")
                    .style(TypedStyle::new().width_pct(100.0).flex_col())
                    .child(
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).flex_row().align_items(FlexAlign::Center).gap(10.0).padding_xy(16.0, 6.0))
                            .child(icon(icons::SEARCH, 18.0, |t| t.text.secondary))
                            .child(
                                NativeTextInput::new()
                                    .id("docs-search-input")
                                    .test_id("docs-search-input")
                                    .accessibility_role(AriaRole::SearchBox)
                                    .accessibility_label("Search documentation query")
                                    .aria_controls("docs-search-results")
                                    .aria_activedescendant(move || {
                                        let count = rows_memo.with(Vec::len);
                                        (count > 0).then(|| {
                                            format!("docs-search-hit-{}", state.search_selected().min(count - 1))
                                        })
                                    })
                                    .autofocus(move || state.search_open())
                                    .placeholder(move || state.ui_strings().search_placeholder)
                                    .value(move || state.search_query())
                                    .nv_style(move || {
                                        let theme = use_theme();
                                        Some(
                                            TypedStyle::new()
                                                .flex_grow(1.0)
                                                .min_width_px(0.0)
                                                .height_px(48.0)
                                                .padding(0.0)
                                                .border(0.0, ColorRgba::TRANSPARENT)
                                                .bg(ColorRgba::TRANSPARENT)
                                                .color(theme.text.primary)
                                                .font_size(theme.typography.body.size + 1.0)
                                                .ring_none(),
                                        )
                                    })
                                    .on_change(move |next: String| {
                                        state.set_search_query(next);
                                        state.trigger_async_entity_search(MAX_SEARCH_HITS);
                                    })
                                    .on_key_down(Rc::new(move |cx| match cx.event().key() {
                                        "ArrowDown" | "ArrowUp" => {
                                            let step = if cx.event().key() == "ArrowDown" { 1 } else { -1 };
                                            cx.stop_propagation();
                                            state.move_search_selection(step, rows_memo.with(Vec::len));
                                        }
                                        "Enter" => {
                                            cx.stop_propagation();
                                            let idx = state.with_untracked(|s| s.search_selected);
                                            if let Some(row) = rows_memo.with(|h| h.get(idx).or_else(|| h.first()).cloned()) {
                                                open_row(state, &row);
                                            }
                                        }
                                        "Escape" | "Esc" => {
                                            cx.stop_propagation();
                                            state.close_search();
                                        }
                                        _ => {}
                                    })),
                            )
                            .child(
                                Node::new()
                                    .debug_id("docs-search-close")
                                    .test_id("docs-search-close")
                                    .aria(AriaProps::new().role(AriaRole::Button).label("Close search dialog"))
                                    .with(focusable_mod())
                                    .style(move || quiet_row(&use_theme()).padding(2.0).flex_shrink(0.0))
                                    .on_press(move |_| state.close_search())
                                    .child(kbd("esc")),
                            ),
                    )
                    .child(Separator::new())
                    .child(
                        Node::new()
                            .debug_id("docs-search-results")
                            .test_id("docs-search-results")
                            .aria(AriaProps::new().role(AriaRole::ListBox).label("Search results"))
                            .with(scroll_y())
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .max_height_px(420.0)
                                    .flex_col()
                                    .gap(1.0)
                                    .padding(8.0)
                                    .at_with(MediaQuery::max_width(COMPACT_MAX_PX), |p| p.max_height_px(300.0)),
                            )
                            .child(results_body),
                    )
                    .child(Separator::new())
                    .child(
                        Node::new()
                            .test_id("docs-search-footer")
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .align_items(FlexAlign::Center)
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(12.0)
                                    .padding_xy(16.0, 10.0)
                                    .bg(surface::sidebar(&theme))
                            })
                            .child(
                                Node::new()
                                    .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(14.0))
                                    .child(key_hint(("↑", Some("↓")), "navigate"))
                                    .child(key_hint(("↵", None), "open"))
                                    .child(key_hint(("esc", None), "close")),
                            )
                            .child(Text(move || {
                                let n = rows_memo.with(Vec::len);
                                let count_text = state.ui_strings().format_result_count(n);
                                if state.entity_search_loading() {
                                    format!("Searching\u{2026} · {count_text}")
                                } else {
                                    count_text
                                }
                            })
                            .style(move || {
                                let theme = use_theme();
                                text(theme.typography.caption.size, 500, theme.text.secondary)
                            })),
                    ),
            )
        })
}

fn key_hint(keys: (&'static str, Option<&'static str>), action: &'static str) -> impl View {
    Node::new()
        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(4.0))
        .child(kbd(keys.0))
        .child(keys.1.map(kbd))
        .child(Text(action).style(move || {
            let theme = use_theme();
            text(theme.typography.caption.size, 400, theme.text.secondary).padding_left(2.0)
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(route: &str, section: &str) -> SearchHit {
        SearchHit {
            route: route.into(),
            title: route.into(),
            section: section.into(),
            anchor: if section.is_empty() { String::new() } else { format!("s{section}") },
            excerpt: String::new(),
            score: 0.0,
        }
    }

    #[test]
    fn hits_group_by_page_in_best_hit_order() {
        let grouped = group_by_page(vec![hit("/b", "1"), hit("/a", "2"), hit("/b", "3"), hit("/a", "4"), hit("/c", "5")]);
        let order: Vec<_> = grouped.iter().map(|h| h.section.as_str()).collect();
        assert_eq!(order, ["1", "3", "2", "4", "5"]);
        assert!(group_by_page(Vec::new()).is_empty());
    }

    #[test]
    fn page_hit_leads_its_group_ahead_of_better_ranked_headings() {
        let grouped = group_by_page(vec![hit("/a", "1"), hit("/b", ""), hit("/a", "2"), hit("/a", ""), hit("/b", "3")]);
        let order: Vec<_> = grouped.iter().map(|h| (h.route.as_str(), h.section.as_str())).collect();
        assert_eq!(order, [("/a", ""), ("/a", "1"), ("/a", "2"), ("/b", ""), ("/b", "3")]);
        assert!(!is_heading_hit(&grouped[0]) && is_heading_hit(&grouped[1]));
    }
}
