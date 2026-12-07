//! `⌘K` instant full-text search dialog built on `nativeview_ui::Dialog` and
//! `nativeview_mdx::SearchIndex`.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify};
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, Display, FlexWrap, OverflowWrap};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{
    accent_indicator, use_is_apple_platform, use_shortcut, use_theme, with_input_states,
    with_pressable_states, Dialog, ModFlags, PhysicalKeyCode, Separator, ShortcutSpec, TextInput,
};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Prop, Text, View};

use crate::render::{focusable_mod, html_data_attrs, scroll_y};
use crate::search_helpers::search_match_segments;
use crate::state::{navigate_to_target, use_docs_state, SearchIndexSource};

#[component]
fn SearchModalShortcuts() -> impl View {
    let state = use_docs_state();
    let alt_mod = if use_is_apple_platform() {
        ModFlags::CTRL
    } else {
        ModFlags::META
    };
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            state.close_search();
        },
    );
    use_shortcut(
        ShortcutSpec::physical(alt_mod, PhysicalKeyCode::KeyK).allow_in_text_input(),
        move || {
            state.close_search();
        },
    );
}

const MAX_SEARCH_HITS: usize = 10;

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
    let mut raw_segments = Vec::with_capacity(8);
    search_match_segments(&text_value, &query, &mut raw_segments);
    let owned_segments: Vec<(String, bool)> = raw_segments
        .into_iter()
        .map(|(seg, m)| (seg.to_owned(), m))
        .collect();

    let children: Vec<AnyView> = owned_segments
        .into_iter()
        .map(|(seg, is_match)| {
            if is_match {
                AnyView::new(
                    Text(seg)
                        .with(html_data_attrs(vec![(
                            "search-match".to_owned(),
                            "true".to_owned(),
                        )]))
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .display(Display::Inline)
                                .font_size(font_size.get())
                                .font_weight(700)
                                .color(theme.text.link)
                                .bg(theme.status.accent.subtle)
                                .radius(3.0)
                                .padding_xy(2.0, 0.0)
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

/// Modal `⌘K` search palette backed by the compiled binary inverted + trigram search index.
#[component]
pub fn SearchModal() -> impl View {
    let state = use_docs_state();

    let hits_memo = Memo::new(move || {
        if state.search_open() {
            state.search_hits(MAX_SEARCH_HITS)
        } else {
            Vec::new()
        }
    });

    let results_scroll_style = TypedStyle::new()
        .width_pct(100.0)
        .max_height_px(360.0)
        .flex_col()
        .gap(6.0)
        .at(
            MediaQuery::max_width(639),
            RowPatch::new().max_height(Dimension::Points(280.0)),
        );

    Dialog::new(move || state.search_open())
        .title("Search Documentation")
        .description("Type to filter pages and headings. Use ↑/↓ and Enter to jump.")
        .focusable_ids(move || {
            let len = hits_memo.with(Vec::len);
            let mut ids = Vec::with_capacity(len + 2);
            ids.push("docs-search-input".to_string());
            for idx in 0..len {
                ids.push(format!("docs-search-hit-{idx}"));
            }
            ids.push("docs-search-close".to_string());
            ids
        })
        .previous_focus("docs-search-trigger")
        .close_on_escape(true)
        .close_on_backdrop(true)
        .test_id("docs-search-dialog")
        .nv_style(move || {
            state.search_open().then(|| {
                TypedStyle::new()
                    .min_width_px(0.0)
                    .width_px(580.0)
                    .max_width_pct(90.0)
                    .padding(18.0)
                    .gap(12.0)
            })
        })
        .on_close(move |()| {
            state.close_search();
        })
        .children(move || {
            let config = state.config();
            let scroll_style = results_scroll_style.clone();

            let results_body = Match::new(
                move || {
                    (
                        state.search_query(),
                        state.search_index_source(),
                        state.signals.api_index_rev().get(),
                    )
                },
                move |(query, _, _): &(String, SearchIndexSource, u64)| {
                    let hits = hits_memo.get();
                    let hit_count = hits.len();
                    if hit_count == 0 {
                        let empty_msg = format!("No matching results for \"{query}\".");
                        return AnyView::new(
                            Node::new()
                                .test_id("docs-search-empty")
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_col()
                                        .gap(6.0)
                                        .padding(20.0)
                                        .radius(8.0)
                                        .bg(theme.surface.subtle)
                                        .align_items(FlexAlign::Center)
                                })
                                .child(Text(empty_msg).style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                }))
                                .child(
                                    Text(
                                        "Try a shorter keyword like \"button\", \"layout\", or \"ABI\".",
                                    )
                                    .style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.label.size)
                                            .color(theme.text.secondary)
                                    }),
                                ),
                        );
                    }

                    let hit_views: Vec<AnyView> = hits
                        .into_iter()
                        .enumerate()
                        .map(|(idx, hit)| {
                            let tid = format!("docs-search-hit-{idx}");
                            let hit_route = config.docs_route_for_content(&hit.route);
                            let hit_anchor = hit.anchor.clone();
                            let section_badge = if hit.section.is_empty() || hit.section == hit.title
                            {
                                hit_route.as_str().to_string()
                            } else {
                                hit.section.clone()
                            };
                            let is_sel = move || {
                                let clamped = state.search_selected().min(hit_count - 1);
                                idx == clamped
                            };
                            let excerpt_view = (!hit.excerpt.is_empty()).then(|| {
                                HighlightedSearchText::new(
                                    hit.excerpt,
                                    query.clone(),
                                    move || use_theme().typography.label.size,
                                    400,
                                    move || use_theme().text.secondary,
                                )
                            });

                            AnyView::new(
                                Node::new()
                                    .debug_id(tid.clone())
                                    .test_id(tid)
                                    .aria(AriaProps::new().role(AriaRole::Option).selected(
                                        move || {
                                            Some(if is_sel() {
                                                AriaTriState::True
                                            } else {
                                                AriaTriState::False
                                            })
                                        },
                                    ))
                                    .with(focusable_mod())
                                    .style(move || {
                                        let theme = use_theme();
                                        let selected = is_sel();
                                        let bg = if selected {
                                            theme.status.accent.subtle
                                        } else {
                                            theme.surface.subtle
                                        };
                                        let border_c = if selected {
                                            accent_indicator(&theme)
                                        } else {
                                            theme.border.default
                                        };
                                        with_pressable_states(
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
                                        )
                                    })
                                    .on_press(move |_| {
                                        let anchor =
                                            (!hit_anchor.is_empty()).then(|| hit_anchor.clone());
                                        navigate_to_target(state, Some(hit_route.clone()), anchor);
                                    })
                                    .child(
                                        Node::new()
                                            .style(
                                                TypedStyle::new()
                                                    .width_pct(100.0)
                                                    .flex_row()
                                                    .justify_content(FlexJustify::SpaceBetween)
                                                    .align_items(FlexAlign::Center)
                                                    .gap(8.0),
                                            )
                                            .child(
                                                Node::new()
                                                    .style(
                                                        TypedStyle::new()
                                                            .flex_grow(1.0)
                                                            .min_width_px(0.0),
                                                    )
                                                    .child(HighlightedSearchText::new(
                                                        hit.title,
                                                        query.clone(),
                                                        move || use_theme().typography.body.size,
                                                        600,
                                                        move || {
                                                            let theme = use_theme();
                                                            if is_sel() {
                                                                theme.text.link
                                                            } else {
                                                                theme.text.primary
                                                            }
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Node::new()
                                                    .style(move || {
                                                        let theme = use_theme();
                                                        TypedStyle::new()
                                                            .flex_shrink(0.0)
                                                            .padding_xy(6.0, 2.0)
                                                            .radius(4.0)
                                                            .bg(theme.surface.base)
                                                            .border(1.0, theme.border.default)
                                                    })
                                                    .child(Text(section_badge).style(move || {
                                                        let theme = use_theme();
                                                        TypedStyle::new()
                                                            .font_size(
                                                                theme.typography.caption.size,
                                                            )
                                                            .color(theme.status.info.text)
                                                    })),
                                            ),
                                    )
                                    .child(excerpt_view),
                            )
                        })
                        .collect();
                    AnyView::new(hit_views)
                },
            );

            (
                SearchModalShortcuts::new(),
                Node::new()
                    .test_id("docs-search-body")
                    .style(TypedStyle::new().width_pct(100.0).flex_col().gap(12.0))
                    // Live query input (single source of keyboard navigation truth)
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(8.0),
                            )
                            .child(
                                TextInput::new()
                                    .id("docs-search-input")
                                    .test_id("docs-search-input")
                                    .accessibility_role(AriaRole::SearchBox)
                                    .accessibility_label("Search documentation query")
                                    .aria_controls("docs-search-results")
                                    .aria_activedescendant(move || {
                                        let count = hits_memo.with(Vec::len);
                                        if count == 0 {
                                            None
                                        } else {
                                            let sel = state.search_selected().min(count - 1);
                                            Some(format!("docs-search-hit-{sel}"))
                                        }
                                    })
                                    .autofocus(move || state.search_open())
                                    .placeholder("Search pages, headings, APIs...")
                                    .value(move || state.search_query())
                                    .nv_style(move || {
                                        let theme = use_theme();
                                        Some(with_input_states(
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
                                        ))
                                    })
                                    .on_change(move |next: String| {
                                        state.set_search_query(next);
                                    })
                                    .on_key_down(Rc::new(move |cx| {
                                        let key = cx.event().key().to_owned();
                                        match key.as_str() {
                                            "ArrowDown" => {
                                                cx.stop_propagation();
                                                let len = hits_memo.with(Vec::len);
                                                state.move_search_selection(1, len);
                                            }
                                            "ArrowUp" => {
                                                cx.stop_propagation();
                                                let len = hits_memo.with(Vec::len);
                                                state.move_search_selection(-1, len);
                                            }
                                            "Enter" => {
                                                cx.stop_propagation();
                                                let idx = state.with_untracked(|s| s.search_selected);
                                                let hit_opt = hits_memo.with(|hits| {
                                                    hits.get(idx).or_else(|| hits.first()).cloned()
                                                });
                                                if let Some(hit) = hit_opt {
                                                    let route = state.with_untracked(|s| {
                                                        s.config.docs_route_for_content(&hit.route)
                                                    });
                                                    let anchor = (!hit.anchor.is_empty())
                                                        .then(|| hit.anchor.clone());
                                                    navigate_to_target(state, Some(route), anchor);
                                                }
                                            }
                                            "Escape" | "Esc" => {
                                                cx.stop_propagation();
                                                state.close_search();
                                            }
                                            _ => {}
                                        }
                                    })),
                            )
                            .child(
                                Node::new()
                                    .debug_id("docs-search-close")
                                    .test_id("docs-search-close")
                                    .aria(
                                        AriaProps::new()
                                            .role(AriaRole::Button)
                                            .label("Close search dialog"),
                                    )
                                    .with(focusable_mod())
                                    .style(move || {
                                        let theme = use_theme();
                                        with_pressable_states(
                                            TypedStyle::new()
                                                .flex_shrink(0.0)
                                                .padding_xy(10.0, 8.0)
                                                .radius(6.0)
                                                .bg(theme.surface.subtle)
                                                .border(1.0, theme.border.default),
                                            &theme,
                                            theme.surface.subtle,
                                            false,
                                        )
                                    })
                                    .on_press(move |_| {
                                        state.close_search();
                                    })
                                    .child(Text("Esc").style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.label.size)
                                            .color(theme.text.secondary)
                                    })),
                            ),
                    )
                    // Scrollable result listbox
                    .child(
                        Node::new()
                            .debug_id("docs-search-results")
                            .test_id("docs-search-results")
                            .aria(
                                AriaProps::new()
                                    .role(AriaRole::ListBox)
                                    .label("Search results"),
                            )
                            .with(scroll_y())
                            .style(scroll_style)
                            .child(results_body),
                    )
                    // Compact keyboard legend footer
                    .child(Separator::new())
                    .child(
                        Node::new()
                            .test_id("docs-search-footer")
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .align_items(FlexAlign::Center)
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(8.0),
                            )
                            .child(Text("↑↓ Navigate · ↵ Open · Esc Close").style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .color(theme.text.secondary)
                            }))
                            .child(
                                Text(move || format!("{} result(s)", hits_memo.with(Vec::len)))
                                    .style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.caption.size)
                                            .color(theme.text.secondary)
                                    }),
                            ),
                    ),
            )
        })
}
