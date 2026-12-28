//! Starter block: Responsive application sidebar shell (`sidebar-shell`).
//! Composes directly over `nativeview_ui::{SidebarLayout, Sidebar, SidebarContent}`.

use nativeview_reactive::Callback;
use nativeview_style::tw;
use nativeview_tables::LayoutDirection;
use nativeview_ui::{
    GlideMotion, Sidebar, SidebarCollapseBehavior, SidebarContent, SidebarHoverStyle,
    SidebarIndicatorStyle, SidebarLayout, SidebarMode,
};
use nativeview_view::{component, AnyView, OptProp, OptTextProp, Prop, View};

/// Responsive sidebar + main workspace layout shell composed directly on [`SidebarLayout`],
/// [`Sidebar`], and [`SidebarContent`].
///
/// Forwards controlled/uncontrolled selection (`active` / `default_active`), collapse mode
/// (`mode` / `default_mode` / `collapse_behavior`), expanded subgroup defaults, RTL direction,
/// and gliding indicator styling while delegating inner padding to `SidebarHeader` / `SidebarBody`
/// / `SidebarFooter` so compact icon-rail collapse remains crisp.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SidebarShell(
    #[prop(default)] active: OptTextProp,
    #[prop(optional, strip_option, into)] default_active: Option<String>,
    #[prop(optional, strip_option, into)] on_active_change: Option<Callback<Option<String>>>,
    #[prop(default)] mode: OptProp<SidebarMode>,
    #[prop(default)] default_mode: SidebarMode,
    #[prop(optional, strip_option, into)] on_mode_change: Option<Callback<SidebarMode>>,
    #[prop(default)] collapse_behavior: Prop<SidebarCollapseBehavior>,
    #[prop(default)] default_expanded: Vec<String>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = 240.0)] width_px: f32,
    #[prop(default = 60.0)] rail_width_px: f32,
    #[prop(optional, strip_option)] collapse_below_px: Option<f32>,
    #[prop(default)] indicator_style: SidebarIndicatorStyle,
    #[prop(default)] hover_style: SidebarHoverStyle,
    #[prop(default)] glide_motion: GlideMotion,
    sidebar: AnyView,
    content: AnyView,
) -> impl View {
    let mut b = SidebarLayout::builder()
        .active(active)
        .mode(mode)
        .default_mode(default_mode)
        .collapse_behavior(collapse_behavior)
        .default_expanded(default_expanded)
        .direction(direction)
        .width_px(width_px)
        .rail_width_px(rail_width_px)
        .indicator_style(indicator_style)
        .hover_style(hover_style)
        .glide_motion(glide_motion)
        .sidebar(AnyView::new(
            Sidebar::builder()
                .width_px(width_px)
                .rail_width_px(rail_width_px)
                .children(sidebar)
                .build(),
        ))
        .content(AnyView::new(
            SidebarContent::builder()
                .class(tw!("p-6"))
                .children(content)
                .build(),
        ));
    if let Some(da) = default_active {
        b = b.default_active(da);
    }
    if let Some(cb) = on_active_change {
        b = b.on_active_change(cb);
    }
    if let Some(cb) = on_mode_change {
        b = b.on_mode_change(cb);
    }
    if let Some(bp) = collapse_below_px {
        b = b.collapse_below_px(bp);
    }
    b.build()
}
