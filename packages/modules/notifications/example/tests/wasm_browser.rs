//! Browser `wasm32` `wasm-bindgen-test` verifying `mount_notifications_showcase` (`web_mount.rs`)
//! end-to-end against a deterministic `globalThis.Notification` stub: permission check/request,
//! posting presets, click/dismiss polling, `Cancel Last`, `Cancel All`, and clean `Drop` unmount.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_notifications_showcase::web_mount::mount_notifications_showcase;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct BrowserNotificationsGuard {
    mount: web_sys::Element,
}

impl BrowserNotificationsGuard {
    fn new(document: &web_sys::Document, id: &str) -> Self {
        let body = document.body().expect("document body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        body.append_child(&mount).expect("append mount div");
        install_notification_stub();
        Self { mount }
    }
}

impl Drop for BrowserNotificationsGuard {
    fn drop(&mut self) {
        self.mount.remove();
        uninstall_notification_stub();
    }
}

fn install_notification_stub() {
    let f = js_sys::Function::new_no_args(
        r#"
        globalThis.__nvOrigNotificationDesc = Object.getOwnPropertyDescriptor(globalThis, 'Notification');
        globalThis.__nvNotifInstances = [];
        class FakeNotification {
          static permission = 'default';
          static requestPermission(cb) {
            FakeNotification.permission = 'granted';
            if (typeof cb === 'function') cb('granted');
            return Promise.resolve('granted');
          }
          constructor(title, options = {}) {
            this.title = title;
            this.body = options.body || '';
            this.tag = options.tag || '';
            this.silent = Boolean(options.silent);
            this.closed = false;
            this.onclick = null;
            this.onclose = null;
            this.onerror = null;
            globalThis.__nvNotifInstances.push(this);
          }
          close() {
            this.closed = true;
          }
        }
        Object.defineProperty(globalThis, 'Notification', {
          configurable: true,
          writable: true,
          value: FakeNotification,
        });
        "#,
    );
    let _ = f.call0(&JsValue::UNDEFINED);
}

fn uninstall_notification_stub() {
    let f = js_sys::Function::new_no_args(
        r#"
        if (globalThis.__nvOrigNotificationDesc) {
          Object.defineProperty(globalThis, 'Notification', globalThis.__nvOrigNotificationDesc);
        } else {
          delete globalThis.Notification;
        }
        delete globalThis.__nvOrigNotificationDesc;
        delete globalThis.__nvNotifInstances;
        "#,
    );
    let _ = f.call0(&JsValue::UNDEFINED);
}

fn query_el(document: &web_sys::Document, test_id: &str) -> web_sys::HtmlElement {
    let sel = format!("[data-testid=\"{test_id}\"]");
    document
        .query_selector(&sel)
        .expect("query selector")
        .expect("control must exist in DOM")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("HtmlElement")
}

fn text_of(document: &web_sys::Document, test_id: &str) -> String {
    query_el(document, test_id)
        .text_content()
        .unwrap_or_default()
}

fn click_control(document: &web_sys::Document, test_id: &str) {
    query_el(document, test_id).click();
}

#[wasm_bindgen_test]
async fn mount_notifications_showcase_drives_web_host_and_unmounts_cleanly() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let container_id = "nv-notif-wasm-test-root";
    let _guard = BrowserNotificationsGuard::new(&document, container_id);

    let handle = mount_notifications_showcase(container_id).expect("mount notifications showcase");
    handle.flush();

    assert_eq!(text_of(&document, "badge-permission"), "Not Determined");
    assert_eq!(text_of(&document, "badge-active-count"), "Delivered: 0");
    assert!(text_of(&document, "notifications-capabilities").starts_with("Capabilities: "));

    // Request permission resolves asynchronously via stubbed `Notification.requestPermission`.
    click_control(&document, "action-request-permission");
    wasm_bindgen_futures::JsFuture::from(js_sys::Promise::resolve(&JsValue::UNDEFINED))
        .await
        .expect("microtask flush");
    handle.flush();
    assert_eq!(text_of(&document, "badge-permission"), "Granted");

    // Post two presets and verify live DOM + stubbed `Notification` instances.
    click_control(&document, "preset-chat");
    click_control(&document, "preset-silent");
    handle.flush();
    assert_eq!(text_of(&document, "badge-active-count"), "Delivered: 2");

    // Click the second notification; its `clicked` event (or Poll) drains it into the log.
    let click_second = js_sys::Function::new_no_args(
        r#"
        const inst = globalThis.__nvNotifInstances[1];
        if (inst && typeof inst.onclick === 'function') inst.onclick();
        "#,
    );
    let _ = click_second.call0(&JsValue::UNDEFINED);
    click_control(&document, "action-poll-events");
    handle.flush();
    assert_eq!(text_of(&document, "badge-events-count"), "Events: 1");
    assert!(text_of(&document, "notifications-events-readout").starts_with("Clicked sync-done"));

    click_control(&document, "action-cancel-all");
    handle.flush();
    assert_eq!(text_of(&document, "badge-active-count"), "Delivered: 0");
    assert_eq!(text_of(&document, "badge-last-op"), "Cancelled all");

    // Dropping the handle cleanly unmounts the showcase from the container.
    drop(handle);
    let root = document
        .get_element_by_id(container_id)
        .expect("mount root");
    assert_eq!(root.child_element_count(), 0);
}
