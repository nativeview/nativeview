//! Gliding Sidebar & Hover Indicator Showcase (Layout section): exercises
//! [`SidebarLayout`], [`Sidebar`], [`SidebarSubgroup`], collapsed-ancestor fallback anchoring,
//! rail collapse, and [`GlideFit`] gliding sub-tabs inside `examples/kitchen-sink`.

use nativeview_reactive::{Callback, LocalSignal, Signal};
use nativeview_style::{tw, TypedStyle};
use nativeview_tables::tables::{BorderStyle, Display, Overflow};
use nativeview_ui::{
    GlideFit, Icon, IconSize, IconSource, Sidebar, SidebarBody, SidebarCollapseBehavior,
    SidebarContent, SidebarHeader, SidebarHoverStyle, SidebarIndicatorStyle, SidebarItem,
    SidebarLayout, SidebarMode, SidebarSubgroup, SidebarTrigger, TabList, TabListVariant,
    TabTrigger, TabsRoot,
};
use nativeview_view::{component, view, AnyView, ChildrenFn, Node, Prop, Text, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

fn ks_nav_icon(paths: &'static [&'static str]) -> AnyView {
    AnyView::new(
        Icon::new(IconSource::from_stroked_paths(24.0, 24.0, 1.75, paths)).size(IconSize::Px(15.0)),
    )
}

#[component]
pub fn SidebarGlideShowcase(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let active = Signal::new(Some(String::from("inbox")));
    let mode = LocalSignal::new(SidebarMode::Expanded);
    let sub_tab = Signal::new(String::from("issues"));

    view! {
        DemoStage(
            test_id: "ks-sidebar-glide-card",
            title: move || Some(copy("SidebarLayout & Glide Indicators", pseudo.get())),
        ) {
            Node(
                class: tw!("w-full rounded-xl border border-border bg-card"),
                style: TypedStyle::new()
                    .height_px(320.0)
                    .overflow_mode(Overflow::Hidden)
                    .border_style(BorderStyle::Solid),
            ) {
                SidebarLayout(
                    active: move || active.get(),
                    on_active_change: Callback::new(move |next| active.set(next)),
                    mode: move || Some(mode.get()),
                    on_mode_change: Callback::new(move |next| mode.set(next)),
                    collapse_behavior: SidebarCollapseBehavior::Rail,
                    default_expanded: vec![String::from("projects")],
                    width_px: 210.0,
                    rail_width_px: 54.0,
                    indicator_style: SidebarIndicatorStyle::Elevated,
                    hover_style: SidebarHoverStyle::Glide,
                    toggle_shortcut: false,
                    sidebar: AnyView::new(
                        Sidebar::builder()
                            .accessibility_label("Showcase workspace navigation")
                            .children(AnyView::new((
                                SidebarHeader::builder()
                                    .children(AnyView::new(
                                        Node::new()
                                            .class(move || {
                                                if mode.get().is_rail() {
                                                    tw!("flex-row items-center justify-center w-full")
                                                } else {
                                                    tw!("flex-row items-center justify-between w-full")
                                                }
                                            })
                                            .child(
                                                Text("Workspace")
                                                    .class(tw!("text-xs font-semibold text-foreground truncate"))
                                                    .style(move || {
                                                        if mode.get().is_rail() {
                                                            TypedStyle::new().display(Display::None)
                                                        } else {
                                                            TypedStyle::new()
                                                        }
                                                    }),
                                            )
                                            .child(
                                                SidebarTrigger::builder()
                                                    .test_id("ks-sidebar-glide-toggle")
                                                    .build(),
                                            ),
                                    ))
                                    .build(),
                                SidebarBody::builder()
                                    .children(AnyView::new((
                                        SidebarItem::builder()
                                            .value("inbox")
                                            .label("Inbox")
                                            .icon(ks_nav_icon(&[
                                                "M22 12h-6l-2 3h-4l-2-3H2",
                                                "M5.45 5.11L2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z",
                                            ]))
                                            .test_id("ks-sg-inbox")
                                            .build(),
                                        SidebarSubgroup::builder()
                                            .value("projects")
                                            .label("Projects")
                                            .icon(ks_nav_icon(&[
                                                "M12 2L2 7l10 5 10-5-10-5Z",
                                                "M2 12l10 5 10-5",
                                                "M2 17l10 5 10-5",
                                            ]))
                                            .default_open(true)
                                            .test_id("ks-sg-projects")
                                            .children(ChildrenFn::new(|| {
                                                AnyView::new((
                                                    SidebarItem::builder()
                                                        .value("sso")
                                                        .label("SSO rollout")
                                                        .test_id("ks-sg-sso")
                                                        .build(),
                                                    SidebarItem::builder()
                                                        .value("billing")
                                                        .label("Billing revamp")
                                                        .test_id("ks-sg-billing")
                                                        .build(),
                                                ))
                                            }))
                                            .build(),
                                        SidebarItem::builder()
                                            .value("settings")
                                            .label("Settings")
                                            .icon(ks_nav_icon(&[
                                                "M4 21v-7",
                                                "M4 10V3",
                                                "M12 21v-9",
                                                "M12 8V3",
                                                "M20 21v-5",
                                                "M20 12V3",
                                                "M2 14h4",
                                                "M10 8h4",
                                                "M18 16h4",
                                            ]))
                                            .test_id("ks-sg-settings")
                                            .build(),
                                    )))
                                    .build(),
                            )))
                            .build(),
                    ),
                    content: AnyView::new(
                        SidebarContent::builder()
                            .class(tw!("p-4 gap-3"))
                            .children(AnyView::new((
                                Text(move || {
                                    match active.get().as_deref() {
                                        Some("projects") => "Projects",
                                        Some("sso") => "Projects › SSO rollout",
                                        Some("billing") => "Projects › Billing revamp",
                                        Some("settings") => "Settings",
                                        _ => "Inbox",
                                    }
                                })
                                .class(tw!("text-sm font-semibold text-foreground")),
                                TabsRoot::builder()
                                    .value(move || Some(sub_tab.get()))
                                    .default_value("issues")
                                    .has_panels(false)
                                    .on_change(Callback::new(move |next| sub_tab.set(next)))
                                    .children(AnyView::new(
                                        TabList::builder()
                                            .variant(TabListVariant::Plain)
                                            .gliding(true)
                                            .hover_glide(true)
                                            .indicator_fit(GlideFit::BottomBar {
                                                thickness_px: 2.0,
                                            })
                                            .class(tw!("bg-transparent rounded-none border-0 border-b border-border p-0 gap-1"))
                                            .children(AnyView::new((
                                                TabTrigger::builder()
                                                    .value("issues")
                                                    .class(tw!("px-2.5 py-1"))
                                                    .children(AnyView::new(Text("Issues")))
                                                    .build(),
                                                TabTrigger::builder()
                                                    .value("updates")
                                                    .class(tw!("px-2.5 py-1"))
                                                    .children(AnyView::new(Text("Updates")))
                                                    .build(),
                                            )))
                                            .build(),
                                    ))
                                    .build(),
                            )))
                            .build(),
                    ),
                )
            }
        }
    }
}
