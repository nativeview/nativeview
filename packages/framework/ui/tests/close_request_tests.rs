//! Runtime close requests ([INV:close-request-single-path]): an unconsumed `Escape` / `GoBack`
//! `KeyDown` reaches the topmost escapable overlay's `onclose` exactly once, a non-escapable modal
//! blocks the overlays beneath it, and a consumed key (`stop_propagation`, `prevent_default`, a
//! bound shortcut) or an IME-composing key is never a close request.

mod common;

use common::UiHarness;
use nativeview_abi::{EventBatchBuf, EventFlags, SurfaceId, TimestampUs};
use nativeview_dioxus::prelude::*;
use nativeview_ui::prelude::*;
use nativeview_ui::{use_shortcut, ModFlags, NamedShortcutKey, ShortcutProvider, ShortcutSpec};

/// Dispatches one `KeyDown` targeting `tid` (as a host does: one batch, then a render).
fn key(h: &mut UiHarness, tid: &str, key: &str, flags: EventFlags) -> bool {
    let id = h.find(tid);
    let ts = TimestampUs(h.next_ts());
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(SurfaceId::ROOT, id, ts, key, "", flags, 0);
    let handled = h.dispatch_events(batch.as_validated());
    h.render();
    handled
}

#[component]
fn EscapableDialogApp() -> Element {
    let mut open = use_signal(|| true);
    let mut changes = use_signal(|| 0u32);
    let mut closes = use_signal(|| 0u32);
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            Col {
                Dialog {
                    open: open(),
                    keep_mounted: true,
                    test_id: "esc-dlg",
                    on_open_change: move |next: bool| {
                        changes += 1;
                        open.set(next);
                    },
                    on_close: move |()| closes += 1,
                    pressable { test_id: "esc-dlg-body", onpress: move |_| {}, text { "body" } }
                }
                pressable { test_id: "reopen", onpress: move |_| open.set(true), text { "reopen" } }
                text { test_id: "state", "{open}:{changes}/{closes}" }
            }
        }
    }
}

#[test]
fn escape_and_go_back_close_the_dialog_exactly_once_per_request() {
    let mut h = UiHarness::new(EscapableDialogApp);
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
fn StackedEscapePolicyApp() -> Element {
    let mut pop_open = use_signal(|| true);
    let mut sticky_open = use_signal(|| true);
    let mut sticky_changes = use_signal(|| 0u32);
    let mut pop_changes = use_signal(|| 0u32);
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            Col {
                Popover {
                    open: pop_open(),
                    keep_mounted: true,
                    trigger_label: "Pop",
                    test_id: "pop",
                    on_open_change: move |next: bool| {
                        pop_changes += 1;
                        pop_open.set(next);
                    },
                    text { "popover body" }
                }
                // Later sibling: the topmost overlay, a modal that refuses `Escape`.
                Dialog {
                    open: sticky_open(),
                    keep_mounted: true,
                    close_on_escape: false,
                    close_label: "Close",
                    test_id: "sticky",
                    on_open_change: move |next: bool| {
                        sticky_changes += 1;
                        sticky_open.set(next);
                    },
                    text { "sticky body" }
                }
                text {
                    test_id: "state",
                    "{pop_open}:{pop_changes}|{sticky_open}:{sticky_changes}"
                }
            }
        }
    }
}

/// HTML `closedby="none"`: the topmost modal owns the close request even when it refuses it, so
/// the escapable popover beneath it stays open; once the modal closes, the popover is next.
#[test]
fn non_escapable_modal_blocks_close_requests_beneath_it() {
    let mut h = UiHarness::new(StackedEscapePolicyApp);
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
fn NonEscapablePopoverInDialogApp() -> Element {
    let mut dlg_open = use_signal(|| true);
    let mut pop_open = use_signal(|| true);
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            Col {
                Dialog {
                    open: dlg_open(),
                    keep_mounted: true,
                    test_id: "dlg",
                    on_open_change: move |next: bool| dlg_open.set(next),
                    Popover {
                        open: pop_open(),
                        keep_mounted: true,
                        close_on_escape: false,
                        trigger_label: "Pop",
                        test_id: "pop",
                        on_open_change: move |next: bool| pop_open.set(next),
                        text { "popover body" }
                    }
                }
                text { test_id: "state", "{dlg_open}|{pop_open}" }
            }
        }
    }
}

/// A non-modal overlay that refuses `Escape` is no close watcher: the request passes it to the
/// escapable dialog beneath. On Web the same flags derive `popover="manual"`
/// (`OverlaySpec::html_popover_mode`), so the browser's close watcher stack skips it too; the
/// Web E2E (`hosts/web-shell/e2e/close_request_e2e.mjs`) checks that half in Chrome.
#[test]
fn non_escapable_non_modal_overlay_is_skipped() {
    let mut h = UiHarness::new(NonEscapablePopoverInDialogApp);
    assert_eq!(h.text_of("state"), "true|true");
    let _ = key(&mut h, "pop-content", "Escape", EventFlags::EMPTY);
    assert_eq!(h.text_of("state"), "false|true");
}

#[component]
fn ConsumedEscapeApp() -> Element {
    let mut pop_open = use_signal(|| true);
    let shortcut_hits = use_signal(|| 0u32);
    let shortcut_on = use_signal(|| true);
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            ShortcutProvider {
                if shortcut_on() {
                    EscapeShortcut { hits: shortcut_hits, on: shortcut_on }
                }
                Col {
                    Popover {
                        open: pop_open(),
                        keep_mounted: true,
                        trigger_label: "Pop",
                        test_id: "pop",
                        on_open_change: move |next: bool| pop_open.set(next),
                        pressable {
                            test_id: "stops",
                            onpress: move |_| {},
                            onkeydown: move |ev: KeyEvent| ev.stop_propagation(),
                            text { "stops" }
                        }
                        pressable {
                            test_id: "prevents",
                            onpress: move |_| {},
                            onkeydown: move |ev: KeyEvent| ev.prevent_default(),
                            text { "prevents" }
                        }
                        pressable { test_id: "plain", onpress: move |_| {}, text { "plain" } }
                    }
                    text { test_id: "state", "{pop_open}|{shortcut_hits}" }
                }
            }
        }
    }
}

#[component]
fn EscapeShortcut(mut hits: Signal<u32>, mut on: Signal<bool>) -> Element {
    use_shortcut(ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Escape), move || {
        hits += 1;
        on.set(false);
    });
    rsx! {}
}

/// A consumed `Escape` is the app's, never a close request: a listener that stops propagation or
/// prevents the default, or a bound app shortcut. The first unconsumed one closes the popover.
#[test]
fn consumed_escape_is_never_a_close_request() {
    let mut h = UiHarness::new(ConsumedEscapeApp);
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
        let mut h = UiHarness::new(ConsumedEscapeApp);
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
    let mut h = UiHarness::new(ConsumedEscapeApp);
    let _ = key(&mut h, "plain", "Escape", EventFlags::EMPTY);
    let mut batch = EventBatchBuf::new();
    h.push_keydown(&mut batch, "prevents", "Escape", false);
    h.push_keydown(&mut batch, "stops", "Escape", false);
    h.dispatch(&batch);
    assert_eq!(h.text_of("state"), "true|1");
}
