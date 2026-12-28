//! Compiled source for the code blocks on `docs/content/guides/sentry-interop.mdx`.

use std::sync::Once;

use nativeview_abi::FlexAlign;
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_ui::prelude::*;
use nativeview_view::{View, component, view};

// region: sentry_bindings
#[cfg(target_arch = "wasm32")]
mod js_bridge {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = ["window", "__nvSentry"], js_name = captureWasmPanic)]
        pub(super) fn capture_wasm_panic(message: &str, location: &str);

        #[wasm_bindgen(js_namespace = ["window", "__nvSentry"], js_name = startSpan)]
        pub(super) fn start_span(name: &str, op: &str) -> u32;

        #[wasm_bindgen(js_namespace = ["window", "__nvSentry"], js_name = finishSpan)]
        pub(super) fn finish_span(span_id: u32, status: &str);
    }
}

pub fn capture_wasm_panic(message: &str, location: &str) {
    #[cfg(target_arch = "wasm32")]
    js_bridge::capture_wasm_panic(message, location);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (message, location);
}

pub fn start_browser_span(name: &str, op: &str) -> u32 {
    #[cfg(target_arch = "wasm32")]
    {
        js_bridge::start_span(name, op)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (name, op);
        0
    }
}

pub fn finish_browser_span(span_id: u32, status: &str) {
    #[cfg(target_arch = "wasm32")]
    js_bridge::finish_span(span_id, status);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (span_id, status);
}
// endregion: sentry_bindings

// region: sentry_panic_hook
static PANIC_HOOK_ONCE: Once = Once::new();

pub fn install_sentry_panic_hook() {
    PANIC_HOOK_ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_owned()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "Rust panic".to_owned()
            };
            let location = match info.location() {
                Some(loc) => format!("{}:{}:{}", loc.file(), loc.line(), loc.column()),
                None => "unknown".to_owned(),
            };
            capture_wasm_panic(&message, &location);
            previous(info);
        }));
    });
}
// endregion: sentry_panic_hook

// region: sentry_trace_action
pub fn with_browser_span<T>(name: &str, op: &str, work: impl FnOnce() -> T) -> T {
    let span_id = start_browser_span(name, op);
    let output = work();
    finish_browser_span(span_id, "ok");
    output
}

#[component]
pub fn CheckoutAction() -> impl View {
    let status = Signal::new("Ready".to_owned());

    view! {
        Row(nv_style: TypedStyle::row().align(FlexAlign::Center).gap(12.0)) {
            Button(
                test_id: "submit-order",
                variant: ButtonVariant::Primary,
                on_press: move |()| {
                    with_browser_span("checkout.submit", "ui.action.click", || {
                        status.set("Order submitted".to_owned());
                    });
                },
            ) {
                Text("Place order")
            }
            Text(move || status.get())
        }
    }
}
// endregion: sentry_trace_action
