//! Live headless-Chrome browser tests verifying:
//! 1. `IslandRegion` with `Load` hydrates automatically and dispatches `nv:island-hydrated`.
//! 2. `IslandRegion` with `Interaction` stays unhydrated until `pointerdown` is dispatched, then
//!    stamps `data-nv-hydrated="true"` and dispatches `nv:island-hydrated`.
//! 3. External `Island` loads its ES module (`data:text/javascript;charset=utf-8,...`), mounts into
//!    `[data-nv-root]`, transitions `data-nv-island-state` through `mounted` -> `paused` ->
//!    reset-while-paused (keeping `state=paused` consistent with `data-nv-island-state`) ->
//!    `resumed` -> `reset` -> `RoomPreset` config-change drop/remount -> `unmount` (DOM removal +
//!    `document.__nvHost.islands` cleanup) -> `Show::new` remount with memoized `default()` init.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_island::attr;
use nativeview_island_showcase::web::start_island_showcase;
use nativeview_island_showcase::{
    EXTERNAL_ISLAND_HOST_TEST_ID, EXTERNAL_ISLAND_INSTANCE, INTERACTION_REGION_ID,
    INTERACTION_REGION_TEST_ID, LOAD_REGION_ID, LOAD_REGION_TEST_ID,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

async fn sleep_ms(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let window = web_sys::window().expect("window");
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = JsFuture::from(promise).await;
}

fn click_by_testid(doc: &web_sys::Document, test_id: &str) {
    let btn = doc
        .query_selector(&format!("[data-testid='{test_id}']"))
        .expect("query selector")
        .expect("button element present")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("button is HtmlElement");
    btn.click();
}

fn read_island_log() -> Vec<String> {
    let func = js_sys::Function::new_no_args(
        "return Array.isArray(document.__nvShowcaseIslandLog) ? document.__nvShowcaseIslandLog.join('|') : '';",
    );
    let raw = func
        .call0(&wasm_bindgen::JsValue::NULL)
        .expect("read log")
        .as_string()
        .unwrap_or_default();
    if raw.is_empty() {
        Vec::new()
    } else {
        raw.split('|').map(str::to_owned).collect()
    }
}

fn read_island_init_count() -> u32 {
    let func = js_sys::Function::new_no_args("return document.__nvShowcaseIslandInits || 0;");
    func.call0(&wasm_bindgen::JsValue::NULL)
        .expect("read init count")
        .as_f64()
        .unwrap_or(0.0) as u32
}

fn has_host_island_entry(instance: &str) -> bool {
    let func = js_sys::Function::new_with_args(
        "id",
        "return Boolean(document.__nvHost && document.__nvHost.islands && document.__nvHost.islands[id]);",
    );
    func.call1(&wasm_bindgen::JsValue::NULL, &wasm_bindgen::JsValue::from_str(instance))
        .expect("check host islands")
        .as_bool()
        .unwrap_or(false)
}

async fn wait_for_island_state(
    doc: &web_sys::Document,
    instance: &str,
    expected: &str,
) -> web_sys::Element {
    for _ in 0..80 {
        if let Some(root) = doc.get_element_by_id(instance) {
            let state = root.get_attribute(attr::STATE);
            if state.as_deref() == Some(expected) {
                return root;
            }
            assert_ne!(
                state.as_deref(),
                Some("failed"),
                "island {instance} entered failed state while waiting for {expected:?}; log={:?}",
                read_island_log()
            );
        }
        sleep_ms(15).await;
    }
    let root = doc.get_element_by_id(instance);
    assert!(
        root.is_some(),
        "timed out waiting for island mount root {instance:?} (log={:?})",
        read_island_log()
    );
    let root = root.expect("checked mount root present");
    assert_eq!(
        root.get_attribute(attr::STATE).as_deref(),
        Some(expected),
        "timed out waiting for island {instance} state={expected:?} (log={:?})",
        read_island_log()
    );
    root
}

#[wasm_bindgen_test]
async fn live_island_load_suspend_resume_reset_room_unmount_remount_and_regions() {
    let reset_globals = js_sys::Function::new_no_args(
        "document.__nvShowcaseIslandLog = []; document.__nvShowcaseIslandInits = 0; if (document.__nvHost) { delete document.__nvHost.modules; }",
    );
    let _ = reset_globals.call0(&wasm_bindgen::JsValue::NULL);

    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");
    let mount = doc.create_element("div").expect("create mount div");
    mount.set_id("island-browser-test");
    body.append_child(&mount).expect("append mount div");

    let hydrated_events: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let events_sink = hydrated_events.clone();
    let listener = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
        if let Ok(custom) = ev.dyn_into::<web_sys::CustomEvent>() {
            let detail = custom.detail();
            let id = js_sys::Reflect::get(&detail, &"islandId".into())
                .ok()
                .and_then(|v| v.as_string())
                .unwrap_or_default();
            let trigger = js_sys::Reflect::get(&detail, &"trigger".into())
                .ok()
                .and_then(|v| v.as_string())
                .unwrap_or_default();
            events_sink.borrow_mut().push(format!("{id}:{trigger}"));
        }
    });
    mount
        .add_event_listener_with_callback(attr::HYDRATED_EVENT, listener.as_ref().unchecked_ref())
        .expect("attach hydrated listener");

    let handle = start_island_showcase("island-browser-test").expect("mount island showcase");
    handle.flush();

    let root_el = wait_for_island_state(&doc, EXTERNAL_ISLAND_INSTANCE, "mounted").await;
    assert_eq!(read_island_init_count(), 1);

    // 1. Load region hydrated automatically; Interaction region still waiting.
    let load_region = doc
        .query_selector(&format!("[data-testid='{LOAD_REGION_TEST_ID}']"))
        .expect("query load region")
        .expect("load region mounted");
    assert_eq!(load_region.get_attribute(attr::ISLAND).as_deref(), Some(LOAD_REGION_ID));
    assert_eq!(load_region.get_attribute(attr::HYDRATED).as_deref(), Some("true"));

    let interaction_region = doc
        .query_selector(&format!("[data-testid='{INTERACTION_REGION_TEST_ID}']"))
        .expect("query interaction region")
        .expect("interaction region mounted");
    assert_eq!(
        interaction_region.get_attribute(attr::ISLAND).as_deref(),
        Some(INTERACTION_REGION_ID)
    );
    assert!(
        interaction_region.get_attribute(attr::HYDRATED).is_none(),
        "interaction region must not hydrate before user interaction"
    );

    let pointer_down = web_sys::Event::new("pointerdown").expect("create pointerdown event");
    interaction_region
        .dispatch_event(&pointer_down)
        .expect("dispatch pointerdown");
    assert_eq!(
        interaction_region.get_attribute(attr::HYDRATED).as_deref(),
        Some("true")
    );
    {
        let evs = hydrated_events.borrow();
        assert!(evs.iter().any(|e| e == &format!("{LOAD_REGION_ID}:load")), "{evs:?}");
        assert!(
            evs.iter().any(|e| e == &format!("{INTERACTION_REGION_ID}:interaction")),
            "{evs:?}"
        );
        assert!(
            evs.iter().any(|e| e == &format!("{EXTERNAL_ISLAND_INSTANCE}:load")),
            "{evs:?}"
        );
    }

    // 2. External island mounted from ES module inside `[data-nv-root]`.
    let host_el = doc
        .query_selector(&format!("[data-testid='{EXTERNAL_ISLAND_HOST_TEST_ID}']"))
        .expect("query external host")
        .expect("external host mounted");
    assert_eq!(host_el.get_attribute(attr::HYDRATED).as_deref(), Some("true"));
    assert_eq!(root_el.get_attribute("data-nv-live").as_deref(), Some("true"));
    assert!(has_host_island_entry(EXTERNAL_ISLAND_INSTANCE));

    // 3. Suspend -> paused, reset while paused keeps `state=paused` consistent, resume -> resumed,
    //    then reset while active -> mounted.
    click_by_testid(&doc, "btn-toggle-suspend");
    handle.flush();
    assert_eq!(root_el.get_attribute(attr::STATE).as_deref(), Some("paused"));
    assert!(root_el.text_content().unwrap_or_default().contains("state=paused"));

    click_by_testid(&doc, "btn-bump-generation");
    handle.flush();
    assert_eq!(root_el.get_attribute(attr::STATE).as_deref(), Some("paused"));
    let paused_reset_text = root_el.text_content().unwrap_or_default();
    assert!(
        paused_reset_text.contains("state=paused") && paused_reset_text.contains("resets=1"),
        "reset while suspended must keep state=paused consistent with attr: {paused_reset_text:?}"
    );

    click_by_testid(&doc, "btn-toggle-suspend");
    handle.flush();
    assert_eq!(root_el.get_attribute(attr::STATE).as_deref(), Some("resumed"));

    click_by_testid(&doc, "btn-bump-generation");
    handle.flush();
    assert_eq!(root_el.get_attribute(attr::STATE).as_deref(), Some("mounted"));
    assert!(root_el.text_content().unwrap_or_default().contains("resets=2"));

    // 4. Cycling RoomPreset changes `config`, dropping and remounting with memoized `default()`.
    click_by_testid(&doc, "btn-cycle-room");
    handle.flush();
    let remounted_room = wait_for_island_state(&doc, EXTERNAL_ISLAND_INSTANCE, "mounted").await;
    assert!(
        remounted_room
            .text_content()
            .unwrap_or_default()
            .contains("room=design"),
        "cycling room must remount island with room=design: {:?}",
        remounted_room.text_content()
    );
    let badge_room = doc
        .query_selector("[data-testid='badge-room']")
        .expect("query badge-room")
        .expect("badge-room present");
    assert!(badge_room.text_content().unwrap_or_default().contains("room: design"));
    let telemetry = doc
        .query_selector("[data-testid='island-telemetry']")
        .expect("query telemetry")
        .expect("telemetry present");
    assert!(
        telemetry
            .text_content()
            .unwrap_or_default()
            .contains("wss://sync.example.test/ws?room=design")
    );
    assert_eq!(read_island_init_count(), 1, "module default() must be memoized across config remounts");

    // 5. Unmount removes both host node and mount root from DOM and clears host entry.
    click_by_testid(&doc, "btn-toggle-mount");
    handle.flush();
    assert!(!has_host_island_entry(EXTERNAL_ISLAND_INSTANCE));
    assert!(
        doc.get_element_by_id(EXTERNAL_ISLAND_INSTANCE).is_none(),
        "unmounting must remove mount root from DOM"
    );
    assert!(
        doc.query_selector(&format!("[data-testid='{EXTERNAL_ISLAND_HOST_TEST_ID}']"))
            .expect("query host after unmount")
            .is_none(),
        "unmounting must remove external island host node from DOM"
    );

    // 6. Remount via Show::new cleanly restores host node, mount root, and memoized module init.
    click_by_testid(&doc, "btn-toggle-mount");
    handle.flush();
    let remounted = wait_for_island_state(&doc, EXTERNAL_ISLAND_INSTANCE, "mounted").await;
    assert!(has_host_island_entry(EXTERNAL_ISLAND_INSTANCE));
    assert!(remounted.text_content().unwrap_or_default().contains("room=design"));
    assert_eq!(read_island_init_count(), 1, "module default() must stay memoized across Show::new remounts");

    let log = read_island_log();
    assert!(log.iter().any(|l| l.contains("room=lobby")), "{log:?}");
    assert!(log.iter().any(|l| l.contains("room=design")), "{log:?}");
    assert!(log.iter().any(|l| l == "suspend:showcase-counter"), "{log:?}");
    assert!(log.iter().any(|l| l == "resume:showcase-counter"), "{log:?}");
    assert!(log.iter().any(|l| l == "reset:showcase-counter(1)"), "{log:?}");
    assert!(log.iter().any(|l| l == "reset:showcase-counter(2)"), "{log:?}");
    assert_eq!(
        log.iter().filter(|l| *l == "unmount:showcase-counter").count(),
        2,
        "expected unmount on both config change and Show::new hide: {log:?}"
    );
    assert_eq!(
        log.iter().filter(|l| l.starts_with("mount:showcase-counter(")).count(),
        3,
        "expected mount on initial load, config change, and Show::new remount: {log:?}"
    );

    let _ = mount.remove_event_listener_with_callback(
        attr::HYDRATED_EVENT,
        listener.as_ref().unchecked_ref(),
    );
    drop(handle);
    let _ = body.remove_child(&mount);
}
