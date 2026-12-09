//! Runtime close requests ([INV:close-request-single-path]): an unconsumed `Escape` / `GoBack`
//! `KeyDown` reaches the topmost escapable overlay's `onclose` exactly once, a non-escapable modal
//! blocks the overlays beneath it, and a consumed key (`stop_propagation`, `prevent_default`, a
//! bound shortcut) or an IME-composing key is never a close request.

use crate::common;

use common::UiHarness;
use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_reactive::Signal;
use nativeview_ui::prelude::*;
use nativeview_ui::{use_shortcut, ModFlags, NamedShortcutKey, ShortcutSpec};
use nativeview_view::{component, view, Node, Show, Text, View};

/// Dispatches one `KeyDown` targeting `tid` (as a host does: one batch, then a render).
fn key(h: &mut UiHarness, tid: &str, key: &str, flags: EventFlags) -> bool {
    let id = h.find(tid);
    let ts = TimestampUs(h.next_ts());
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: id, timestamp: ts, key, code: "", flags, key_code: 0 });
    let handled = h.dispatch_events(batch.as_validated());
    h.render();
    handled
}

#[component]
fn EscapableDialogApp() -> impl View {
    let open = Signal::new(true);
    let changes = Signal::new(0u32);
    let closes = Signal::new(0u32);

    let reopen = Node::new()
        .test_id("reopen")
        .on_press(move |_| open.set(true))
        .child(Text("reopen"));
    let state_txt = Text(move || format!("{}:{}/{}", open.get(), changes.get(), closes.get()))
        .test_id("state");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                {reopen}
                {state_txt}
                Dialog(
                    open: open,
                    keep_mounted: true,
                    test_id: "esc-dlg",
                    on_open_change: move |next: bool| {
                        changes.update(|c| *c += 1);
                        open.set(next);
                    },
                    on_close: move |()| closes.update(|c| *c += 1),
                    children: ChildrenFn::new(|| {
                        Node::new()
                            .test_id("esc-dlg-body")
                            .on_press(|_| {})
                            .child(Text("body"))
                    }),
                )
            }
        }
    }
}

#[test]
fn escape_and_go_back_close_the_dialog_exactly_once_per_request() {
    let mut h = UiHarness::new(|| EscapableDialogApp::builder().build());
    assert_eq!(h.text_of("state"), "true:0/0");

    assert!(key(&mut h, "esc-dlg-body", "Escape", EventFlags::EMPTY));
    assert_eq!(h.text_of("state"), "false:1/1");

    // Android Back / browser "GoBack" is the same close request.
    h.press("reopen");
    assert!(key(&mut h, "esc-dlg-body", "GoBack", EventFlags::EMPTY));
    assert_eq!(h.text_of("state"), "false:2/2");

    // Neither the legacy `Esc` spelling nor an auto-repeat `Escape` is a close request.
    h.press("reopen");
    let _ = key(&mut h, "esc-dlg-body", "Esc", EventFlags::EMPTY);
    let _ = key(&mut h, "esc-dlg-body", "Escape", EventFlags::MOD_REPEAT);
    assert_eq!(h.text_of("state"), "true:2/2");

    // Two `Escape`s in ONE host batch coalesce into one close request: one report.
    let mut batch = EventBatchBuf::new();
    h.push_keydown(&mut batch, "esc-dlg-body", "Escape", false);
    h.push_keydown(&mut batch, "esc-dlg-body", "Escape", false);
    h.dispatch(&batch);
    assert_eq!(h.text_of("state"), "false:3/3");

    // An `Escape` committing an IME composition belongs to the IME, never a close request.
    h.press("reopen");
    let _ = key(&mut h, "esc-dlg-body", "Escape", EventFlags::COMPOSING);
    assert_eq!(h.text_of("state"), "true:3/3");

    // Non-close keys never close.
    let _ = key(&mut h, "esc-dlg-body", "Backspace", EventFlags::EMPTY);
    assert_eq!(h.text_of("state"), "true:3/3");

    // Once closed, a further `Escape` has no target and changes nothing.
    assert!(key(&mut h, "esc-dlg-body", "Escape", EventFlags::EMPTY));
    assert_eq!(h.text_of("state"), "false:4/4");
    let _ = key(&mut h, "reopen", "Escape", EventFlags::EMPTY);
    assert_eq!(h.text_of("state"), "false:4/4");
}

#[component]
fn StackedEscapePolicyApp() -> impl View {
    let pop_open = Signal::new(true);
    let sticky_open = Signal::new(true);
    let sticky_changes = Signal::new(0u32);
    let pop_changes = Signal::new(0u32);

    let state_txt = Text(move || {
        format!(
            "{}:{}|{}:{}",
            pop_open.get(),
            pop_changes.get(),
            sticky_open.get(),
            sticky_changes.get()
        )
    })
    .test_id("state");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                Popover(
                    open: pop_open,
                    keep_mounted: true,
                    trigger_label: "Pop",
                    test_id: "pop",
                    on_open_change: move |next: bool| {
                        pop_changes.update(|c| *c += 1);
                        pop_open.set(next);
                    },
                ) {
                    "popover body"
                }
                // Later sibling: the topmost overlay, a modal that refuses `Escape`.
                Dialog(
                    open: sticky_open,
                    keep_mounted: true,
                    close_on_escape: false,
                    close_label: "Close",
                    test_id: "sticky",
                    on_open_change: move |next: bool| {
                        sticky_changes.update(|c| *c += 1);
                        sticky_open.set(next);
                    },
                ) {
                    "sticky body"
                }
                {state_txt}
            }
        }
    }
}

/// HTML `closedby="none"`: the topmost modal owns the close request even when it refuses it, so
/// the escapable popover beneath it stays open; once the modal closes, the popover is next.
#[test]
fn non_escapable_modal_blocks_close_requests_beneath_it() {
    let mut h = UiHarness::new(|| StackedEscapePolicyApp::builder().build());
    assert_eq!(h.text_of("state"), "true:0|true:0");
    assert_eq!(
        h.overlay_row(h.find("sticky")).map(|(_, _, f)| f
            .contains(nativeview_tables::tables::OverlayFlags::CLOSE_ON_ESCAPE)),
        Some(false)
    );

    let _ = key(&mut h, "pop-content", "Escape", EventFlags::EMPTY);
    let _ = key(&mut h, "sticky", "Escape", EventFlags::EMPTY);
    assert_eq!(h.text_of("state"), "true:0|true:0");

    h.press("sticky-close");
    assert_eq!(h.text_of("state"), "true:0|false:1");
    let _ = key(&mut h, "pop-content", "Escape", EventFlags::EMPTY);
    assert_eq!(h.text_of("state"), "false:1|false:1");
}

#[component]
fn NonEscapablePopoverInDialogApp() -> impl View {
    let dlg_open = Signal::new(true);
    let pop_open = Signal::new(true);
    let state_txt = Text(move || format!("{}|{}", dlg_open.get(), pop_open.get())).test_id("state");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                Dialog(
                    open: dlg_open,
                    keep_mounted: true,
                    test_id: "dlg",
                    on_open_change: move |next: bool| dlg_open.set(next),
                ) {
                    Popover(
                        open: pop_open,
                        keep_mounted: true,
                        close_on_escape: false,
                        trigger_label: "Pop",
                        test_id: "pop",
                        on_open_change: move |next: bool| pop_open.set(next),
                    ) {
                        "popover body"
                    }
                }
                {state_txt}
            }
        }
    }
}

/// A non-modal overlay that refuses `Escape` is no close watcher: the request passes it to the
/// escapable dialog beneath. On Web the same flags derive `popover="manual"`
/// (`OverlaySpec::html_popover_mode`), so the browser's close watcher stack skips it too; the
/// Web E2E (`hosts/web-shell/e2e/close_request.mjs`) checks that half in Chrome.
#[test]
fn non_escapable_non_modal_overlay_is_skipped() {
    let mut h = UiHarness::new(|| NonEscapablePopoverInDialogApp::builder().build());
    assert_eq!(h.text_of("state"), "true|true");
    let _ = key(&mut h, "pop-content", "Escape", EventFlags::EMPTY);
    assert_eq!(h.text_of("state"), "false|true");
}

#[component]
fn ConsumedEscapeApp() -> impl View {
    let pop_open = Signal::new(true);
    let shortcut_hits = Signal::new(0u32);
    let shortcut_on = Signal::new(true);

    let state_txt =
        Text(move || format!("{}|{}", pop_open.get(), shortcut_hits.get())).test_id("state");

    let shortcut_view = Show::new(shortcut_on, move || {
        EscapeShortcut::builder()
            .hits(shortcut_hits)
            .on(shortcut_on)
            .build()
    });

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            ShortcutProvider {
                {shortcut_view}
                Col {
                    {state_txt}
                    Popover(
                        open: pop_open,
                        keep_mounted: true,
                        trigger_label: "Pop",
                        test_id: "pop",
                        on_open_change: move |next: bool| pop_open.set(next),
                        children: ChildrenFn::new(|| {
                            (
                                Node::new()
                                    .test_id("stops")
                                    .on_press(|_| {})
                                    .on_key(InteractionEvent::KeyDown, |cx| cx.stop_propagation())
                                    .child(Text("stops")),
                                Node::new()
                                    .test_id("prevents")
                                    .on_press(|_| {})
                                    .on_key(InteractionEvent::KeyDown, |cx| cx.prevent_default())
                                    .child(Text("prevents")),
                                Node::new()
                                    .test_id("plain")
                                    .on_press(|_| {})
                                    .child(Text("plain")),
                            )
                        }),
                    )
                }
            }
        }
    }
}

#[component]
fn EscapeShortcut(hits: Signal<u32>, on: Signal<bool>) -> impl View {
    use_shortcut(
        ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Escape),
        move || {
            hits.update(|c| *c += 1);
            on.set(false);
        },
    );
}

/// A consumed `Escape` is the app's, never a close request: a listener that stops propagation or
/// prevents the default, or a bound app shortcut. The first unconsumed one closes the popover.
#[test]
fn consumed_escape_is_never_a_close_request() {
    let mut h = UiHarness::new(|| ConsumedEscapeApp::builder().build());
    assert_eq!(h.text_of("state"), "true|0");

    // The app shortcut consumes the first `Escape` (and then unregisters itself).
    let _ = key(&mut h, "plain", "Escape", EventFlags::EMPTY);
    assert_eq!(h.text_of("state"), "true|1");

    let _ = key(&mut h, "stops", "Escape", EventFlags::EMPTY);
    assert_eq!(h.text_of("state"), "true|1");
    let _ = key(&mut h, "prevents", "Escape", EventFlags::EMPTY);
    assert_eq!(h.text_of("state"), "true|1");

    let _ = key(&mut h, "plain", "Escape", EventFlags::EMPTY);
    assert_eq!(h.text_of("state"), "false|1");
}

/// Close-request granularity is the host batch (one native key event per batch on every host):
/// a batch whose keys include an unconsumed close key routes ONE request, wherever the consumed
/// ones sit in it. One request per unconsumed key would route every request against the same
/// pre-dispatch scene, so the second would target the overlay the first already closes.
#[test]
fn a_batch_with_an_unconsumed_close_key_routes_one_request_in_any_order() {
    for order in [["plain", "prevents"], ["prevents", "plain"]] {
        let mut h = UiHarness::new(|| ConsumedEscapeApp::builder().build());
        let _ = key(&mut h, "plain", "Escape", EventFlags::EMPTY); // spend the app shortcut
        assert_eq!(h.text_of("state"), "true|1");
        let mut batch = EventBatchBuf::new();
        for tid in order {
            h.push_keydown(&mut batch, tid, "Escape", false);
        }
        h.dispatch(&batch);
        assert_eq!(h.text_of("state"), "false|1", "{order:?}");
    }
    // Only consumed keys in the batch: no request.
    let mut h = UiHarness::new(|| ConsumedEscapeApp::builder().build());
    let _ = key(&mut h, "plain", "Escape", EventFlags::EMPTY);
    let mut batch = EventBatchBuf::new();
    h.push_keydown(&mut batch, "prevents", "Escape", false);
    h.push_keydown(&mut batch, "stops", "Escape", false);
    h.dispatch(&batch);
    assert_eq!(h.text_of("state"), "true|1");
}
