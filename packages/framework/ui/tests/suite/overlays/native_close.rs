//! Browser-initiated overlay closes: a bridged native `close` (`<dialog>` `close`, `[popover]`
//! `toggle` to `closed`, delivered target-only via `NV_EVENT_FLAG_NO_BUBBLE`) drives `Dialog` /
//! `Popover` / `DropdownMenu` `on_open_change(false)` exactly once per open period, is a no-op
//! while already closed, and never reaches an enclosing overlay.

use crate::common;

use common::UiHarness;
use nativeview_abi::{EventBatchBuf, InteractionEvent};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, AnyView, Node, Show, Text, View};

#[component]
fn OverlayCloseApp() -> impl View {
    let dialog_open = Signal::new(true);
    let popover_open = Signal::new(true);
    let closes = Signal::new(0u32);
    let changes = Signal::new(0u32);
    let popover_changes = Signal::new(0u32);

    let reopen = Node::new()
        .test_id("reopen")
        .on_press(move |_| {
            dialog_open.set(true);
            popover_open.set(true);
        })
        .child(Text("reopen"));
    let state_txt = Text(move || {
        format!(
            "{}|{}|{}|{}",
            dialog_open.get(),
            popover_open.get(),
            changes.get(),
            closes.get()
        )
    })
    .test_id("state");
    let pop_changes_txt = Text(move || popover_changes.get().to_string()).test_id("popover-changes");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                Dialog(
                    open: dialog_open,
                    keep_mounted: true,
                    test_id: "dlg",
                    title: "Settings",
                    on_open_change: move |open: bool| {
                        changes.update(|c| *c += 1);
                        dialog_open.set(open);
                    },
                    on_close: move |()| closes.update(|c| *c += 1),
                ) {
                    "body"
                }
                Popover(
                    open: popover_open,
                    keep_mounted: true,
                    trigger_label: "More",
                    test_id: "pop",
                    on_open_change: move |open: bool| {
                        popover_changes.update(|c| *c += 1);
                        popover_open.set(open);
                    },
                ) {
                    "menu"
                }
                {reopen}
                {state_txt}
                {pop_changes_txt}
            }
        }
    }
}

#[test]
fn native_close_drives_dialog_and_popover_state_exactly_once() {
    let mut h = UiHarness::new(|| OverlayCloseApp::builder().build());
    assert_eq!(h.text_of("state"), "true|true|0|0");

    h.custom("dlg", "close", false);
    assert_eq!(
        h.text_of("state"),
        "false|true|1|1",
        "native dialog close reports once"
    );
    // A late duplicate `close` (app-driven `close()` echo) while closed is a no-op.
    h.custom("dlg", "close", false);
    assert_eq!(h.text_of("state"), "false|true|1|1");

    h.custom("pop-content", "close", false);
    assert_eq!(
        h.text_of("state"),
        "false|false|1|1",
        "popover light dismiss closes"
    );
    h.custom("pop-content", "close", false);
    assert_eq!(h.text_of("state"), "false|false|1|1");
    assert_eq!(h.text_of("popover-changes"), "1");

    // Reopened overlays close again through the same bridge.
    h.press("reopen");
    assert_eq!(h.text_of("state"), "true|true|1|1");
    h.custom("dlg", "close", false);
    h.custom("pop-content", "close", false);
    assert_eq!(h.text_of("state"), "false|false|2|2");
    assert_eq!(h.text_of("popover-changes"), "2");
}

/// `Escape` and the bridged `close` it triggers can land in ONE host batch: the popover reports
/// its close once (the latch, not the captured `open` prop, decides).
#[test]
fn popover_same_batch_escape_and_native_close_report_once() {
    let mut h = UiHarness::new(|| OverlayCloseApp::builder().build());
    let mut batch = EventBatchBuf::new();
    h.push_keydown(&mut batch, "pop-content", "Escape", false);
    h.push_custom(&mut batch, "pop-content", "close", false);
    h.dispatch(&batch);
    assert_eq!(h.text_of("popover-changes"), "1");
    assert_eq!(h.text_of("state"), "true|false|0|0");

    // Trigger toggle + bridged close in one batch, after reopening.
    h.press("reopen");
    batch.clear();
    h.push_keydown(&mut batch, "pop-trigger", "Escape", false);
    h.push_custom(&mut batch, "pop-content", "close", false);
    h.dispatch(&batch);
    assert_eq!(h.text_of("popover-changes"), "2");
}

#[test]
fn unrelated_custom_events_do_not_close_overlays() {
    let mut h = UiHarness::new(|| OverlayCloseApp::builder().build());
    assert!(!h.try_custom("dlg", "toggle", false));
    assert!(!h.try_custom("pop-content", "cancel", false));
    assert_eq!(h.text_of("state"), "true|true|0|0");
}

#[component]
fn NestedOverlayApp() -> impl View {
    let dialog_open = Signal::new(true);
    let popover_open = Signal::new(true);
    let menu_open = Signal::new(true);
    let menu_changes = Signal::new(0u32);

    let state_txt = Text(move || {
        format!(
            "{}|{}|{}|{}",
            dialog_open.get(),
            popover_open.get(),
            menu_open.get(),
            menu_changes.get()
        )
    })
    .test_id("state");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                {state_txt}
                Dialog(
                    open: dialog_open,
                    keep_mounted: true,
                    test_id: "outer",
                    on_open_change: move |open: bool| dialog_open.set(open),
                    children: ChildrenFn::new(move || {
                        (
                            Popover::builder()
                                .open(popover_open)
                                .keep_mounted(true)
                                .trigger_label("Menu")
                                .test_id("inner")
                                .on_open_change(move |open: bool| popover_open.set(open))
                                .children(ChildrenFn::new(|| Text("item")))
                                .build(),
                            DropdownMenu::builder()
                                .open(menu_open)
                                .keep_mounted(true)
                                .trigger_label("Actions")
                                .test_id("dd")
                                .items(vec![
                                    MenuItem::new("copy", "Copy"),
                                    MenuItem::new("paste", "Paste"),
                                ])
                                .on_open_change(move |open: bool| {
                                    menu_changes.update(|c| *c += 1);
                                    menu_open.set(open);
                                })
                                .build(),
                            Node::new()
                                .test_id("bare")
                                .on_press(|_| {})
                                .child(Text("bare")),
                        )
                    }),
                )
            }
        }
    }
}

/// `close` does not bubble natively: a nested popover's light dismiss closes only itself.
#[test]
fn nested_popover_close_is_target_only() {
    let mut h = UiHarness::new(|| NestedOverlayApp::builder().build());
    assert_eq!(h.text_of("state"), "true|true|true|0");
    h.custom("inner-content", "close", false);
    assert_eq!(h.text_of("state"), "true|false|true|0");
    h.custom("outer", "close", false);
    assert_eq!(h.text_of("state"), "false|false|true|0");
}

/// `DropdownMenu { keep_mounted }` (`popover="auto"`) light dismiss / `Esc` syncs its `open` and
/// the trigger's `aria-expanded`, and leaves the enclosing `Dialog` open.
#[test]
fn dropdown_native_close_syncs_open_and_aria_expanded_inside_dialog() {
    let mut h = UiHarness::new(|| NestedOverlayApp::builder().build());
    let trigger = h.find("dd-trigger");
    assert_eq!(h.raw_str(trigger, "ariaExpanded"), Some("true"));
    h.custom("dd-menu", "close", false);
    assert_eq!(h.text_of("state"), "true|true|false|1");
    assert_eq!(h.raw_str(trigger, "ariaExpanded"), Some("false"));
    // Escape + bridged close in one batch after reopening: one report.
    h.press("dd-trigger");
    assert_eq!(h.text_of("state"), "true|true|true|2");
    let mut batch = EventBatchBuf::new();
    h.push_keydown(&mut batch, "dd-menu", "Escape", false);
    h.push_custom(&mut batch, "dd-menu", "close", false);
    h.dispatch(&batch);
    assert_eq!(
        h.text_of("state"),
        "true|true|false|3",
        "Escape closes only the topmost menu, not the enclosing dialog"
    );
    // With the menu closed, each close request closes the next topmost overlay: the nested
    // popover, then the dialog.
    h.keydown("dd-menu", "Escape", false);
    assert_eq!(h.text_of("state"), "true|false|false|3");
    h.keydown("dd-menu", "Escape", false);
    assert_eq!(h.text_of("state"), "false|false|false|3");
}

/// A target-only `close` on an `onclose`-less nested overlay reaches nobody; the same event
/// marked bubbling WOULD reach the enclosing `Dialog`, proving delivery honors the flag.
#[test]
fn onclose_less_nested_overlay_close_never_reaches_enclosing_dialog() {
    let mut h = UiHarness::new(|| NestedOverlayApp::builder().build());
    assert!(
        !h.try_custom("bare", "close", false),
        "target-only close on an onclose-less node must not match any listener"
    );
    assert_eq!(h.text_of("state"), "true|true|true|0");
    h.custom("bare", "close", true);
    assert_eq!(
        h.text_of("state"),
        "false|true|true|0",
        "control: a bubbling close does reach the dialog"
    );
}

#[component]
fn VetoAndNoHandlerApp() -> impl View {
    let bump = Signal::new(0u32);
    let outer_escapes = Signal::new(0u32);
    let dd_false = Signal::new(0u32);
    let dd_true = Signal::new(0u32);
    let pop_false = Signal::new(0u32);
    let pop_true = Signal::new(0u32);

    let bump_btn = Node::new()
        .test_id("unrelated-rerender")
        .on_press(move |_| bump.update(|c| *c += 1))
        .child(Text("bump"));
    let state_txt = Text(move || {
        format!(
            "{}|{}|{}|{}|{}|{}",
            bump.get(),
            outer_escapes.get(),
            dd_false.get(),
            dd_true.get(),
            pop_false.get(),
            pop_true.get()
        )
    })
    .test_id("veto-state");

    let outer = Node::new()
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if matches!(cx.event().key(), "Escape" | "Esc") {
                outer_escapes.update(|c| *c += 1);
            }
        })
        .child((
            DropdownMenu::builder()
                .open(true)
                .keep_mounted(true)
                .trigger_label("VetoMenu")
                .test_id("veto-dd")
                .items(vec![
                    MenuItem::new("copy", "Copy"),
                    MenuItem::new("paste", "Paste"),
                    MenuItem::new("delete", "Delete"),
                ])
                .on_open_change(move |next: bool| {
                    if next {
                        dd_true.update(|c| *c += 1);
                    } else {
                        dd_false.update(|c| *c += 1);
                    }
                })
                .build(),
            Popover::builder()
                .open(true)
                .keep_mounted(true)
                .trigger_label("VetoPop")
                .test_id("veto-pop")
                .on_open_change(move |next: bool| {
                    if next {
                        pop_true.update(|c| *c += 1);
                    } else {
                        pop_false.update(|c| *c += 1);
                    }
                })
                .children(ChildrenFn::new(|| Text("body")))
                .build(),
            Popover::builder()
                .open(true)
                .keep_mounted(true)
                .trigger_label("NonePop")
                .test_id("none-pop")
                .children(ChildrenFn::new(|| Text("unhandled")))
                .build(),
            bump_btn,
            state_txt,
        ));

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            {outer}
        }
    }
}

/// A controlled parent that vetoes `on_open_change(false)` (or omits `on_open_change`) keeps
/// `latch.is_open() == true` after the self-healing render: subsequent target-only `close`s (what
/// light dismiss and the runtime close request deliver) still report, trigger click requests
/// `false` (never `true`), and `RovingFocus` is never reset.
#[test]
fn close_latch_self_heals_when_parent_vetoes_or_omits_on_open_change() {
    let mut h = UiHarness::new(|| VetoAndNoHandlerApp::builder().build());
    assert_eq!(h.raw_str(h.find("veto-dd-item-copy"), "tabIndex"), Some("0"));

    // Advance roving focus to the second item ("paste"), then Escape (vetoed by parent).
    h.keydown("veto-dd-item-copy", "ArrowDown", false);
    assert_eq!(
        h.raw_str(h.find("veto-dd-item-paste"), "tabIndex"),
        Some("0")
    );

    h.custom("veto-dd-menu", "close", false);
    assert_eq!(h.text_of("veto-state"), "0|0|1|0|0|0");
    assert_eq!(
        h.raw_str(h.find("veto-dd-item-paste"), "tabIndex"),
        Some("0"),
        "vetoed close must not fire `opened` or reset DropdownMenu RovingFocus"
    );

    // An unrelated parent re-render must also preserve RovingFocus.
    h.press("unrelated-rerender");
    assert_eq!(
        h.raw_str(h.find("veto-dd-item-paste"), "tabIndex"),
        Some("0")
    );

    // A second close must still be reported.
    h.custom("veto-dd-menu", "close", false);
    assert_eq!(h.text_of("veto-state"), "1|0|2|0|0|0");

    // Clicking the trigger while still open must request `false`, never `true`.
    h.press("veto-dd-trigger");
    assert_eq!(h.text_of("veto-state"), "1|0|3|0|0|0");

    // Same veto self-healing on Popover.
    h.custom("veto-pop-content", "close", false);
    h.custom("veto-pop-content", "close", false);
    h.press("veto-pop-trigger");
    assert_eq!(h.text_of("veto-state"), "1|0|3|0|3|0");

    // `on_open_change: None` must not wedge the latch across consecutive closes.
    h.custom("none-pop-content", "close", false);
    h.custom("none-pop-content", "close", false);
    assert_eq!(h.text_of("veto-state"), "1|0|3|0|3|0");

    // An `Escape` the overlays never see reaches the outer listener, and its close request goes to
    // the topmost overlay (the handler-less popover) only: the vetoing parents hear nothing.
    h.keydown("veto-dd-menu", "Escape", false);
    assert_eq!(h.text_of("veto-state"), "1|1|3|0|3|0");
}

#[component]
fn NestedAndSameBatchDialogApp() -> impl View {
    let outer_open = Signal::new(true);
    let inner_open = Signal::new(true);
    let backdrop_open = Signal::new(true);
    let outer_changes = Signal::new(0u32);
    let outer_closes = Signal::new(0u32);
    let inner_changes = Signal::new(0u32);
    let inner_closes = Signal::new(0u32);
    let backdrop_changes = Signal::new(0u32);
    let backdrop_closes = Signal::new(0u32);

    let reopen_all = Node::new()
        .test_id("reopen-all")
        .on_press(move |_| {
            outer_open.set(true);
            inner_open.set(true);
            backdrop_open.set(true);
        })
        .child(Text("reopen"));
    let dlg_state = Text(move || {
        format!(
            "{}:{}/{}|{}:{}/{}|{}:{}/{}",
            outer_open.get(),
            outer_changes.get(),
            outer_closes.get(),
            inner_open.get(),
            inner_changes.get(),
            inner_closes.get(),
            backdrop_open.get(),
            backdrop_changes.get(),
            backdrop_closes.get()
        )
    })
    .test_id("dlg-state");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                Dialog(
                    open: outer_open,
                    keep_mounted: true,
                    test_id: "outer-dlg",
                    close_label: "Close Outer",
                    on_open_change: move |next: bool| {
                        outer_changes.update(|c| *c += 1);
                        outer_open.set(next);
                    },
                    on_close: move |()| outer_closes.update(|c| *c += 1),
                ) {
                    Dialog(
                        open: inner_open,
                        keep_mounted: true,
                        test_id: "inner-dlg",
                        close_label: "Close Inner",
                        on_open_change: move |next: bool| {
                            inner_changes.update(|c| *c += 1);
                            inner_open.set(next);
                        },
                        on_close: move |()| inner_closes.update(|c| *c += 1),
                    ) {
                        "nested body"
                    }
                }
                Dialog(
                    open: backdrop_open,
                    test_id: "scrim-dlg",
                    on_open_change: move |next: bool| {
                        backdrop_changes.update(|c| *c += 1);
                        backdrop_open.set(next);
                    },
                    on_close: move |()| backdrop_closes.update(|c| *c += 1),
                ) {
                    "scrim body"
                }
                {reopen_all}
                {dlg_state}
            }
        }
    }
}

/// `Dialog` uses `CloseLatch`: same-batch native `close` + close button (or backdrop) press fires
/// `on_open_change(false)` and `on_close` once, and each `Escape` closes exactly the topmost open
/// dialog (back-to-front order), whichever node the key targeted.
#[test]
fn dialog_close_latch_dedupes_same_batch_and_escape_closes_topmost_first() {
    let mut h = UiHarness::new(|| NestedAndSameBatchDialogApp::builder().build());
    assert_eq!(h.text_of("dlg-state"), "true:0/0|true:0/0|true:0/0");

    // Escape targeting the nested dialog closes the topmost one (the later sibling scrim dialog).
    h.keydown("inner-dlg", "Escape", false);
    assert_eq!(h.text_of("dlg-state"), "true:0/0|true:0/0|false:1/1");

    // Then the nested inner dialog, never its enclosing outer dialog in the same step.
    h.keydown("inner-dlg", "Escape", false);
    assert_eq!(h.text_of("dlg-state"), "true:0/0|false:1/1|false:1/1");

    // Then the outer dialog.
    h.keydown("inner-dlg", "Escape", false);
    assert_eq!(h.text_of("dlg-state"), "false:1/1|false:1/1|false:1/1");

    // Reopen and deliver native `close` + close-button click in ONE batch: fires once.
    h.press("reopen-all");
    let mut batch = EventBatchBuf::new();
    h.push_custom(&mut batch, "inner-dlg", "close", false);
    h.push_press(&mut batch, "inner-dlg-close");
    h.dispatch(&batch);
    assert_eq!(h.text_of("dlg-state"), "true:1/1|false:2/2|true:1/1");

    // Top-layer scrim Dialog carries `OverlayLayer::Modal` + `OPEN | BACKDROP_SCRIM` (no in-flow
    // backdrop wrapper), and same-batch Escape + native `close` fires once.
    assert!(h.maybe_find("scrim-dlg-backdrop").is_none());
    assert_eq!(
        h.overlay_row(h.find("scrim-dlg")),
        Some((
            nativeview_tables::tables::OverlayLayer::Modal,
            String::new(),
            nativeview_tables::tables::OverlayFlags::OPEN
                | nativeview_tables::tables::OverlayFlags::BACKDROP_SCRIM
                | nativeview_tables::tables::OverlayFlags::LIGHT_DISMISS
                | nativeview_tables::tables::OverlayFlags::CLOSE_ON_ESCAPE,
        ))
    );
    // A host that ALSO sends a native `close` with the `Escape` in one batch: the runtime close
    // request hits the same (not yet re-rendered) dialog, and the latch reports once.
    batch.clear();
    h.push_keydown(&mut batch, "scrim-dlg", "Escape", false);
    h.push_custom(&mut batch, "scrim-dlg", "close", false);
    h.dispatch(&batch);
    assert_eq!(h.text_of("dlg-state"), "true:1/1|false:2/2|false:2/2");
}

#[component]
fn DialogUnmountDropBody() -> impl View {
    let mounted = Signal::new(true);
    let with_prev = Signal::new(true);
    let focus_scope = use_focus_scope();

    let dlg_view = Show::new(mounted, move || {
        Dialog::builder()
            .open(true)
            .test_id("drop-dlg")
            .previous_focus(move || with_prev.get().then_some("launcher-btn"))
            .children(ChildrenFn::new(|| {
                (
                    Text("Mounted while open"),
                    nativeview_ui::Button::builder()
                        .id("dlg-first")
                        .children(AnyView::new(Text("First")))
                        .build(),
                    nativeview_ui::Button::builder()
                        .id("dlg-second")
                        .children(AnyView::new(Text("Second")))
                        .build(),
                )
            }))
            .build()
    });
    let unmount_btn = Node::new()
        .test_id("unmount-dlg")
        .on_press(move |_| mounted.set(false))
        .child(Text("Unmount"));
    let remount_btn = Node::new()
        .test_id("remount-no-prev")
        .on_press(move |_| {
            if let Some(s) = focus_scope {
                s.with_mut(|scope| scope.blur());
            }
            with_prev.set(false);
            mounted.set(true);
        })
        .child(Text("RemountNoPrev"));
    let active_txt = Text(move || {
        focus_scope
            .and_then(|s| s.with(|sc| sc.active().map(str::to_owned)))
            .unwrap_or_else(|| "none".into())
    })
    .test_id("drop-scope-active");

    view! {
        Col {
            {dlg_view}
            {unmount_btn}
            {remount_btn}
            {active_txt}
        }
    }
}

#[component]
fn DialogUnmountDropApp() -> impl View {
    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            FocusScopeProvider { DialogUnmountDropBody() }
        }
    }
}

/// Pass-4 P2-1: unmounting a `Dialog` while `open == true` must clean up `FocusScope` via
/// `on_cleanup` (restoring `previous_focus`, or blurring the trap's active ID if none existed).
#[test]
fn dialog_unmount_while_open_restores_focus_scope_via_use_drop() {
    let mut h = UiHarness::new(|| DialogUnmountDropApp::builder().build());
    // Initial render activates trap -> `dlg-first` active in FocusScope.
    h.render();
    assert_eq!(h.text_of("drop-scope-active"), "dlg-first");

    // Unmount Dialog WITHOUT closing `open` first -> `on_cleanup` restores `launcher-btn`!
    h.press("unmount-dlg");
    assert!(h.maybe_find("drop-dlg").is_none());
    assert_eq!(h.text_of("drop-scope-active"), "launcher-btn");

    // Remount with `FocusScope` blurred and `previous_focus: None` -> unmounting must hit the
    // `scope.blur()` fallback branch in `Dialog` cleanup, clearing `drop-scope-active` to "none"!
    h.press("remount-no-prev");
    h.render();
    assert_eq!(h.text_of("drop-scope-active"), "dlg-first");
    h.press("unmount-dlg");
    assert!(h.maybe_find("drop-dlg").is_none());
    assert_eq!(
        h.text_of("drop-scope-active"),
        "none",
        "unmounting Dialog with no prior focus must blur FocusScope cleanly via cleanup"
    );
}

#[component]
fn DialogVetoBody() -> impl View {
    let open = Signal::new(true);
    let allow_close = Signal::new(false);
    let close_requests = Signal::new(0u32);
    let outer_escapes = Signal::new(0u32);
    let focus_log = LocalSignal::new(Vec::<String>::new());
    let focus_scope = use_focus_scope();

    let allow_btn = Node::new()
        .test_id("allow-close")
        .on_press(move |_| allow_close.set(true))
        .child(Text("allow"));
    let log_txt = Text(move || {
        let scope_active = focus_scope
            .and_then(|s| s.with(|sc| sc.active().map(str::to_owned)))
            .unwrap_or_else(|| "none".into());
        let log_csv = focus_log.with(|v| v.join(","));
        format!(
            "{}|{}|{}|{}|{}",
            open.get(),
            close_requests.get(),
            outer_escapes.get(),
            scope_active,
            log_csv
        )
    })
    .test_id("vdlg-log");

    Node::new()
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if matches!(cx.event().key(), "Escape" | "Esc") {
                outer_escapes.update(|c| *c += 1);
            }
        })
        .child((
            Dialog::builder()
                .open(open)
                .keep_mounted(true)
                .test_id("vdlg")
                .close_label("X")
                .previous_focus("opener")
                .on_open_change(move |next: bool| {
                    if !next {
                        close_requests.update(|c| *c += 1);
                        if allow_close.peek() {
                            open.set(false);
                        }
                    }
                })
                .on_focus_change(move |f: Option<String>| {
                    focus_log.with_mut(|v| v.push(f.unwrap_or_else(|| "none".into())));
                })
                .children(ChildrenFn::new(|| {
                    (
                        Text("body"),
                        nativeview_ui::Button::builder()
                            .id("f1")
                            .children(AnyView::new(Text("F1")))
                            .build(),
                        nativeview_ui::Button::builder()
                            .id("f2")
                            .children(AnyView::new(Text("F2")))
                            .build(),
                        nativeview_ui::Button::builder()
                            .id("f3")
                            .children(AnyView::new(Text("F3")))
                            .build(),
                    )
                }))
                .build(),
            allow_btn,
            log_txt,
        ))
}

#[component]
fn DialogVetoApp() -> impl View {
    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            FocusScopeProvider { DialogVetoBody() }
        }
    }
}

/// Vetoing `Dialog` close (via Escape, close button, or native `close`) must keep `FocusTrap`
/// active at its current index and leave `FocusScope` + `on_focus_change` untouched; closing for
/// real later restores the original `previous_focus` once.
#[test]
fn dialog_veto_self_heals_preserving_trap_and_focus_scope() {
    let mut h = UiHarness::new(|| DialogVetoApp::builder().build());
    assert_eq!(h.raw_str(h.find("vdlg"), "ariaControls"), Some("f1"));
    assert_eq!(h.text_of("vdlg-log"), "true|0|0|f1|f1");

    // Advance trap to index 1 ("f2"), then veto Escape, close button, and native close.
    h.keydown("vdlg", "Tab", false);
    assert_eq!(h.raw_str(h.find("vdlg"), "ariaControls"), Some("f2"));
    assert_eq!(h.text_of("vdlg-log"), "true|0|0|f2|f1,f2");

    // `Escape` bubbles to the app's own listener (HTML: `keydown` before `cancel`), then its
    // close request reaches the dialog's `onclose`.
    h.keydown("vdlg", "Escape", false);
    h.press("vdlg-close");
    h.custom("vdlg", "close", false);
    assert_eq!(h.raw_str(h.find("vdlg"), "ariaControls"), Some("f2"));
    assert_eq!(h.text_of("vdlg-log"), "true|3|1|f2|f1,f2");

    // Trap stays at index 1: next Tab moves to "f3" (not "f1"), and another Escape still reports.
    h.keydown("vdlg", "Tab", false);
    assert_eq!(h.raw_str(h.find("vdlg"), "ariaControls"), Some("f3"));
    assert_eq!(h.text_of("vdlg-log"), "true|3|1|f3|f1,f2,f3");
    h.keydown("vdlg", "Escape", false);
    assert_eq!(h.text_of("vdlg-log"), "true|4|2|f3|f1,f2,f3");

    // Allowing close deactivates the trap and restores original `previous_focus` once.
    h.press("allow-close");
    h.keydown("vdlg", "Escape", false);
    assert_eq!(h.raw_str(h.find("vdlg"), "ariaControls"), None);
    assert_eq!(h.text_of("vdlg-log"), "false|5|3|opener|f1,f2,f3,opener");
}
