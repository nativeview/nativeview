//! A modal's shortcut barrier (`Dialog` / `Sheet` / `BottomSheet`) follows the overlay's live
//! open state at dispatch time: a close reported earlier in the same host batch, or in an earlier
//! dispatch the host has not rendered yet (C ABI `dispatch_events` before `tick`), releases
//! background shortcuts at once instead of at the next render.

mod common;

use common::UiHarness;
use nativeview_abi::{EventBatchBuf, EventFlags, SurfaceId, TimestampUs};
use nativeview_dioxus::prelude::*;
use nativeview_ui::prelude::*;
use nativeview_ui::{
    ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutProvider, ShortcutSpec, use_shortcut,
};

#[component]
fn CtrlK(mut hits: Signal<u32>) -> Element {
    use_shortcut(
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
        move || {
            hits += 1;
        },
    );
    rsx! {}
}

#[component]
fn ModalBarrierApp() -> Element {
    let mut open = use_signal(|| true);
    let mut veto = use_signal(|| false);
    let hits = use_signal(|| 0u32);
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            ShortcutProvider {
                platform: PlatformKeyStyle::Standard,
                Col {
                    CtrlK { hits }
                    Dialog {
                        open: open(),
                        keep_mounted: true,
                        test_id: "dlg",
                        title: "Modal",
                        on_open_change: move |next: bool| {
                            if !veto() {
                                open.set(next);
                            }
                        },
                        text { "body" }
                    }
                    pressable {
                        test_id: "reopen",
                        onpress: move |_| open.set(true),
                        text { "reopen" }
                    }
                    pressable {
                        test_id: "veto",
                        onpress: move |_| veto.set(true),
                        text { "veto" }
                    }
                    text { test_id: "state", "{open}|{hits}" }
                }
            }
        }
    }
}

fn push_ctrl_k(h: &mut UiHarness, batch: &mut EventBatchBuf) {
    let id = h.find("reopen");
    let ts = TimestampUs(h.next_ts());
    batch.push_key_down(
        SurfaceId::ROOT,
        id,
        ts,
        "k",
        "KeyK",
        EventFlags::MOD_CTRL,
        75,
    );
}

fn ctrl_k(h: &mut UiHarness) {
    let mut batch = EventBatchBuf::new();
    push_ctrl_k(h, &mut batch);
    let _ = h.dispatch_events(batch.as_validated());
    h.render();
}

#[test]
fn close_earlier_in_the_batch_releases_background_shortcuts() {
    let mut h = UiHarness::new(ModalBarrierApp);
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
    let mut h = UiHarness::new(ModalBarrierApp);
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
    let mut h = UiHarness::new(ModalBarrierApp);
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
