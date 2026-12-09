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
use nativeview_style::{cn, tw, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Separator,
};
use nativeview_view::{AriaProps, Node, Prop, Show, Text, View, component, view};

use crate::direct_host;
use crate::state::{ActiveView, HOST_SURFACES};
use crate::theme::badge_min_w;
use crate::ui::store::{NavCounts, use_studio};
use crate::ui::style::{
    pressable_mod, studio_control_class, studio_control_label_class, use_studio_style,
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

fn count_badge_min_w(label: &str) -> TypedStyle {
    TypedStyle::new().min_width_px(badge_min_w(label) as f32)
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
        .class(move || {
            cn((
                studio_control_class(is_active(), false),
                tw!("w-full shrink-0 flex-row justify-between items-center h-[28px]"),
            ))
        })
        .style(move || {
            let mut st = TypedStyle::new().padding_x(padding as f32);
            st.merge(&use_studio_style().xray_control());
            st
        })
        .on_press(move |_| store.update(|st| st.select_view(view)))
        .child(Text(label).class(move || studio_control_label_class(is_active())))
        .child(view! {
            Badge(
                label: count_str,
                variant: move || if is_active() { BadgeVariant::Accent } else { BadgeVariant::Neutral },
                class: "min-h-[18px] shrink-0 px-1 py-0 rounded-full",
                nv_style: move || count_badge_min_w(&count_str()),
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

    let pill_class = |active: Option<bool>| -> StyleSpec {
        let base = tw!("min-h-[26px] shrink-0 px-2 rounded-full whitespace-nowrap");
        match active {
            Some(a) => cn((base, studio_control_class(a, true))),
            None => base,
        }
    };
    let pill_style = |w: f32| {
        move || {
            let mut st = TypedStyle::new().min_width_px(w);
            st.merge(&use_studio_style().xray_control());
            st
        }
    };

    view! {
        Node(
            test_id: "mobile-top-bar",
            class: "w-full shrink-0 flex-row justify-between items-center h-[42px] px-2.5 bg-surface border border-border-subtle",
            style: move || use_studio_style().xray_panel(),
        ) {
            Node(class: "flex-row items-center gap-2") {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "mobile-toggle-nav",
                    class: move || pill_class(Some(store.nav.with(|n| n.mobile_nav_open))),
                    nv_style: pill_style(52.0),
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
                Text("AETHER", class: "text-[13px] text-accent-foreground")
            }
            Node(class: "flex-row items-center gap-1.5") {
                Button(
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    test_id: "btn-new-task",
                    class: pill_class(None),
                    nv_style: move || TypedStyle::new().min_width_px(58.0),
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
                    class: move || pill_class(Some(store.nav.with(|n| n.mobile_studio_open))),
                    nv_style: pill_style(72.0),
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
                        class: "w-full shrink-0 p-2 gap-[5px] rounded-none border border-border",
                        nv_style: move || use_studio_style().xray_card(),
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
        .class(move || {
            cn((
                studio_control_class(studio_open(), false),
                tw!("w-full shrink-0 flex-row justify-between items-center h-[30px] px-[9px]"),
            ))
        })
        .style(move || use_studio_style().xray_control())
        .on_press(move |_| store.update(|st| st.toggle_studio_panel()))
        .child(Text("NV Studio").class(tw!("text-[11px] text-foreground")))
        .child(view! {
            Badge(
                label: move || if studio_open() { "ON" } else { "OFF" },
                variant: move || if studio_open() { BadgeVariant::Accent } else { BadgeVariant::Neutral },
                class: "min-h-[18px] shrink-0 px-1 py-0 rounded-full",
                nv_style: move || count_badge_min_w(if studio_open() { "ON" } else { "OFF" }),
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
            class: "w-[172px] h-full shrink-0 flex-col p-3 gap-2 bg-surface border border-border-subtle",
            style: move || use_studio_style().xray_panel(),
        ) {
            Card(
                variant: CardVariant::Subtle,
                class: "w-full shrink-0 p-2 gap-0.5 bg-sunken rounded-md border border-border",
                nv_style: move || use_studio_style().xray_card(),
            ) {
                Text("AETHER", class: "text-[15px] text-accent-foreground")
                Text("LOCAL-FIRST | NV", class: "text-[10px] text-muted-foreground uppercase")
            }

            Node(
                aria: AriaProps::new().role(AriaRole::TabList),
                class: "w-full shrink-0 flex-col gap-[5px]",
                style: move || use_studio_style().xray_row(),
            ) {
                NavTabList(padding: 9)
            }

            Node(class: "w-full flex-1")

            Separator()

            Node(
                class: "w-full shrink-0 flex-col gap-1.5",
                style: move || use_studio_style().xray_row(),
            ) {
                Button(
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    test_id: "btn-new-task",
                    class: "w-full h-[30px] min-h-[30px] shrink-0 px-1.5 py-0 rounded-md",
                    nv_style: move || use_studio_style().xray_row(),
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

    let step_class = |enabled: bool| -> StyleSpec {
        cn((
            tw!("w-[22px] h-5 min-h-5 shrink-0 px-0 rounded-sm bg-subtle border border-border"),
            if enabled {
                tw!("opacity-100")
            } else {
                tw!("opacity-35")
            },
        ))
    };

    view! {
        Node(
            test_id: "route-nav-bar",
            class: "w-full shrink-0 flex-row items-center gap-1 px-1.5 py-[3px] bg-sunken rounded-md border border-border",
            style: move || use_studio_style().xray_card(),
        ) {
            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: "nav-back",
                accessibility_label: "Navigate back",
                class: move || step_class(store.route.with(|r| r.can_back)),
                nv_style: move || use_studio_style().xray_card(),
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
                class: move || step_class(store.route.with(|r| r.can_forward)),
                nv_style: move || use_studio_style().xray_card(),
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
                class: "flex-1 text-[10px] text-muted-foreground",
            )
            Button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                test_id: "btn-copy-route-url",
                accessibility_label: "Copy deep-link route URL",
                class: move || {
                    cn((
                        tw!("min-h-5 shrink-0 px-1.5 rounded-full whitespace-nowrap bg-subtle border border-accent-foreground"),
                        if compact_header.get() {
                            tw!("min-w-[34px]")
                        } else {
                            tw!("min-w-[58px]")
                        },
                    ))
                },
                nv_style: move || use_studio_style().xray_control(),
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
