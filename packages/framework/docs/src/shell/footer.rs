//! Parent breadcrumbs above the page title, and the page footer: a quiet "Edit this page" link
//! and elevated Previous / Next cards.

use nativeview_abi::FlexAlign;
use nativeview_mdx::NavLink;
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::{GridSingleTrack, GridTrack, GridTrackUnit};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::{link_href_modifier, use_theme, Link as UiLink, Separator};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Text, View};

use crate::config::DocsSiteConfig;
use crate::render::focusable_mod;
use crate::route::DocsRoute;
use crate::shell::icons;
use crate::state::{DocsLanguage, DocsState, navigate_to, use_docs_state};
use crate::tokens::{card_link, icon, quiet_row, text, COMPACT_MAX_PX};

/// Parent trail of the active page (`Modules / Camera`), rendered above the title. The page itself
/// is the title below, so a page without parents shows no breadcrumbs.
#[component]
pub fn Breadcrumbs() -> impl View {
    let state = use_docs_state();

    Match::new(
        move || (state.active_route(), state.signals.api_index_rev().get(), state.language(), state.locale()),
        move |_: &(DocsRoute, u64, DocsLanguage, String)| {
            let base_path = state.with_untracked(|s| s.config.base_path.clone());
            let mut trail = state.breadcrumbs();
            trail.pop();
            if trail.is_empty() {
                return AnyView::empty();
            }
            let crumbs: Vec<AnyView> = trail
                .into_iter()
                .enumerate()
                .map(|(idx, (label, route))| {
                    let sep = (idx > 0).then(|| icon(icons::CHEVRON_RIGHT, 12.0, |t| t.text.tertiary));
                    // Linked and plain crumbs share one box (same padding and line height), so
                    // every label sits on the same baseline.
                    let label_view = move || {
                        Text(label.clone()).style(move || {
                            let theme = use_theme();
                            text(theme.typography.label.size, 500, theme.text.secondary).padding_xy(4.0, 2.0)
                        })
                    };
                    let item: AnyView = if route.is_empty() {
                        AnyView::new(label_view())
                    } else {
                        let target = DocsRoute::new(&route);
                        AnyView::new(
                            Node::new()
                                .test_id(format!("docs-breadcrumb-{idx}"))
                                .aria(AriaProps::new().role(AriaRole::Link))
                                .with(focusable_mod())
                                .with(link_href_modifier(target.href(&base_path)))
                                .style(move || quiet_row(&use_theme()).radius(4.0))
                                .on_press(move |_| navigate_to(state, target.clone()))
                                .child(label_view()),
                        )
                    };
                    AnyView::new((sep, item))
                })
                .collect();

            AnyView::new(
                Node::new()
                    .test_id("docs-breadcrumbs")
                    .aria(AriaProps::new().role(AriaRole::Navigation).label("Breadcrumb"))
                    .style(TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center).gap(4.0).margin_left(-4.0))
                    .children(crumbs),
            )
        },
    )
}

/// Previous or Next card; `None` renders an empty grid cell so Next stays right-aligned.
fn pager_card(state: DocsState, config: &DocsSiteConfig, link: Option<NavLink>, next: bool) -> AnyView {
    let Some(link) = link else {
        return AnyView::new(Node::new().show_on(MediaQuery::min_width(COMPACT_MAX_PX + 1)));
    };
    let route = state.with_untracked(|s| s.localized_route_for_content(&link.route));
    let href = config.resolve_href(route.as_str());
    let strings = state.ui_strings();
    let (tid, caption, aria) = if next {
        ("docs-next-link", strings.next_page.clone(), format!("{}: {}", strings.next_page, link.title))
    } else {
        ("docs-prev-link", strings.previous_page.clone(), format!("{}: {}", strings.previous_page, link.title))
    };
    let align = if next { FlexAlign::FlexEnd } else { FlexAlign::FlexStart };
    let arrow = move || icon(if next { icons::ARROW_RIGHT } else { icons::ARROW_LEFT }, 14.0, |t| t.text.tertiary);
    AnyView::new(
        Node::new()
            .test_id(tid)
            .aria(AriaProps::new().role(AriaRole::Link).label(aria))
            .with(focusable_mod())
            .with(link_href_modifier(href))
            .style(move || card_link(&use_theme()).min_width_px(0.0).align_items(align).gap(4.0).padding_xy(16.0, 14.0))
            .on_press(move |_| navigate_to(state, route.clone()))
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0))
                    .child((!next).then(arrow))
                    .child(Text(caption).style(move || {
                        let theme = use_theme();
                        text(theme.typography.label.size, 500, theme.text.secondary)
                    }))
                    .child(next.then(arrow)),
            )
            .child(Text(link.title).style(move || {
                let theme = use_theme();
                text(theme.typography.body.size, 600, theme.text.primary)
            })),
    )
}

/// Page footer: optional GitHub edit link and Previous / Next cards.
#[component]
pub fn PageFooter() -> impl View {
    let state = use_docs_state();

    Match::new(
        move || (state.active_route(), state.signals.api_index_rev().get(), state.language(), state.locale()),
        move |_: &(DocsRoute, u64, DocsLanguage, String)| {
            let (prev_next, config, edit_url, strings) = state.with_untracked(|s| {
                let edit = s
                    .current_page()
                    .and_then(|page| s.config.edit_url_for(&page.source_path));
                (s.prev_next(), s.config.clone(), edit, s.ui_strings())
            });

            let edit_view = edit_url.map(|url| {
                let edit_label = strings.edit_this_page.clone();
                let edit_a11y = edit_label.clone();
                Node::new().style(TypedStyle::new().flex_row()).child(
                    UiLink::new(url)
                        .test_id("docs-edit-link")
                        .accessibility_label(edit_a11y)
                        .nv_style(move || Some(quiet_row(&use_theme()).gap(6.0).padding_xy(6.0, 4.0).margin_left(-6.0)))
                        .children((
                            icon(icons::PENCIL, 13.0, |t| t.text.secondary),
                            Text(edit_label).style(move || {
                                let theme = use_theme();
                                text(theme.typography.label.size, 500, theme.text.secondary)
                            }),
                        )),
                )
            });

            let pager = (prev_next.prev.is_some() || prev_next.next.is_some()).then(|| {
                let half = GridTrack::repeat(2, GridSingleTrack::MinMax(GridTrackUnit::Px(0.0), GridTrackUnit::Fr(1.0)));
                Node::new()
                    .test_id("docs-prev-next")
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .display_grid()
                            .grid_cols(vec![half])
                            .gap(12.0)
                            .at_with(MediaQuery::max_width(COMPACT_MAX_PX), |p| {
                                p.grid_cols(vec![GridTrack::Fr(1.0)])
                            }),
                    )
                    .child(pager_card(state, &config, prev_next.prev, false))
                    .child(pager_card(state, &config, prev_next.next, true))
            });

            Node::new()
                .test_id("docs-page-footer")
                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(20.0).margin_top(40.0).padding_bottom(48.0))
                .child(Separator::new())
                .child(edit_view)
                .child(pager)
        },
    )
}
