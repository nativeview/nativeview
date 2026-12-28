//! End-to-end integration tests for [`nativeview_ui::SidebarLayout`], [`nativeview_ui::Sidebar`],
//! [`nativeview_ui::SidebarSubgroup`], [`nativeview_ui::TabList`] gliding indicators, Web SSR
//! CSS Anchor Positioning emission, and Skia `MotionDriver` spring anchor-fill glide frames.

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, PointerEventInput, SurfaceId,
    TimestampUs, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH,
};
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    Accessibility, AriaCurrent, AriaRelations, AriaRole, AriaTriState, DebugId, Layout, Position,
    Responsive, Visual,
};
use nativeview_ui::{
    glide_anchor_name, GlideFit, Sidebar, SidebarBody, SidebarCollapseBehavior, SidebarContent,
    SidebarFooter, SidebarGroup, SidebarHeader, SidebarHoverStyle, SidebarIndicatorStyle,
    SidebarItem, SidebarLayout, SidebarMode, SidebarSearchTrigger, SidebarSubgroup, SidebarTrigger,
    TabList, TabTrigger, TabsRoot, Theme, ThemeProvider,
};
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, Text};

use crate::common::UiHarness;

fn find_by_slot(store: &nativeview_store::NodeStore, slot: &str) -> Option<nativeview_store::NodeId> {
    store.live_nodes().find(|&id| {
        store
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.slot() == slot)
    })
}

fn dispatch_pointer(
    h: &mut UiHarness,
    node: nativeview_store::NodeId,
    event: InteractionEvent,
    x: f32,
    y: f32,
    pointer_type: u8,
) {
    let ts = TimestampUs(h.next_ts());
    let flags = if matches!(event, InteractionEvent::PointerEnter | InteractionEvent::PointerLeave) {
        EventFlags::NO_BUBBLE
    } else {
        EventFlags::EMPTY
    };
    let mut batch = EventBatchBuf::new();
    batch.push_pointer(PointerEventInput {
        pointer_type,
        flags,
        ..PointerEventInput::at(SurfaceId::ROOT, node, ts, event, x, y)
    });
    h.dispatch_events(batch.as_validated());
    h.render();
}

#[test]
fn sidebar_layout_active_glide_hover_glide_subgroup_chevron_fallback_and_rail_collapse() {
    let active_cell: std::rc::Rc<std::cell::Cell<Option<Signal<Option<String>>>>> =
        std::rc::Rc::new(std::cell::Cell::new(None));
    let mode_cell: std::rc::Rc<std::cell::Cell<Option<LocalSignal<SidebarMode>>>> =
        std::rc::Rc::new(std::cell::Cell::new(None));
    let active_init = active_cell.clone();
    let mode_init = mode_cell.clone();

    let mut h = UiHarness::new(move || {
        let active = Signal::new(Some("inbox".to_owned()));
        let mode = LocalSignal::new(SidebarMode::Expanded);
        active_init.set(Some(active));
        mode_init.set(Some(mode));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                SidebarLayout::builder()
                    .test_id("sb-layout")
                    .active(move || active.get())
                    .on_active_change(move |next: Option<String>| active.set(next))
                    .mode(move || Some(mode.get()))
                    .on_mode_change(move |next: SidebarMode| mode.set(next))
                    .collapse_behavior(SidebarCollapseBehavior::Rail)
                    .default_expanded(vec!["projects".to_owned()])
                    .indicator_style(SidebarIndicatorStyle::Elevated)
                    .hover_style(SidebarHoverStyle::Glide)
                    .sidebar(AnyView::new(
                        Sidebar::builder()
                            .test_id("sb-panel")
                            .accessibility_label("Workspace navigation")
                            .children(AnyView::new((
                                SidebarHeader::builder()
                                    .children(AnyView::new((
                                        SidebarTrigger::builder().test_id("sb-toggle").build(),
                                        SidebarSearchTrigger::builder()
                                            .test_id("sb-search")
                                            .shortcut_hint("⌘K")
                                            .build(),
                                    )))
                                    .build(),
                                SidebarBody::builder()
                                    .leave_grace_ms(0)
                                    .children(AnyView::new(
                                        SidebarGroup::builder()
                                            .label("Workspace")
                                            .children(AnyView::new((
                                                SidebarItem::builder()
                                                    .value("inbox")
                                                    .label("Inbox")
                                                    .badge(AnyView::new(Text("12")))
                                                    .test_id("item-inbox")
                                                    .build(),
                                                SidebarItem::builder()
                                                    .value("my-issues")
                                                    .label("My issues")
                                                    .badge(AnyView::new(Text("4")))
                                                    .test_id("item-issues")
                                                    .build(),
                                                SidebarSubgroup::builder()
                                                    .value("projects")
                                                    .label("Projects")
                                                    .test_id("group-projects")
                                                    .children(ChildrenFn::new(|| {
                                                        AnyView::new((
                                                            SidebarItem::builder()
                                                                .value("sso-rollout")
                                                                .label("SSO rollout")
                                                                .test_id("item-sso")
                                                                .build(),
                                                            SidebarItem::builder()
                                                                .value("billing-revamp")
                                                                .label("Billing revamp")
                                                                .badge(AnyView::new(Text("3")))
                                                                .test_id("item-billing")
                                                                .build(),
                                                        ))
                                                    }))
                                                    .build(),
                                                SidebarItem::builder()
                                                    .value("settings")
                                                    .label("Settings")
                                                    .test_id("item-settings")
                                                    .build(),
                                            )))
                                            .build(),
                                    ))
                                    .build(),
                                SidebarFooter::builder()
                                    .children(AnyView::new(Text("v1")))
                                    .build(),
                            )))
                            .build(),
                    ))
                    .content(AnyView::new(
                        SidebarContent::builder()
                            .test_id("sb-content")
                            .children(AnyView::new(Text("Main Workspace")))
                            .build(),
                    ))
                    .build(),
            ))
            .build()
    });
    h.render();

    let active_ind = find_by_slot(h.surface.store(), "sidebar-active-indicator")
        .expect("active indicator mounted");
    let hover_ind = find_by_slot(h.surface.store(), "sidebar-hover-indicator")
        .expect("hover indicator mounted");

    // 1. Initial active pill targets "inbox" at opacity 1; hover pill starts hidden.
    assert_eq!(
        h.surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("inbox")
    );
    assert!((h.surface.store().row::<Visual>(active_ind).opacity() - 1.0).abs() < 1e-3);
    assert!(h.surface.store().row::<Visual>(hover_ind).opacity().abs() < 1e-3);

    // Valid ARIA: `aria-current="page"` on active item, `aria-controls` on subgroup chevron.
    let inbox_node = h.find("item-inbox");
    assert_eq!(
        h.surface.store().row::<Accessibility>(inbox_node).current(),
        Some(AriaCurrent::Page)
    );
    let projects_toggle = h.find("group-projects-toggle");
    assert_eq!(
        h.surface.store().row::<Accessibility>(projects_toggle).expanded(),
        Some(AriaTriState::True)
    );
    let toggle_a11y = h.surface.store().row::<Accessibility>(projects_toggle);
    let toggle_rels = h
        .surface
        .store()
        .resource::<AriaRelations>(toggle_a11y.relations())
        .expect("subgroup chevron toggle must expose aria relations");
    assert!(
        !toggle_rels.controls().is_empty(),
        "subgroup chevron toggle must expose aria-controls pointing to sidebar-sublist"
    );

    // 2. Hovering "my-issues" with mouse reveals hover indicator on "my-issues".
    let issues_id = h.find("item-issues");
    dispatch_pointer(
        &mut h,
        issues_id,
        InteractionEvent::PointerEnter,
        24.0,
        90.0,
        NV_POINTER_TYPE_MOUSE,
    );
    assert_eq!(
        h.surface.store().row::<Responsive>(hover_ind).anchor_target(),
        glide_anchor_name("my-issues")
    );
    assert!((h.surface.store().row::<Visual>(hover_ind).opacity() - 1.0).abs() < 1e-3);

    // 3. Touch contact clears pre-existing mouse hover so no sticky hover pill stays behind.
    let settings_id = h.find("item-settings");
    dispatch_pointer(
        &mut h,
        settings_id,
        InteractionEvent::PointerEnter,
        24.0,
        220.0,
        NV_POINTER_TYPE_TOUCH,
    );
    assert!(h.surface.store().row::<Visual>(hover_ind).opacity().abs() < 1e-3);

    // 4. Selecting nested child "billing-revamp" glides active indicator into nested child!
    h.press("item-billing");
    h.render();
    assert_eq!(
        h.surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("billing-revamp")
    );

    // 5. Clicking dedicated chevron button collapses "Projects" WITHOUT clobbering `active_id`
    //    ("billing-revamp"), gliding the active indicator smoothly UP onto "projects"!
    h.press("group-projects-toggle");
    h.render();
    assert_eq!(
        h.surface
            .in_root_scope(|| active_cell.get().expect("active").get())
            .as_deref(),
        Some("billing-revamp"),
        "folding subgroup via chevron must preserve nested active selection"
    );
    assert_eq!(
        h.surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("projects"),
        "active indicator must glide up onto collapsed parent ancestor"
    );

    // 6. Re-expanding via chevron glides active indicator right back DOWN onto "billing-revamp"!
    h.press("group-projects-toggle");
    h.render();
    assert_eq!(
        h.surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("billing-revamp")
    );

    // 7. Clicking "Projects" primary row navigates to "projects" WITHOUT collapsing children!
    h.press("group-projects-header");
    h.render();
    assert_eq!(
        h.surface
            .in_root_scope(|| active_cell.get().expect("active").get())
            .as_deref(),
        Some("projects")
    );
    assert_eq!(
        h.surface.store().row::<Accessibility>(projects_toggle).expanded(),
        Some(AriaTriState::True),
        "navigating to an already-open selectable subgroup must not collapse it"
    );

    // 8. Toggling sidebar into Rail mode updates mode cleanly and keeps rail width compact.
    h.press("sb-toggle");
    h.render();
    assert_eq!(
        h.surface
            .in_root_scope(|| mode_cell.get().expect("mode").get()),
        SidebarMode::Rail
    );
    let panel_rect = h.backend.layout_of(h.find("sb-panel")).expect("panel laid out");
    assert!(
        (panel_rect.width - 60.0).abs() < 2.0,
        "rail mode width should be ~60px, got {panel_rect:?}"
    );
}

#[test]
fn tab_list_gliding_stacks_triggers_above_indicators_and_emits_web_anchor_css() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                TabsRoot::builder()
                    .default_value("issues")
                    .has_panels(false)
                    .children(AnyView::new(
                        TabList::builder()
                            .gliding(true)
                            .hover_glide(true)
                            .indicator_fit(GlideFit::BottomBar { thickness_px: 2.0 })
                            .children(AnyView::new((
                                TabTrigger::builder()
                                    .value("issues")
                                    .test_id("tab-issues")
                                    .children(AnyView::new(Text("Issues")))
                                    .build(),
                                TabTrigger::builder()
                                    .value("updates")
                                    .test_id("tab-updates")
                                    .children(AnyView::new(Text("Updates")))
                                    .build(),
                                TabTrigger::builder()
                                    .value("files")
                                    .test_id("tab-files")
                                    .children(AnyView::new(Text("Files")))
                                    .build(),
                            )))
                            .build(),
                    ))
                    .build(),
            ))
            .build()
    });

    let mut web = WebBackend::new();
    surface.commit_to(FrameId(1), &mut web).expect("web commit");

    // Triggers inside a gliding TabList automatically lift to `relative z-[1]` above indicators.
    let tab_issues = surface
        .store()
        .live_nodes()
        .find(|&n| {
            surface
                .store()
                .try_row::<DebugId>(n)
                .is_some_and(|d| d.test_id() == "tab-issues")
        })
        .expect("tab-issues");
    assert_eq!(
        surface.store().row::<Layout>(tab_issues).position(),
        Position::Relative
    );
    assert_eq!(surface.store().row::<Visual>(tab_issues).z_index(), Some(1));

    // `tabs-list` itself is the anchor-scoped flex container (zero extra wrapper div), keeping
    // direct `tablist -> tab` ARIA ownership and forwarding caller layout classes untouched.
    let list_node = find_by_slot(surface.store(), "tabs-list").expect("tabs-list");
    assert_eq!(
        surface.store().row::<Accessibility>(list_node).role(),
        Some(AriaRole::TabList)
    );
    assert!(
        surface.store().row::<Responsive>(list_node).is_anchor_scope_all(),
        "gliding tabs-list must own anchor-scope: all directly"
    );
    assert_eq!(
        surface.store().parent(tab_issues),
        Some(list_node),
        "TabTrigger must remain a direct child of tabs-list when gliding"
    );

    let ssr = web.render_ssr(surface.store());
    let expected_anchor = glide_anchor_name("issues");
    assert!(
        ssr.style_css.contains("anchor-scope:all;"),
        "gliding TabList must scope CSS anchor names: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains(&format!("anchor-name:--nv-a-{expected_anchor};")),
        "TabTrigger must emit deterministic CSS anchor-name: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css
            .contains(&format!("position-anchor:--nv-a-{expected_anchor};")),
        "active indicator must target active tab anchor: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("width:anchor-size(width);"),
        "BottomBar indicator must match anchor width: {}",
        ssr.style_css
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn skia_sidebar_active_indicator_glides_between_items_with_zero_relayout() {
    use nativeview_backend_skia::SkiaBackend;
    use nativeview_engine::Viewport;
    use nativeview_tables::tables::AnchorSizeMatch;

    let active_cell: std::rc::Rc<std::cell::Cell<Option<Signal<Option<String>>>>> =
        std::rc::Rc::new(std::cell::Cell::new(None));
    let active_init = active_cell.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let active = Signal::new(Some("inbox".to_owned()));
        active_init.set(Some(active));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Node::new()
                    .style(TypedStyle::new().width_px(640.0).height_px(420.0))
                    .child(
                        SidebarLayout::builder()
                            .active(move || active.get())
                            .on_active_change(move |n| active.set(n))
                            .indicator_style(SidebarIndicatorStyle::Elevated)
                            .hover_style(SidebarHoverStyle::Glide)
                            .sidebar(AnyView::new(
                                Sidebar::builder()
                                    .children(AnyView::new(
                                        SidebarBody::builder()
                                            .children(AnyView::new((
                                                SidebarItem::builder()
                                                    .value("inbox")
                                                    .label("Inbox")
                                                    .test_id("sk-inbox")
                                                    .build(),
                                                SidebarItem::builder()
                                                    .value("projects")
                                                    .label("Projects")
                                                    .test_id("sk-projects")
                                                    .build(),
                                                SidebarItem::builder()
                                                    .value("settings")
                                                    .label("Settings")
                                                    .test_id("sk-settings")
                                                    .build(),
                                            )))
                                            .build(),
                                    ))
                                    .build(),
                            ))
                            .content(AnyView::new(
                                SidebarContent::builder()
                                    .children(AnyView::new(Text("Workspace")))
                                    .build(),
                            ))
                            .build(),
                    ),
            ))
            .build()
    });

    let mut skia = SkiaBackend::new();
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 640.0,
            height: 420.0,
            scale_factor: 1.0,
        },
    );

    surface.commit_to(FrameId(1), &mut skia).expect("commit 1");
    let active_ind = find_by_slot(surface.store(), "sidebar-active-indicator").expect("ind");
    let inbox_node = surface
        .store()
        .live_nodes()
        .find(|&n| {
            surface
                .store()
                .try_row::<DebugId>(n)
                .is_some_and(|d| d.test_id() == "sk-inbox")
        })
        .expect("sk-inbox");
    let settings_node = surface
        .store()
        .live_nodes()
        .find(|&n| {
            surface
                .store()
                .try_row::<DebugId>(n)
                .is_some_and(|d| d.test_id() == "sk-settings")
        })
        .expect("sk-settings");

    let r_inbox = skia.visual_rect_of(surface.store(), inbox_node).expect("inbox rect");
    let r_settings = skia.visual_rect_of(surface.store(), settings_node).expect("settings rect");
    assert!(
        r_settings.y > r_inbox.y + 40.0,
        "settings should lay out below inbox: inbox={r_inbox:?}, settings={r_settings:?}"
    );
    let r_ind0 = skia.visual_rect_of(surface.store(), active_ind).expect("ind 0");
    assert!(
        (r_ind0.y - r_inbox.y).abs() < 1.0 && (r_ind0.height - r_inbox.height).abs() < 1.0,
        "initial pill must snap cleanly to inbox: ind={r_ind0:?}, inbox={r_inbox:?}"
    );
    assert_eq!(
        surface.store().row::<Responsive>(active_ind).anchor_size_match(),
        AnchorSizeMatch::Both
    );

    // Retarget selection from inbox -> settings: pill resolves anchor-fill directly onto settings!
    surface.in_root_scope(|| active_cell.get().expect("active").set(Some("settings".to_owned())));
    surface.commit_to(FrameId(2), &mut skia).expect("commit 2");

    assert_eq!(
        surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("settings")
    );
    let r_ind2 = skia.visual_rect_of(surface.store(), active_ind).expect("ind 2");
    assert!(
        (r_ind2.y - r_settings.y).abs() < 1.0 && (r_ind2.height - r_settings.height).abs() < 1.0,
        "retargeted pill must resolve anchor-fill onto settings: ind={r_ind2:?}, target={r_settings:?}"
    );
}
