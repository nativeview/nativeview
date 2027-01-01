//! Regression tests covering Slice 2C review fixes:
//! - Deterministic `ScopeId`-scoped unique IDs across multiple unnamed component instances
//! - Calendar single-step keyboard navigation (`ArrowRight` +1 day, not +2), `DateRangePicker`
//!   single-Enter anchor set, guarded hover & `onpointerleave` clearing, and nested `Escape`
//!   stop-propagation isolation inside an open `Dialog`
//! - `Combobox` closed single-select label display, `keep_focus_on_press` on listbox, and nested `Escape`
//! - `Tooltip` hover + keyboard focus coordination
//! - Drift-free pointer drags & live prop synchronization on `SplitPane` and `BottomSheet`
//! - `VirtualList` `scroll_seq` `1 -> 0 -> 1` reset

use crate::common;

use std::collections::HashSet;

use common::UiHarness;
use nativeview_abi::InteractionEvent;
use nativeview_i18n::CalendarDate;
use nativeview_reactive::{Callback, Signal};
use nativeview_store::NodeId;
use nativeview_tables::tables::{DebugId, Overlay};
use nativeview_ui::prelude::*;
use nativeview_ui::{
    Orientation, VirtualList, VirtualListController, VirtualListControllerConfig,
};
use nativeview_view::{view, AnyView, ChildrenFn, Node, Text, View};

// ---------------------------------------------------------------------------
// 1. Multi-instance unnamed controls produce distinct DOM / anchor / ARIA IDs
// ---------------------------------------------------------------------------

fn multi_unnamed_instances_app() -> impl View {
    let opts = vec![
        ComboboxOption::new("a", "Alpha"),
        ComboboxOption::new("b", "Beta"),
    ];
    let today = CalendarDate::new(2026, 6, 15).expect("valid date");
    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                Popover(open: true, trigger_label: "P1") { Text("One") }
                Popover(open: true, trigger_label: "P2") { Text("Two") }
                Combobox(options: opts.clone(), label: "C1")
                Combobox(options: opts, label: "C2")
                Tooltip(open: true, content: "T1") { Text("Hover1") }
                Tooltip(open: true, content: "T2") { Text("Hover2") }
                DatePicker(default_open: true, today: today, label: "D1")
                DatePicker(default_open: true, today: today, label: "D2")
                Input(label: "I1", helper_text: "H1")
                Input(label: "I2", helper_text: "H2")
                TabsRoot(default_value: "x") {
                    TabList {
                        TabTrigger(value: "x") { Text("X1") }
                    }
                    TabPanel(value: "x") { Text("PX1") }
                }
                TabsRoot(default_value: "x") {
                    TabList {
                        TabTrigger(value: "x") { Text("X2") }
                    }
                    TabPanel(value: "x") { Text("PX2") }
                }
            }
        }
    }
}

#[test]
fn unnamed_multi_instance_controls_have_distinct_dom_and_aria_ids() {
    let h = UiHarness::new(multi_unnamed_instances_app);
    let mut dom_ids = HashSet::<String>::new();
    let mut overlay_anchors = HashSet::<String>::new();
    let store = h.surface.store();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if id != NodeId::ROOT {
            if let Some(dbg) = store.try_row::<DebugId>(id)
                && !dbg.id().is_empty()
            {
                assert!(
                    dom_ids.insert(dbg.id().to_owned()),
                    "duplicate DOM id `{}` across unnamed sibling instances",
                    dbg.id()
                );
            }
            if let Some(ov) = store.try_row::<Overlay>(id)
                && !ov.anchor_id().is_empty()
            {
                assert!(
                    overlay_anchors.insert(ov.anchor_id().to_owned()),
                    "duplicate Overlay anchor_id `{}` across unnamed sibling instances",
                    ov.anchor_id()
                );
            }
        }
        stack.extend_from_slice(store.children(id));
    }
    assert!(
        dom_ids.len() >= 18,
        "expected >= 18 unique DOM IDs across multi-instance controls, got {}",
        dom_ids.len()
    );
    assert!(
        overlay_anchors.len() >= 6,
        "expected >= 6 unique anchored overlays (2 Popover + 2 Tooltip + 2 DatePicker), got {}",
        overlay_anchors.len()
    );
    for anchor in &overlay_anchors {
        assert!(
            dom_ids.contains(anchor),
            "anchor_id `{anchor}` must match an existing trigger DOM id"
        );
    }
}

// ---------------------------------------------------------------------------
// 2. Calendar single-step nav, Range hover/leave, and Escape isolation in Dialog
// ---------------------------------------------------------------------------

fn nested_popups_in_dialog_app() -> impl View {
    let dlg_open = Signal::new(true);
    let outer_escapes = Signal::new(0u32);
    let today = CalendarDate::new(2026, 6, 15).expect("valid date");
    let opts = vec![
        ComboboxOption::new("rust", "Rust (Native + WASM)"),
        ComboboxOption::new("swift", "SwiftUI / AppKit Host"),
    ];

    let dlg = Dialog::builder()
        .open(dlg_open)
        .test_id("outer-dlg")
        .on_open_change(move |next: bool| dlg_open.set(next))
        .children(ChildrenFn::new(move || {
            let opts = opts.clone();
            AnyView::new(view! {
                Col {
                    Combobox(
                        test_id: "nested-cb",
                        options: opts,
                        selected: vec!["rust".to_owned()],
                        multi: false,
                    )
                    DatePicker(
                        test_id: "nested-dp",
                        today: today,
                        default_open: true,
                    )
                    DateRangePicker(
                        test_id: "nested-drp",
                        today: today,
                        default_open: true,
                    )
                }
            })
        }))
        .build();

    let status = Text(move || format!("{}|{}", dlg_open.get(), outer_escapes.get()))
        .test_id("nested-status");

    ThemeProvider::builder()
        .theme(Theme::LIGHT)
        .children(AnyView::new(
            Node::new()
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if matches!(cx.event().key(), "Escape" | "Esc") {
                        outer_escapes.update(|n| *n += 1);
                    }
                })
                .child(dlg)
                .child(status),
        ))
        .build()
}

#[test]
fn calendar_single_step_nav_range_hover_leave_and_nested_escape_isolation() {
    let mut h = UiHarness::new(nested_popups_in_dialog_app);

    // 1. Combobox closed single-select input shows selected option's label!
    let cb_input = h.find("nested-cb-input");
    assert_eq!(h.raw_str(cb_input, "value"), Some("Rust (Native + WASM)"));
    // Open Combobox -> listbox keeps focus on press (never steals input focus); Escape closes ONLY Combobox, NOT Dialog!
    h.press("nested-cb-input");
    let lb = h.find("nested-cb-listbox");
    let lb_inter = h.surface.store().row::<nativeview_tables::tables::Interaction>(lb);
    assert!(!lb_inter.focusable(), "combobox listbox container must not be focusable");
    assert!(lb_inter.keep_focus_on_press(), "combobox listbox container must keep focus on press");
    assert_eq!(h.raw_str(lb, "tabIndex"), None);
    assert_eq!(
        nativeview_engine::press_focus_target(
            h.surface.store(),
            &nativeview_engine::semantics::StaticSemanticOracle,
            Some(lb),
            Some(cb_input),
        ),
        Some(cb_input),
        "pressing combobox listbox must keep focus on the combobox input"
    );
    h.keydown("nested-cb-input", "Escape", false);
    assert!(h.maybe_find("nested-cb-listbox").is_none());
    assert!(
        h.maybe_find("outer-dlg").is_some(),
        "Dialog must remain open after Combobox Escape"
    );
    assert_eq!(h.text_of("nested-status"), "true|0");

    // 2. DatePicker: ArrowRight on focused day cell (June 15) moves by +1 day (June 16, NOT 17)!
    assert_eq!(
        h.raw_str(h.find("nested-dp-cell-2026-06-15"), "data-focused"),
        Some("true")
    );
    h.keydown("nested-dp-cell-2026-06-15", "ArrowRight", false);
    assert_eq!(
        h.raw_str(h.find("nested-dp-cell-2026-06-16"), "data-focused"),
        Some("true"),
        "ArrowRight on a day cell must advance by exactly 1 day (no double-fire)"
    );
    assert_eq!(
        h.raw_str(h.find("nested-dp-cell-2026-06-17"), "data-focused"),
        Some("false")
    );
    // 3. DateRangePicker: hover BEFORE anchor does not highlight range; Enter sets anchor and stays open!
    h.pointer_event(
        "nested-drp-cell-2026-06-18",
        InteractionEvent::PointerEnter,
        10.0,
        10.0,
        0,
        false,
    );
    assert_eq!(
        h.raw_str(h.find("nested-drp-cell-2026-06-18"), "data-range-end"),
        Some("false")
    );
    h.keydown("nested-drp-cell-2026-06-15", "Enter", false);
    assert!(
        h.maybe_find("nested-drp-dialog").is_some(),
        "First Enter on DateRangePicker cell must set anchor and STAY OPEN (no double-fire)"
    );
    h.pointer_event(
        "nested-drp-cell-2026-06-18",
        InteractionEvent::PointerEnter,
        10.0,
        10.0,
        0,
        false,
    );
    assert_eq!(
        h.raw_str(h.find("nested-drp-cell-2026-06-18"), "data-range-end"),
        Some("true")
    );
    // PointerLeave on grid clears stale hover preview back to [anchor, focused] (June 15).
    h.pointer_event(
        "nested-drp-grid",
        InteractionEvent::PointerLeave,
        0.0,
        0.0,
        0,
        false,
    );
    assert_eq!(
        h.raw_str(h.find("nested-drp-cell-2026-06-18"), "data-range-end"),
        Some("false"),
        "Leaving calendar grid must clear stale hover preview"
    );
    // Escape closes ONLY the topmost open overlay (the later DateRangePicker), whichever cell it
    // targeted, and bubbles to the app's own listener first (unconsumed -> close request).
    h.keydown("nested-dp-cell-2026-06-16", "Escape", false);
    assert!(h.maybe_find("nested-drp-dialog").is_none());
    assert!(h.maybe_find("nested-dp-dialog").is_some());
    assert!(h.maybe_find("outer-dlg").is_some());
    assert_eq!(h.text_of("nested-status"), "true|1");

    // The next Escape closes ONLY the DatePicker, NOT the enclosing Dialog.
    h.keydown("nested-dp-cell-2026-06-16", "Escape", false);
    assert!(h.maybe_find("nested-dp-dialog").is_none());
    assert!(
        h.maybe_find("outer-dlg").is_some(),
        "Dialog must remain open after DatePicker Escape"
    );

    // 4. Now Escape on closed Combobox is unconsumed and closes the enclosing Dialog.
    h.keydown("nested-cb-input", "Escape", false);
    assert!(h.maybe_find("outer-dlg").is_none());
    assert_eq!(h.text_of("nested-status"), "false|3");
}

// ---------------------------------------------------------------------------
// 3. Tooltip hover + focus coordination
// ---------------------------------------------------------------------------

fn tooltip_coord_app() -> impl View {
    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Tooltip(
                test_id: "coord-tip",
                content: "Coordinated hint",
                trigger: nativeview_ui::TooltipTrigger::Wrapper,
            ) {
                Text("Target")
            }
        }
    }
}

#[test]
fn tooltip_keeps_open_until_both_hover_and_focus_end_and_escape_dismisses() {
    let mut h = UiHarness::new(tooltip_coord_app);
    assert!(h.maybe_find("coord-tip-bubble").is_none());

    // Focus opens; pointer enter + leave must NOT close while still focused; blur closes.
    h.focus("coord-tip-trigger");
    assert!(h.maybe_find("coord-tip-bubble").is_some());
    h.pointer_event(
        "coord-tip-trigger",
        InteractionEvent::PointerEnter,
        10.0,
        10.0,
        0,
        false,
    );
    h.pointer_event(
        "coord-tip-trigger",
        InteractionEvent::PointerLeave,
        80.0,
        80.0,
        0,
        false,
    );
    assert!(
        h.maybe_find("coord-tip-bubble").is_some(),
        "pointer leave must not close Tooltip while trigger remains focused"
    );
    h.blur("coord-tip-trigger");
    assert!(h.maybe_find("coord-tip-bubble").is_none());

    // Hover opens; focus + blur must NOT close while still hovered; Escape closes immediately.
    h.pointer_event(
        "coord-tip-trigger",
        InteractionEvent::PointerEnter,
        10.0,
        10.0,
        0,
        false,
    );
    assert!(h.maybe_find("coord-tip-bubble").is_some());
    h.focus("coord-tip-trigger");
    h.blur("coord-tip-trigger");
    assert!(
        h.maybe_find("coord-tip-bubble").is_some(),
        "blur must not close Tooltip while pointer remains hovered"
    );
    h.keydown("coord-tip-trigger", "Escape", false);
    assert!(
        h.maybe_find("coord-tip-bubble").is_none(),
        "Escape must dismiss Tooltip immediately even while hovered"
    );
}

// ---------------------------------------------------------------------------
// 4. SplitPane & BottomSheet drift-free drag and prop sync
// ---------------------------------------------------------------------------

fn drift_and_prop_sync_app() -> impl View {
    let collapsible = Signal::new(true);
    let dismissible = Signal::new(true);

    let sp = SplitPane::builder()
        .test_id("drift-sp")
        .orientation(Orientation::Horizontal)
        .container_size(806.0)
        .divider_size(6.0)
        .initial_ratio(0.5)
        .min_primary(SplitBound::Pixels(200.0))
        .max_primary(SplitBound::Pixels(500.0))
        .min_secondary(SplitBound::Pixels(200.0))
        .collapsible(collapsible)
        .primary(AnyView::new(Text("P")))
        .secondary(AnyView::new(Text("S")))
        .build();
    let disable_collapse = Node::new()
        .test_id("disable-collapse")
        .on_press(move |_| collapsible.set(false))
        .child(Text("DisableCollapse"));
    let bs = BottomSheet::builder()
        .test_id("drift-bs")
        .open(true)
        .detents(vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full])
        .initial_detent(1)
        .viewport_height(800.0)
        .dismissible(dismissible)
        .children(ChildrenFn::new(|| AnyView::new(Text("Body"))))
        .build();
    let disable_dismiss = Node::new()
        .test_id("disable-dismiss")
        .on_press(move |_| dismissible.set(false))
        .child(Text("DisableDismiss"));

    ThemeProvider::builder()
        .theme(Theme::LIGHT)
        .children(AnyView::new(
            Col::builder()
                .children(AnyView::new((sp, disable_collapse, bs, disable_dismiss)))
                .build(),
        ))
        .build()
}

#[test]
fn split_pane_and_bottom_sheet_are_drift_free_and_sync_props() {
    let mut h = UiHarness::new(drift_and_prop_sync_app);

    // SplitPane starts at 400px (max 500px). Drag +200px past max (cursor at 600),
    // then drag back -50px (cursor at 550): must stay pinned at 500px (zero drift!),
    // NOT immediately drop to 450px!
    h.pointer_event(
        "drift-sp-divider",
        InteractionEvent::PointerDown,
        400.0,
        20.0,
        1,
        true,
    );
    h.pointer_event(
        "drift-sp-divider",
        InteractionEvent::PointerMove,
        600.0,
        20.0,
        1,
        true,
    );
    assert_eq!(h.raw_str(h.find("drift-sp-divider"), "ariaValueNow"), Some("62.5")); // 500 / 800
    h.pointer_event(
        "drift-sp-divider",
        InteractionEvent::PointerMove,
        550.0,
        20.0,
        1,
        true,
    );
    assert_eq!(
        h.raw_str(h.find("drift-sp-divider"), "ariaValueNow"),
        Some("62.5"),
        "dragging back while still past max_primary must remain clamped without drift"
    );
    h.pointer_event(
        "drift-sp-divider",
        InteractionEvent::PointerUp,
        550.0,
        20.0,
        0,
        true,
    );

    // Collapse then flip `collapsible` prop to `false` -> sync_config uncollapses immediately!
    h.keydown("drift-sp-divider", "Enter", false);
    assert_eq!(
        h.raw_str(h.find("drift-sp-primary"), "data-collapsed"),
        Some("true")
    );
    h.press("disable-collapse");
    assert_eq!(
        h.raw_str(h.find("drift-sp-primary"), "data-collapsed"),
        Some("false")
    );

    // BottomSheet: drag upward past Full (0.92) by -500px, then back +80px -> stays at 0.92 (zero drift!).
    h.pointer_event(
        "drift-bs-handle",
        InteractionEvent::PointerDown,
        100.0,
        400.0,
        1,
        true,
    );
    h.pointer_event(
        "drift-bs-handle",
        InteractionEvent::PointerMove,
        100.0,
        -100.0,
        1,
        true,
    );
    assert_eq!(
        h.raw_str(h.find("drift-bs"), "data-detent-fraction"),
        Some("0.92")
    );
    h.pointer_event(
        "drift-bs-handle",
        InteractionEvent::PointerMove,
        100.0,
        -20.0,
        1,
        true,
    );
    assert_eq!(
        h.raw_str(h.find("drift-bs"), "data-detent-fraction"),
        Some("0.92"),
        "BottomSheet drag must remain clamped at Full without drift while cursor stays above top"
    );
    // Drag to an intermediate height (between Half=0.50 and Full=0.92), then deliver an uncaptured
    // move with buttons == 0 -> MUST snap cleanly AND ignore subsequent moves (not stuck dragging!).
    h.pointer_event(
        "drift-bs-handle",
        InteractionEvent::PointerMove,
        100.0,
        260.0,
        1,
        true,
    );
    let mid_frac = h
        .raw_str(h.find("drift-bs"), "data-detent-fraction")
        .map(str::to_owned);
    assert_ne!(mid_frac.as_deref(), Some("0.50"));
    assert_ne!(mid_frac.as_deref(), Some("0.92"));
    h.pointer_event(
        "drift-bs-handle",
        InteractionEvent::PointerMove,
        100.0,
        260.0,
        0,
        false,
    );
    let snapped = h
        .raw_str(h.find("drift-bs"), "data-detent-fraction")
        .map(str::to_owned);
    assert!(
        matches!(snapped.as_deref(), Some("0.50" | "0.92")),
        "uncaptured buttons=0 move must end drag and snap to a detent, got {snapped:?}"
    );
    // Subsequent move without PointerDown must be ignored because drag ended.
    h.pointer_event(
        "drift-bs-handle",
        InteractionEvent::PointerMove,
        100.0,
        100.0,
        1,
        true,
    );
    assert_eq!(
        h.raw_str(h.find("drift-bs"), "data-detent-fraction"),
        snapped.as_deref(),
        "subsequent PointerMove after uncaptured end_drag must not move the sheet"
    );

    // Chorded non-primary PointerUp (button = 2) mid-drag must NOT abort an active primary drag.
    h.pointer_event(
        "drift-bs-handle",
        InteractionEvent::PointerDown,
        100.0,
        400.0,
        1,
        true,
    );
    h.pointer_event_button(
        "drift-bs-handle",
        InteractionEvent::PointerUp,
        100.0,
        400.0,
        2,
        1,
        true,
    );
    h.pointer_event(
        "drift-bs-handle",
        InteractionEvent::PointerMove,
        100.0,
        250.0,
        1,
        true,
    );
    assert_ne!(
        h.raw_str(h.find("drift-bs"), "data-detent-fraction"),
        snapped.as_deref(),
        "chorded right-button PointerUp must not terminate active primary BottomSheet drag"
    );
    h.pointer_event(
        "drift-bs-handle",
        InteractionEvent::PointerUp,
        100.0,
        250.0,
        0,
        true,
    );

    // Flipping `dismissible` prop to `false` syncs into state so Escape does NOT dismiss.
    h.press("disable-dismiss");
    h.keydown("drift-bs-handle", "Escape", false);
    assert!(
        h.maybe_find("drift-bs").is_some(),
        "disabling `dismissible` prop must sync into BottomSheetState"
    );
}

// ---------------------------------------------------------------------------
// 5. VirtualList repeated programmatic scroll after user scroll
// ---------------------------------------------------------------------------

fn virtual_list_seq_reset_app() -> impl View {
    let ctrl = VirtualListController::new(VirtualListControllerConfig {
        item_count: 200,
        item_size_estimate: 40.0,
        fixed_item_size: Some(40.0),
        ..VirtualListControllerConfig::default()
    });

    let btn1 = Node::new()
        .test_id("vl-seq-1")
        .on_press(move |_| {
            ctrl.scroll_to_offset(800.0);
        })
        .child(Text("Seq1"));
    let vl = VirtualList::builder()
        .test_id("reset-vl")
        .controller(ctrl)
        .viewport_override(200.0f32)
        .render_item(Callback::new(|idx: usize| AnyView::new(Text(format!("R{idx}")))))
        .build();

    ThemeProvider::builder()
        .theme(Theme::LIGHT)
        .children(AnyView::new(
            Col::builder().children(AnyView::new((btn1, vl))).build(),
        ))
        .build()
}

#[test]
fn virtual_list_scroll_seq_resets_when_zero_so_one_zero_one_retriggers_jump() {
    let mut h = UiHarness::new(virtual_list_seq_reset_app);
    // 1. Trigger programmatic scroll to y=800 (Item 20 visible).
    h.press("vl-seq-1");
    assert!(h.maybe_find("reset-vl-item-20").is_some());
    // Hosts report the position they jumped to. Until then, a report of the old one is taken as sent before the jump.
    h.scroll("reset-vl", 800.0);
    // 2. Simulate user scrolling back to 0.
    h.scroll("reset-vl", 0.0);
    assert!(h.maybe_find("reset-vl-item-0").is_some());
    // 3. Re-trigger programmatic scroll to y=800 -> MUST jump to y=800 again!
    h.press("vl-seq-1");
    assert!(
        h.maybe_find("reset-vl-item-20").is_some(),
        "VirtualList controller must re-trigger programmatic scroll jump to same offset after user scroll"
    );
}

// ---------------------------------------------------------------------------
// 6. Round-2 regressions: header Escape, collapsed SplitPane jitter, chorded
//    PointerUp, Tooltip same-batch Escape, empty id fallback, scroll reversal
// ---------------------------------------------------------------------------

fn round2_ui_regression_app() -> impl View {
    let dlg_open = Signal::new(true);
    let today = CalendarDate::new(2026, 6, 15).expect("valid date");

    let dlg = Dialog::builder()
        .open(dlg_open)
        .id("")
        .test_id("r2-outer-dialog")
        .on_close(move |()| dlg_open.set(false))
        .children(ChildrenFn::new(move || {
            AnyView::new(view! {
                DatePicker(
                    default_open: true,
                    today: today,
                    test_id: "r2-dp",
                )
                Disclosure(
                    id: "",
                    test_id: "r2-disc",
                    summary: "Details",
                ) {
                    Text("Body")
                }
                Tooltip(
                    test_id: "r2-tip",
                    content: "Tip body",
                    trigger: nativeview_ui::TooltipTrigger::Wrapper,
                    open_delay_ms: 0u32,
                ) {
                    Text("Trigger")
                }
            })
        }))
        .build();

    let sp = SplitPane::builder()
        .test_id("r2-sp")
        .initial_ratio(0.5)
        .container_size(1000.0)
        .min_primary(SplitBound::Pixels(120.0))
        .min_secondary(SplitBound::Pixels(120.0))
        .collapsible(true)
        .primary(AnyView::new(Text("P")))
        .secondary(AnyView::new(Text("S")))
        .build();

    ThemeProvider::builder()
        .theme(Theme::LIGHT)
        .children(AnyView::new(
            Col::builder().children(AnyView::new((dlg, sp))).build(),
        ))
        .build()
}

#[test]
fn round2_header_escape_collapsed_jitter_chorded_up_tooltip_batch_and_empty_id() {
    let mut h = UiHarness::new(round2_ui_regression_app);

    // P2-4: empty id: "" falls back to non-empty generated base_id on Dialog & Disclosure.
    assert!(
        h.raw_str(h.find("r2-outer-dialog"), "id")
            .is_some_and(|s| !s.is_empty())
    );
    assert!(
        h.raw_str(h.find("r2-disc"), "id")
            .is_some_and(|s| !s.is_empty())
    );

    // P1-1: Escape from DatePicker header prev-month button closes calendar WITHOUT dismissing Dialog.
    assert!(h.maybe_find("r2-dp-dialog").is_some());
    h.keydown("r2-dp-prev-month", "Escape", false);
    assert!(
        h.maybe_find("r2-dp-dialog").is_none(),
        "Escape from calendar header button must close DatePicker"
    );
    assert!(
        h.maybe_find("r2-outer-dialog").is_some(),
        "Escape from calendar header button must stop propagation and not dismiss outer Dialog"
    );

    // P2-4: Same-batch PointerEnter + Escape on Tooltip closes it and never leaks Escape to Dialog.
    {
        let tip_tid = "r2-tip-trigger";
        let tip_id = h.find(tip_tid);
        let mut batch = nativeview_abi::EventBatchBuf::new();
        let ts1 = nativeview_abi::TimestampUs(h.next_ts());
        batch.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 0, pointer_type: nativeview_abi::NV_POINTER_TYPE_MOUSE, flags: nativeview_abi::EventFlags::NO_BUBBLE, ..nativeview_abi::PointerEventInput::at(nativeview_abi::SurfaceId::ROOT, tip_id, ts1, InteractionEvent::PointerEnter, 10.0, 10.0) });
        h.push_keydown(&mut batch, tip_tid, "Escape", false);
        h.dispatch(&batch);
    }
    assert!(h.maybe_find("r2-tip-bubble").is_none());
    assert!(
        h.maybe_find("r2-outer-dialog").is_some(),
        "same-batch Tooltip PointerEnter + Escape must stop propagation and keep outer Dialog open"
    );

    // P1-2: a click on a collapsed SplitPane with <= 2px of jitter opens nothing and loses no ratio.
    h.keydown("r2-sp-divider", "Enter", false);
    assert_eq!(
        h.raw_str(h.find("r2-sp-primary"), "data-collapsed"),
        Some("true")
    );
    h.pointer_event(
        "r2-sp-divider",
        InteractionEvent::PointerDown,
        100.0,
        20.0,
        1,
        true,
    );
    h.pointer_event(
        "r2-sp-divider",
        InteractionEvent::PointerMove,
        101.0,
        20.0,
        1,
        true,
    );
    h.pointer_event(
        "r2-sp-divider",
        InteractionEvent::PointerUp,
        101.0,
        20.0,
        0,
        true,
    );
    h.press("r2-sp-divider");
    assert_eq!(
        h.raw_str(h.find("r2-sp-primary"), "data-collapsed"),
        Some("true")
    );
    h.keydown("r2-sp-divider", "Enter", false);
    assert_eq!(
        h.raw_str(h.find("r2-sp-divider"), "ariaValueNow"),
        Some("50"),
        "Enter must restore the saved 50% ratio after a click with 1px of jitter"
    );

    // P2-1: Chorded right-button PointerUp mid-drag must not abort active SplitPane primary drag.
    h.pointer_event(
        "r2-sp-divider",
        InteractionEvent::PointerDown,
        500.0,
        20.0,
        1,
        true,
    );
    h.pointer_event_button(
        "r2-sp-divider",
        InteractionEvent::PointerUp,
        500.0,
        20.0,
        2,
        1,
        true,
    );
    h.pointer_event(
        "r2-sp-divider",
        InteractionEvent::PointerMove,
        600.0,
        20.0,
        1,
        true,
    );
    assert_eq!(
        h.raw_str(h.find("r2-sp-divider"), "ariaValueNow"),
        Some("60.1"),
        "chorded non-primary PointerUp must not abort primary SplitPane drag"
    );
    h.pointer_event(
        "r2-sp-divider",
        InteractionEvent::PointerUp,
        600.0,
        20.0,
        0,
        true,
    );

    // P2-2: SheetState::update_drag_2d resets extent when reversing below scroll_top.
    let mut bs = SheetState::new(
        SheetEdge::Bottom,
        &[SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
        1,
        800.0,
    )
    .with_open_immediate(true);
    bs.begin_drag(false);
    let _ = bs.update_drag_2d(nativeview_tables::LayoutDirection::Ltr, 0.0, 200.0, 100.0);
    assert!(bs.extent_fraction() < 0.5);
    let handoff = bs.update_drag_2d(nativeview_tables::LayoutDirection::Ltr, 0.0, 50.0, 100.0);
    assert!(matches!(handoff, DragHandoff::InnerScroll { .. }));
    assert!(
        (bs.extent_fraction() - 0.5).abs() < 1e-4,
        "reversing total_dy back below inner_scroll_top must reset extent_fraction to start"
    );
}
