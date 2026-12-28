//! Comprehensive unit, edge-case, zero-alloc, and headless compound tests for `sidebar`.

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, PointerEventInput,
    SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_primitives::glide::glide_anchor_name;
use nativeview_primitives::sidebar::{
    self, SidebarCollapseBehavior, SidebarEntry, SidebarKeyAction, SidebarKeyActionRef,
    SidebarMode, SidebarState,
};
use nativeview_reactive::Signal;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    Accessibility, AriaCurrent, AriaRole, DebugId, Interaction, Responsive, Visual,
};
use nativeview_test_support::measure_allocs;
use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text};

nativeview_test_support::install_counting_allocator!();

fn dispatch_key_down(surface: &mut ReactiveSurface, node: NodeId, key: &str, ts_us: u64) {
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, node, TimestampUs(ts_us), key));
    surface.dispatch_events(batch.as_validated());
}

fn dispatch_pointer(
    surface: &mut ReactiveSurface,
    node: NodeId,
    event: InteractionEvent,
    x: f32,
    y: f32,
    pointer_type: u8,
    ts_us: u64,
) {
    let mut batch = EventBatchBuf::new();
    let flags = if matches!(event, InteractionEvent::PointerEnter | InteractionEvent::PointerLeave) {
        EventFlags::NO_BUBBLE
    } else {
        EventFlags::EMPTY
    };
    batch.push_pointer(PointerEventInput {
        pointer_type,
        flags,
        ..PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(ts_us), event, x, y)
    });
    surface.dispatch_events(batch.as_validated());
}

fn dispatch_press(surface: &mut ReactiveSurface, node: NodeId, ts_us: u64) {
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, node, TimestampUs(ts_us), 4.0, 4.0);
    surface.dispatch_events(batch.as_validated());
}

fn sample_entries() -> Vec<SidebarEntry> {
    vec![
        SidebarEntry::new("inbox"),
        SidebarEntry::new("my-issues"),
        SidebarEntry::new("projects").with_children(true),
        SidebarEntry::new("sso-rollout").with_parent("projects"),
        SidebarEntry::new("billing-revamp").with_parent("projects"),
        SidebarEntry::new("audit-export")
            .with_parent("projects")
            .with_disabled(true),
        SidebarEntry::new("reports"),
        SidebarEntry::new("settings"),
    ]
}

fn find_by_test_id(store: &NodeStore, tid: &str) -> Option<NodeId> {
    store.live_nodes().find(|&id| {
        store
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == tid)
    })
}

#[test]
fn collapsed_ancestor_fallback_anchoring_tracks_expand_collapse_and_rail() {
    let entries = sample_entries();
    let mut st = SidebarState::new()
        .with_active("billing-revamp")
        .with_expanded(["projects".to_owned()]);

    assert_eq!(st.resolved_active_anchor(&entries), Some("billing-revamp"));

    assert!(st.set_expanded("projects", false));
    assert_eq!(st.resolved_active_anchor(&entries), Some("projects"));
    assert_eq!(st.active_id(), Some("billing-revamp"));

    assert!(st.set_expanded("projects", true));
    assert_eq!(st.resolved_active_anchor(&entries), Some("billing-revamp"));

    st.set_mode(SidebarMode::Rail);
    assert_eq!(st.resolved_active_anchor(&entries), Some("projects"));

    st.set_mode(SidebarMode::Expanded);
    assert_eq!(st.resolved_active_anchor(&entries), Some("billing-revamp"));
}

#[test]
fn mode_toggle_and_mobile_breakpoint_preserve_desktop_preference() {
    let mut st = SidebarState::new().with_collapse_behavior(SidebarCollapseBehavior::Rail);
    assert_eq!(st.mode(), SidebarMode::Expanded);
    assert!(st.is_open());

    st.toggle();
    assert_eq!(st.mode(), SidebarMode::Rail);
    assert!(!st.is_open());

    assert!(st.set_mobile(true));
    assert!(!st.is_mobile_open());
    assert!(!st.is_open());
    st.toggle();
    assert!(st.is_mobile_open());
    assert!(st.is_open());

    assert!(st.set_mobile(false));
    assert!(!st.is_mobile_open());
    assert_eq!(st.mode(), SidebarMode::Rail);
    assert_eq!(st.desktop_mode(), SidebarMode::Rail);

    st.set_mode(SidebarMode::Expanded);
    st.set_collapse_behavior(SidebarCollapseBehavior::Hidden);
    st.toggle();
    assert_eq!(st.mode(), SidebarMode::Hidden);
    st.toggle();
    assert_eq!(st.mode(), SidebarMode::Expanded);
}

#[test]
fn keyboard_tree_navigation_skips_collapsed_disabled_and_mirrors_rtl() {
    let entries = sample_entries();
    let mut st = SidebarState::new().with_active("inbox");

    assert_eq!(
        st.handle_key(&entries, "projects", "ArrowDown", false, true),
        SidebarKeyAction::Focus("reports".to_owned())
    );
    assert_eq!(
        st.handle_key(&entries, "projects", "ArrowRight", false, true),
        SidebarKeyAction::ToggleExpand("projects".to_owned(), true)
    );
    assert!(st.is_expanded("projects"));
    assert_eq!(
        st.handle_key(&entries, "projects", "ArrowRight", false, true),
        SidebarKeyAction::Focus("sso-rollout".to_owned())
    );
    assert_eq!(
        st.handle_key(&entries, "billing-revamp", "ArrowDown", false, true),
        SidebarKeyAction::Focus("reports".to_owned())
    );
    assert_eq!(
        st.handle_key(&entries, "billing-revamp", "ArrowLeft", false, true),
        SidebarKeyAction::Focus("projects".to_owned())
    );
    assert_eq!(
        st.handle_key(&entries, "projects", "ArrowRight", true, true),
        SidebarKeyAction::ToggleExpand("projects".to_owned(), false)
    );
    assert!(!st.is_expanded("projects"));
    assert_eq!(
        st.handle_key(&entries, "projects", "ArrowLeft", true, true),
        SidebarKeyAction::ToggleExpand("projects".to_owned(), true)
    );
    assert_eq!(
        st.handle_key(&entries, "reports", "Home", false, true),
        SidebarKeyAction::Focus("inbox".to_owned())
    );
    assert_eq!(
        st.handle_key(&entries, "inbox", "End", false, true),
        SidebarKeyAction::Focus("settings".to_owned())
    );
    assert_eq!(
        st.handle_key(&entries, "settings", "ArrowDown", false, true),
        SidebarKeyAction::Focus("inbox".to_owned())
    );
    assert_eq!(
        st.handle_key(&entries, "settings", "ArrowDown", false, false),
        SidebarKeyAction::None
    );
    assert_eq!(
        st.handle_key(&entries, "billing-revamp", "Enter", false, true),
        SidebarKeyAction::Activate("billing-revamp".to_owned())
    );
    assert_eq!(st.active_id(), Some("billing-revamp"));

    // In desktop `Rail` mode, neither expand nor collapse keys mutate preserved `expanded` state.
    st.set_expanded("projects", true);
    st.set_mode(SidebarMode::Rail);
    assert_eq!(
        st.handle_key(&entries, "projects", "ArrowLeft", false, true),
        SidebarKeyAction::None
    );
    assert_eq!(
        st.handle_key(&entries, "projects", "ArrowRight", true, true),
        SidebarKeyAction::None
    );
    assert!(
        st.is_expanded("projects"),
        "collapse key in desktop Rail mode must not silently mutate preserved expanded state"
    );
}

#[test]
fn sidebar_state_hot_paths_are_zero_alloc() {
    let entries = sample_entries();
    let st = SidebarState::new()
        .with_active("billing-revamp")
        .with_expanded(["projects".to_owned()]);

    let ((), stats) = measure_allocs(|| {
        for _ in 0..500 {
            assert_eq!(st.resolved_active_anchor(&entries), Some("billing-revamp"));
            assert_eq!(
                st.handle_key_ref(&entries, "projects", "ArrowRight", false, true),
                SidebarKeyActionRef::Focus("sso-rollout")
            );
            assert_eq!(
                st.handle_key_ref(&entries, "billing-revamp", "ArrowDown", false, true),
                SidebarKeyActionRef::Focus("reports")
            );
            assert_eq!(
                st.handle_key_ref(&entries, "billing-revamp", "ArrowLeft", false, true),
                SidebarKeyActionRef::Focus("projects")
            );
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "SidebarState::resolved_active_anchor and handle_key_ref must be strictly 0-alloc"
    );
}

#[test]
fn headless_sidebar_compound_collapsed_fallback_aria_current_and_tree_order_nav() {
    let projects_open_cell: std::rc::Rc<std::cell::Cell<Option<Signal<bool>>>> =
        std::rc::Rc::new(std::cell::Cell::new(None));
    let projects_open_init = projects_open_cell.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let projects_open = Signal::new(false);
        projects_open_init.set(Some(projects_open));
        sidebar::Root::builder()
            .default_active("billing-revamp")
            .children(AnyView::new((
                sidebar::Panel::builder()
                    .test_id("sb-panel")
                    .accessibility_label("Workspace navigation")
                    .children(AnyView::new((
                        sidebar::Header::builder()
                            .children(AnyView::new(
                                sidebar::Trigger::builder()
                                    .test_id("sb-trigger")
                                    .children(AnyView::new(Text("Toggle")))
                                    .build(),
                            ))
                            .build(),
                        sidebar::Body::builder()
                            .leave_grace_ms(0)
                            .children(AnyView::new((
                                sidebar::ActiveIndicator::builder()
                                    .test_id("sb-active-ind")
                                    .build(),
                                sidebar::HoverIndicator::builder()
                                    .test_id("sb-hover-ind")
                                    .build(),
                                sidebar::Item::builder()
                                    .value("inbox")
                                    .test_id("sb-inbox")
                                    .children(AnyView::new(Text("Inbox")))
                                    .build(),
                                sidebar::Subgroup::builder()
                                    .value("projects")
                                    .open(move || Some(projects_open.get()))
                                    .on_open_change(move |next| projects_open.set(next))
                                    .header(AnyView::new(
                                        sidebar::Item::builder()
                                            .value("projects")
                                            .has_children(true)
                                            .test_id("sb-projects")
                                            .children(AnyView::new(Text("Projects")))
                                            .build(),
                                    ))
                                    .children(ChildrenFn::new(|| {
                                        AnyView::new(
                                            sidebar::Item::builder()
                                                .value("billing-revamp")
                                                .test_id("sb-billing")
                                                .children(AnyView::new(Text("Billing revamp")))
                                                .build(),
                                        )
                                    }))
                                    .build(),
                                sidebar::Item::builder()
                                    .value("settings")
                                    .test_id("sb-settings")
                                    .children(AnyView::new(Text("Settings")))
                                    .build(),
                            )))
                            .build(),
                    )))
                    .build(),
                sidebar::Content::builder()
                    .test_id("sb-main")
                    .children(AnyView::new(Text("Main")))
                    .build(),
            )))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let panel = find_by_test_id(surface.store(), "sb-panel").expect("panel");
    let main = find_by_test_id(surface.store(), "sb-main").expect("main");
    let active_ind = find_by_test_id(surface.store(), "sb-active-ind").expect("active ind");
    let hover_ind = find_by_test_id(surface.store(), "sb-hover-ind").expect("hover ind");
    let inbox = find_by_test_id(surface.store(), "sb-inbox").expect("inbox");
    let projects = find_by_test_id(surface.store(), "sb-projects").expect("projects");
    let billing = find_by_test_id(surface.store(), "sb-billing").expect("billing");
    let settings = find_by_test_id(surface.store(), "sb-settings").expect("settings");

    // Landmarks & valid WAI-ARIA: `aria-current="page"` on active item, NEVER `aria-selected`.
    assert_eq!(
        surface.store().row::<Accessibility>(panel).role(),
        Some(AriaRole::Navigation)
    );
    assert_eq!(
        surface.store().row::<Accessibility>(main).role(),
        Some(AriaRole::Main)
    );
    assert_eq!(
        surface.store().row::<Accessibility>(billing).current(),
        Some(AriaCurrent::Page)
    );
    assert_eq!(
        surface.store().row::<Accessibility>(billing).selected(),
        None
    );

    // Starts collapsed with nested `default_active("billing-revamp")`: active indicator MUST
    // immediately resolve onto visible parent `"projects"` from Frame 1!
    assert_eq!(
        surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("projects")
    );

    // Expanding "projects" via ArrowRight routes cleanly through controlled `on_open_change`,
    // gliding the active indicator down onto "billing-revamp"!
    dispatch_key_down(&mut surface, projects, "ArrowRight", 16_000);
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(surface.in_root_scope(|| projects_open_cell.get().expect("projects_open").get()));
    assert_eq!(
        surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("billing-revamp")
    );

    // Tree-order keyboard nav AFTER expanding: ArrowDown from "projects" lands on "billing-revamp"
    // (NOT "settings"!), and ArrowDown from "billing-revamp" lands on "settings"!
    dispatch_key_down(&mut surface, projects, "ArrowDown", 32_000);
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(surface.store().row::<Interaction>(billing).tab_index(), Some(0));

    dispatch_key_down(&mut surface, billing, "ArrowDown", 48_000);
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert_eq!(surface.store().row::<Interaction>(settings).tab_index(), Some(0));

    // Collapsing "projects" again glides active indicator back up onto "projects" while keeping
    // "billing-revamp" active!
    surface.in_root_scope(|| projects_open_cell.get().expect("projects_open").set(false));
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert_eq!(
        surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("projects")
    );
    assert_eq!(
        surface.store().row::<Accessibility>(billing).current(),
        Some(AriaCurrent::Page)
    );

    // Hovering "inbox" glides the hover indicator onto "inbox".
    dispatch_pointer(
        &mut surface,
        inbox,
        InteractionEvent::PointerEnter,
        10.0,
        10.0,
        NV_POINTER_TYPE_MOUSE,
        64_000,
    );
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    assert_eq!(
        surface.store().row::<Responsive>(hover_ind).anchor_target(),
        glide_anchor_name("inbox")
    );
    assert!((surface.store().row::<Visual>(hover_ind).opacity() - 1.0).abs() < 1e-3);

    // Pressing "inbox" activates "inbox" and retargets active indicator to "inbox".
    dispatch_press(&mut surface, inbox, 80_000);
    surface.commit_to(FrameId(7), &mut headless).unwrap();
    assert_eq!(
        surface.store().row::<Responsive>(active_ind).anchor_target(),
        glide_anchor_name("inbox")
    );
    assert_eq!(
        surface.store().row::<Accessibility>(inbox).current(),
        Some(AriaCurrent::Page)
    );
}
