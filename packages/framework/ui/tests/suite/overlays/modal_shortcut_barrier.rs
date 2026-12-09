//! A modal's shortcut barrier (`Dialog` / `Sheet` / `BottomSheet`) follows the overlay's live
//! open state at dispatch time: a close reported earlier in the same host batch, or in an earlier
//! dispatch the host has not rendered yet (C ABI `dispatch_events` before `tick`), releases
//! background shortcuts at once instead of at the next render.

use crate::common;

use common::UiHarness;
use nativeview_abi::{EventBatchBuf, EventFlags, SurfaceId, TimestampUs};
use nativeview_reactive::Signal;
use nativeview_ui::prelude::*;
use nativeview_ui::{
    use_shortcut, ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutProvider, ShortcutSpec,
};
use nativeview_view::{component, view, Node, Text, View};

#[component]
fn CtrlK(hits: Signal<u32>) -> impl View {
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
        move || {
            hits.update(|c| *c += 1);
        },
    );
}

#[component]
fn ModalBarrierApp() -> impl View {
    let open = Signal::new(true);
    let veto = Signal::new(false);
    let hits = Signal::new(0u32);

    let reopen = Node::new()
        .test_id("reopen")
        .on_press(move |_| open.set(true))
        .child(Text("reopen"));
    let veto_btn = Node::new()
        .test_id("veto")
        .on_press(move |_| veto.set(true))
        .child(Text("veto"));
    let state_txt = Text(move || format!("{}|{}", open.get(), hits.get())).test_id("state");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            ShortcutProvider(platform: PlatformKeyStyle::Standard) {
                Col {
                    CtrlK(hits: hits)
                    Dialog(
                        open: open,
                        keep_mounted: true,
                        test_id: "dlg",
                        title: "Modal",
                        on_open_change: move |next: bool| {
                            if !veto.peek() {
                                open.set(next);
                            }
                        },
                    ) {
                        "body"
                    }
                    {reopen}
                    {veto_btn}
                    {state_txt}
                }
            }
        }
    }
}

fn push_ctrl_k(h: &mut UiHarness, batch: &mut EventBatchBuf) {
    let id = h.find("reopen");
    let ts = TimestampUs(h.next_ts());
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: id, timestamp: ts, key: "k", code: "KeyK", flags: EventFlags::MOD_CTRL, key_code: 75 });
}

fn ctrl_k(h: &mut UiHarness) {
    let mut batch = EventBatchBuf::new();
    push_ctrl_k(h, &mut batch);
    let _ = h.dispatch_events(batch.as_validated());
    h.render();
}

#[test]
fn close_earlier_in_the_batch_releases_background_shortcuts() {
    let mut h = UiHarness::new(|| ModalBarrierApp::builder().build());
    ctrl_k(&mut h);
    assert_eq!(h.text_of("state"), "true|0", "the open modal blocks Ctrl+K");

    // The Web host delivers a bridged native `close` and the next key down in one batch.
    let mut batch = EventBatchBuf::new();
    h.push_custom(&mut batch, "dlg", "close", false);
    push_ctrl_k(&mut h, &mut batch);
    h.dispatch(&batch);
    assert_eq!(h.text_of("state"), "false|1");

    // Reopened, the barrier blocks again.
    h.press("reopen");
    ctrl_k(&mut h);
    assert_eq!(h.text_of("state"), "true|1");
}

#[test]
fn close_in_an_unrendered_earlier_dispatch_releases_background_shortcuts() {
    let mut h = UiHarness::new(|| ModalBarrierApp::builder().build());
    // C ABI hosts dispatch every input batch at once and render once per `tick`.
    let mut batch = EventBatchBuf::new();
    h.push_custom(&mut batch, "dlg", "close", false);
    assert!(h.dispatch_events(batch.as_validated()));
    batch.clear();
    push_ctrl_k(&mut h, &mut batch);
    assert!(h.dispatch_events(batch.as_validated()));
    h.render();
    assert_eq!(h.text_of("state"), "false|1");
}

#[test]
fn vetoed_close_restores_the_barrier_on_the_next_render() {
    let mut h = UiHarness::new(|| ModalBarrierApp::builder().build());
    h.press("veto");
    // Within the batch the close is pending (like `CloseLatch::is_open`): Ctrl+K passes.
    let mut batch = EventBatchBuf::new();
    h.push_custom(&mut batch, "dlg", "close", false);
    push_ctrl_k(&mut h, &mut batch);
    h.dispatch(&batch);
    assert_eq!(h.text_of("state"), "true|1");
    // The parent kept it open: the re-render re-arms the barrier.
    ctrl_k(&mut h);
    assert_eq!(h.text_of("state"), "true|1");
}
