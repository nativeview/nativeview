//! Sidebar rows: pages, external links, folders with a disclosure chevron, and collapsible
//! category sections. The active page carries the shared [`SIDEBAR_ACTIVE_LAYOUT_ID`] highlight,
//! which glides to the next active row on navigation.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_mdx::NavNode;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaCurrent, AriaRole, AriaTriState};
use nativeview_ui::{link_href_modifier, use_theme, Link as UiLink, Separator};
use nativeview_view::{component, AnyView, AriaProps, Node, Show, Text, View};

use super::tree::SidebarGroup;
use crate::render::focusable_mod;
use crate::shell::icons;
use crate::state::{navigate_to, use_docs_state, DocsState};
use crate::tokens::{
    above_indicator, count_badge, eyebrow, icon, quiet_row, row_radius, sliding_fill, text,
    SIDEBAR_ACTIVE_LAYOUT_ID,
};

/// Convert a normalized route into a deterministic `test_id` slug (e.g. `"/guides/intro"` ->
/// `"guides-intro"`).
pub fn route_test_id_slug(route: &str) -> String {
    let trimmed = route.trim().trim_matches('/');
    if trimmed.is_empty() {
        return "root".to_string();
    }
    trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

fn expanded(collapsed: bool) -> Option<AriaTriState> {
    Some(if collapsed {
        AriaTriState::False
    } else {
        AriaTriState::True
    })
}

/// Chevron that points right when collapsed and down when expanded.
fn chevron(collapsed: impl Fn() -> bool + 'static) -> impl View {
    Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_shrink(0.0)
                .rotate(if collapsed() { 0.0 } else { 90.0 })
                .transition_transform()
                .duration_ms(crate::tokens::press_ms(&theme))
                .ease_out()
        })
        .child(icon(icons::CHEVRON_RIGHT, 14.0, |t| t.text.tertiary))
}

/// Row label: primary + medium when active or a section `heading`, secondary otherwise.
///
/// Only top-level folders of an untitled group are headings (they title their section). Inside a
/// titled category the category is the heading, so its folders read exactly like its pages
/// (their chevron marks them) and one level of the tree keeps one weight.
fn row_label(title: String, active: impl Fn() -> bool + 'static, heading: bool) -> impl View {
    Text(title).style(move || {
        let theme = use_theme();
        let is_active = active();
        let (size, weight, color) = if heading {
            (
                13.0 * theme.text_scale,
                600,
                if is_active {
                    theme.text.link
                } else {
                    theme.text.secondary
                },
            )
        } else {
            (
                14.0 * theme.text_scale,
                if is_active { 500 } else { 400 },
                if is_active {
                    theme.text.link
                } else {
                    theme.text.secondary
                },
            )
        };
        above_indicator(text(size, weight, color))
            .line_height_ratio(1.35)
            .flex_grow(1.0)
            .min_width_px(0.0)
    })
}

fn row_badge(badge: Option<String>) -> Option<impl View> {
    badge
        .filter(|b| nativeview_mdx::is_allowed_badge(b))
        .map(|b| {
            Node::new()
                .style(above_indicator(TypedStyle::new()).flex_shrink(0.0))
                .child(count_badge(b))
        })
}

fn active_highlight(is_active: LocalSignal<bool>) -> impl View {
    Show::new(
        move || is_active.get(),
        || {
            sliding_fill(SIDEBAR_ACTIVE_LAYOUT_ID, |theme| {
                TypedStyle::new()
                    .bg(theme.status.accent.subtle)
                    .radius(row_radius(theme))
            })
        },
    )
}

/// A navigable page row (`docs-nav-<route>`).
fn page_link(
    state: DocsState,
    test_id: String,
    title: String,
    content_route: &str,
    badge: Option<String>,
    folder: bool,
    heading: bool,
) -> Node {
    // `folder` rows are folder headers sharing their line with the chevron toggle.
    let (target, href) = state.with_untracked(|s| {
        let t = s.localized_route_for_content(content_route);
        let h = s.config.resolve_href(t.as_str());
        (t, h)
    });
    let is_active = state.is_route_active_signal(&target);
    Node::new()
        .test_id(test_id)
        .aria(AriaProps::new().role(AriaRole::Link).current(move || {
            is_active.get().then_some(AriaCurrent::Page)
        }))
        .with(focusable_mod())
        .with(link_href_modifier(href))
        .style(move || {
            let theme = use_theme();
            let row = quiet_row(&theme)
                .min_width_px(0.0)
                .min_height_px(theme.scaled_control_px(32.0))
                .justify_content(FlexJustify::SpaceBetween)
                .padding_xy(10.0, 5.0)
                .gap(8.0);
            if folder { row.flex_grow(1.0) } else { row.width_pct(100.0) }
        })
        .on_press(move |_| navigate_to(state, target.clone()))
        .child(active_highlight(is_active))
        .child(row_label(title, move || is_active.get(), heading))
        .child(row_badge(badge))
}

/// One node of the sidebar navigation tree.
#[component]
pub(crate) fn SidebarNodeView(node: NavNode, depth: usize) -> impl View {
    let state = use_docs_state();
    match node {
        NavNode::Separator { title } => AnyView::new(
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).padding_y(8.0).flex_col().gap(6.0))
                .child(Separator::new())
                .child(title.map(|t| Text(t).style(move || eyebrow(&use_theme()).padding_x(10.0)))),
        ),
        NavNode::Page {
            title,
            route,
            badge,
            ..
        } => {
            let tid = format!("docs-nav-{}", route_test_id_slug(&route));
            AnyView::new(page_link(state, tid, title, &route, badge, false, false))
        }
        NavNode::ExternalLink {
            title, href, badge, ..
        } => AnyView::new(
            UiLink::new(href)
                .nv_style(move || {
                    let theme = use_theme();
                    Some(
                        quiet_row(&theme)
                            .width_pct(100.0)
                            .min_height_px(theme.scaled_control_px(32.0))
                            .justify_content(FlexJustify::SpaceBetween)
                            .padding_xy(10.0, 5.0)
                            .gap(8.0),
                    )
                })
                .children((
                    Text(format!("{title} ↗")).style(move || {
                        let theme = use_theme();
                        text(14.0 * theme.text_scale, 400, theme.text.secondary)
                            .line_height_ratio(1.35)
                    }),
                    row_badge(badge),
                )),
        ),
        NavNode::Folder {
            title,
            slug,
            index_route,
            badge,
            children,
            ..
        } => AnyView::new(folder_view(state, title, slug, index_route, badge, children, depth)),
    }
}

fn folder_toggle(state: DocsState, slug: &str, title: &str) -> Node {
    let (s_exp, s_press) = (slug.to_owned(), slug.to_owned());
    Node::new()
        .test_id(format!("docs-nav-toggle-{slug}"))
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(format!("Toggle {title} section"))
                .expanded(move || expanded(state.is_folder_collapsed(&s_exp))),
        )
        .with(focusable_mod())
        .on_press(move |_| state.toggle_folder(&s_press))
}

#[allow(clippy::too_many_arguments)]
fn folder_view(
    state: DocsState,
    title: String,
    slug: String,
    index_route: Option<String>,
    badge: Option<String>,
    children: Vec<NavNode>,
    depth: usize,
) -> impl View {
    let s_chev = slug.clone();
    let s_vis = slug.clone();
    let chev = chevron(move || state.is_folder_collapsed(&s_chev));
    let header: AnyView = match index_route {
        Some(route) => AnyView::new(
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).flex_row().align_items(FlexAlign::Center).gap(2.0))
                .child(page_link(
                    state,
                    format!("docs-nav-{}", route_test_id_slug(&route)),
                    title.clone(),
                    &route,
                    badge,
                    true,
                    depth == 0,
                ))
                .child(folder_toggle(state, &slug, &title).style(move || {
                    let theme = use_theme();
                    quiet_row(&theme)
                        .flex_shrink(0.0)
                        .justify_content(FlexJustify::Center)
                        .width_px(28.0)
                        .height_px(28.0)
                }).child(chev)),
        ),
        None => AnyView::new(
            folder_toggle(state, &slug, &title)
                .style(move || {
                    let theme = use_theme();
                    let pad_y = if depth == 0 { 4.0 } else { 5.0 };
                    let min_h = if depth == 0 { 28.0 } else { 32.0 };
                    quiet_row(&theme)
                        .width_pct(100.0)
                        .min_height_px(theme.scaled_control_px(min_h))
                        .justify_content(FlexJustify::SpaceBetween)
                        .padding_xy(10.0, pad_y)
                        .gap(8.0)
                })
                .child(row_label(title, || false, depth == 0))
                .child(row_badge(badge))
                .child(chev),
        ),
    };

    let body = Show::new(
        move || !state.is_folder_collapsed(&s_vis),
        move || {
            let rows: Vec<AnyView> = children
                .iter()
                .cloned()
                .map(|child| AnyView::new(SidebarNodeView::new(child, depth + 1)))
                .collect();
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).flex_row().padding_left(10.0).padding_y(2.0))
                .child(Node::new().style(move || {
                    let theme = use_theme();
                    TypedStyle::new().width_px(1.0).flex_shrink(0.0).bg(theme.border.default)
                }))
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0).flex_col().gap(1.0).padding_left(6.0))
                        .children(rows),
                )
        },
    );

    Node::new()
        .test_id(format!("docs-sidebar-folder-{slug}"))
        .style(move || {
            let mut st = TypedStyle::new().width_pct(100.0).flex_col().gap(1.0);
            if depth == 0 {
                st = st.margin_top(12.0);
            }
            st
        })
        .child(header)
        .child(body)
}

/// A sidebar group: plain rows, a hairline-divided run, or a collapsible titled category.
#[component]
pub(crate) fn SidebarGroupView(group: SidebarGroup, first: bool) -> impl View {
    let state = use_docs_state();
    // A titled category heads its rows itself, so they start one level down (no folder
    // headings); an untitled group's top-level folders are its section headings.
    let depth = usize::from(group.title.is_some());
    let list = move |items: &[NavNode]| {
        let rows: Vec<AnyView> = items
            .iter()
            .cloned()
            .map(|node| AnyView::new(SidebarNodeView::new(node, depth)))
            .collect();
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(1.0))
            .children(rows)
    };
    let Some(title) = group.title else {
        return AnyView::new(
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).flex_col().gap(8.0))
                .child((group.divider && !first).then(|| Separator::new().nv_style(TypedStyle::new().margin_y(6.0))))
                .child(list(&group.items)),
        );
    };

    let key = group.key;
    let items = group.items;
    let (k_exp, k_chev, k_press, k_vis) = (key.clone(), key.clone(), key.clone(), key.clone());
    AnyView::new(
        Node::new()
            .test_id(format!("docs-sidebar-category-{key}"))
            .style(move || TypedStyle::new().width_pct(100.0).flex_col().gap(2.0).margin_top(if first { 0.0 } else { 10.0 }))
            .child(
                Node::new()
                    .test_id(format!("docs-category-toggle-{key}"))
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Button)
                            .label(title.clone())
                            .expanded(move || expanded(state.is_category_collapsed(&k_exp))),
                    )
                    .with(focusable_mod())
                    .style(move || {
                        let theme = use_theme();
                        quiet_row(&theme)
                            .width_pct(100.0)
                            .min_height_px(theme.scaled_control_px(28.0))
                            .padding_xy(10.0, 4.0)
                            .gap(8.0)
                    })
                    .on_press(move |_| state.toggle_category(&k_press))
                    .child(Text(title).style(move || {
                        let theme = use_theme();
                        text(13.0 * theme.text_scale, 600, theme.text.secondary)
                            .flex_grow(1.0)
                            .min_width_px(0.0)
                    }))
                    .child(chevron(move || state.is_category_collapsed(&k_chev))),
            )
            .child(Show::new(move || !state.is_category_collapsed(&k_vis), move || list(&items))),
    )
}
