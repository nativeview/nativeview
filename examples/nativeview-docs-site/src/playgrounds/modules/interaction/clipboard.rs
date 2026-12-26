//! `module-clipboard`: a voucher code that goes from its card into the checkout.

use std::sync::Arc;

use nativeview_clipboard::MemoryClipboard;
use nativeview_docs::{DemoPanel, try_use_docs_state};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify, NvModStatus};
use nativeview_clipboard::{ClipboardAsyncBackend, ClipboardBackend, ClipboardService};
use nativeview_reactive::{LocalSignal, SharedSignal, create_effect, use_shared_signal};
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, ButtonVariant, Input, use_theme};
use nativeview_view::{View, component, view};

const CODE: &str = "SUMMER-20";

fn is_valid(code: &str) -> bool {
    code.trim().eq_ignore_ascii_case(CODE)
}

#[component]
pub fn Checkout(clipboard: ClipboardService) -> impl View {
    let copied = LocalSignal::new(false);
    let code = LocalSignal::new(String::new());
    let refused = LocalSignal::new(false);

    let copy = {
        let clipboard = clipboard.clone();
        move |()| copied.set(clipboard.write_text(CODE).is_ok())
    };
    // The browser asks the reader first, so the answer comes later, and may be no.
    let answer = SharedSignal::new(None::<Result<Option<String>, NvModStatus>>);
    let answered = use_shared_signal(&answer);
    create_effect(move || match answered.get() {
        Some(Ok(text)) => {
            refused.set(false);
            code.set(text.unwrap_or_default().trim().to_owned());
        }
        Some(Err(_)) => refused.set(true),
        None => {}
    });
    let paste = move |()| {
        let answer = answer.clone();
        clipboard.read_text_async(Box::new(move |text| _ = answer.set(Some(text))));
    };

    view! {
        Node(style: TypedStyle::col().width_px(300.0).gap(16.0)) {
            Node(
                style: move || TypedStyle::row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .padding(12.0)
                    .radius(12.0)
                    .border(1.0, use_theme().border.default),
            ) {
                Node(style: TypedStyle::col().gap(2.0)) {
                    Text(
                        "20% off your order",
                        style: move || TypedStyle::new().font_size(13.0).color(use_theme().text.secondary),
                    )
                    Text(
                        CODE,
                        style: move || TypedStyle::new().font_size(17.0).font_weight(600).color(use_theme().text.primary),
                    )
                }
                Button(
                    label: move || if copied.get() { "Copied" } else { "Copy" },
                    test_id: "voucher-copy",
                    variant: ButtonVariant::Secondary,
                    on_press: copy,
                )
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::FlexEnd).gap(8.0)) {
                Input(
                    test_id: "voucher-code",
                    label: "Voucher code",
                    value: move || code.get(),
                    on_change: move |text: String| code.set(text),
                    nv_style: TypedStyle::new().flex_grow(1.0).min_width_px(0.0),
                )
                Button(
                    label: "Paste",
                    test_id: "voucher-paste",
                    variant: ButtonVariant::Secondary,
                    nv_style: TypedStyle::new().flex_shrink(0.0),
                    on_press: paste,
                )
            }
            Node(style: TypedStyle::row().justify_content(FlexJustify::SpaceBetween)) {
                Text(
                    move || {
                        let code = code.get();
                        if is_valid(&code) {
                            "Voucher used"
                        } else if !code.is_empty() {
                            "This code is not valid"
                        } else if refused.get() {
                            "Paste the code into the field"
                        } else {
                            "Total"
                        }
                    },
                    test_id: "voucher-status",
                    style: move || TypedStyle::new().font_size(15.0).color(use_theme().text.secondary),
                )
                Text(
                    move || if is_valid(&code.get()) { "$48.00" } else { "$60.00" },
                    test_id: "voucher-total",
                    style: move || TypedStyle::new()
                        .font_size(15.0)
                        .font_weight(600)
                        .color(use_theme().text.primary),
                )
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("clipboard.rs"), "demo")
}

#[component]
pub fn ModuleClipboardDemo() -> impl View {
    let clipboard = try_use_docs_state()
        .and_then(|docs| docs.with_untracked(|state| state.host_services.clipboard().cloned()))
        .unwrap_or_else(|| ClipboardService::new(Arc::new(MemoryClipboard::new())));
    DemoPanel::new("pg-mod-clipboard-root").demo(Checkout::new(clipboard)).build()
}

#[cfg(test)]
mod tests {
    use super::is_valid;

    #[test]
    fn a_code_is_valid_as_it_was_copied_or_typed() {
        for code in ["SUMMER-20", " SUMMER-20\n", "summer-20"] {
            assert!(is_valid(code), "{code:?}");
        }
        for code in ["", "SUMMER", "SUMMER-200"] {
            assert!(!is_valid(code), "{code:?}");
        }
    }
}
