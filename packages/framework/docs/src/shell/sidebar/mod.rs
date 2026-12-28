//! Left navigation sidebar (`AriaRole::Navigation`): inline on desktop (`>= 960pt`) on the
//! sidebar surface, or a left [`nativeview_ui::Sheet`] drawer on smaller viewports. Titled
//! separators become collapsible categories, and sections that configure
//! [`crate::DocsNavSection::with_sidebar_filter`] get an in-place filter.

mod filter;
mod rows;
mod tree;

pub use rows::route_test_id_slug;

use nativeview_motion::projection::LayoutGroup;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaCurrent, AriaRole, Display};
use nativeview_ui::{link_href_modifier, use_theme, Orientation, Separator, Sheet, SheetEdge};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Text, View};

use self::filter::SidebarFilter;
use self::rows::SidebarGroupView;
use self::tree::{filter_nodes, group_by_category};
use crate::render::{focusable_mod, scroll_y};
use crate::state::{navigate_to, use_docs_state, DocsState};
use crate::tokens::{
    above_indicator, active_fill, quiet_row, sliding_fill, surface, text, DESKTOP_MIN_PX,
    row_radius, DRAWER_WIDTH, SIDEBAR_WIDTH,
};

/// The active section's sidebar scope: `(is_api, root_slug, filter placeholder)`.
fn sidebar_scope(state: DocsState) -> (bool, Option<String>, Option<String>) {
    let active = state.active_route();
    state.with_untracked(|s| {
        let is_api = s
            .config
            .unlocalized_content_route(active.as_str())
            .is_some_and(|cr| crate::state::is_api_content_route(&cr));
        let section = s.config.active_section_for(active.as_str());
        (
            is_api,
            section.and_then(|sec| sec.sidebar_root_slug.clone()),
            section.and_then(|sec| sec.sidebar_filter.clone()),
        )
    })
}

/// Section switcher at the top of the mobile drawer (the navbar tabs are hidden there).
fn mobile_sections(state: DocsState) -> Option<impl View> {
    let sections = state.config().sections;
    (!sections.is_empty()).then(|| {
        Match::new(
            move || state.locale(),
            move |_: &String| {
                let rows: Vec<AnyView> = sections
                    .iter()
                    .cloned()
                    .map(|sec| {
                        let (route, href) = state.with_untracked(|s| {
                            let r = s.localized_public_route(&sec.default_route);
                            let h = s.config.resolve_href(r.as_str());
                            (r, h)
                        });
                        let is_active = state.is_section_active_signal(&sec.id);
                        AnyView::new(
                            Node::new()
                                .test_id(format!("docs-mobile-section-{}", sec.id))
                                .aria(AriaProps::new().role(AriaRole::Link).current(move || {
                                    is_active.get().then_some(AriaCurrent::Page)
                                }))
                                .with(focusable_mod())
                                .with(link_href_modifier(href))
                                .style(move || quiet_row(&use_theme()).padding_xy(10.0, 7.0))
                                .on_press(move |_| navigate_to(state, route.clone()))
                                .child(nativeview_view::Show::new(
                                    move || is_active.get(),
                                    || {
                                        sliding_fill("docs-mobile-section-active", |t| {
                                            TypedStyle::new().bg(active_fill(t)).radius(row_radius(t))
                                        })
                                    },
                                ))
                                .child(Text(sec.label).style(move || {
                                    let theme = use_theme();
                                    let on = is_active.get();
                                    let color = if on { theme.text.primary } else { theme.text.secondary };
                                    above_indicator(text(theme.typography.ui.size, if on { 600 } else { 500 }, color))
                                })),
                        )
                    })
                    .collect();
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0).padding_bottom(12.0))
                    .children(rows)
                    .child(Separator::new().nv_style(TypedStyle::new().margin_top(10.0)))
            },
        )
    })
}

/// Filter input + grouped navigation tree of the active section.
#[component]
fn SidebarNav(mobile_overlay: bool) -> impl View {
    let state = use_docs_state();
    LayoutGroup::provide(if mobile_overlay { "docs-sidebar-drawer" } else { "docs-sidebar-desktop" });
    let tree = Match::new(
        move || (sidebar_scope(state), state.sidebar_filter(), state.locale()),
        move |((is_api, root_slug, _), query, active_locale): &(
            (bool, Option<String>, Option<String>),
            String,
            String,
        )| {
            if *is_api {
                return AnyView::new(crate::api_view::ApiSidebarView::new());
            }
            let items = state.with_untracked(|s| {
                let locale_items = crate::locale::filter_nav_for_locale(
                    &s.site.nav.items,
                    &s.config.locales,
                    Some(s.config.default_locale_code()),
                    active_locale,
                );
                s.config.scoped_sidebar_items(&locale_items, root_slug.as_deref())
            });
            let groups = group_by_category(filter_nodes(&items, query));
            if groups.is_empty() {
                let msg = format!("No matches for \u{201c}{}\u{201d}", query.trim());
                return AnyView::new(
                    Text(msg).test_id("docs-sidebar-empty").style(move || {
                        let theme = use_theme();
                        text(theme.typography.ui.size, 400, theme.text.secondary).padding_xy(10.0, 8.0)
                    }),
                );
            }
            let views: Vec<AnyView> = groups
                .into_iter()
                .enumerate()
                .map(|(idx, group)| AnyView::new(SidebarGroupView::new(group, idx == 0)))
                .collect();
            AnyView::new(
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).flex_col().gap(6.0))
                    .children(views),
            )
        },
    );
    let filter = Match::new(
        move || {
            let (is_api, root_slug, placeholder) = sidebar_scope(state);
            (!is_api).then_some((placeholder?, root_slug))
        },
        move |scope: &Option<(String, Option<String>)>| {
            scope.clone().map_or_else(AnyView::empty, |(placeholder, root_slug)| {
                let id = if mobile_overlay { "docs-sidebar-filter-mobile" } else { "docs-sidebar-filter" };
                AnyView::new(SidebarFilter::new(placeholder, root_slug, id.to_owned()))
            })
        },
    );
    (mobile_overlay.then(|| mobile_sections(state)).flatten(), filter, tree)
}

/// Left sidebar rendered inline at `272px` on desktop (`>= 960pt`) or as a left-anchored
/// [`nativeview_ui::Sheet`] top-layer modal drawer on mobile.
#[component]
pub fn DocsSidebar(mobile_overlay: bool) -> impl View {
    let state = use_docs_state();

    if mobile_overlay {
        return AnyView::new(
            Sheet::new(move || state.mobile_drawer_open())
                .edge(SheetEdge::Leading)
                .width_px(DRAWER_WIDTH)
                .title("Navigation")
                .close_label("Close")
                .close_test_id("docs-sidebar-close")
                .accessibility_label("Documentation sidebar")
                .previous_focus("docs-mobile-menu-toggle")
                .close_on_escape(true)
                .close_on_backdrop(true)
                .test_id("docs-sidebar-drawer")
                .on_close(move |()| state.set_mobile_drawer(false))
                .children(move || {
                    Node::new()
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Navigation)
                                .label("Documentation navigation"),
                        )
                        .style(TypedStyle::new().width_pct(100.0).flex_col().padding_xy(4.0, 0.0))
                        .child(SidebarNav::new(true))
                }),
        );
    }

    AnyView::new(
        Node::new()
            .debug_id("docs-sidebar-desktop")
            .test_id("docs-sidebar-desktop")
            .show_on(MediaQuery::min_width(DESKTOP_MIN_PX))
            .aria(
                AriaProps::new()
                    .role(AriaRole::Navigation)
                    .label("Documentation sidebar"),
            )
            .style(move || {
                let theme = use_theme();
                let style = TypedStyle::new()
                    .width_px(SIDEBAR_WIDTH)
                    .height_pct(100.0)
                    .flex_shrink(0.0)
                    .flex_row()
                    .bg(surface::sidebar(&theme));
                if state.sidebar_collapsed() {
                    style.display(Display::None)
                } else {
                    style
                }
            })
            .child(
                Node::new()
                    .test_id("docs-sidebar-scroll")
                    .with(scroll_y())
                    .style(
                        TypedStyle::new()
                            .flex_grow(1.0)
                            .flex_shrink(1.0)
                            .min_width_px(0.0)
                            .height_pct(100.0)
                            .flex_col()
                            .padding_xy(16.0, 12.0)
                            .padding_bottom(32.0),
                    )
                    .child(SidebarNav::new(false)),
            )
            .child(
                Separator::new()
                    .orientation(Orientation::Vertical)
                    .nv_style(TypedStyle::new().flex_shrink(0.0)),
            ),
    )
}
