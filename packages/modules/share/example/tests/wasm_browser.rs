//! Browser `wasm32` `wasm-bindgen-test` verifying `mount_share_showcase` (`web_mount.rs`)
//! end-to-end against `navigator.share` / `navigator.canShare`.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_share_showcase::web_mount::mount_share_showcase;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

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
    query_el(document, test_id).text_content().unwrap_or_default()
}

fn click_control(document: &web_sys::Document, test_id: &str) {
    query_el(document, test_id).click();
}

#[wasm_bindgen_test]
async fn mount_share_showcase_drives_web_share_and_unmounts_cleanly() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let body = document.body().expect("body");
    let mount = document.create_element("div").expect("div");
    let container_id = "nv-share-wasm-test-root";
    mount.set_id(container_id);
    body.append_child(&mount).expect("append");

    let install = js_sys::Function::new_no_args(
        r#"
        globalThis.__nvShareCalls = [];
        Object.defineProperty(navigator, 'canShare', {
          configurable: true,
          value: () => true,
        });
        Object.defineProperty(navigator, 'share', {
          configurable: true,
          value: async (data) => {
            globalThis.__nvShareCalls.push(data);
          },
        });
        "#,
    );
    let _ = install.call0(&JsValue::UNDEFINED);

    let handle = mount_share_showcase(container_id).expect("mount share showcase");
    handle.flush();
    assert_eq!(text_of(&document, "badge-can-share"), "Can Share: Yes");

    click_control(&document, "action-share");
    wasm_bindgen_futures::JsFuture::from(js_sys::Promise::resolve(&JsValue::UNDEFINED))
        .await
        .expect("microtask flush");
    handle.flush();
    assert_eq!(text_of(&document, "badge-outcome"), "Completed");

    drop(handle);
    assert_eq!(mount.child_element_count(), 0);
    mount.remove();
}
