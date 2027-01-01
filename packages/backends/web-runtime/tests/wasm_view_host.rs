#![cfg(target_arch = "wasm32")]

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId, SurfaceToken};
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::{WebDirectState, mount_reactive_app_with};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    AriaProps, For, Node, ReactiveSurface, RetainPolicy, SPLIT_HOST_FN, SPLIT_HOST_OBJECT, Text,
    is_wasm_chunk_loaded, load_wasm_chunk, reset_wasm_chunk_cache,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(inline_js = r#"
export function installLoader(hostKey, loaderKey) {
  const previous = document[hostKey];
  // Without `isChunkLoaded` a host counts as not split.
  const host = { calls: 0, isChunkLoaded: () => false };
  host[loaderKey] = function (id) {
    if (this !== host) throw new Error("loader receiver was lost");
    if (id === "throws") throw new Error("synchronous failure");
    if (++this.calls === 1) return Promise.reject("retry me");
    return Promise.resolve();
  };
  document[hostKey] = host;
  return { host, restore: () => { document[hostKey] = previous; } };
}

export function withJsSplitTableState(hostKey, chunkId, tableState) {
  const prevHost = document[hostKey];
  const prevEngine = globalThis.__nvWebEngine;
  const prevRt = globalThis.__rt;
  document[hostKey] = { isChunkLoaded: (id) => id === chunkId };
  globalThis.__nvWebEngine = "js";
  if (tableState === "missing_rt") {
    globalThis.__rt = undefined;
  } else if (tableState === "missing_table") {
    globalThis.__rt = {};
  } else {
    globalThis.__rt = { __nv_split_table: { [chunkId]: () => {} } };
  }
  return () => {
    document[hostKey] = prevHost;
    globalThis.__nvWebEngine = prevEngine;
    globalThis.__rt = prevRt;
  };
}
"#)]
extern "C" {
    type LoaderFixture;

    #[wasm_bindgen(js_name = installLoader)]
    fn install_loader(host_key: &str, loader_key: &str) -> LoaderFixture;
    #[wasm_bindgen(js_name = withJsSplitTableState)]
    fn with_js_split_table_state(
        host_key: &str,
        chunk_id: &str,
        table_state: &str,
    ) -> js_sys::Function;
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

    // JS split mode must fail closed when `__rt` or `__nv_split_table` is absent.
    for (state, expected) in [("missing_rt", false), ("missing_table", false), ("ready", true)] {
        reset_wasm_chunk_cache();
        let restore = with_js_split_table_state(SPLIT_HOST_OBJECT, "pg_bento", state);
        assert_eq!(is_wasm_chunk_loaded("pg_bento"), expected, "state={state}");
        let _ = restore.call0(&JsValue::NULL);
    }

    controller.unmount();
    root.remove();
}

#[wasm_bindgen_test]
fn browser_for_retain_detaches_hidden_dom_and_reuses_exact_elements_on_reshow() {
    nativeview_tables::tables::register_core_tables();
    let document = web_sys::window().unwrap().document().unwrap();
    let root = document.create_element("div").unwrap();
    root.set_id("retain-dom-test");
    document.body().unwrap().append_child(&root).unwrap();

    let list_sig = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let row_states: Rc<RefCell<Vec<(u32, Signal<i32>)>>> = Rc::new(RefCell::new(Vec::new()));
    let ls = Rc::clone(&list_sig);
    let rs = Rc::clone(&row_states);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new(vec![0u32, 1, 2, 3]);
        *ls.borrow_mut() = Some(items);
        let rs = Rc::clone(&rs);
        Node::new()
            .test_id("retain-list")
            .style(TypedStyle::col().width_px(240.0))
            .child(
                For::from_signal(items, |id| *id, move |id| {
                    let key = id.peek();
                    let local = Signal::new(0i32);
                    rs.borrow_mut().push((key, local));
                    Node::new()
                        .test_id(format!("row-{key}"))
                        .aria(AriaProps::new().role(AriaRole::Button))
                        .style(
                            TypedStyle::new()
                                .height_px(30.0)
                                .width_pct(100.0)
                                .bg(ColorRgba::rgb(0x1e, 0x29, 0x3b)),
                        )
                        .child(Text(move || format!("Row {} state={}", id.get(), local.get())))
                })
                .retain(RetainPolicy::new(16)),
            )
    });

    let mut backend = WebBackend::mount_into(root.clone());
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    // Verify all 4 rows rendered and measure container height.
    let list_el = root
        .query_selector("[data-testid='retain-list']")
        .unwrap()
        .expect("list mounted");
    assert_eq!(list_el.child_element_count(), 4);
    let height_4 = list_el.get_bounding_client_rect().height();
    assert!(
        (height_4 - 120.0).abs() < 1.0,
        "expected 4 * 30px = 120px height, got {height_4}"
    );

    // Mutate row 1's local reactive state and focus row 1 before hiding it.
    let el1_before = root
        .query_selector("[data-testid='row-1']")
        .unwrap()
        .expect("row-1 mounted");
    surface.run_in_runtime(|| {
        row_states
            .borrow()
            .iter()
            .find(|(k, _)| *k == 1)
            .unwrap()
            .1
            .set(42);
    });
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert!(
        el1_before
            .text_content()
            .unwrap_or_default()
            .contains("state=42")
    );
    if let Some(html_el) = el1_before.dyn_ref::<web_sys::HtmlElement>() {
        let _ = html_el.focus();
    }

    // Filter down to [0, 2]: rows 1 and 3 are detached from the DOM.
    let items = list_sig.borrow().unwrap();
    surface.run_in_runtime(|| items.set(vec![0, 2]));
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");

    assert_eq!(list_el.child_element_count(), 2);
    assert!(
        root.query_selector("[data-testid='row-1']").unwrap().is_none(),
        "hidden row-1 must be detached from the live DOM"
    );
    assert!(!el1_before.is_connected(), "detached row-1 must not be connected");
    let height_2 = list_el.get_bounding_client_rect().height();
    assert!(
        (height_2 - 60.0).abs() < 1.0,
        "expected 2 * 30px = 60px height after filtering, got {height_2}"
    );
    assert!(
        document
            .active_element()
            .is_none_or(|a| !a.is_same_node(Some(&el1_before))),
        "focus must not remain on detached hidden row"
    );

    // Re-show [3, 1, 2, 0]: row-1 reuses the EXACT same DOM Element and keeps state=42.
    surface.run_in_runtime(|| items.set(vec![3, 1, 2, 0]));
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");

    assert_eq!(list_el.child_element_count(), 4);
    let el1_after = root
        .query_selector("[data-testid='row-1']")
        .unwrap()
        .expect("row-1 re-shown");
    assert!(
        el1_after.is_same_node(Some(&el1_before)),
        "re-shown row must reuse the exact same DOM Element without recreation"
    );
    assert!(
        el1_after
            .text_content()
            .unwrap_or_default()
            .contains("state=42"),
        "re-shown row must preserve its local reactive state"
    );
    let height_restored = list_el.get_bounding_client_rect().height();
    assert!(
        (height_restored - 120.0).abs() < 1.0,
        "expected 120px height after re-show, got {height_restored}"
    );

    backend.detach_dom();
    root.remove();
}
