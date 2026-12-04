//! `⌘K` instant full-text search dialog built on `nativeview_ui::Dialog` and `nativeview_mdx::SearchIndex`.

use nativeview_abi::{ColorRgba, Dimension};
use nativeview_dioxus::prelude::*;
use nativeview_ui::{
    accent_indicator, use_is_apple_platform, use_shortcut, with_input_states,
    with_pressable_states, Dialog, ModFlags, PhysicalKeyCode, Separator, ShortcutSpec, TextInput,
};

use crate::search_helpers::search_match_segments;
use crate::state::{navigate_to_target, use_docs_state};

#[component]
fn SearchModalShortcuts() -> Element {
    let mut state = use_docs_state();
    let alt_mod = if use_is_apple_platform() {
        ModFlags::CTRL
    } else {
        ModFlags::META
    };
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            state.write().close_search();
        },
    );
    use_shortcut(
        ShortcutSpec::physical(alt_mod, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            state.write().close_search();
        },
    );
    rsx! {}
}

const MAX_SEARCH_HITS: usize = 10;

/// Renders `text` with case-insensitive query match highlights via [`search_match_segments`].
#[component]
fn HighlightedSearchText(
    text_value: String,
    query: String,
    font_size: f32,
    font_weight: u16,
    base_color: ColorRgba,
) -> Element {
    let theme = nativeview_ui::use_theme();

    let mut raw_segments = Vec::with_capacity(8);
    search_match_segments(&text_value, &query, &mut raw_segments);

    rsx! {
        view {
            nv_style: TypedStyle::new()
                .display(Display::Block)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .min_width_px(0.0)
                .overflow_wrap(OverflowWrap::BreakWord),
            for (seg_idx, (seg, is_match)) in raw_segments.into_iter().enumerate() {
                if is_match {
                    text {
                        key: "seg-{seg_idx}",
                        nv_table: crate::render::html_data_attrs(vec![(
                            "search-match".to_owned(),
                            "true".to_owned(),
                        )]),
                        nv_style: TypedStyle::new()
                            .display(Display::Inline)
                            .font_size(font_size)
                            .font_weight(700)
                            .color(theme.text.link)
                            .bg(theme.status.accent.subtle)
                            .radius(3.0)
                            .padding_xy(2.0, 0.0),
                        "{seg}"
                    }
                } else {
                    text {
                        key: "seg-{seg_idx}",
                        nv_style: TypedStyle::new()
                            .display(Display::Inline)
                            .font_size(font_size)
                            .font_weight(font_weight)
                            .color(base_color),
                        "{seg}"
                    }
                }
            }
        }
    }
}

/// Modal `⌘K` search palette backed by the compiled binary inverted + trigram search index.
#[component]
pub fn SearchModal() -> Element {
    let mut state = use_docs_state();
    let theme = nativeview_ui::use_theme();
    let snap = state.read();
    let is_open = snap.search_open;
    let query = snap.search_query.clone();
    let selected_idx = snap.search_selected;
    let config = snap.config.clone();
    let hits = if is_open {
        snap.search_hits(MAX_SEARCH_HITS)
    } else {
        Vec::new()
    };
    drop(snap);

    let mut focusable_ids = Vec::with_capacity(hits.len() + 2);
    focusable_ids.push("docs-search-input".to_string());
    for idx in 0..hits.len() {
        focusable_ids.push(format!("docs-search-hit-{idx}"));
    }
    focusable_ids.push("docs-search-close".to_string());

    let hit_count = hits.len();
    let clamped_selected = if hit_count == 0 {
        0
    } else {
        selected_idx.min(hit_count - 1)
    };
    let active_descendant = (hit_count > 0).then(|| format!("docs-search-hit-{clamped_selected}"));
    let hits_for_input_key = hits.clone();

    let input_style = with_input_states(
        TypedStyle::new()
            .flex_grow(1.0)
            .min_width_px(0.0)
            .padding_xy(12.0, 10.0)
            .radius(8.0)
            .border(1.0, accent_indicator(&theme))
            .bg(theme.surface.canvas)
            .color(theme.text.primary)
            .font_size(theme.typography.body.size),
        &theme,
        theme.surface.canvas,
        false,
        false,
    );

    let close_style = with_pressable_states(
        TypedStyle::new()
            .flex_shrink(0.0)
            .padding_xy(10.0, 8.0)
            .radius(6.0)
            .bg(theme.surface.subtle)
            .border(1.0, theme.border.default),
        &theme,
        theme.surface.subtle,
        false,
    );

    let results_scroll_style = TypedStyle::new()
        .width_pct(100.0)
        .max_height_px(360.0)
        .flex_col()
        .gap(6.0)
        .at(
            MediaQuery::max_width(639),
            RowPatch::new().max_height(Dimension::Points(280.0)),
        );

    rsx! {
        Dialog {
            open: is_open,
            title: Some("Search Documentation".to_string()),
            description: Some("Type to filter pages and headings. Use ↑/↓ and Enter to jump.".to_string()),
            focusable_ids: focusable_ids,
            previous_focus: Some("docs-search-trigger".to_string()),
            close_on_escape: true,
            close_on_backdrop: true,
            test_id: Some("docs-search-dialog".to_string()),
            nv_style: is_open.then(|| {
                TypedStyle::new()
                    .min_width_px(0.0)
                    .width_px(580.0)
                    .max_width_pct(90.0)
                    .padding(18.0)
                    .gap(12.0)
            }),
            on_close: move |_| {
                state.write().close_search();
            },

            SearchModalShortcuts {}

            view {
                test_id: "docs-search-body",
                nv_style: TypedStyle::new().width_pct(100.0).flex_col().gap(12.0),

                // Live query input (single source of keyboard navigation truth)
                view {
                    nv_style: TypedStyle::new().width_pct(100.0).flex_row().align_items(FlexAlign::Center).gap(8.0),
                    TextInput {
                        id: "docs-search-input".to_owned(),
                        test_id: "docs-search-input".to_owned(),
                        accessibility_role: "searchbox".to_owned(),
                        accessibility_label: "Search documentation query".to_owned(),
                        aria_controls: "docs-search-results".to_owned(),
                        aria_activedescendant: active_descendant,
                        autofocus: is_open,
                        placeholder: "Search pages, headings, APIs...".to_owned(),
                        value: query.clone(),
                        nv_style: input_style,
                        on_change: move |next: String| {
                            state.write().set_search_query(next);
                        },
                        on_key_down: move |ev: KeyEvent| {
                            let data = ev.data();
                            match data.key.as_str() {
                                "ArrowDown" => {
                                    ev.stop_propagation();
                                    state.write().move_search_selection(1, hits_for_input_key.len());
                                }
                                "ArrowUp" => {
                                    ev.stop_propagation();
                                    state.write().move_search_selection(-1, hits_for_input_key.len());
                                }
                                "Enter" => {
                                    ev.stop_propagation();
                                    let idx = state.read().search_selected;
                                    if let Some(hit) = hits_for_input_key
                                        .get(idx)
                                        .or_else(|| hits_for_input_key.first())
                                    {
                                        let route = state.read().config.docs_route_for_content(&hit.route);
                                        let anchor = (!hit.anchor.is_empty()).then(|| hit.anchor.clone());
                                        navigate_to_target(state, Some(route), anchor);
                                    }
                                }
                                "Escape" | "Esc" => {
                                    ev.stop_propagation();
                                    state.write().close_search();
                                }
                                _ => {}
                            }
                        },
                    }
                    pressable {
                        id: "docs-search-close",
                        test_id: "docs-search-close",
                        accessibility_role: "button",
                        accessibility_label: "Close search dialog",
                        nv_style: close_style,
                        onpress: move |_| {
                            state.write().close_search();
                        },
                        text {
                            nv_style: TypedStyle::new().font_size(theme.typography.label.size).color(theme.text.secondary),
                            "Esc"
                        }
                    }
                }

                // Scrollable result listbox
                scrollview {
                    id: "docs-search-results",
                    test_id: "docs-search-results",
                    accessibility_role: "listbox",
                    accessibility_label: "Search results",
                    nv_style: results_scroll_style,

                    if hit_count == 0 {
                        view {
                            test_id: "docs-search-empty",
                            nv_style: TypedStyle::new()
                                .width_pct(100.0)
                                .flex_col()
                                .gap(6.0)
                                .padding(20.0)
                                .radius(8.0)
                                .bg(theme.surface.subtle)
                                .align_items(FlexAlign::Center),
                            text {
                                nv_style: TypedStyle::new().font_size(theme.typography.ui.size).font_weight(600).color(theme.text.primary),
                                "No matching results for \"{query}\"."
                            }
                            text {
                                nv_style: TypedStyle::new().font_size(theme.typography.label.size).color(theme.text.secondary),
                                "Try a shorter keyword like \"button\", \"layout\", or \"ABI\"."
                            }
                        }
                    } else {
                        for (idx, hit) in hits.into_iter().enumerate() {
                            {
                                let is_selected = idx == clamped_selected;
                                let bg = if is_selected { theme.status.accent.subtle } else { theme.surface.subtle };
                                let border_c = if is_selected { accent_indicator(&theme) } else { theme.border.default };
                                let title_c = if is_selected { theme.text.link } else { theme.text.primary };
                                let tid = format!("docs-search-hit-{idx}");
                                let sel_attr = if is_selected { "true" } else { "false" };
                                let hit_route = config.docs_route_for_content(&hit.route);
                                let hit_anchor = hit.anchor.clone();
                                let section_badge = if hit.section.is_empty() || hit.section == hit.title {
                                    hit_route.as_str().to_string()
                                } else {
                                    hit.section.clone()
                                };
                                let hit_style = with_pressable_states(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_col()
                                        .gap(4.0)
                                        .padding_xy(12.0, 10.0)
                                        .radius(8.0)
                                        .bg(bg)
                                        .border(1.0, border_c),
                                    &theme,
                                    bg,
                                    false,
                                );

                                rsx! {
                                    pressable {
                                        key: "search-hit-{idx}-{hit.route}-{hit.anchor}",
                                        id: "{tid}",
                                        test_id: "{tid}",
                                        accessibility_role: "option",
                                        aria_selected: "{sel_attr}",
                                        nv_style: hit_style,
                                        onpress: move |_| {
                                            let anchor = (!hit_anchor.is_empty()).then(|| hit_anchor.clone());
                                            navigate_to_target(state, Some(hit_route.clone()), anchor);
                                        },
                                        view {
                                            nv_style: TypedStyle::new()
                                                .width_pct(100.0)
                                                .flex_row()
                                                .justify_content(FlexJustify::SpaceBetween)
                                                .align_items(FlexAlign::Center)
                                                .gap(8.0),
                                            view {
                                                nv_style: TypedStyle::new().flex_grow(1.0).min_width_px(0.0),
                                                HighlightedSearchText {
                                                    text_value: hit.title,
                                                    query: query.clone(),
                                                    font_size: theme.typography.body.size,
                                                    font_weight: 600,
                                                    base_color: title_c,
                                                }
                                            }
                                            view {
                                                nv_style: TypedStyle::new()
                                                    .flex_shrink(0.0)
                                                    .padding_xy(6.0, 2.0)
                                                    .radius(4.0)
                                                    .bg(theme.surface.base)
                                                    .border(1.0, theme.border.default),
                                                text {
                                                    nv_style: TypedStyle::new().font_size(theme.typography.caption.size).color(theme.status.info.text),
                                                    "{section_badge}"
                                                }
                                            }
                                        }
                                        if !hit.excerpt.is_empty() {
                                            HighlightedSearchText {
                                                text_value: hit.excerpt,
                                                query: query.clone(),
                                                font_size: theme.typography.label.size,
                                                font_weight: 400,
                                                base_color: theme.text.secondary,
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // Compact keyboard legend footer
                Separator {}
                view {
                    test_id: "docs-search-footer",
                    nv_style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                    text {
                        nv_style: TypedStyle::new().font_size(theme.typography.caption.size).color(theme.text.secondary),
                        "↑↓ Navigate · ↵ Open · Esc Close"
                    }
                    text {
                        nv_style: TypedStyle::new().font_size(theme.typography.caption.size).color(theme.text.secondary),
                        "{hit_count} result(s)"
                    }
                }
            }
        }
    }
}
