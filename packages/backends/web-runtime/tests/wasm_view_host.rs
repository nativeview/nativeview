#![cfg(target_arch = "wasm32")]

use nativeview_abi::SurfaceToken;
use nativeview_backend_web_runtime::{WebDirectState, mount_reactive_app_with};
use nativeview_view::{SPLIT_HOST_FN, SPLIT_HOST_OBJECT, Text, load_wasm_chunk};
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(inline_js = r#"
export function installLoader(hostKey, loaderKey) {
  const previous = document[hostKey];
  const host = { calls: 0 };
  host[loaderKey] = function (id) {
    if (this !== host) throw new Error("loader receiver was lost");
    if (id === "throws") throw new Error("synchronous failure");
    if (++this.calls === 1) return Promise.reject("retry me");
    return Promise.resolve();
  };
  document[hostKey] = host;
  return { host, restore: () => { document[hostKey] = previous; } };
}
"#)]
extern "C" {
    type LoaderFixture;

    #[wasm_bindgen(js_name = installLoader)]
    fn install_loader(host_key: &str, loader_key: &str) -> LoaderFixture;
    #[wasm_bindgen(method, getter)]
    fn host(this: &LoaderFixture) -> LoaderHost;
    #[wasm_bindgen(method)]
    fn restore(this: &LoaderFixture);

    type LoaderHost;

    #[wasm_bindgen(method, getter)]
    fn calls(this: &LoaderHost) -> u32;
}

#[wasm_bindgen_test]
async fn browser_direct_host_installs_split_loader_with_retry_and_unsplit_fallback() {
    nativeview_tables::tables::register_core_tables();
    let document = web_sys::window().unwrap().document().unwrap();
    let root = document.create_element("div").unwrap();
    root.set_id("split-test");
    document.body().unwrap().append_child(&root).unwrap();

    let _host = WebDirectState::new(SurfaceToken::NULL, Vec::new());
    assert_eq!(load_wasm_chunk("unsplit_direct_host").await, Ok(()));

    let fixture = install_loader(SPLIT_HOST_OBJECT, SPLIT_HOST_FN);
    let first = load_wasm_chunk("reports");
    let second = load_wasm_chunk("reports");
    assert_eq!(first.await, Err("retry me".into()));
    assert_eq!(second.await, Err("retry me".into()));
    assert_eq!(fixture.host().calls(), 1);
    assert_eq!(
        load_wasm_chunk("throws").await,
        Err("synchronous failure".into())
    );
    assert_eq!(load_wasm_chunk("reports").await, Ok(()));
    assert_eq!(load_wasm_chunk("reports").await, Ok(()));
    assert_eq!(fixture.host().calls(), 2);

    fixture.restore();
    let controller = mount_reactive_app_with(|| Text("Split loader test"), "split-test", |_| {})
        .expect("mount browser session");
    assert_eq!(load_wasm_chunk("unsplit_session").await, Ok(()));
    controller.unmount();
    root.remove();
}
