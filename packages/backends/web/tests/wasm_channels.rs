//! Real headless-Chrome `wasm32` copy-count and dispatch checks for
//! `nativeview_backend_web::document_host` typed byte channels (#17).
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web --target wasm32-unknown-unknown --test wasm_channels`

#![cfg(target_arch = "wasm32")]

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Function, Reflect, Uint8Array};
use nativeview_backend_web::document_host::{
    publish_channel, subscribe_channel, subscribe_channel_bytes, ChannelHandler,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(inline_js = "
export function install_slice_spy() {
  const state = { count: 0, orig: Uint8Array.prototype.slice };
  Uint8Array.prototype.slice = function(...args) {
    state.count += 1;
    return state.orig.apply(this, args);
  };
  return state;
}
export function read_and_restore_slice_spy(state) {
  Uint8Array.prototype.slice = state.orig;
  return state.count;
}
export function simulate_external_publish(doc, id, bytes) {
  const h = doc.__nvHost;
  const c = h.channels.get(id);
  c.last = bytes;
  for (const f of [...c.subs]) {
    f(bytes);
  }
}
export function channel_sub_count(doc, id) {
  const c = doc.__nvHost?.channels?.get(id);
  return c ? c.subs.size : 0;
}
")]
extern "C" {
    fn install_slice_spy() -> JsValue;
    fn read_and_restore_slice_spy(state: &JsValue) -> u32;
    fn simulate_external_publish(doc: &web_sys::Document, id: u32, bytes: &Uint8Array);
    fn channel_sub_count(doc: &web_sys::Document, id: u32) -> u32;
}

#[wasm_bindgen_test]
fn publish_and_subscribe_perform_zero_js_slice_copies_and_bypass_js_for_local_subs() {
    let doc = web_sys::window()
        .expect("browser window")
        .document()
        .expect("browser document");
    const CH: u32 = 0x7a01;

    let local_got: Rc<RefCell<Vec<Vec<u8>>>> = Rc::new(RefCell::new(Vec::new()));
    let local_got_cb = Rc::clone(&local_got);
    let sub_local = subscribe_channel_bytes(&doc, CH, move |bytes: &[u8]| {
        local_got_cb.borrow_mut().push(bytes.to_vec());
    });

    let js_got: Rc<RefCell<Vec<u32>>> = Rc::new(RefCell::new(Vec::new()));
    let js_got_cb = Rc::clone(&js_got);
    let sub_js = subscribe_channel(
        &doc,
        CH,
        Closure::<ChannelHandler>::new(move |arr: Uint8Array| {
            js_got_cb.borrow_mut().push(arr.byte_length());
        }),
    );

    let spy = install_slice_spy();

    // 1. Same-module Rust publish: local sub gets direct &[u8] (once, NOT duplicated via JS),
    //    and JS subscriber receives shared read-only Uint8Array with 0 .slice() calls.
    publish_channel(&doc, CH, b"hello-channel");
    assert_eq!(local_got.borrow().as_slice(), &[b"hello-channel".to_vec()]);
    assert_eq!(js_got.borrow().as_slice(), &[13]);

    // 2. Late subscriber replays retained value with 0 .slice() calls.
    let late_got: Rc<RefCell<Vec<Vec<u8>>>> = Rc::new(RefCell::new(Vec::new()));
    let late_got_cb = Rc::clone(&late_got);
    let sub_late = subscribe_channel_bytes(&doc, CH, move |bytes: &[u8]| {
        late_got_cb.borrow_mut().push(bytes.to_vec());
    });
    assert_eq!(late_got.borrow().as_slice(), &[b"hello-channel".to_vec()]);

    // 3. Cross-module external publish reaches local Rust slice subscribers (both <=256B stack
    //    path and >256B heap path) with 0 .slice() calls.
    let small = Uint8Array::from(&[1u8, 2, 3, 4][..]);
    simulate_external_publish(&doc, CH, &small);
    let big_bytes = vec![0x5Au8; 512];
    let big = Uint8Array::from(big_bytes.as_slice());
    simulate_external_publish(&doc, CH, &big);

    let slices = read_and_restore_slice_spy(&spy);
    assert_eq!(slices, 0, "document_host channels must perform 0 Uint8Array.slice copies");

    assert_eq!(local_got.borrow().len(), 3);
    assert_eq!(local_got.borrow()[1], vec![1, 2, 3, 4]);
    assert_eq!(local_got.borrow()[2], big_bytes);

    // 4. Dropping subscriptions removes both local Rust and JS listeners cleanly.
    drop(sub_late);
    drop(sub_js);
    drop(sub_local);
    assert_eq!(channel_sub_count(&doc, CH), 0);

    // Ensure channel exists and no stray references remain.
    let host = Reflect::get(&doc, &JsValue::from_str("__nvHost")).expect("__nvHost");
    let channels = Reflect::get(&host, &JsValue::from_str("channels")).expect("channels");
    let get_fn: Function = Reflect::get(&channels, &JsValue::from_str("get"))
        .expect("Map.get")
        .into();
    assert!(!get_fn
        .call1(&channels, &JsValue::from(CH))
        .expect("Map.get call")
        .is_undefined());
}
