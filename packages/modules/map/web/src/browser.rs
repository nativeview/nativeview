use js_sys::{Object, Reflect};
use nativeview_abi::{BinValueView, BinWriter};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/js/host.js")]
extern "C" {
    fn publish(data: &str) -> u32;
    fn revoke(id: u32);
    fn install(script: &str, reader: &str, decode: JsValue, encode: JsValue);
}

pub(super) fn setup() {
    thread_local! {static READY:std::cell::OnceCell<()>=const{std::cell::OnceCell::new()};}
    READY.with(|ready| {
        ready.get_or_init(|| {
            let decode = Closure::wrap(Box::new(|bytes: Vec<u8>| -> JsValue {
                let Ok(value) = BinValueView::parse(&bytes) else {
                    return JsValue::NULL;
                };
                let Some(fields) = value.as_map() else {
                    return JsValue::NULL;
                };
                let props = Object::new();
                for (k, v) in fields {
                    let value = if let Some(n) = v.as_f64() {
                        JsValue::from_f64(n)
                    } else if let Some(b) = v.as_bool() {
                        JsValue::from_bool(b)
                    } else if let Some(s) = v.as_str() {
                        JsValue::from_str(s)
                    } else {
                        continue;
                    };
                    let _ = Reflect::set(&props, &JsValue::from_str(k), &value);
                }
                props.into()
            }) as Box<dyn Fn(Vec<u8>) -> JsValue>);
            let encode = Closure::wrap(Box::new(|values: Vec<f64>| -> Vec<u8> {
                let mut writer = BinWriter::new();
                writer.array(|array| {
                    for n in values {
                        array.item().f64(n);
                    }
                });
                writer.finish().unwrap_or_default()
            }) as Box<dyn Fn(Vec<f64>) -> Vec<u8>>);
            let script = include!(concat!(env!("OUT_DIR"), "/renderer.rs"));
            let reader = include!(concat!(env!("OUT_DIR"), "/reader.rs"));
            install(
                &script,
                &reader,
                decode.into_js_value(),
                encode.into_js_value(),
            );
        });
    });
}

/// Keep the large source out of the native component's bounded props map. Only a
/// fresh Arc crosses the JS string boundary, once, regardless of camera updates.
#[derive(Default)]
pub(super) struct Data(std::cell::RefCell<Option<(std::sync::Arc<str>, u32)>>);

impl Data {
    pub(super) fn set(&self, data: std::sync::Arc<str>) -> u32 {
        let mut slot = self.0.borrow_mut();
        if let Some((old, id)) = slot.as_ref() {
            if std::sync::Arc::ptr_eq(old, &data) {
                return *id;
            }
            revoke(*id);
        }
        if data.is_empty() {
            *slot = None;
            return 0;
        }
        let id = publish(&data);
        *slot = Some((data, id));
        id
    }
}
impl Drop for Data {
    fn drop(&mut self) {
        if let Some((_, id)) = self.0.get_mut().take() {
            revoke(id);
        }
    }
}
