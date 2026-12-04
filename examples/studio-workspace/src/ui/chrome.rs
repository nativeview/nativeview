//! Responsive navigation chrome for **Aether Studio Workspace**:
//! - Mobile portrait compact top bar + collapsible navigation drawer (`SizeClass::Compact`)
//! - Desktop fixed left sidebar (`SizeClass::Medium` / `SizeClass::Expanded`)
//! - Synchronized `nativeview-router` Back/Forward route bar with `nativeview-clipboard` deep-link URL copy
//!
//! Fine-grained reactive closures subscribe only at the leaves: the tab list reads `nav` + `counts`,
//! the Studio toggle reads `chrome`, and the route bar reads `route`, so typing, scrolling,
//! creating content, or toggling the panel never remounts an unrelated pane.

use nativeview_app::use_direct_host;
use nativeview_router::Routable;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, WhiteSpace};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Separator,
};
use nativeview_view::{AriaProps, Node, Prop, Show, Text, View, component, view};

use crate::direct_host;
use crate::state::{ActiveView, HOST_SURFACES};
use crate::theme::badge_min_w;
use crate::ui::store::{NavCounts, use_studio};
use crate::ui::style::{
    StudioStyle, StudioStyleExt, badge_dims, fixed_dims, min_w_dims, pressable_mod, row_between,
    row_center, text_style, use_studio_style,
};

struct NavSpec {
    view: ActiveView,
    test_id: &'static str,
    label: &'static str,
    count: fn(&NavCounts) -> String,
}

const NAV_SPECS: [NavSpec; 8] = [
    NavSpec {
        view: ActiveView::Board,
        test_id: "nav-board",
        label: "Board",
        count: |c| c.tasks.to_string(),
    },
    NavSpec {
        view: ActiveView::ChannelEngineering,
        test_id: "nav-engineering",
        label: "# engineering",
        count: |c| c.eng_messages.to_string(),
    },
    NavSpec {
        view: ActiveView::ChannelDesign,
        test_id: "nav-design",
        label: "# design-sync",
        count: |c| c.design_messages.to_string(),
    },
    NavSpec {
        view: ActiveView::Docs,
        test_id: "nav-docs",
        label: "Docs",
        count: |c| c.docs.to_string(),
    },
    NavSpec {
        view: ActiveView::Workbench,
        test_id: "nav-workbench",
        label: "Workbench",
        count: |_| HOST_SURFACES.len().to_string(),
    },
    NavSpec {
        view: ActiveView::Stream100k,
        test_id: "nav-stream",
        label: "100k Stream",
        count: |_| "100k".into(),
    },
    NavSpec {
        view: ActiveView::Islands,
        test_id: "nav-islands",
        label: "Islands",
        count: |c| c.island_cards.to_string(),
    },
    NavSpec {
        view: ActiveView::Metrics,
        test_id: "nav-metrics",
        label: "Metrics",
        count: |c| c.stress_rows.to_string(),
    },
];

fn count_badge_style(s: &StudioStyle, label: &str) -> TypedStyle {
    s.compact_control(
        badge_dims(badge_min_w(label) as f32, 18.0),
        4,
        s.m.pill_radius,
        None,
    )
}

/// One navigation tab (sidebar or mobile drawer).
#[component]
fn NavTab(
    view: ActiveView,
    test_id: &'static str,
    label: &'static str,
    count_fn: fn(&NavCounts) -> String,
    padding: u32,
) -> impl View {
    let store = use_studio();
    let is_active = move || store.nav.with(|n| n.active_view == view);
    let count_str = move || store.counts.with(|c| count_fn(&c.counts));

    Node::new()
        .test_id(test_id)
        .with(pressable_mod())
        .aria(
            AriaProps::new()
                .role(AriaRole::Tab)
                .selected(move || {
                    Some(if is_active() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }),
        )
        .style(move || {
            let s = use_studio_style();
            let active = is_active();
            row_between()
                .height_px(28.0)
                .padding_x(padding as f32)
                .bg(s.control_bg(active))
                .radius(s.m.button_radius as f32)
                .outline(s.control(active))
        })
        .on_press(move |_| store.update(|st| st.select_view(view)))
        .child(
            Text(label).style(move || {
                let s = use_studio_style();
                text_style(s.control_fg(is_active()), 11.0)
            }),
        )
        .child(view! {
            Badge(
                label: count_str,
                variant: move || if is_active() { BadgeVariant::Accent } else { BadgeVariant::Neutral },
                nv_style: move || {
                    let s = use_studio_style();
                    let cnt = count_str();
                    count_badge_style(&s, &cnt)
                },
            )
        })
}

/// The 8 static view tabs with reactive active states and badge counts.
#[component]
fn NavTabList(padding: u32) -> impl View {
    NAV_SPECS
        .iter()
        .map(|spec| {
            view! {
                NavTab(
                    view: spec.view,
                    test_id: spec.test_id,
                    label: spec.label,
                    count_fn: spec.count,
                    padding: padding,
                )
            }
        })
        .collect::<Vec<_>>()
}

/// Mobile portrait top bar plus its collapsible navigation drawer.
#[component]
pub(crate) fn MobileChrome() -> impl View {
    let store = use_studio();
    let host = use_direct_host();

    let pill = move |w: f32, active: Option<bool>| {
        let s = use_studio_style();
        s.compact_control(min_w_dims(w, 26.0), 8, s.m.pill_radius, active)
            .white_space(WhiteSpace::NoWrap)
    };

    view! {
        Node(
            test_id: "mobile-top-bar",
            style: move || {
                let s = use_studio_style();
                row_between()
                    .height_px(42.0)
                    .padding_x(10.0)
                    .bg(s.t.surface.base)
                    .outline(s.panel())
            },
        ) {
            Node(style: row_center(8.0)) {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "mobile-toggle-nav",
                    nv_style: move || {
                        let open = store.nav.with(|n| n.mobile_nav_open);
                        pill(52.0, Some(open))
                    },
                    on_press: move |()| store.update(|st| st.toggle_mobile_nav()),
                ) {
                    Text(move || {
                        if store.nav.with(|n| n.mobile_nav_open) {
                            "Close"
                        } else {
                            "Menu"
                        }
                    })
                }
                Text(
                    "AETHER",
                    style: move || text_style(use_studio_style().t.text.link, 13.0),
                )
            }
            Node(style: row_center(6.0)) {
                Button(
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    test_id: "btn-new-task",
                    nv_style: move || pill(58.0, None),
                    on_press: move |()| {
                        store.update(|st| st.create_new_task());
                        let services = store.services();
                        direct_host::haptic_confirm_batch(Some(&host), Some(services.slots()));
                    },
                ) {
                    Text("+ Task")
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "btn-toggle-studio",
                    nv_style: move || {
                        let open = store.nav.with(|n| n.mobile_studio_open);
                        pill(72.0, Some(open))
                    },
                    on_press: move |()| store.update(|st| st.toggle_studio_panel()),
                ) {
                    Text(move || {
                        if store.nav.with(|n| n.mobile_studio_open) {
                            "Studio ON"
                        } else {
                            "Studio OFF"
                        }
                    })
                }
            }
        }

        {Show::new(
            move || store.nav.with(|n| n.mobile_nav_open),
            || {
                view! {
                    Card(
                        variant: CardVariant::Outlined,
                        test_id: "mobile-nav-drawer",
                        padding: 8.0,
                        gap: 5.0,
                        nv_style: move || {
                            let s = use_studio_style();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_shrink(0.0)
                                .radius(0.0)
                                .outline(s.card())
                        },
                    ) {
                        NavTabList(padding: 10)
                    }
                }
            },
        )}
    }
}

/// The sidebar's docked-Studio toggle: the only sidebar part subscribed to `chrome`.
#[component]
fn StudioPanelToggle() -> impl View {
    let store = use_studio();
    let studio_open = move || store.chrome.with(|c| c.panel_open);

    Node::new()
        .test_id("btn-toggle-studio")
        .with(pressable_mod())
        .style(move || {
            let s = use_studio_style();
            let open = studio_open();
            row_between()
                .height_px(30.0)
                .padding_x(9.0)
                .bg(s.control_bg(open))
                .radius(s.m.button_radius as f32)
                .outline(s.control(open))
        })
        .on_press(move |_| store.update(|st| st.toggle_studio_panel()))
        .child(
            Text("NV Studio").style(move || text_style(use_studio_style().t.text.primary, 11.0)),
        )
        .child(view! {
            Badge(
                label: move || if studio_open() { "ON" } else { "OFF" },
                variant: move || if studio_open() { BadgeVariant::Accent } else { BadgeVariant::Neutral },
                nv_style: move || {
                    let s = use_studio_style();
                    let txt = if studio_open() { "ON" } else { "OFF" };
                    count_badge_style(&s, txt)
                },
            )
        })
}

/// Desktop fixed left sidebar (style-only shell around the subscribed leaves).
#[component]
pub(crate) fn DesktopSidebar() -> impl View {
    let store = use_studio();
    let host = use_direct_host();

    view! {
        Node(
            test_id: "desktop-sidebar",
            style: move || {
                let s = use_studio_style();
                TypedStyle::new()
                    .width_px(172.0)
                    .height_pct(100.0)
                    .flex_shrink(0.0)
                    .flex_col()
                    .padding(12.0)
                    .gap(8.0)
                    .bg(s.t.surface.base)
                    .outline(s.panel())
            },
        ) {
            Card(
                variant: CardVariant::Subtle,
                padding: 8.0,
                gap: 2.0,
                nv_style: move || {
                    let s = use_studio_style();
                    s.card_surface(8, 2, s.t.surface.sunken, s.m.button_radius)
                },
            ) {
                Text(
                    "AETHER",
                    style: move || text_style(use_studio_style().t.text.link, 15.0),
                )
                Text(
                    "LOCAL-FIRST | NV",
                    style: move || text_style(use_studio_style().t.text.tertiary, 10.0),
                )
            }

            Node(
                aria: AriaProps::new().role(AriaRole::TabList),
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_shrink(0.0)
                        .flex_col()
                        .gap(5.0)
                        .outline(s.row())
                },
            ) {
                NavTabList(padding: 9)
            }

            Node(style: TypedStyle::new().width_pct(100.0).flex_1())

            Separator()

            Node(
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_shrink(0.0)
                        .flex_col()
                        .gap(6.0)
                        .outline(s.row())
                },
            ) {
                Button(
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    test_id: "btn-new-task",
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .height_px(30.0)
                                .min_height_px(30.0)
                                .flex_shrink(0.0),
                            6,
                            s.m.button_radius,
                            None,
                        )
                        .outline(s.row())
                    },
                    on_press: move |()| {
                        store.update(|st| st.create_new_task());
                        let services = store.services();
                        direct_host::haptic_confirm_batch(Some(&host), Some(services.slots()));
                    },
                ) {
                    Text("+ New Task")
                }
                StudioPanelToggle()
            }
        }
    }
}

/// `nativeview-router` Back/Forward bar with the current path and a deep-link copy button.
#[component]
pub(crate) fn RouteNavBar(compact_header: Prop<bool>) -> impl View {
    let store = use_studio();
    let host = use_direct_host();
    let compact_header = compact_header.into_copy();

    let step_style = move |enabled: bool| {
        let s = use_studio_style();
        let card = s.card();
        s.compact_control(fixed_dims(22.0, 20.0), 0, s.t.radius.sm as u32, None)
            .bg(s.t.surface.subtle)
            .border(1.0, card.color)
            .opacity(if enabled { 1.0 } else { 0.35 })
    };

    view! {
        Node(
            test_id: "route-nav-bar",
            style: move || {
                let s = use_studio_style();
                row_center(4.0)
                    .width_pct(100.0)
                    .flex_shrink(0.0)
                    .padding_xy(6.0, 3.0)
                    .bg(s.t.surface.sunken)
                    .radius(s.m.button_radius as f32)
                    .outline(s.card())
            },
        ) {
            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: "nav-back",
                accessibility_label: "Navigate back",
                nv_style: move || step_style(store.route.with(|r| r.can_back)),
                on_press: move |()| {
                    store.update(|st| {
                        let _ = st.navigate_back();
                    });
                },
            ) {
                Text("<")
            }
            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: "nav-forward",
                accessibility_label: "Navigate forward",
                nv_style: move || step_style(store.route.with(|r| r.can_forward)),
                on_press: move |()| {
                    store.update(|st| {
                        let _ = st.navigate_forward();
                    });
                },
            ) {
                Text(">")
            }
            Text(
                move || {
                    let compact = compact_header.get();
                    store.route.with(|route| match &route.clipboard_notice {
                        Some(notice) if !compact => {
                            format!("{} | {notice}", route.route.to_path())
                        }
                        _ => route.route.to_path(),
                    })
                },
                test_id: "route-current-path",
                style: move || text_style(use_studio_style().t.text.secondary, 10.0).flex_1(),
            )
            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: "btn-copy-route-url",
                accessibility_label: "Copy deep-link route URL",
                nv_style: move || {
                    let s = use_studio_style();
                    let w = if compact_header.get() { 34.0 } else { 58.0 };
                    s.compact_control(min_w_dims(w, 20.0), 6, s.m.pill_radius, None)
                        .white_space(WhiteSpace::NoWrap)
                        .bg(s.t.surface.subtle)
                        .outline(s.control(true))
                },
                on_press: move |()| {
                    let services = store.services();
                    let ok = store.update(|st| {
                        st.copy_current_route_url(Some(&host), &services).is_ok()
                    });
                    if ok {
                        direct_host::haptic_selection(Some(&host), Some(services.slots()));
                    }
                },
            ) {
                Text(move || if compact_header.get() { "URL" } else { "Copy URL" })
            }
        }
    }
}
