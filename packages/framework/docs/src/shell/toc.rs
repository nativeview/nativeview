//! "On this page" table of contents: a quiet right rail (`AriaRole::Complementary`, `>= 1200pt`)
//! drawn as a continuous 1px track with a 2px accent rail that springs to the active heading, and
//! a [`DocsTocMobile`] disclosure below `1200pt`.

use std::num::NonZeroU16;

use nativeview_mdx::{Block, DirectiveBlock, TocHeading};
use nativeview_motion::projection::LayoutGroup;
use nativeview_reactive::{untrack, Memo, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    AriaCurrent, AriaRole, CursorKind, Overflow, OverflowWrap, Typography, WhiteSpace,
};
use nativeview_tables::StylePatchExt;
use nativeview_ui::{accent_indicator, link_href_modifier, use_theme, Disclosure, Orientation, Separator};
use nativeview_view::{
    component, table_fn, AnyModifier, AnyView, AriaProps, Match, Node, Show, Text, View,
};

use crate::primitives::stage::{page_has_stage, STAGE_SPLIT_MIN_PX};
use crate::render::{focusable_mod, html_data_attrs_reactive, scroll_y};
use crate::route::DocsRoute;
use crate::state::{DocsLanguage, DocsState, navigate_to_target, use_docs_state};
use crate::tokens::{eyebrow, sliding_indicator, surface, TOC_ACTIVE_LAYOUT_ID, TOC_MIN_PX, TOC_WIDTH};

fn page_toc_headings(state: DocsState) -> Vec<TocHeading> {
    let language = state.language();
    if let Some(cr) = state.active_unlocalized_content_route()
        && crate::state::is_api_content_route(&cr)
    {
        let api_index = state.api_index();
        return crate::state::api_toc_headings(&api_index, &cr, language);
    }
    state
        .current_page()
        .map(|page| {
            let mut headings = Vec::new();
            collect_visible_toc_headings(&page.blocks, language, &mut headings);
            headings
        })
        .unwrap_or_default()
}

fn collect_visible_toc_headings(
    blocks: &[Block],
    language: DocsLanguage,
    out: &mut Vec<TocHeading>,
) {
    for block in blocks {
        match block {
            Block::Heading {
                level: 2,
                id,
                text,
                line,
                ..
            } => out.push(TocHeading {
                level: 2,
                id: id.clone(),
                text: text.clone(),
                line: *line,
            }),
            Block::Component(comp) => {
                if comp.name == crate::primitives::LANG_ONLY_TAG
                    && !crate::primitives::lang_only_matches(comp, language)
                {
                    continue;
                }
                collect_visible_toc_headings(&comp.children, language, out);
            }
            Block::Blockquote { blocks, .. } => {
                collect_visible_toc_headings(blocks, language, out);
            }
            Block::Directive(dir) => match dir {
                DirectiveBlock::Callout { blocks, .. }
                | DirectiveBlock::Demo { blocks, .. }
                | DirectiveBlock::Custom { blocks, .. } => {
                    collect_visible_toc_headings(blocks, language, out);
                }
                DirectiveBlock::Tabs { items, .. } => {
                    for it in items {
                        collect_visible_toc_headings(&it.blocks, language, out);
                    }
                }
                DirectiveBlock::Steps { items, .. } => {
                    for it in items {
                        collect_visible_toc_headings(&it.blocks, language, out);
                    }
                }
                DirectiveBlock::Cards { items, .. } => {
                    for it in items {
                        collect_visible_toc_headings(&it.blocks, language, out);
                    }
                }
            },
            _ => {}
        }
    }
}

/// One heading link sitting on the track; `close` collapses the mobile disclosure on press.
fn toc_item(state: DocsState, heading: TocHeading, tid_prefix: &str, close: Option<Signal<bool>>) -> AnyView {
    let indent = 12.0;
    let id = heading.id.clone();
    let is_active_memo = Memo::new(move || state.active_anchor().as_deref() == Some(id.as_str()));
    let is_active = move || is_active_memo.get();
    let (a_aria, a_data, a_style, a_text) = (is_active.clone(), is_active.clone(), is_active.clone(), is_active.clone());
    let a_rail = is_active;
    let anchor = heading.id.clone();
    let is_single_token = !heading.text.contains(' ');
    let label_node = if is_single_token {
        Text(heading.text)
            .with(AnyModifier::new(table_fn(|tx, node| {
                tx.edit::<Typography>(node).max_lines(NonZeroU16::new(1));
            })))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .white_space(WhiteSpace::NoWrap)
                    .overflow(Overflow::Hidden)
                    .font_size(theme.typography.ui.size)
                    .line_height_ratio(1.45)
                    .font_weight(if a_text() { 500 } else { 400 })
            })
    } else {
        Text(heading.text).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .min_width_px(0.0)
                .overflow_wrap(OverflowWrap::BreakWord)
                .font_size(theme.typography.ui.size)
                .line_height_ratio(1.45)
                .font_weight(if a_text() { 500 } else { 400 })
        })
    };
    AnyView::new(
        Node::new()
            .test_id(format!("{tid_prefix}{}", heading.id))
            .aria(AriaProps::new().role(AriaRole::Link).current(move || a_aria().then_some(AriaCurrent::Location)))
            .with(focusable_mod())
            .with(link_href_modifier(format!("#{}", heading.id)))
            .with(html_data_attrs_reactive(move || {
                vec![("active".to_owned(), if a_data() { "true" } else { "false" }.to_owned())]
            }))
            .style(move || {
                let theme = use_theme();
                let on = a_style();
                let (rest, hover, focus) = (theme.text.secondary, theme.text.primary, theme.border.focus);
                TypedStyle::new()
                    .position_relative()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .padding_left(indent)
                    .padding_right(4.0)
                    .padding_y(5.0)
                    .cursor(CursorKind::Pointer)
                    .color(if on { theme.text.link } else { rest })
                    .transition_colors()
                    .duration_ms(crate::tokens::press_ms(&theme))
                    .on_hover_with(|p| p.color(hover))
                    .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-2.0))
            })
            .on_press(move |_| {
                if let Some(open) = close {
                    open.set(false);
                }
                navigate_to_target(state, None, Some(anchor.clone()));
            })
            .child(Show::new(a_rail, || {
                sliding_indicator(TOC_ACTIVE_LAYOUT_ID, |t| {
                    TypedStyle::new()
                        .inset_left_px(0.0)
                        .inset_top_px(0.0)
                        .inset_bottom_px(0.0)
                        .width_px(2.0)
                        .radius(1.0)
                        .bg(accent_indicator(t))
                })
            }))
            .child(label_node),
    )
}

/// Headings on a continuous 1px track.
fn toc_track(items: Vec<AnyView>) -> Node {
    Node::new()
        .style(TypedStyle::new().position_relative().width_pct(100.0).flex_col())
        .child(Node::new().style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(0.0)
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .width_px(1.0)
                .bg(theme.border.default)
        }))
        .children(items)
}

#[component]
fn TocList(mobile: bool, close: Option<Signal<bool>>) -> impl View {
    let state = use_docs_state();
    LayoutGroup::provide(if mobile { "docs-toc-mobile" } else { "docs-toc" });
    Match::new(
        move || {
            (
                state.active_route(),
                state.signals.api_index_rev().get(),
                state.signals.page_rev().get(),
                state.language(),
            )
        },
        move |_: &(DocsRoute, u64, u64, DocsLanguage)| {
            let prefix = if mobile { "docs-toc-mobile-" } else { "docs-toc-" };
            let items: Vec<AnyView> = page_toc_headings(state)
                .into_iter()
                .map(|h| toc_item(state, h, prefix, close))
                .collect();
            toc_track(items)
        },
    )
}

/// Right-rail table of contents showing H2 and H3 headings from the active compiled page (the
/// shell omits it on pages with a live stage, which takes the rail). Hides the "On this page"
/// heading when the active page/language has no headings.
#[component]
pub fn DocsToc() -> impl View {
    let state = use_docs_state();
    let has_headings = move || {
        let _ = (
            state.active_route(),
            state.signals.api_index_rev().get(),
            state.signals.page_rev().get(),
            state.language(),
        );
        !page_toc_headings(state).is_empty()
    };
    Node::new()
        .test_id("docs-toc")
        .show_on(MediaQuery::min_width(TOC_MIN_PX))
        .aria(AriaProps::new().role(AriaRole::Complementary).label("On this page"))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_px(TOC_WIDTH)
                .height_pct(100.0)
                .flex_shrink(0.0)
                .flex_row()
                .overflow(Overflow::Hidden)
                .bg(surface::sidebar(&theme))
        })
        .child(
            Separator::new()
                .orientation(Orientation::Vertical)
                .nv_style(TypedStyle::new().flex_shrink(0.0)),
        )
        .child(Show::new(has_headings, move || {
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_width_px(0.0)
                        .min_height_px(0.0)
                        .height_pct(100.0)
                        .flex_col()
                        .padding_top(36.0)
                        .padding_right(20.0)
                        .padding_left(16.0)
                        .gap(12.0),
                )
                .child(
                    Text(move || state.ui_strings().on_this_page)
                        .test_id("docs-toc-title")
                        .style(move || eyebrow(&use_theme())),
                )
                .child(
                    Node::new()
                        .test_id("docs-toc-scroll")
                        .with(scroll_y())
                        .style(
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .min_height_px(0.0)
                                .width_pct(100.0)
                                .flex_col()
                                .padding_bottom(24.0),
                        )
                        .child(TocList::new(false, None)),
                )
        }))
}

/// Collapsible mobile/tablet "On this page" disclosure (`< 1200pt`) built on
/// `nativeview_ui::Disclosure`.
#[component]
pub fn DocsTocMobile() -> impl View {
    let state = use_docs_state();
    let expanded = Signal::new(false);

    Match::new(
        move || {
            (
                state.active_route(),
                state.signals.api_index_rev().get(),
                state.signals.page_rev().get(),
                state.language(),
            )
        },
        move |_: &(DocsRoute, u64, u64, DocsLanguage)| {
            let headings = page_toc_headings(state);
            if headings.is_empty() {
                return AnyView::empty();
            }
            // Stage pages have no rail: the disclosure covers every width below the split, and the
            // stage column replaces it above.
            let last_px = if untrack(|| page_has_stage(state)) { STAGE_SPLIT_MIN_PX } else { TOC_MIN_PX } - 1;
            AnyView::new(
                Node::new()
                    .test_id("docs-toc-mobile-wrap")
                    .show_on(MediaQuery::max_width(last_px))
                    .style(TypedStyle::new().width_pct(100.0))
                    .child(
                        Disclosure::new(move || {
                            let active = state.active_anchor();
                            let heading_label = state.ui_strings().on_this_page;
                            let title = active
                                .as_deref()
                                .and_then(|aid| headings.iter().find(|h| h.id == aid))
                                .or_else(|| headings.first())
                                .map(|h| h.text.as_str());
                            match title {
                                Some(t) if !t.is_empty() => format!("{heading_label} · {t}"),
                                _ => heading_label,
                            }
                        })
                        .open(move || Some(expanded.get()))
                        .on_open_change(move |next| expanded.set(next))
                        .test_id("docs-toc-mobile")
                        .children(TocList::new(true, Some(expanded))),
                    ),
            )
        },
    )
}
