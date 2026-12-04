use nativeview_abi::SurfaceId;
use nativeview_interop::{
    AppPresence, DismissPolicy, FlyoutAnchor, FlyoutChrome, FlyoutEdge, FlyoutSizing,
    FrameworkKind, InteropRuntime, SceneState, SurfaceDescriptor, SurfaceEnvironment,
    SurfaceMaterial, SurfacePresentation, WindowCommand, WindowDescriptor, WindowError,
    WindowFlags, WindowLifecycleEvent, WindowLifecycleState, WindowManager, WindowRect,
    WindowState,
};

fn anchored_surface_flyout(
    surface_id: SurfaceId,
    rect: WindowRect,
    descriptor: WindowDescriptor,
) -> SurfacePresentation {
    SurfacePresentation::AnchoredFlyout {
        anchor: FlyoutAnchor::SurfaceRect { surface_id, rect },
        sizing: FlyoutSizing::Fixed,
        preferred_edge: FlyoutEdge::Auto,
        chrome: FlyoutChrome::FloatingPanel,
        dismiss: DismissPolicy::Transient,
        material: SurfaceMaterial::PopoverVibrancy,
        descriptor,
    }
}

#[test]
fn window_manager_is_single_source_of_presentation_and_cascades_on_surface_destroy() {
    let mut rt = InteropRuntime::new();
    let _embedded = rt
        .register_root(FrameworkKind::Nv, "EmbeddedCard", SurfaceEnvironment::default())
        .unwrap();
    assert!(rt.windows.is_empty());

    let primary_desc = WindowDescriptor::new("Main Studio", 1280.0, 800.0)
        .with_bounds(WindowRect::new(100.0, 80.0, 1280.0, 800.0))
        .with_min_size(640.0, 480.0);
    let primary_surface = rt
        .register_surface(SurfaceDescriptor::new(FrameworkKind::Nv, "PrimaryWindow"))
        .unwrap();

    let sid = rt
        .windows
        .open_window(primary_surface, SurfacePresentation::PrimaryWindow(primary_desc))
        .unwrap();
    assert_eq!(sid, primary_surface);
    assert_eq!(rt.windows.open_window_count(), 1);
    assert!(rt.windows.contains(primary_surface));

    // Cascading surface destruction closes the associated OS window cleanly.
    rt.destroy_surface_cascade(primary_surface).unwrap();
    assert!(rt.windows.is_empty());
}

#[test]
fn multi_window_open_focus_resize_move_title_state_and_flags() {
    let mut wm = WindowManager::new();
    let primary = wm
        .open_window(
            SurfaceId::ROOT,
            SurfacePresentation::PrimaryWindow(
                WindowDescriptor::new("Primary", 1024.0, 768.0)
                    .with_bounds(WindowRect::new(20.0, 30.0, 1024.0, 768.0))
                    .with_min_size(320.0, 240.0)
                    .with_max_size(1920.0, 1080.0),
            ),
        )
        .unwrap();
    let secondary = wm
        .open_window(
            SurfaceId::new(2, 0),
            SurfacePresentation::SecondaryWindow {
                parent: Some(SurfaceId::ROOT),
                modal: false,
                descriptor: WindowDescriptor::new("Inspector", 420.0, 600.0),
            },
        )
        .unwrap();

    assert_eq!(wm.primary_window(), Some(primary));
    assert_eq!(wm.focused_window(), Some(secondary));
    assert_eq!(wm.open_window_count(), 2);

    // Reject duplicate surface window and Embedded presentation.
    assert_eq!(
        wm.open_window(SurfaceId::ROOT, SurfacePresentation::PrimaryWindow(WindowDescriptor::default())),
        Err(WindowError::SurfaceAlreadyHasWindow(SurfaceId::ROOT))
    );
    assert!(matches!(
        wm.open_window(SurfaceId::new(99, 0), SurfacePresentation::Embedded),
        Err(WindowError::InvalidDescriptor(_))
    ));

    // Focus back to primary, update title, bounds (clamped to min/max), state, decorations, always-on-top.
    wm.drain_events();
    wm.focus_window(primary).unwrap();
    assert_eq!(wm.focused_window(), Some(primary));
    assert!(wm.get(primary).unwrap().focused);
    assert!(!wm.get(secondary).unwrap().focused);

    wm.set_title(primary, "Primary — Edited".into()).unwrap();
    assert_eq!(wm.get(primary).unwrap().descriptor.title, "Primary — Edited");

    // Bounds below min_size clamp to (320, 240) and emit both Moved and Resized.
    wm.set_bounds_with_scale(primary, WindowRect::new(50.0, 60.0, 200.0, 100.0), 2.0)
        .unwrap();
    let clamped = wm.get(primary).unwrap().descriptor.bounds;
    assert_eq!(clamped, WindowRect::new(50.0, 60.0, 320.0, 240.0));

    wm.set_window_state(primary, WindowState::Maximized).unwrap();
    wm.set_decorations(primary, false).unwrap();
    wm.set_always_on_top(secondary, true).unwrap();
    assert!(!wm.get(primary).unwrap().descriptor.flags.contains(WindowFlags::DECORATED));
    assert!(wm.get(secondary).unwrap().descriptor.flags.contains(WindowFlags::ALWAYS_ON_TOP));

    let events = wm.drain_events();
    assert_eq!(
        events,
        vec![
            WindowLifecycleEvent::Focused { surface_id: secondary, focused: false },
            WindowLifecycleEvent::Focused { surface_id: primary, focused: true },
            WindowLifecycleEvent::Moved { surface_id: primary, x: 50.0, y: 60.0 },
            WindowLifecycleEvent::Resized {
                surface_id: primary,
                width: 320.0,
                height: 240.0,
                scale_factor: 2.0,
            },
            WindowLifecycleEvent::StateChanged {
                surface_id: primary,
                state: WindowState::Maximized,
            },
            WindowLifecycleEvent::SceneStateChanged {
                surface_id: primary,
                state: SceneState::Maximized,
            },
        ]
    );
}

#[test]
fn modal_parent_focus_blocking_and_release_after_modal_close() {
    let mut wm = WindowManager::new();
    let parent = wm
        .open_window(
            SurfaceId::ROOT,
            SurfacePresentation::PrimaryWindow(WindowDescriptor::new("Main", 800.0, 600.0)),
        )
        .unwrap();
    let modal = wm
        .open_window(
            SurfaceId::new(2, 0),
            SurfacePresentation::SecondaryWindow {
                parent: Some(SurfaceId::ROOT),
                modal: true,
                descriptor: WindowDescriptor::new("Confirm Save", 400.0, 220.0),
            },
        )
        .unwrap();
    let nested_modal = wm
        .open_window(
            SurfaceId::new(3, 0),
            SurfacePresentation::SecondaryWindow {
                parent: Some(SurfaceId::new(2, 0)),
                modal: true,
                descriptor: WindowDescriptor::new("Nested Alert", 300.0, 160.0),
            },
        )
        .unwrap();

    // Parent and intermediate modal are both blocked by the deepest modal descendant.
    assert_eq!(
        wm.focus_window(parent),
        Err(WindowError::BlockedByModalChild {
            target: parent,
            modal_child: nested_modal,
        })
    );
    assert_eq!(
        wm.focus_window(modal),
        Err(WindowError::BlockedByModalChild {
            target: modal,
            modal_child: nested_modal,
        })
    );
    assert!(wm.focus_window(nested_modal).is_ok());

    // Closing nested modal unblocks intermediate modal, still blocks root parent.
    wm.close_window(nested_modal).unwrap();
    assert_eq!(wm.focused_window(), Some(modal));
    assert_eq!(
        wm.focus_window(parent),
        Err(WindowError::BlockedByModalChild {
            target: parent,
            modal_child: modal,
        })
    );

    // Closing modal restores focusability on root parent.
    wm.close_window(modal).unwrap();
    assert_eq!(wm.focused_window(), Some(parent));
    assert!(wm.focus_window(parent).is_ok());
}

#[test]
fn cascading_close_of_owned_sheets_popovers_and_utility_panels_preserves_independent_secondary() {
    let mut wm = WindowManager::new();
    let parent = wm
        .open_window(
            SurfaceId::new(10, 0),
            SurfacePresentation::PrimaryWindow(WindowDescriptor::new("Workspace", 1000.0, 700.0)),
        )
        .unwrap();
    let sheet = wm
        .open_window(
            SurfaceId::new(11, 0),
            SurfacePresentation::Sheet {
                parent: SurfaceId::new(10, 0),
                descriptor: WindowDescriptor::new("Export Sheet", 480.0, 360.0),
            },
        )
        .unwrap();
    let popover_on_sheet = wm
        .open_window(
            SurfaceId::new(12, 0),
            anchored_surface_flyout(
                SurfaceId::new(11, 0),
                WindowRect::new(20.0, 40.0, 120.0, 32.0),
                WindowDescriptor::new("Format Picker", 220.0, 180.0),
            ),
        )
        .unwrap();
    let panel = wm
        .open_window(
            SurfaceId::new(13, 0),
            SurfacePresentation::FloatingPanel {
                parent: Some(SurfaceId::new(10, 0)),
                always_on_top: true,
                follow_active_space: true,
                descriptor: WindowDescriptor::new("Color Palette", 240.0, 320.0),
            },
        )
        .unwrap();
    let independent = wm
        .open_window(
            SurfaceId::new(14, 0),
            SurfacePresentation::SecondaryWindow {
                parent: Some(SurfaceId::new(10, 0)),
                modal: false,
                descriptor: WindowDescriptor::new("Detached Docs", 640.0, 480.0),
            },
        )
        .unwrap();

    wm.drain_events();
    let closed = wm.close_window(parent).unwrap();
    // Bottom-up order: popover_on_sheet before sheet, plus panel, then parent; independent stays open.
    assert_eq!(closed, vec![popover_on_sheet, sheet, panel, parent]);
    assert_eq!(wm.open_window_count(), 1);
    assert!(wm.get(independent).is_some());
    assert_eq!(wm.get(independent).unwrap().parent_window, None);
    assert_eq!(wm.focused_window(), Some(independent));

    let closed_events: Vec<SurfaceId> = wm
        .drain_events()
        .into_iter()
        .filter_map(|e| match e {
            WindowLifecycleEvent::Closed { surface_id } => Some(surface_id),
            _ => None,
        })
        .collect();
    assert_eq!(closed_events, vec![popover_on_sheet, sheet, panel, parent]);
}

#[test]
fn close_request_veto_allow_and_deny_flows() {
    let mut wm = WindowManager::new();
    let win = wm
        .open_window(
            SurfaceId::ROOT,
            SurfacePresentation::PrimaryWindow(WindowDescriptor::new("Doc", 640.0, 480.0)),
        )
        .unwrap();
    let popover = wm
        .open_window(
            SurfaceId::new(2, 0),
            anchored_surface_flyout(
                SurfaceId::ROOT,
                WindowRect::new(10.0, 10.0, 80.0, 24.0),
                WindowDescriptor::new("Menu", 180.0, 120.0),
            ),
        )
        .unwrap();

    // Responding before CloseRequested fails cleanly.
    assert_eq!(wm.respond_close_request(win, true), Err(WindowError::NotClosePending(win)));

    wm.drain_events();
    assert!(wm.request_close(win).unwrap());
    // Repeated request_close while already pending is idempotent.
    assert!(!wm.request_close(win).unwrap());
    assert_eq!(wm.get(win).unwrap().lifecycle, WindowLifecycleState::ClosePending);
    assert_eq!(
        wm.drain_events(),
        vec![WindowLifecycleEvent::CloseRequested {
            surface_id: SurfaceId::ROOT,
        }]
    );

    // Deny (veto) returns window to Open with no windows closed.
    let vetoed = wm.respond_close_request(win, false).unwrap();
    assert!(vetoed.is_empty());
    assert_eq!(wm.get(win).unwrap().lifecycle, WindowLifecycleState::Open);
    assert_eq!(wm.open_window_count(), 2);

    // Re-request and allow -> cascades popover and closes primary.
    assert!(wm.request_close(win).unwrap());
    let allowed = wm.respond_close_request(win, true).unwrap();
    assert_eq!(allowed, vec![popover, win]);
    assert!(wm.is_empty());
}

#[test]
fn direct_typed_window_commands_and_lifecycle_event_flows() {
    let open_cmds = [
        WindowCommand::OpenWindow {
            surface_id: SurfaceId::ROOT,
            presentation: SurfacePresentation::PrimaryWindow(
                WindowDescriptor::new("Main Window — 日本語", 1280.0, 720.0)
                    .with_bounds(WindowRect::new(40.0, 50.0, 1280.0, 720.0))
                    .with_min_size(400.0, 300.0)
                    .with_max_size(3840.0, 2160.0)
                    .with_state(WindowState::Normal),
            ),
        },
        WindowCommand::OpenWindow {
            surface_id: SurfaceId::new(2, 0),
            presentation: SurfacePresentation::SecondaryWindow {
                parent: Some(SurfaceId::ROOT),
                modal: true,
                descriptor: WindowDescriptor::new("Modal", 400.0, 250.0),
            },
        },
        WindowCommand::OpenWindow {
            surface_id: SurfaceId::new(3, 0),
            presentation: SurfacePresentation::FloatingPanel {
                parent: Some(SurfaceId::ROOT),
                always_on_top: true,
                follow_active_space: false,
                descriptor: WindowDescriptor::new("Tools", 220.0, 480.0),
            },
        },
        WindowCommand::OpenWindow {
            surface_id: SurfaceId::new(4, 0),
            presentation: anchored_surface_flyout(
                SurfaceId::ROOT,
                WindowRect::new(120.0, 64.0, 88.0, 32.0),
                WindowDescriptor::new("Quick Actions", 260.0, 180.0),
            ),
        },
        WindowCommand::OpenWindow {
            surface_id: SurfaceId::new(5, 0),
            presentation: SurfacePresentation::Sheet {
                parent: SurfaceId::ROOT,
                descriptor: WindowDescriptor::new("Settings Sheet", 540.0, 400.0),
            },
        },
    ];

    let s1 = SurfaceId::ROOT;
    let s2 = SurfaceId::new(2, 0);
    let s3 = SurfaceId::new(3, 0);
    let s4 = SurfaceId::new(4, 0);
    let s5 = SurfaceId::new(5, 0);

    let mut wm = WindowManager::new();
    let opened = wm.apply_commands(&open_cmds).unwrap();
    assert_eq!(opened, vec![Some(s1), Some(s2), Some(s3), Some(s4), Some(s5)]);

    let mutate_cmds = [
        WindowCommand::SetTitle { surface_id: s1, title: "Renamed".into() },
        WindowCommand::SetBounds {
            surface_id: s1,
            bounds: WindowRect::new(10.0, 20.0, 900.0, 600.0),
        },
        WindowCommand::SetSizeConstraints {
            surface_id: s1,
            min_size: Some((300.0, 200.0)),
            max_size: None,
        },
        WindowCommand::SetWindowState { surface_id: s1, state: WindowState::Fullscreen },
        WindowCommand::FocusWindow { surface_id: s2 },
        WindowCommand::SetDecorations { surface_id: s1, decorated: false },
        WindowCommand::SetAlwaysOnTop { surface_id: s3, always_on_top: false },
    ];
    let mutate_res = wm.apply_commands(&mutate_cmds).unwrap();
    assert!(mutate_res.iter().all(Option::is_none));
    assert_eq!(wm.get(s1).unwrap().descriptor.title, "Renamed");
    assert_eq!(wm.get(s1).unwrap().descriptor.state, WindowState::Fullscreen);
    assert!(!wm.get(s1).unwrap().descriptor.flags.contains(WindowFlags::DECORATED));
    assert!(!wm.get(s3).unwrap().descriptor.flags.contains(WindowFlags::ALWAYS_ON_TOP));
    assert_eq!(wm.focused_window(), Some(s2));

    wm.request_close(s5).unwrap();
    wm.apply_commands(&[
        WindowCommand::RespondCloseRequest { surface_id: s5, allow: false },
        WindowCommand::CloseWindow { surface_id: s5 },
    ])
    .unwrap();
    assert!(wm.get(s5).is_none());

    let events = wm.drain_events();
    assert!(events.iter().any(|e| matches!(e, WindowLifecycleEvent::Opened { .. })));
    assert!(events.iter().any(|e| matches!(e, WindowLifecycleEvent::CloseRequested { .. })));
    assert!(events.iter().any(|e| matches!(e, WindowLifecycleEvent::Closed { .. })));
    assert!(events.iter().any(|e| matches!(e, WindowLifecycleEvent::Focused { .. })));
    assert!(events.iter().any(|e| matches!(e, WindowLifecycleEvent::Moved { .. })));
    assert!(events.iter().any(|e| matches!(e, WindowLifecycleEvent::Resized { .. })));
    assert!(events.iter().any(|e| matches!(e, WindowLifecycleEvent::StateChanged { .. })));
}

#[test]
fn window_manager_validation_rejects_invalid_descriptors_bounds_and_constraints() {
    let mut wm = WindowManager::new();
    let h = wm
        .open_window(
            SurfaceId::ROOT,
            SurfacePresentation::PrimaryWindow(WindowDescriptor::new("Main", 640.0, 480.0)),
        )
        .unwrap();

    // Non-finite or zero bounds rejected cleanly.
    assert!(matches!(
        wm.set_bounds(h, WindowRect::new(0.0, 0.0, f32::NAN, 400.0)),
        Err(WindowError::InvalidDescriptor(_))
    ));
    assert!(matches!(
        wm.set_bounds(h, WindowRect::new(0.0, 0.0, 0.0, 400.0)),
        Err(WindowError::InvalidDescriptor(_))
    ));
    assert!(matches!(
        wm.set_bounds_with_scale(h, WindowRect::new(0.0, 0.0, 800.0, 600.0), 0.0),
        Err(WindowError::InvalidDescriptor(_))
    ));

    // Invalid size constraints (min > max, negative min, non-positive max) rejected cleanly.
    assert!(matches!(
        wm.set_size_constraints(h, Some((500.0, 500.0)), Some((400.0, 400.0))),
        Err(WindowError::InvalidDescriptor(_))
    ));
    assert!(matches!(
        wm.set_size_constraints(h, Some((-1.0, 0.0)), None),
        Err(WindowError::InvalidDescriptor(_))
    ));
    assert!(matches!(
        wm.set_size_constraints(h, None, Some((0.0, 100.0))),
        Err(WindowError::InvalidDescriptor(_))
    ));

    // Oversized title rejected cleanly.
    assert!(matches!(
        wm.set_title(h, "x".repeat(20_000)),
        Err(WindowError::InvalidDescriptor(_))
    ));

    // Unknown surface fails cleanly.
    let missing = SurfaceId::new(999, 0);
    assert_eq!(wm.close_window(missing), Err(WindowError::WindowNotFound(missing)));
}

#[test]
fn headless_controller_adaptive_presence_and_hibernation_lifecycle() {
    let mut wm = WindowManager::new();
    wm.set_presence(AppPresence::Adaptive);
    let controller = wm
        .open_window(SurfaceId::ROOT, SurfacePresentation::Headless)
        .unwrap();
    assert_eq!(controller, SurfaceId::ROOT);
    assert_eq!(wm.open_window_count(), 1);
    assert_eq!(wm.visible_window_count(), 0);
    assert_eq!(wm.primary_window(), None);
    assert_eq!(wm.focused_window(), None);
    assert_eq!(wm.effective_presence(), AppPresence::Accessory);
    assert!(!wm.should_exit_on_last_window_closed());

    // Opening a status-item flyout does NOT promote Adaptive presence to Standard.
    let flyout = wm
        .open_window(
            SurfaceId::new(2, 0),
            SurfacePresentation::AnchoredFlyout {
                anchor: FlyoutAnchor::StatusItem {
                    item_id: 1,
                    fallback_rect: Some(WindowRect::new(1200.0, 0.0, 24.0, 24.0)),
                },
                sizing: FlyoutSizing::Intrinsic,
                preferred_edge: FlyoutEdge::Bottom,
                chrome: FlyoutChrome::FloatingPanel,
                dismiss: DismissPolicy::Transient,
                material: SurfaceMaterial::PopoverVibrancy,
                descriptor: WindowDescriptor::new("Status Flyout", 340.0, 420.0),
            },
        )
        .unwrap();
    assert_eq!(wm.visible_window_count(), 1);
    assert_eq!(wm.effective_presence(), AppPresence::Accessory);

    // Hibernating the flyout releases focus and reduces visible_window_count to 0 while keeping controller alive.
    wm.set_scene_state(flyout, SceneState::Hibernated).unwrap();
    assert_eq!(wm.visible_window_count(), 0);
    assert_eq!(wm.focused_window(), None);
    assert!(!wm.should_exit_on_last_window_closed());

    // Opening a Secondary Settings window promotes Adaptive -> Standard.
    let settings = wm
        .open_window(
            SurfaceId::new(3, 0),
            SurfacePresentation::SecondaryWindow {
                parent: None,
                modal: false,
                descriptor: WindowDescriptor::new("Settings", 640.0, 480.0),
            },
        )
        .unwrap();
    assert_eq!(wm.effective_presence(), AppPresence::Standard);

    // Closing Settings demotes Adaptive -> Accessory without exiting.
    wm.close_window(settings).unwrap();
    assert_eq!(wm.effective_presence(), AppPresence::Accessory);
    assert!(!wm.should_exit_on_last_window_closed());
}
