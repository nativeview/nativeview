//! Interactive `"sidebar-glide"` live demo: collapsible workspace [`SidebarLayout`] with
//! spring-gliding active selection pill, magnetic hover glide, expandable `Projects` subgroup
//! with collapsed-ancestor fallback anchoring, rail collapse toggle with tooltips, and
//! variable-width gliding sub-tabs inside the main workspace.

use nativeview_reactive::{Callback, LocalSignal, Signal};
use nativeview_style::{tw, TypedStyle};
use nativeview_tables::tables::{BorderStyle, Display, Overflow};
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Card, CardVariant, GlideFit, Icon, IconSize, IconSource,
    Sidebar, SidebarBody, SidebarCollapseBehavior, SidebarContent, SidebarHeader,
    SidebarHoverStyle, SidebarIndicatorStyle, SidebarItem, SidebarLayout, SidebarMode,
    SidebarSearchTrigger, SidebarSubgroup, SidebarTrigger, TabList, TabListVariant, TabTrigger,
    TabsRoot, Theme, Tone,
};
use nativeview_view::{component, AnyView, ChildrenFn, Match, Node, Text, View};

pub const SIDEBAR_GLIDE_SOURCE: &str = r#"use nativeview_reactive::Signal;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, ChildrenFn, Text, View, component};

#[component]
pub fn WorkspaceSidebar() -> impl View {
    let active = Signal::new(Some(String::from("inbox")));

    SidebarLayout::builder()
        .active(move || active.get())
        .on_active_change(move |next| active.set(next))
        .default_expanded(vec![String::from("projects")])
        .indicator_style(SidebarIndicatorStyle::Elevated)
        .hover_style(SidebarHoverStyle::Glide)
        .sidebar(AnyView::new(
            Sidebar::builder()
                .children(AnyView::new((
                    SidebarHeader::builder()
                        .children(AnyView::new(
                            SidebarSearchTrigger::builder().shortcut_hint("⌘K").build(),
                        ))
                        .build(),
                    SidebarBody::builder()
                        .children(AnyView::new((
                            SidebarItem::builder().value("inbox").label("Inbox").build(),
                            SidebarItem::builder().value("my-issues").label("My issues").build(),
                            SidebarSubgroup::builder()
                                .value("projects")
                                .label("Projects")
                                .children(ChildrenFn::new(|| {
                                    AnyView::new((
                                        SidebarItem::builder().value("sso-rollout").label("SSO rollout").build(),
                                        SidebarItem::builder().value("billing-revamp").label("Billing revamp").build(),
                                        SidebarItem::builder().value("audit-export").label("Audit export").build(),
                                    ))
                                }))
                                .build(),
                            SidebarItem::builder().value("reports").label("Reports").build(),
                            SidebarItem::builder().value("settings").label("Settings").build(),
                        )))
                        .build(),
                )))
                .build(),
        ))
        .content(AnyView::new(
            SidebarContent::builder()
                .children(AnyView::new(Text("Workspace")))
                .build(),
        ))
        .build()
}"#;

#[derive(Clone, Copy)]
enum ProjectTone {
    Success,
    Warning,
    Info,
}

impl ProjectTone {
    fn resolve(self, theme: Theme) -> Tone {
        match self {
            Self::Success => theme.status.success,
            Self::Warning => theme.status.warning,
            Self::Info => theme.status.info,
        }
    }
}

fn dot(tone: ProjectTone) -> AnyView {
    AnyView::new(Node::new().style(move || {
        TypedStyle::new()
            .width_px(7.0)
            .height_px(7.0)
            .radius(999.0)
            .bg(tone.resolve(use_theme()).solid)
    }))
}

fn nav_icon(paths: &'static [&'static str]) -> AnyView {
    // Uniform 15px stroked vector icons inheriting `currentColor` from `SidebarRecipe::item_icon`.
    AnyView::new(
        Icon::new(IconSource::from_stroked_paths(24.0, 24.0, 1.75, paths)).size(IconSize::Px(15.0)),
    )
}

fn skeleton_row(tone: ProjectTone, unread: bool, primary_w: f32, secondary_w: f32) -> Node {
    let unread_dot = Node::new().style(move || {
        TypedStyle::new()
            .width_px(6.0)
            .height_px(6.0)
            .radius(999.0)
            .bg(use_theme().status.info.solid)
            .opacity(if unread { 1.0 } else { 0.0 })
    });
    let avatar = Node::new().style(move || {
        let theme = use_theme();
        let resolved = tone.resolve(theme);
        let fill = if theme.is_dark() {
            resolved.solid.with_alpha(52)
        } else {
            resolved.subtle
        };
        TypedStyle::new()
            .width_px(24.0)
            .height_px(24.0)
            .radius(999.0)
            .bg(fill)
    });
    let bars = Node::new()
        .class(tw!("flex-col gap-1.5 flex-1 min-w-0"))
        .child(
            Node::new()
                .class(tw!("rounded-full bg-foreground/10"))
                .style(TypedStyle::new().width_pct(primary_w).height_px(8.0)),
        )
        .child(
            Node::new()
                .class(tw!("rounded-full bg-foreground/6"))
                .style(TypedStyle::new().width_pct(secondary_w).height_px(6.0)),
        );
    Node::new()
        .class(tw!("flex-row items-center gap-3 py-2.5"))
        .child(unread_dot)
        .child(avatar)
        .child(bars)
}

fn project_progress_row(name: &'static str, tone: ProjectTone, pct: f32, pct_label: &'static str) -> Node {
    Node::new()
        .class(tw!("flex-row items-center gap-3 py-2.5"))
        .child(
            Node::new()
                .class(tw!("flex-row items-center gap-2 flex-1 min-w-0"))
                .child(Node::new().style(move || {
                    TypedStyle::new()
                        .width_px(8.0)
                        .height_px(8.0)
                        .radius(2.0)
                        .bg(tone.resolve(use_theme()).solid)
                }))
                .child(Text(name).class(tw!("text-sm font-medium text-foreground"))),
        )
        .child(
            Node::new()
                .class(tw!("flex-row items-center gap-2 shrink-0"))
                .child(
                    Node::new()
                        .class(tw!("rounded-full bg-subtle overflow-hidden"))
                        .style(TypedStyle::new().width_px(84.0).height_px(5.0))
                        .child(Node::new().style(move || {
                            TypedStyle::new()
                                .width_pct(pct)
                                .height_pct(100.0)
                                .radius(999.0)
                                .bg(tone.resolve(use_theme()).solid)
                        })),
                )
                .child(
                    Text(pct_label)
                        .class(tw!("text-xs text-muted-foreground tabular-nums"))
                        .style(TypedStyle::new().width_px(32.0)),
                ),
        )
}

fn metric_card(label: &'static str, value: &'static str) -> Node {
    Node::new()
        .class(tw!("flex-1 min-w-0"))
        .child(
            Card::builder()
                .variant(CardVariant::Outlined)
                .class(tw!("p-3 gap-1 bg-card"))
                .children(AnyView::new((
                    Text(label).class(tw!("text-xs text-muted-foreground")),
                    Text(value).class(tw!("text-lg font-semibold text-foreground tabular-nums")),
                )))
                .build(),
        )
}

#[component]
pub fn SidebarGlideDemo() -> impl View {
    let active = Signal::new(Some(String::from("inbox")));
    let mode = LocalSignal::new(SidebarMode::Expanded);
    let inbox_tab = Signal::new(String::from("all"));
    let projects_filter_tab = Signal::new(String::from("all"));
    let project_tab = Signal::new(String::from("issues"));

    let header = SidebarHeader::builder()
        .children(AnyView::new((
            Node::new()
                .class(move || {
                    if mode.get().is_rail() {
                        tw!("flex-row items-center justify-center w-full")
                    } else {
                        tw!("flex-row items-center justify-between gap-2 w-full pl-1")
                    }
                })
                .child(
                    Node::new()
                        .class(tw!("flex-row items-center gap-2 min-w-0"))
                        .style(move || {
                            if mode.get().is_rail() {
                                TypedStyle::new().display(Display::None)
                            } else {
                                TypedStyle::new()
                            }
                        })
                        .child(
                            Node::new()
                                .class(tw!("flex items-center justify-center shrink-0"))
                                .style(move || {
                                    let tone = use_theme().status.success;
                                    TypedStyle::new()
                                        .width_px(20.0)
                                        .height_px(20.0)
                                        .radius(6.0)
                                        .bg(tone.solid)
                                        .color(tone.on_solid)
                                })
                                .child(Text("N").class(tw!("text-xs font-bold leading-none"))),
                        )
                        .child(Text("Northfield").class(tw!("text-sm font-semibold text-foreground truncate"))),
                )
                .child(
                    SidebarTrigger::builder()
                        .test_id("pg-sidebar-collapse")
                        .accessibility_label("Toggle icon rail")
                        .build(),
                ),
            SidebarSearchTrigger::builder()
                .test_id("pg-sidebar-search")
                .placeholder("Search")
                .shortcut_hint("⌘K")
                .build(),
        )))
        .build();

    let body = SidebarBody::builder()
        .children(AnyView::new((
            SidebarItem::builder()
                .value("inbox")
                .label("Inbox")
                .icon(nav_icon(&[
                    "M22 12h-6l-2 3h-4l-2-3H2",
                    "M5.45 5.11L2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z",
                ]))
                .badge(AnyView::new(Text("12")))
                .test_id("pg-sb-inbox")
                .build(),
            SidebarItem::builder()
                .value("my-issues")
                .label("My issues")
                .icon(nav_icon(&[
                    "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18Z",
                    "M12 8a4 4 0 1 0 0 8a4 4 0 1 0 0-8Z",
                ]))
                .badge(AnyView::new(Text("4")))
                .test_id("pg-sb-issues")
                .build(),
            SidebarSubgroup::builder()
                .value("projects")
                .label("Projects")
                .icon(nav_icon(&[
                    "M12 2L2 7l10 5 10-5-10-5Z",
                    "M2 12l10 5 10-5",
                    "M2 17l10 5 10-5",
                ]))
                .default_open(true)
                .test_id("pg-sb-projects")
                .children(ChildrenFn::new(|| {
                    AnyView::new((
                        SidebarItem::builder()
                            .value("sso-rollout")
                            .label("SSO rollout")
                            .icon(dot(ProjectTone::Success))
                            .test_id("pg-sb-sso")
                            .build(),
                        SidebarItem::builder()
                            .value("billing-revamp")
                            .label("Billing revamp")
                            .icon(dot(ProjectTone::Warning))
                            .badge(AnyView::new(
                                Badge::builder()
                                    .label("3")
                                    .variant(BadgeVariant::Neutral)
                                    .subtle(true)
                                    .class(tw!("px-1.5 py-0 rounded-full text-xs"))
                                    .build(),
                            ))
                            .test_id("pg-sb-billing")
                            .build(),
                        SidebarItem::builder()
                            .value("audit-export")
                            .label("Audit export")
                            .icon(dot(ProjectTone::Info))
                            .test_id("pg-sb-audit")
                            .build(),
                    ))
                }))
                .build(),
            SidebarItem::builder()
                .value("reports")
                .label("Reports")
                .icon(nav_icon(&["M18 20V10", "M12 20V4", "M6 20v-6"]))
                .test_id("pg-sb-reports")
                .build(),
            SidebarItem::builder()
                .value("settings")
                .label("Settings")
                .icon(nav_icon(&[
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
                .test_id("pg-sb-settings")
                .build(),
        )))
        .build();

    let content = SidebarContent::builder()
        .class(tw!("p-6 gap-4 overflow-y-auto"))
        .children(AnyView::new(
            Node::new()
                .class(tw!("flex-col gap-4 w-full"))
                .child(Match::new(
                    move || active.get().unwrap_or_else(|| String::from("inbox")),
                    move |current: &String| match current.as_str() {
                    "projects" => AnyView::new(
                        Node::new()
                            .class(tw!("flex-col gap-4 w-full"))
                            .child(Text("Projects").class(tw!("text-xl font-bold text-foreground")))
                            .child(
                                TabsRoot::builder()
                                    .id_prefix("pg-sb-projects-tabs")
                                    .value(move || Some(projects_filter_tab.get()))
                                    .default_value("all")
                                    .has_panels(false)
                                    .on_change(Callback::new(move |v| projects_filter_tab.set(v)))
                                    .children(AnyView::new(
                                        TabList::builder()
                                            .variant(TabListVariant::Plain)
                                            .gliding(true)
                                            .hover_glide(true)
                                            .indicator_fit(GlideFit::BottomBar { thickness_px: 2.0 })
                                            .class(tw!("bg-transparent rounded-none border-0 border-b border-border p-0 gap-1"))
                                            .children(AnyView::new((
                                                TabTrigger::builder()
                                                    .value("all")
                                                    .class(tw!("px-2.5 py-1.5"))
                                                    .children(AnyView::new(Text("Active")))
                                                    .build(),
                                                TabTrigger::builder()
                                                    .value("planned")
                                                    .class(tw!("px-2.5 py-1.5"))
                                                    .children(AnyView::new(Text("Planned")))
                                                    .build(),
                                                TabTrigger::builder()
                                                    .value("completed")
                                                    .class(tw!("px-2.5 py-1.5"))
                                                    .children(AnyView::new(Text("Completed")))
                                                    .build(),
                                            )))
                                            .build(),
                                    ))
                                    .build(),
                            )
                            .child(project_progress_row("SSO rollout", ProjectTone::Success, 82.0, "82%"))
                            .child(project_progress_row("Billing revamp", ProjectTone::Warning, 46.0, "46%"))
                            .child(project_progress_row("Audit export", ProjectTone::Info, 64.0, "64%")),
                    ),
                    "billing-revamp" | "sso-rollout" | "audit-export" => {
                        let (title, tone, open_n, review_n, due) = match current.as_str() {
                            "sso-rollout" => ("SSO rollout", ProjectTone::Success, "6", "2", "14 Jan"),
                            "audit-export" => ("Audit export", ProjectTone::Info, "9", "1", "2 Feb"),
                            _ => ("Billing revamp", ProjectTone::Warning, "14", "3", "23 Jan"),
                        };
                        AnyView::new(
                            Node::new()
                                .class(tw!("flex-col gap-4 w-full"))
                                .child(
                                    Node::new()
                                        .class(tw!("flex-col gap-1"))
                                        .child(
                                            Text(format!("Projects › {title}"))
                                                .class(tw!("text-xs text-muted-foreground")),
                                        )
                                        .child(
                                            Node::new()
                                                .class(tw!("flex-row items-center gap-2"))
                                                .child(dot(tone))
                                                .child(
                                                    Text(title)
                                                        .class(tw!("text-xl font-bold text-foreground")),
                                                ),
                                        ),
                                )
                                .child(
                                    Node::new()
                                        .class(tw!("flex-row gap-3 w-full"))
                                        .child(metric_card("Open issues", open_n))
                                        .child(metric_card("In review", review_n))
                                        .child(metric_card("Due", due)),
                                )
                                .child(
                                    TabsRoot::builder()
                                        .id_prefix("pg-sb-project-tabs")
                                        .value(move || Some(project_tab.get()))
                                        .default_value("issues")
                                        .has_panels(false)
                                        .on_change(Callback::new(move |v| project_tab.set(v)))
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
                                                        .class(tw!("px-2.5 py-1.5"))
                                                        .children(AnyView::new(Text("Issues")))
                                                        .build(),
                                                    TabTrigger::builder()
                                                        .value("updates")
                                                        .class(tw!("px-2.5 py-1.5"))
                                                        .children(AnyView::new(Text("Updates")))
                                                        .build(),
                                                    TabTrigger::builder()
                                                        .value("files")
                                                        .class(tw!("px-2.5 py-1.5"))
                                                        .children(AnyView::new(Text("Files")))
                                                        .build(),
                                                )))
                                                .build(),
                                        ))
                                        .build(),
                                )
                                .child(skeleton_row(tone, false, 78.0, 48.0))
                                .child(skeleton_row(tone, false, 90.0, 42.0)),
                        )
                    }
                    other => {
                        let heading = match other {
                            "my-issues" => "My issues",
                            "reports" => "Reports",
                            "settings" => "Settings",
                            _ => "Inbox",
                        };
                        AnyView::new(
                            Node::new()
                                .class(tw!("flex-col gap-4 w-full"))
                                .child(
                                    Text(heading).class(tw!("text-xl font-bold text-foreground")),
                                )
                                .child(
                                    TabsRoot::builder()
                                        .id_prefix("pg-sb-inbox-tabs")
                                        .value(move || Some(inbox_tab.get()))
                                        .default_value("all")
                                        .has_panels(false)
                                        .on_change(Callback::new(move |v| inbox_tab.set(v)))
                                        .children(AnyView::new(
                                            TabList::builder()
                                                .variant(TabListVariant::Plain)
                                                .gliding(true)
                                                .hover_glide(true)
                                                .class(tw!("w-fit self-start bg-subtle rounded-lg p-1 gap-1 border border-border"))
                                                .children(AnyView::new((
                                                    TabTrigger::builder()
                                                        .value("all")
                                                        .class(tw!("px-3 py-1"))
                                                        .children(AnyView::new(Text("All")))
                                                        .build(),
                                                    TabTrigger::builder()
                                                        .value("mentions")
                                                        .class(tw!("px-3 py-1"))
                                                        .children(AnyView::new(Text("Mentions")))
                                                        .build(),
                                                    TabTrigger::builder()
                                                        .value("assigned")
                                                        .class(tw!("px-3 py-1"))
                                                        .children(AnyView::new(Text("Assigned")))
                                                        .build(),
                                                    TabTrigger::builder()
                                                        .value("reviews")
                                                        .class(tw!("px-3 py-1"))
                                                        .children(AnyView::new(Text("Reviews")))
                                                        .build(),
                                                )))
                                                .build(),
                                        ))
                                        .build(),
                                )
                                .child(
                                    Text("TODAY")
                                        .class(tw!("text-xs font-medium text-muted-foreground")),
                                )
                                .child(skeleton_row(ProjectTone::Warning, true, 82.0, 44.0))
                                .child(skeleton_row(ProjectTone::Info, true, 68.0, 52.0))
                                .child(skeleton_row(ProjectTone::Success, false, 76.0, 38.0)),
                        )
                    }
                },
                )),
        ))
        .build();

    Node::new()
        .test_id("pg-sidebar-glide-root")
        .class(tw!("w-full rounded-xl border border-border bg-card shadow-xs"))
        .style(
            TypedStyle::new()
                .height_px(420.0)
                .overflow_mode(Overflow::Hidden)
                .border_style(BorderStyle::Solid),
        )
        .child(
            SidebarLayout::builder()
                .id("pg-sidebar-glide")
                .active(move || active.get())
                .on_active_change(move |next| active.set(next))
                .mode(move || Some(mode.get()))
                .on_mode_change(move |next| mode.set(next))
                .collapse_behavior(SidebarCollapseBehavior::Rail)
                .default_expanded(vec![String::from("projects")])
                .width_px(236.0)
                .rail_width_px(56.0)
                .indicator_style(SidebarIndicatorStyle::Elevated)
                .hover_style(SidebarHoverStyle::Glide)
                .toggle_shortcut(false)
                .sidebar(AnyView::new(
                    Sidebar::builder()
                        .accessibility_label("Workspace navigation")
                        .children(AnyView::new((header, body)))
                        .build(),
                ))
                .content(AnyView::new(content))
                .build(),
        )
}
