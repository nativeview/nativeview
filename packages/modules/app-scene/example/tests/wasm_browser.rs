//! Live headless-Chrome `wasm-bindgen-test` suite verifying `nativeview-example-app-scene-demo`
//! and `WebAppScene` end-to-end on real browser DOM & Popover APIs:
//! - Live `start_app_scene_demo` mount across `"popover"`, `"settings"`, `"sheet"`, and `"pip"`;
//! - Live `window.screen` display hydration and honest browser `AppSceneCapabilities` readout;
//! - Interactive DOM button controls (`Sample +5%`, `Pause`/`Resume`, `Set Badge`/`Clear Badge`,
//!   `Veto Close`, `Toggle Chrome`, `Hide CPU`, `Bump +10%`, `Reset`) and live cross-surface
//!   `SharedAtom<MonitorMetrics>` propagation;
//! - Real browser Popover API (`[popover="auto"]` + `:popover-open`), `set_surface_bounds`,
//!   hibernate/restore lifecycle, browser light-dismiss callback routing, and clean `Drop` teardown.

#![cfg(all(target_arch = "wasm32", feature = "web"))]
#![allow(clippy::panic)]

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceId, SurfaceToken, sink_bytes};
use nativeview_app_scene::spec::AppSceneBackend as AppSceneSpecOps;
use nativeview_app_scene::{
    AppPresence, AppSceneEvent, DismissPolicy, FlyoutAnchorKind, SceneState, ScreenRect, Size2f,
    SurfaceLifecycleKind, SurfaceOpenSpec,
};
use nativeview_app_scene_demo::web_mount::start_app_scene_demo;
use nativeview_app_scene_demo::{MONITOR_STATE, MonitorMetrics};
use nativeview_app_scene_web::WebAppScene;
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{Document, Element, HtmlElement, Window};

wasm_bindgen_test_configure!(run_in_browser);

struct BrowserMountGuard {
    mount: Element,
}

impl BrowserMountGuard {
    fn new(document: &Document, id: &str) -> Self {
        let body = document.body().expect("document.body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        let html_mount: HtmlElement = mount.clone().dyn_into().expect("HtmlElement");
        let _ = html_mount.style().set_property("width", "480px");
        let _ = html_mount.style().set_property("height", "440px");
        body.append_child(&mount).expect("append mount div");
        Self { mount }
    }
}

impl Drop for BrowserMountGuard {
    fn drop(&mut self) {
        self.mount.remove();
    }
}

struct MetricsResetGuard;

impl Drop for MetricsResetGuard {
    fn drop(&mut self) {
        MONITOR_STATE.with_mut(|m| *m = MonitorMetrics::default());
    }
}

fn window_and_document() -> (Window, Document) {
    let win = web_sys::window().expect("window");
    let doc = win.document().expect("document");
    (win, doc)
}

fn find_button_by_text(container: &Element, label: &str) -> Option<HtmlElement> {
    let nodes = container
        .query_selector_all("button, [role=\"button\"]")
        .expect("query buttons");
    for i in 0..nodes.length() {
        let Some(node) = nodes.item(i) else {
            continue;
        };
        if let Ok(el) = node.dyn_into::<HtmlElement>()
            && el.text_content().unwrap_or_default().trim() == label
        {
            return Some(el);
        }
    }
    None
}

fn click_button_by_text(container: &Element, label: &str) {
    let btn = find_button_by_text(container, label).unwrap_or_else(|| {
        let text = container.text_content().unwrap_or_default();
        panic!("expected button {label:?} in container, got text: {text:?}");
    });
    btn.click();
}

#[wasm_bindgen_test]
fn app_scene_demo_surfaces_hydrate_browser_caps_and_sync_shared_atom() {
    let _reset = MetricsResetGuard;
    MONITOR_STATE.with_mut(|m| *m = MonitorMetrics::default());

    let (win, doc) = window_and_document();
    let pop_guard = BrowserMountGuard::new(&doc, "nv-app-scene-popover-mount");
    let set_guard = BrowserMountGuard::new(&doc, "nv-app-scene-settings-mount");
    let sheet_guard = BrowserMountGuard::new(&doc, "nv-app-scene-sheet-mount");
    let pip_guard = BrowserMountGuard::new(&doc, "nv-app-scene-pip-mount");

    let popover = start_app_scene_demo("nv-app-scene-popover-mount", "popover")
        .expect("mount popover surface");
    assert_eq!(popover.surface_key(), "popover");
    popover.pump();

    let pop_text = pop_guard.mount.text_content().unwrap_or_default();
    assert!(
        pop_text.contains("NV App Scene Demo"),
        "expected title in popover DOM, got: {pop_text:?}"
    );
    assert!(
        pop_text.contains("Live") && pop_text.contains("Standard"),
        "expected Live + Standard presence badges on Web, got: {pop_text:?}"
    );
    assert!(
        pop_text.contains("Displays: 1 display(s)"),
        "expected live browser window.screen display readout, got: {pop_text:?}"
    );
    assert!(
        pop_text.contains("Caps: multi=true accessory=false flyout=true sheet=false"),
        "expected honest browser capabilities readout, got: {pop_text:?}"
    );
    assert!(
        pop_text.contains("CPU Usage: 24% | Memory: 512 MB"),
        "expected initial metrics readout, got: {pop_text:?}"
    );
    assert!(
        find_button_by_text(&pop_guard.mount, "Cycle Presence").is_none(),
        "Cycle Presence must stay hidden when supports_accessory_mode is false"
    );
    assert!(
        find_button_by_text(&pop_guard.mount, "Open Sheet").is_none(),
        "Open Sheet must stay hidden when supports_sheet is false"
    );

    // Interactive metrics + pause + app badge toggle in popover.
    click_button_by_text(&pop_guard.mount, "Sample +5%");
    popover.pump();
    let after_sample = pop_guard.mount.text_content().unwrap_or_default();
    assert!(
        after_sample.contains("CPU Usage: 29% | Memory: 544 MB"),
        "Sample +5% must update CPU and Memory live, got: {after_sample:?}"
    );

    click_button_by_text(&pop_guard.mount, "Pause");
    popover.pump();
    let after_pause = pop_guard.mount.text_content().unwrap_or_default();
    assert!(
        after_pause.contains("Paused") && after_pause.contains("Resume"),
        "Pause must toggle Paused badge and Resume button, got: {after_pause:?}"
    );
    click_button_by_text(&pop_guard.mount, "Resume");
    popover.pump();

    let supports_badge = pop_text.contains("badge=true");
    let badge_btn = find_button_by_text(&pop_guard.mount, "Set Badge");
    assert_eq!(
        badge_btn.is_some(),
        supports_badge,
        "Set Badge button presence must match caps.supports_app_badge ({supports_badge})"
    );
    if let Some(badge_btn) = badge_btn {
        badge_btn.click();
        popover.pump();
        assert!(
            find_button_by_text(&pop_guard.mount, "Clear Badge").is_some(),
            "Set Badge must toggle to Clear Badge"
        );
        click_button_by_text(&pop_guard.mount, "Clear Badge");
        popover.pump();
        assert!(
            find_button_by_text(&pop_guard.mount, "Set Badge").is_some(),
            "Clear Badge must toggle back to Set Badge"
        );
    }

    // Mount secondary surfaces and verify SharedAtom<MonitorMetrics> cross-surface propagation.
    let settings = start_app_scene_demo("nv-app-scene-settings-mount", "settings")
        .expect("mount settings surface");
    let sheet =
        start_app_scene_demo("nv-app-scene-sheet-mount", "sheet").expect("mount sheet surface");
    let pip = start_app_scene_demo("nv-app-scene-pip-mount", "pip").expect("mount pip surface");
    settings.pump();
    sheet.pump();
    pip.pump();

    assert!(
        set_guard
            .mount
            .text_content()
            .unwrap_or_default()
            .contains("App Scene Demo Settings")
    );
    assert!(
        sheet_guard
            .mount
            .text_content()
            .unwrap_or_default()
            .contains("Native Modal Sheet")
    );
    assert!(
        pip_guard
            .mount
            .text_content()
            .unwrap_or_default()
            .contains("PiP Monitor")
    );

    click_button_by_text(&set_guard.mount, "Veto Close");
    click_button_by_text(&set_guard.mount, "Toggle Chrome");
    click_button_by_text(&set_guard.mount, "Bump +10%");
    settings.pump();
    popover.pump();
    sheet.pump();
    pip.pump();

    let set_text = set_guard.mount.text_content().unwrap_or_default();
    assert!(
        set_text.contains("Close-veto mode: true")
            && set_text.contains("Flyout chrome: AttachedPopover")
            && set_text.contains("Current CPU: 39%"),
        "unexpected settings DOM after mutations: {set_text:?}"
    );
    assert!(
        pop_guard
            .mount
            .text_content()
            .unwrap_or_default()
            .contains("CPU Usage: 39% | Memory: 544 MB")
            && pop_guard
                .mount
                .text_content()
                .unwrap_or_default()
                .contains("Chrome: AttachedPopover"),
        "settings SharedAtom mutations must propagate to popover"
    );
    assert!(
        sheet_guard
            .mount
            .text_content()
            .unwrap_or_default()
            .contains("Live CPU: 39%"),
        "settings SharedAtom mutations must propagate to sheet"
    );
    assert!(
        pip_guard
            .mount
            .text_content()
            .unwrap_or_default()
            .contains("39%"),
        "settings SharedAtom mutations must propagate to pip"
    );

    // Resize event + Reset + clean Drop teardown.
    let resize = web_sys::Event::new("resize").expect("create resize event");
    let _ = win.dispatch_event(&resize);
    click_button_by_text(&set_guard.mount, "Reset");
    settings.pump();
    popover.pump();
    assert!(
        pop_guard
            .mount
            .text_content()
            .unwrap_or_default()
            .contains("CPU Usage: 24% | Memory: 512 MB"),
        "Reset must restore default metrics across surfaces"
    );

    drop(pip);
    drop(sheet);
    drop(settings);
    drop(popover);
    // `detach_dom()` tears down all delegated DOM listeners; clicking after drop must be a no-op.
    let cpu_before = MONITOR_STATE.get().cpu_pct;
    click_button_by_text(&pop_guard.mount, "Sample +5%");
    assert_eq!(
        MONITOR_STATE.get().cpu_pct,
        cpu_before,
        "dropping WebDemoHandle must detach delegated DOM event listeners"
    );
}

async fn yield_browser_task() {
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        let win = web_sys::window().expect("window");
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

struct EventSinkGuard<'a> {
    scene: &'a WebAppScene,
}

impl Drop for EventSinkGuard<'_> {
    fn drop(&mut self) {
        self.scene.set_event_sink(None);
    }
}

#[wasm_bindgen_test]
async fn web_app_scene_realizes_html_popover_lifecycle_and_light_dismiss() {
    let (_win, doc) = window_and_document();
    // Declare `events` strictly before `scene` and detach via RAII guard so unwind drop order
    // never frees `events` while `scene` holds a raw `sink_ctx` pointer to it.
    let events: Rc<RefCell<Vec<(SurfaceId, SurfaceLifecycleKind)>>> =
        Rc::new(RefCell::new(Vec::new()));
    let scene = WebAppScene::new();

    let caps = scene.capabilities().expect("capabilities");
    assert!(caps.supports_multi_surface);
    assert!(!caps.supports_accessory_mode);
    assert!(caps.supports_anchored_flyout);
    assert!(!caps.supports_sheet);
    assert!(scene.set_app_presence(AppPresence::Standard).is_ok());
    assert!(scene.set_app_presence(AppPresence::Accessory).is_err());

    let displays = scene.list_displays().expect("list_displays");
    assert_eq!(displays.len(), 1);
    assert!(displays[0].bounds_width >= 100.0 && displays[0].bounds_height >= 100.0);

    // Capture Direct-FFI lifecycle events emitted when the browser light-dismisses a popover.
    unsafe extern "C" fn record_event(
        ctx: *mut core::ffi::c_void,
        _target: SurfaceToken,
        _service_id: HostServiceId,
        event_id: u32,
        _flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        if ctx.is_null() {
            return NvModStatus::InvalidArg.as_i32();
        }
        // SAFETY: `ctx` is an `Rc<RefCell<Vec<...>>>` declared before `scene` and detached by
        // `_sink_guard` before either drops, including on panic unwind.
        let log = unsafe { &*(ctx as *const RefCell<Vec<(SurfaceId, SurfaceLifecycleKind)>>) };
        // SAFETY: Direct-FFI emitter guarantees `(ptr, len)` is readable during this call.
        if let Some(bytes) = unsafe { sink_bytes(ptr, len) }
            && let Some(AppSceneEvent::SurfaceLifecycle { surface_id, kind }) =
                AppSceneEvent::read_direct(event_id, bytes)
        {
            log.borrow_mut().push((surface_id, kind));
        }
        NvModStatus::Ok.as_i32()
    }
    scene.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: Rc::as_ptr(&events).cast::<core::ffi::c_void>().cast_mut(),
        emit_fn: Some(record_event),
    }));
    let sink_guard = EventSinkGuard { scene: &scene };

    let mut spec = SurfaceOpenSpec::status_flyout(
        "popover",
        0,
        Some(ScreenRect::new(40.0, 12.0, 80.0, 28.0)),
        Size2f::new(300.0, 220.0),
    );
    spec.title = "Browser Flyout".to_owned();
    spec.anchor_kind = FlyoutAnchorKind::ScreenRect;
    spec.dismiss = DismissPolicy::Transient;
    spec.hibernate_on_dismiss = false;
    spec.min_size = Some(Size2f::new(200.0, 140.0));

    let sid = scene.open_surface(spec).expect("open browser popover flyout");
    assert_eq!(scene.open_surface_count(), 1);

    let popover_el: HtmlElement = doc
        .query_selector("[id^=\"nv-flyout-root-\"]")
        .expect("query popover")
        .expect("real browser popover element must be mounted in document.body")
        .dyn_into()
        .expect("HtmlElement");
    assert_eq!(popover_el.get_attribute("popover").as_deref(), Some("auto"));
    assert!(
        popover_el.matches(":popover-open").expect("matches :popover-open"),
        "opened flyout must be in the browser top layer (:popover-open)"
    );

    // Resize/reposition via set_surface_bounds updates live inline CSS geometry.
    scene
        .set_surface_bounds(sid, ScreenRect::new(96.0, 72.0, 320.0, 240.0))
        .expect("set_surface_bounds");
    assert_eq!(popover_el.style().get_property_value("left").expect("left"), "96px");
    assert_eq!(popover_el.style().get_property_value("width").expect("width"), "320px");

    // Hibernate tears down the DOM popover while preserving the tracked surface; Normal re-realizes it.
    scene
        .set_surface_state(sid, SceneState::Hibernated)
        .expect("hibernate");
    assert!(
        doc.query_selector("[id^=\"nv-flyout-root-\"]")
            .expect("query after hibernate")
            .is_none(),
        "hibernating must remove the DOM popover"
    );
    assert_eq!(scene.open_surface_count(), 1);

    scene
        .set_surface_state(sid, SceneState::Normal)
        .expect("restore");
    let restored: HtmlElement = doc
        .query_selector("[id^=\"nv-flyout-root-\"]")
        .expect("query after restore")
        .expect("restoring from Hibernated must re-realize the DOM popover")
        .dyn_into()
        .expect("HtmlElement");
    assert!(
        restored.matches(":popover-open").expect("restored :popover-open"),
        "restored flyout must re-enter :popover-open"
    );

    // Triggering browser `hidePopover()` queues the native `toggle` event (`newState === "closed"`),
    // which routes `SurfaceLifecycleKind::DismissedOutside` back to `WebAppScene`.
    let hide_fn = js_sys::Reflect::get(&restored, &JsValue::from_str("hidePopover"))
        .expect("hidePopover property")
        .dyn_into::<js_sys::Function>()
        .expect("hidePopover must be a function");
    hide_fn.call0(&restored).expect("call hidePopover()");
    yield_browser_task().await;
    assert!(
        events
            .borrow()
            .iter()
            .any(|(id, kind)| id.raw() == sid && *kind == SurfaceLifecycleKind::DismissedOutside),
        "browser light-dismiss must emit SurfaceLifecycleKind::DismissedOutside, got: {:?}",
        events.borrow()
    );

    drop(sink_guard);
    drop(scene);
    assert!(
        doc.query_selector("[id^=\"nv-flyout-root-\"]")
            .expect("query after drop")
            .is_none(),
        "dropping WebAppScene must leave zero DOM popover elements behind"
    );
}
