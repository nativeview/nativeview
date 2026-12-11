//! In-place sidebar filter input (`docs-sidebar-filter`): narrows the tree as you type, Enter opens
//! the first match, Escape or the clear button empties it.

use std::rc::Rc;

use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, PointerEvents};
use nativeview_ui::{use_theme, with_input_states, NativeTextInput};
use nativeview_view::{component, AriaProps, Node, Show, View};

use super::tree::{filter_nodes, first_route};
use crate::render::focusable_mod;
use crate::shell::icons;
use crate::state::{navigate_to, use_docs_state, DocsState};
use crate::tokens::{control_radius, icon, quiet_row, surface};

fn open_first_match(state: DocsState, root_slug: Option<&str>) {
    let target = state.with_untracked(|s| {
        let items = s.config.scoped_sidebar_items(&s.site.nav.items, root_slug);
        let hits = filter_nodes(&items, s.sidebar.filter());
        first_route(&hits).map(|r| s.config.docs_route_for_content(r))
    });
    if let Some(route) = target {
        navigate_to(state, route);
    }
}

/// Filter input shown above a section's sidebar tree when the section configures one.
#[component]
pub(crate) fn SidebarFilter(placeholder: String, root_slug: Option<String>, input_id: String) -> impl View {
    let state = use_docs_state();
    let slug = root_slug.clone();
    Node::new()
        .style(TypedStyle::new().width_pct(100.0).position_relative().flex_row().margin_bottom(10.0))
        .child(
            NativeTextInput::new()
                .id(input_id.clone())
                .test_id(input_id)
                .accessibility_role(AriaRole::SearchBox)
                .accessibility_label(placeholder.clone())
                .placeholder(placeholder)
                .value(move || state.sidebar_filter())
                .nv_style(move || {
                    let theme = use_theme();
                    let bg = surface::elevated(&theme);
                    Some(with_input_states(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .height_px(32.0)
                            .padding_left(30.0)
                            .padding_right(30.0)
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
                .on_change(move |next: String| state.set_sidebar_filter(next))
                .on_submit(move |_| open_first_match(state, slug.as_deref()))
                .on_key_down(Rc::new(move |cx| {
                    if matches!(cx.event().key(), "Escape" | "Esc") && !state.sidebar_filter().is_empty() {
                        cx.stop_propagation();
                        state.set_sidebar_filter(String::new());
                    }
                })),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(10.0)
                        .inset_top_px(9.0)
                        .pointer_events(PointerEvents::None),
                )
                .child(icon(icons::SEARCH, 14.0, |t| t.text.tertiary)),
        )
        .child(Show::new(
            move || !state.sidebar_filter().is_empty(),
            move || {
                Node::new()
                    .test_id("docs-sidebar-filter-clear")
                    .aria(AriaProps::new().role(AriaRole::Button).label("Clear filter"))
                    .with(focusable_mod())
                    .style(move || {
                        let theme = use_theme();
                        quiet_row(&theme)
                            .position_absolute()
                            .inset_right_px(4.0)
                            .inset_top_px(4.0)
                            .width_px(24.0)
                            .height_px(24.0)
                            .justify_content(nativeview_abi::FlexJustify::Center)
                    })
                    .on_press(move |_| state.set_sidebar_filter(String::new()))
                    .child(icon(icons::X, 14.0, |t| t.text.secondary))
            },
        ))
}
