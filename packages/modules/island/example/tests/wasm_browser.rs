//! Live headless-Chrome browser tests verifying:
//! 1. `IslandRegion` with `Load` hydrates automatically and dispatches `nv:island-hydrated`.
//! 2. `IslandRegion` with `Interaction` stays unhydrated until `pointerdown` is dispatched, then
//!    stamps `data-nv-hydrated="true"` and dispatches `nv:island-hydrated`.
//! 3. External `Island` loads its ES module (`data:text/javascript,...`), mounts into
//!    `[data-nv-root]`, transitions `data-nv-island-state` through `mounted` -> `paused` ->
//!    `resumed` -> `reset` (generation bump) -> `unmount` (DOM removal), and cleans up
//!    `document.__nvHost.islands`.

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

#[wasm_bindgen_test]
async fn live_island_load_suspend_resume_reset_unmount_and_region_triggers() {
    let clear_log = js_sys::Function::new_no_args("document.__nvShowcaseIslandLog = [];");
    let _ = clear_log.call0(&wasm_bindgen::JsValue::NULL);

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

    // Poll briefly until the async `import(data:text/javascript,...)` mounts the external island.
    for _ in 0..40 {
        if let Some(root) = doc.get_element_by_id(EXTERNAL_ISLAND_INSTANCE)
            && root.get_attribute(attr::STATE).as_deref() == Some("mounted")
        {
            break;
        }
        sleep_ms(15).await;
    }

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

    // Dispatch pointerdown on interaction region -> hydrates immediately and emits nv:island-hydrated.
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
        assert!(
            evs.iter().any(|e| e == &format!("{LOAD_REGION_ID}:load")),
            "expected load region event in {evs:?}"
        );
        assert!(
            evs.iter().any(|e| e == &format!("{INTERACTION_REGION_ID}:interaction")),
            "expected interaction region event in {evs:?}"
        );
        assert!(
            evs.iter().any(|e| e == &format!("{EXTERNAL_ISLAND_INSTANCE}:load")),
            "expected external island event in {evs:?}"
        );
    }

    // 2. External island mounted from ES module inside `[data-nv-root]`.
    let host_el = doc
        .query_selector(&format!("[data-testid='{EXTERNAL_ISLAND_HOST_TEST_ID}']"))
        .expect("query external host")
        .expect("external host mounted");
    assert_eq!(host_el.get_attribute(attr::HYDRATED).as_deref(), Some("true"));
    let root_el = doc
        .get_element_by_id(EXTERNAL_ISLAND_INSTANCE)
        .expect("mount root present");
    assert_eq!(root_el.get_attribute(attr::STATE).as_deref(), Some("mounted"));
    assert_eq!(root_el.get_attribute("data-nv-live").as_deref(), Some("true"));
    assert!(has_host_island_entry(EXTERNAL_ISLAND_INSTANCE));

    // 3. Suspend -> paused, Resume -> resumed, Generation bump -> reset in place.
    click_by_testid(&doc, "btn-toggle-suspend");
    handle.flush();
    assert_eq!(root_el.get_attribute(attr::STATE).as_deref(), Some("paused"));

    click_by_testid(&doc, "btn-toggle-suspend");
    handle.flush();
    assert_eq!(root_el.get_attribute(attr::STATE).as_deref(), Some("resumed"));

    click_by_testid(&doc, "btn-bump-generation");
    handle.flush();
    assert_eq!(root_el.get_attribute(attr::STATE).as_deref(), Some("mounted"));
    assert!(
        root_el.text_content().unwrap_or_default().contains("resets=1"),
        "generation bump must invoke ctrl.reset(): {:?}",
        root_el.text_content()
    );

    // 4. Unmount removes the island node, invokes ctrl.unmount(), and deletes host entry.
    click_by_testid(&doc, "btn-toggle-mount");
    handle.flush();
    assert!(
        !has_host_island_entry(EXTERNAL_ISLAND_INSTANCE),
        "unmounting island must clear document.__nvHost.islands entry"
    );

    let log = read_island_log();
    assert!(log.iter().any(|l| l.starts_with("mount:showcase-counter(")), "{log:?}");
    assert!(log.iter().any(|l| l == "suspend:showcase-counter"), "{log:?}");
    assert!(log.iter().any(|l| l == "resume:showcase-counter"), "{log:?}");
    assert!(log.iter().any(|l| l == "reset:showcase-counter(1)"), "{log:?}");
    assert!(log.iter().any(|l| l == "unmount:showcase-counter"), "{log:?}");

    let _ = mount.remove_event_listener_with_callback(
        attr::HYDRATED_EVENT,
        listener.as_ref().unchecked_ref(),
    );
    drop(handle);
    let _ = body.remove_child(&mount);
}
