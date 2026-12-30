//! Tests for native-by-default [`PresentationPolicy::ADAPTIVE`] resolution across high-level
//! `nativeview-ui` controls (`Switch`, `Checkbox`, `SegmentedControl`, `Select`, `Slider`,
//! `Stepper`, `Button`, `DatePicker`, `TimePicker`), and of overlays (`Popover`, `ContextMenu`)
//! that need a host presenter.

use nativeview_abi::{
    host_environment_batch, FrameId, SurfaceId, NV_HOST_CAP_NATIVE_OVERLAY,
    NV_HOST_TOOLKIT_ANDROID_COMPOSE, NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_FLUTTER,
    NV_HOST_TOOLKIT_GTK, NV_HOST_TOOLKIT_QT, NV_HOST_TOOLKIT_SKIA, NV_HOST_TOOLKIT_SWIFTUI,
    NV_HOST_TOOLKIT_WIN32,
};
use nativeview_backend_web::WebBackend;
use nativeview_context_menu::ContextMenu as ContextMenuTable;
use nativeview_tables::tables::{Overlay, OverlayPresentation};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::RuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{HostToolkit, PlatformOs, RealizedTables, TraitOverrides};
use nativeview_store::{NodeId, NodeStore, NvTable, TableValue};
use nativeview_tables::TestIdExt;
use nativeview_ui::prelude::*;
use nativeview_ui::{
    ButtonValue, CheckboxValue, DatePickerValue, ListOption, SegmentedControlValue, SelectValue,
    SliderValue, StepperValue, TimePickerValue, ToggleValue,
};
use nativeview_view::{AnyView, Node, Prop, ReactiveSurface, Text, TraitScope};

/// Whether `node` carries the native leaf table `V` writes.
fn has_leaf<V: TableValue>(store: &NodeStore, node: NodeId) -> bool {
    store.try_row::<V::Table>(node).is_some()
}

/// Every control under test, inside an optional (possibly reactive) policy provider.
fn controls_view(policy: Option<Prop<PresentationPolicy>>) -> AnyView {
    let opts = vec![
        ListOption::new("a", "Alpha"),
        ListOption::new("b", "Beta"),
    ];
    let body = Node::new()
        .child(Switch::builder().test_id("ctrl-switch").checked(true).label("Notifications").build())
        .child(
            Checkbox::builder()
                .test_id("ctrl-checkbox")
                .checked(CheckboxState::Checked)
                .label("Agree")
                .build(),
        )
        .child(
            SegmentedControl::builder()
                .test_id("ctrl-segmented")
                .options(opts.clone())
                .value("a")
                .build(),
        )
        .child(
            Select::builder()
                .test_id("ctrl-select")
                .options(opts)
                .value("a")
                .build(),
        )
        .child(Slider::builder().test_id("ctrl-slider").value(42.0).build())
        .child(Stepper::builder().test_id("ctrl-stepper").value(3.0).build())
        .child(Button::builder().test_id("ctrl-button-label").label("Save").build())
        .child(
            Button::builder()
                .test_id("ctrl-button-rich")
                .children(AnyView::new(Text("Rich child")))
                .build(),
        )
        .child(DatePicker::builder().test_id("ctrl-date").build())
        .child(TimePicker::builder().test_id("ctrl-time").build());
    match policy {
        Some(pol) => AnyView::new(
            PresentationPolicyProvider::builder()
                .policy(pol)
                .children(AnyView::new(body))
                .build(),
        ),
        None => AnyView::new(body),
    }
}

/// The leaf table keys of every control above, as a host realizing all of them declares them.
fn all_leaf_keys() -> Vec<u64> {
    fn key<V: TableValue>() -> u64 {
        <V::Table as NvTable>::DESC.key.0
    }
    vec![
        key::<ToggleValue>(),
        key::<CheckboxValue>(),
        key::<SegmentedControlValue>(),
        key::<SelectValue>(),
        key::<SliderValue>(),
        key::<StepperValue>(),
        key::<ButtonValue>(),
        key::<DatePickerValue>(),
        key::<TimePickerValue>(),
    ]
}

fn mount_controls(
    platform: PlatformOs,
    toolkit: HostToolkit,
    policy: Option<Prop<PresentationPolicy>>,
) -> ReactiveSurface {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitScope::new(
            TraitOverrides::new()
                .with::<PlatformOs>(platform)
                .with::<HostToolkit>(toolkit)
                .with::<RealizedTables>(RealizedTables::from_keys(all_leaf_keys())),
            controls_view(policy),
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).expect("first frame");
    surface
}

#[test]
fn adaptive_default_emits_native_leaf_controls_on_native_os_hosts() {
    let native_hosts = [
        (PlatformOs::MacOs, HostToolkit::AppKit),
        (PlatformOs::Ios, HostToolkit::UiKit),
        (PlatformOs::Android, HostToolkit::AndroidCompose),
        (PlatformOs::Windows, HostToolkit::WinUiFabric),
        (PlatformOs::Linux, HostToolkit::Gtk),
    ];

    for (platform, toolkit) in native_hosts {
        // `policy = None` verifies `PresentationPolicy::ADAPTIVE` is the ambient default.
        let surface = mount_controls(platform, toolkit, None);
        let store = surface.store();

        let sw = store.find_by_test_id("ctrl-switch").expect("switch");
        assert!(has_leaf::<ToggleValue>(store, sw), "{platform:?}: Switch -> ToggleValue");
        assert!(store.children(sw).is_empty(), "{platform:?}: NativeSwitch is a zero-child leaf");

        let cb = store.find_by_test_id("ctrl-checkbox").expect("checkbox");
        assert!(has_leaf::<CheckboxValue>(store, cb), "{platform:?}: Checkbox -> CheckboxValue");
        assert!(store.children(cb).is_empty(), "{platform:?}: NativeCheckbox is a zero-child leaf");

        let seg = store.find_by_test_id("ctrl-segmented").expect("segmented");
        assert!(
            has_leaf::<SegmentedControlValue>(store, seg),
            "{platform:?}: SegmentedControl -> SegmentedControlValue"
        );
        assert!(store.children(seg).is_empty(), "{platform:?}: NativeSegmentedControl is a zero-child leaf");

        let sel = store.find_by_test_id("ctrl-select").expect("select");
        assert!(has_leaf::<SelectValue>(store, sel), "{platform:?}: Select -> SelectValue");
        assert!(store.children(sel).is_empty(), "{platform:?}: NativeSelect is a zero-child leaf");

        let sl = store.find_by_test_id("ctrl-slider").expect("slider");
        assert!(has_leaf::<SliderValue>(store, sl), "{platform:?}: Slider -> SliderValue");
        assert!(store.children(sl).is_empty(), "{platform:?}: NativeSlider is a zero-child leaf");

        let st = store.find_by_test_id("ctrl-stepper").expect("stepper");
        assert!(has_leaf::<StepperValue>(store, st), "{platform:?}: Stepper -> StepperValue");
        assert!(store.children(st).is_empty(), "{platform:?}: NativeStepper is a zero-child leaf");

        let btn = store.find_by_test_id("ctrl-button-label").expect("button-label");
        assert!(has_leaf::<ButtonValue>(store, btn), "{platform:?}: Button(label) -> ButtonValue");
        assert!(store.children(btn).is_empty(), "{platform:?}: NativeButton is a zero-child leaf");

        // Button with rich children and no `label` falls back to styled Button cleanly.
        let rich = store.find_by_test_id("ctrl-button-rich").expect("button-rich");
        assert!(!has_leaf::<ButtonValue>(store, rich), "{platform:?}: rich Button stays styled");
        assert!(!store.children(rich).is_empty(), "{platform:?}: rich Button keeps children");

        let dp = store.find_by_test_id("ctrl-date").expect("date");
        assert!(has_leaf::<DatePickerValue>(store, dp), "{platform:?}: DatePicker -> DatePickerValue");
        assert!(store.children(dp).is_empty(), "{platform:?}: NativeDatePicker is a zero-child leaf");

        let tp = store.find_by_test_id("ctrl-time").expect("time");
        assert!(has_leaf::<TimePickerValue>(store, tp), "{platform:?}: TimePicker -> TimePickerValue");
        assert!(store.children(tp).is_empty(), "{platform:?}: NativeTimePicker is a zero-child leaf");
    }
}

#[test]
fn custom_policy_and_web_skia_emit_styled_controls() {
    let custom_cases = [
        (PlatformOs::MacOs, HostToolkit::AppKit, Some(PresentationPolicy::CUSTOM)),
        (PlatformOs::Web, HostToolkit::WebDom, None),
        (PlatformOs::MacOs, HostToolkit::Skia, None),
    ];

    for (platform, toolkit, policy) in custom_cases {
        let surface = mount_controls(platform, toolkit, policy.map(Prop::Static));
        let store = surface.store();

        let sw = store.find_by_test_id("ctrl-switch").expect("switch");
        assert!(!store.children(sw).is_empty(), "{platform:?}/{toolkit:?}: styled Switch has track/thumb");

        let cb = store.find_by_test_id("ctrl-checkbox").expect("checkbox");
        assert!(!has_leaf::<CheckboxValue>(store, cb), "{platform:?}/{toolkit:?}: styled Checkbox");
        assert!(!store.children(cb).is_empty());

        let seg = store.find_by_test_id("ctrl-segmented").expect("segmented");
        assert!(!has_leaf::<SegmentedControlValue>(store, seg));
        assert!(!store.children(seg).is_empty());

        let sel = store.find_by_test_id("ctrl-select").expect("select");
        assert!(!has_leaf::<SelectValue>(store, sel));
        assert!(!store.children(sel).is_empty());

        let sl = store.find_by_test_id("ctrl-slider").expect("slider");
        assert!(!has_leaf::<SliderValue>(store, sl));
        assert!(!store.children(sl).is_empty());

        let st = store.find_by_test_id("ctrl-stepper").expect("stepper");
        assert!(!has_leaf::<StepperValue>(store, st));
        assert!(!store.children(st).is_empty());

        let btn = store.find_by_test_id("ctrl-button-label").expect("button");
        assert!(!has_leaf::<ButtonValue>(store, btn));
        assert!(!store.children(btn).is_empty());

        let dp = store.find_by_test_id("ctrl-date").expect("date");
        assert!(!has_leaf::<DatePickerValue>(store, dp));
        assert!(!store.children(dp).is_empty());

        let tp = store.find_by_test_id("ctrl-time").expect("time");
        assert!(!has_leaf::<TimePickerValue>(store, tp));
        assert!(!store.children(tp).is_empty());
    }
}

#[test]
fn per_component_presentation_override_takes_precedence() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        TraitScope::new(
            TraitOverrides::new()
                .with::<PlatformOs>(PlatformOs::MacOs)
                .with::<HostToolkit>(HostToolkit::AppKit)
                .with::<RealizedTables>(RealizedTables::from_keys(all_leaf_keys())),
            Node::new()
                .child(
                    Switch::builder()
                        .test_id("sw-override-custom")
                        .presentation(PresentationPolicy::CUSTOM)
                        .build(),
                )
                .child(
                    Switch::builder()
                        .test_id("sw-default-native")
                        .build(),
                ),
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let store = surface.store();

    let custom_sw = store.find_by_test_id("sw-override-custom").unwrap();
    assert!(!store.children(custom_sw).is_empty(), "CUSTOM override must render styled Switch");

    let native_sw = store.find_by_test_id("sw-default-native").unwrap();
    assert!(store.children(native_sw).is_empty(), "ambient ADAPTIVE on macOS must render NativeSwitch");
    assert!(has_leaf::<ToggleValue>(store, native_sw));
}

/// Mounts the controls in a [`ReactiveRuntimeApp`] (the root store a real host runtime uses, no
/// trait overrides) after delivering `env` the way `SurfaceRuntime` does before the first frame.
fn mount_with_host_environment(env: Option<(u32, Vec<u64>)>) -> ReactiveRuntimeApp {
    let batch = env.map(|(toolkit, keys)| host_environment_batch(toolkit, &keys));
    mount_with_report(None, batch.as_deref())
}

/// Mounts the controls under `policy` after an in-process host delivered `report` (an
/// `NV_EVENT_WINDOW_HOST_ENVIRONMENT` batch), committed to a headless backend.
fn mount_with_report(policy: Option<PresentationPolicy>, report: Option<&[u8]>) -> ReactiveRuntimeApp {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || controls_view(policy.map(Prop::Static)));
    if let Some(batch) = report {
        assert!(app.dispatch_host_events(batch), "the environment changes traits");
    }
    let mut headless = HeadlessBackend::new();
    app.commit_to(FrameId(1), &mut headless).expect("first frame");
    app
}

/// Delivers `NV_EVENT_WINDOW_HOST_ENVIRONMENT` (the host's toolkit and realized leaf tables) the
/// way a host does, at any point of the app's life.
fn deliver_host_environment(app: &mut ReactiveRuntimeApp, toolkit: u32, keys: &[u64]) {
    let batch = host_environment_batch(toolkit, keys);
    assert!(app.dispatch_host_events(&batch), "the environment changes traits");
}

/// `(test id, native?)` for every leaf control: a native leaf carries its table and no children
/// (the drawn Switch also writes `ToggleValue`, for semantics, but draws a track and thumb).
fn leaf_states(app: &ReactiveRuntimeApp) -> Vec<(&'static str, bool)> {
    leaf_states_in(app.surface().store())
}

/// Each control of [`controls_view`] with whether it mounted its OS-native leaf.
fn leaf_states_in(store: &NodeStore) -> Vec<(&'static str, bool)> {
    fn native<V: TableValue>(store: &NodeStore, test_id: &'static str) -> (&'static str, bool) {
        let node = store.find_by_test_id(test_id).expect(test_id);
        (test_id, has_leaf::<V>(store, node) && store.children(node).is_empty())
    }
    vec![
        native::<ToggleValue>(store, "ctrl-switch"),
        native::<CheckboxValue>(store, "ctrl-checkbox"),
        native::<SegmentedControlValue>(store, "ctrl-segmented"),
        native::<SelectValue>(store, "ctrl-select"),
        native::<SliderValue>(store, "ctrl-slider"),
        native::<StepperValue>(store, "ctrl-stepper"),
        native::<ButtonValue>(store, "ctrl-button-label"),
        native::<DatePickerValue>(store, "ctrl-date"),
        native::<TimePickerValue>(store, "ctrl-time"),
    ]
}

#[test]
fn host_environment_event_decides_native_leaves_without_trait_overrides() {
    // The runtime app seeds the OS from the process (macOS, Linux and Windows are all native
    // under ADAPTIVE), so only the host's toolkit and tables decide.
    assert!(matches!(
        PlatformOs::runtime(),
        PlatformOs::MacOs | PlatformOs::Linux | PlatformOs::Windows
    ));

    // A native toolkit that realizes every leaf: all native.
    let app = mount_with_host_environment(Some((NV_HOST_TOOLKIT_APPKIT, all_leaf_keys())));
    for (id, native) in leaf_states(&app) {
        assert!(native, "AppKit with every leaf: {id} must be native");
    }

    // The Skia renderer stays drawn even though it realizes the tables.
    let app = mount_with_host_environment(Some((NV_HOST_TOOLKIT_SKIA, all_leaf_keys())));
    for (id, native) in leaf_states(&app) {
        assert!(!native, "Skia: {id} must be drawn");
    }

    // A host without the select leaf: only Select falls back.
    let select = <<SelectValue as TableValue>::Table as NvTable>::DESC.key.0;
    let keys: Vec<u64> = all_leaf_keys().into_iter().filter(|k| *k != select).collect();
    let app = mount_with_host_environment(Some((NV_HOST_TOOLKIT_APPKIT, keys)));
    for (id, native) in leaf_states(&app) {
        assert_eq!(native, id != "ctrl-select", "AppKit without nv.select: {id}");
    }
    let store = app.surface().store();
    let sel = store.find_by_test_id("ctrl-select").unwrap();
    assert!(!store.children(sel).is_empty(), "the drawn Select renders its own trigger");

    // Nothing reported (headless, SSR, not yet attached): fail closed, all drawn.
    let app = mount_with_host_environment(None);
    for (id, native) in leaf_states(&app) {
        assert!(!native, "no host environment: {id} must be drawn");
    }
}

#[test]
fn rebuilt_apps_inherit_the_host_environment() {
    let mut first = mount_with_host_environment(Some((NV_HOST_TOOLKIT_APPKIT, all_leaf_keys())));
    let mut next = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || controls_view(None));
    next.inherit_host_state_from(&mut first);
    let mut headless = HeadlessBackend::new();
    next.commit_to(FrameId(1), &mut headless).unwrap();
    for (id, native) in leaf_states(&next) {
        assert!(native, "inherited environment: {id} must be native");
    }
}


/// A web DOM backend reports the toolkit and exactly the leaves it registered: `ADAPTIVE` keeps
/// every control drawn, `NATIVE` gets native leaves where (and only where) the DOM realizes
/// them, and the `nv.select` leaf renders as a real `<select>`.
#[test]
fn web_backend_report_keeps_adaptive_drawn_and_gives_native_its_registered_leaves() {
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_select_web::register(web.table_registry_mut());
    nativeview_toggle_web::register(web.table_registry_mut());
    nativeview_segmented_control_web::register(web.table_registry_mut());
    let report = web.host_environment_batch();

    let app = mount_with_report(None, Some(&report));
    for (id, native) in leaf_states(&app) {
        assert!(!native, "Web DOM under ADAPTIVE: {id} must be drawn");
    }

    let app = mount_with_report(Some(PresentationPolicy::NATIVE), Some(&report));
    let registered = ["ctrl-select", "ctrl-switch", "ctrl-segmented"];
    for (id, native) in leaf_states(&app) {
        assert_eq!(native, registered.contains(&id), "Web DOM under NATIVE: {id}");
    }
    let html = web.render_ssr(app.surface().store()).html;
    assert!(html.contains("<select"), "NATIVE Select renders a DOM <select>: {html}");
}

/// An open popover and a context menu under the ambient `ADAPTIVE` policy.
fn overlays_view() -> AnyView {
    use nativeview_ui::primitives::popover;
    use nativeview_view::ChildrenFn;
    AnyView::new(
        Node::new()
            .child(
                popover::Root::builder()
                    .default_open(true)
                    .children(AnyView::new((
                        popover::Trigger::builder().test_id("pop-trigger").children(AnyView::new(Text("Open"))).build(),
                        popover::Content::builder()
                            .test_id("pop-content")
                            .children(ChildrenFn::new(|| AnyView::new(Text("Panel"))))
                            .build(),
                    )))
                    .build(),
            )
            .child(
                nativeview_ui::ContextMenu::builder()
                    .test_id("ctx")
                    .items(vec![MenuItem::new("copy", "Copy")])
                    .children(AnyView::new(Node::new().child(Text("Target"))))
                    .build(),
            ),
    )
}

/// `(popover presentation, context menu bound to nv.context_menu?)` after `env` arrives as a host
/// event, the way `SurfaceRuntime` delivers it.
fn overlay_states(env: Option<(u32, Vec<u64>)>) -> (OverlayPresentation, bool) {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, overlays_view);
    if let Some((toolkit, keys)) = env {
        app.dispatch_host_events(&host_environment_batch(toolkit, &keys));
    }
    app.commit_to(FrameId(1), &mut HeadlessBackend::new()).expect("first frame");
    read_overlay_states(&app)
}

fn read_overlay_states(app: &ReactiveRuntimeApp) -> (OverlayPresentation, bool) {
    let store = app.surface().store();
    let content = store.find_by_test_id("pop-content").expect("open popover content");
    let presentation = store.try_row::<Overlay>(content).expect("overlay row").presentation();
    let trigger = store.find_by_test_id("ctx-trigger").expect("context menu trigger");
    (presentation, store.try_row::<ContextMenuTable>(trigger).is_some())
}

#[test]
fn overlays_present_natively_only_through_a_declared_host_presenter() {
    let menu_key = ContextMenuTable::DESC.key.0;
    let apple = vec![NV_HOST_CAP_NATIVE_OVERLAY.0, menu_key];
    // AppKit and SwiftUI (macOS / iOS) declare their popover and menu presenters.
    for toolkit in [NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_SWIFTUI] {
        assert_eq!(
            overlay_states(Some((toolkit, apple.clone()))),
            (OverlayPresentation::Native, true),
            "toolkit {toolkit}"
        );
    }

    // A native toolkit that realizes leaf tables but presents neither (SwiftUI on tvOS / watchOS,
    // GTK, Qt, Win32, Compose, Flutter before they declare one): both draw themselves.
    for toolkit in [
        NV_HOST_TOOLKIT_SWIFTUI,
        NV_HOST_TOOLKIT_GTK,
        NV_HOST_TOOLKIT_QT,
        NV_HOST_TOOLKIT_WIN32,
        NV_HOST_TOOLKIT_ANDROID_COMPOSE,
        NV_HOST_TOOLKIT_FLUTTER,
    ] {
        assert_eq!(
            overlay_states(Some((toolkit, all_leaf_keys()))),
            (OverlayPresentation::Inline, false),
            "toolkit {toolkit}"
        );
    }

    // Each presenter is independent.
    assert_eq!(
        overlay_states(Some((NV_HOST_TOOLKIT_APPKIT, vec![menu_key]))),
        (OverlayPresentation::Inline, true)
    );

    // Skia (ADAPTIVE → Custom) and no report at all: drawn.
    let skia = vec![NV_HOST_CAP_NATIVE_OVERLAY.0, menu_key];
    assert_eq!(overlay_states(Some((NV_HOST_TOOLKIT_SKIA, skia))), (OverlayPresentation::Inline, false));
    assert_eq!(overlay_states(None), (OverlayPresentation::Inline, false));
}

/// The docs settings panel case: a popover open (or opened) before the host reports moves to the
/// OS presenter once the report arrives, and back to its drawn card when a later report drops it.
#[test]
fn an_open_popover_follows_a_presenter_reported_after_the_first_frame() {
    let menu_key = ContextMenuTable::DESC.key.0;
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, overlays_view);
    let mut headless = HeadlessBackend::new();
    app.commit_to(FrameId(1), &mut headless).unwrap();
    assert_eq!(read_overlay_states(&app), (OverlayPresentation::Inline, false), "no report yet");

    deliver_host_environment(&mut app, NV_HOST_TOOLKIT_SWIFTUI, &[NV_HOST_CAP_NATIVE_OVERLAY.0, menu_key]);
    app.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(read_overlay_states(&app), (OverlayPresentation::Native, true));

    deliver_host_environment(&mut app, NV_HOST_TOOLKIT_SWIFTUI, &[]);
    app.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(read_overlay_states(&app), (OverlayPresentation::Inline, false), "fails closed again");
}

mod color_scheme;
mod labels;
mod switching;
