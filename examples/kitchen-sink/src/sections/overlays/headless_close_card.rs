//! Headless close-request card: `nativeview_primitives::dialog` overlays render as plain elements
//! (no `<dialog>` / `[popover]`), so on the Web the browser has no close watcher for them and the
//! top-layer runtime routes `Escape` / Android back to them itself. Nests a second headless
//! dialog, a non-escapable one, and a native `popover="auto"` to show the one show-order stack.

use nativeview_style::{tw, StyleSpec};
use nativeview_ui::primitives::dialog;
use nativeview_ui::Popover;
use nativeview_reactive::LocalSignal;
use nativeview_view::{component, AnyView, ChildrenFn, Node, Prop, Text, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

fn button(test_id: &'static str, label: &'static str) -> (StyleSpec, &'static str, &'static str) {
    (tw!("px-3 py-1.5 rounded-md border border-border bg-surface text-sm text-foreground"), test_id, label)
}

/// One headless dialog: a trigger and a panel that closes on `Escape` iff `escapable`.
fn headless_dialog(
    trigger: &'static str,
    content: &'static str,
    label: &'static str,
    escapable: bool,
    body: impl Fn() -> AnyView + 'static,
) -> impl View {
    let (class, tid, text) = button(trigger, label);
    dialog::Root::builder()
        .close_on_escape(escapable)
        .close_on_backdrop(false)
        .children(AnyView::new((
            dialog::Trigger::builder().test_id(tid).class(class).children(AnyView::new(Text(text))).build(),
            dialog::Content::builder()
                .test_id(content)
                .class(tw!("flex-col gap-2 p-3 rounded-lg border border-border-strong bg-background text-sm text-foreground shadow-lg"))
                .children(ChildrenFn::new(body))
                .build(),
        )))
        .build()
}

fn close_button(test_id: &'static str) -> impl View {
    let (class, tid, text) = button(test_id, "Close");
    dialog::Close::builder().test_id(tid).class(class).children(AnyView::new(Text(text))).build()
}

#[component]
pub fn HeadlessCloseCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let inner_popover = LocalSignal::new(false);
    DemoStage::builder()
        .test_id("ks-headless-close-card")
        .title(move || Some(copy("Headless Close Requests", pseudo.get())))
        .description("Plain-element dialogs from nativeview-primitives close on Escape and Android back like native ones, topmost first.")
        .children(AnyView::new(headless_dialog("ks-headless-trigger", "ks-headless", "Open headless dialog", true, move || {
            AnyView::new((
                Text("Escape closes the topmost overlay only."),
                Node::new().class(tw!("flex-row flex-wrap gap-2")).child((
                    headless_dialog("ks-headless-nested-trigger", "ks-headless-nested", "Open nested", true, || {
                        AnyView::new((Text("Nested headless dialog"), close_button("ks-headless-nested-close")))
                    }),
                    headless_dialog("ks-headless-sticky-trigger", "ks-headless-sticky", "Open non-escapable", false, || {
                        AnyView::new((
                            Text("Escape does nothing here; use Close."),
                            close_button("ks-headless-sticky-close"),
                        ))
                    }),
                    Popover::builder()
                        .test_id("ks-headless-popover")
                        .open(inner_popover)
                        .trigger_label("Native popover")
                        .on_open_change(move |next: bool| inner_popover.set(next))
                        .children(ChildrenFn::new(|| AnyView::new(Text("popover=\"auto\" above a headless dialog"))))
                        .build(),
                    close_button("ks-headless-close"),
                )),
            ))
        })))
        .build()
}
