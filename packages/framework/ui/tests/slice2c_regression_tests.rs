//! Regression tests covering Slice 2C review fixes:
//! - Deterministic `ScopeId`-scoped unique IDs across multiple unnamed component instances
//! - Calendar single-step keyboard navigation (`ArrowRight` +1 day, not +2), `DateRangePicker`
//!   single-Enter anchor set, guarded hover & `onpointerleave` clearing, and nested `Escape`
//!   stop-propagation isolation inside an open `Dialog`
//! - `Combobox` closed single-select label display, `tab_index: -1` on listbox, and nested `Escape`
//! - `Tooltip` hover + keyboard focus coordination
//! - Drift-free pointer drags & live prop synchronization on `SplitPane` and `BottomSheet`
//! - `VirtualList` `scroll_seq` `1 -> 0 -> 1` reset

mod common;

use std::collections::HashSet;

use common::UiHarness;
use dioxus_core::Callback;
use nve_abi::InteractionEvent;
use nve_dioxus::prelude::*;
use nve_i18n::CalendarDate;
use nve_store::NodeId;
use nve_tables::tables::{DebugId, Overlay};
use nve_ui::prelude::*;
use nve_ui::{Orientation, RowHeights, VirtualList};

// ---------------------------------------------------------------------------
// 1. Multi-instance unnamed controls produce distinct DOM / anchor / ARIA IDs
// ---------------------------------------------------------------------------

#[component]
fn MultiUnnamedInstancesApp() -> Element {
    let opts = vec![
        ComboboxOption::new("a", "Alpha"),
        ComboboxOption::new("b", "Beta"),
    ];
    let today = CalendarDate::new(2026, 6, 15).expect("valid date");
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            Col {
                Popover { open: true, trigger_label: "P1", text { "One" } }
                Popover { open: true, trigger_label: "P2", text { "Two" } }
                Combobox { options: opts.clone(), label: Some("C1".to_owned()) }
                Combobox { options: opts, label: Some("C2".to_owned()) }
                Tooltip { open: Some(true), content: "T1", text { "Hover1" } }
                Tooltip { open: Some(true), content: "T2", text { "Hover2" } }
                DatePicker { default_open: true, today: Some(today), label: Some("D1".to_owned()) }
                DatePicker { default_open: true, today: Some(today), label: Some("D2".to_owned()) }
                Input { label: Some("I1".to_owned()), helper_text: Some("H1".to_owned()) }
                Input { label: Some("I2".to_owned()), helper_text: Some("H2".to_owned()) }
                TabsRoot {
                    default_value: "x".to_owned(),
                    TabList {
                        TabTrigger { value: "x".to_owned(), text { "X1" } }
                    }
                    TabPanel { value: "x".to_owned(), text { "PX1" } }
                }
                TabsRoot {
                    default_value: "x".to_owned(),
                    TabList {
                        TabTrigger { value: "x".to_owned(), text { "X2" } }
                    }
                    TabPanel { value: "x".to_owned(), text { "PX2" } }
                }
            }
        }
    }
}

#[test]
fn unnamed_multi_instance_controls_have_distinct_dom_and_aria_ids() {
    let h = UiHarness::new(MultiUnnamedInstancesApp);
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

#[component]
fn NestedPopupsInDialogApp() -> Element {
    let mut dlg_open = use_signal(|| true);
    let mut outer_escapes = use_signal(|| 0u32);
    let today = CalendarDate::new(2026, 6, 15).expect("valid date");
    let opts = vec![
        ComboboxOption::new("rust", "Rust (Native + WASM)"),
        ComboboxOption::new("swift", "SwiftUI / AppKit Host"),
    ];
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            view {
                onkeydown: move |ev: KeyEvent| {
                    if matches!(ev.data().key.as_str(), "Escape" | "Esc") {
                        outer_escapes += 1;
                    }
                },
                Dialog {
                    open: dlg_open(),
                    test_id: "outer-dlg",
                    on_open_change: move |next: bool| dlg_open.set(next),
                    Col {
                        Combobox {
                            test_id: "nested-cb",
                            options: opts,
                            selected: vec!["rust".to_owned()],
                            multi: false,
                        }
                        DatePicker {
                            test_id: "nested-dp",
                            today: Some(today),
                            default_open: true,
                        }
                        DateRangePicker {
                            test_id: "nested-drp",
                            today: Some(today),
                            default_open: true,
                        }
                    }
                }
                text { test_id: "nested-status", "{dlg_open}|{outer_escapes}" }
            }
        }
    }
}

#[test]
fn calendar_single_step_nav_range_hover_leave_and_nested_escape_isolation() {
    let mut h = UiHarness::new(NestedPopupsInDialogApp);

    // 1. Combobox closed single-select input shows selected option's label!
    let cb_input = h.find("nested-cb-input");
    assert_eq!(h.raw_str(cb_input, "value"), Some("Rust (Native + WASM)"));
    // Open Combobox -> listbox has tab_index == -1; Escape closes ONLY Combobox, NOT Dialog!
    h.press("nested-cb-input");
    let lb = h.find("nested-cb-listbox");
    assert_eq!(h.raw_str(lb, "tabIndex"), Some("-1"));
    h.keydown("nested-cb-input", "Escape", false);
    assert!(h.maybe_find("nested-cb-listbox").is_none());
    assert!(h.maybe_find("outer-dlg").is_some(), "Dialog must remain open after Combobox Escape");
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
    // Escape on day cell closes ONLY DatePicker, NOT enclosing Dialog!
    h.keydown("nested-dp-cell-2026-06-16", "Escape", false);
    assert!(h.maybe_find("nested-dp-dialog").is_none());
    assert!(h.maybe_find("outer-dlg").is_some(), "Dialog must remain open after DatePicker Escape");

    // 3. DateRangePicker: hover BEFORE anchor does not highlight range; Enter sets anchor and stays open!
    h.pointer_event("nested-drp-cell-2026-06-18", InteractionEvent::PointerEnter, 10.0, 10.0, 0, false);
    assert_eq!(
        h.raw_str(h.find("nested-drp-cell-2026-06-18"), "data-range-end"),
        Some("false")
    );
    h.keydown("nested-drp-cell-2026-06-15", "Enter", false);
    assert!(
        h.maybe_find("nested-drp-dialog").is_some(),
        "First Enter on DateRangePicker cell must set anchor and STAY OPEN (no double-fire)"
    );
    h.pointer_event("nested-drp-cell-2026-06-18", InteractionEvent::PointerEnter, 10.0, 10.0, 0, false);
    assert_eq!(
        h.raw_str(h.find("nested-drp-cell-2026-06-18"), "data-range-end"),
        Some("true")
    );
    // PointerLeave on grid clears stale hover preview back to [anchor, focused] (June 15).
    h.pointer_event("nested-drp-grid", InteractionEvent::PointerLeave, 0.0, 0.0, 0, false);
    assert_eq!(
        h.raw_str(h.find("nested-drp-cell-2026-06-18"), "data-range-end"),
        Some("false"),
        "Leaving calendar grid must clear stale hover preview"
    );
    // Escape on DateRangePicker grid closes ONLY DateRangePicker, NOT enclosing Dialog!
    h.keydown("nested-drp-grid", "Escape", false);
    assert!(h.maybe_find("nested-drp-dialog").is_none());
    assert!(h.maybe_find("outer-dlg").is_some());

    // 4. Now Escape on closed Combobox bubbles cleanly and closes enclosing Dialog!
    h.keydown("nested-cb-input", "Escape", false);
    assert!(h.maybe_find("outer-dlg").is_none());
    assert_eq!(h.text_of("nested-status"), "false|0");
}

// ---------------------------------------------------------------------------
// 3. Tooltip hover + focus coordination
// ---------------------------------------------------------------------------

#[component]
fn TooltipCoordApp() -> Element {
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            Tooltip {
                test_id: "coord-tip",
                content: "Coordinated hint",
                text { "Target" }
            }
        }
    }
}

#[test]
fn tooltip_keeps_open_until_both_hover_and_focus_end_and_escape_dismisses() {
    let mut h = UiHarness::new(TooltipCoordApp);
    assert!(h.maybe_find("coord-tip-bubble").is_none());

    // Focus opens; pointer enter + leave must NOT close while still focused; blur closes.
    h.focus("coord-tip-trigger");
    assert!(h.maybe_find("coord-tip-bubble").is_some());
    h.pointer_event("coord-tip-trigger", InteractionEvent::PointerEnter, 10.0, 10.0, 0, false);
    h.pointer_event("coord-tip-trigger", InteractionEvent::PointerLeave, 80.0, 80.0, 0, false);
    assert!(
        h.maybe_find("coord-tip-bubble").is_some(),
        "pointer leave must not close Tooltip while trigger remains focused"
    );
    h.blur("coord-tip-trigger");
    assert!(h.maybe_find("coord-tip-bubble").is_none());

    // Hover opens; focus + blur must NOT close while still hovered; Escape closes immediately.
    h.pointer_event("coord-tip-trigger", InteractionEvent::PointerEnter, 10.0, 10.0, 0, false);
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

#[component]
fn DriftAndPropSyncApp() -> Element {
    let mut collapsible = use_signal(|| true);
    let mut dismissible = use_signal(|| true);
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            Col {
                SplitPane {
                    test_id: "drift-sp",
                    orientation: Orientation::Horizontal,
                    container_size: 806.0,
                    divider_size: 6.0,
                    initial_ratio: 0.5,
                    min_primary: SplitBound::Pixels(200.0),
                    max_primary: Some(SplitBound::Pixels(500.0)),
                    min_secondary: SplitBound::Pixels(200.0),
                    collapsible: collapsible(),
                    primary: rsx! { text { "P" } },
                    secondary: rsx! { text { "S" } },
                }
                pressable {
                    test_id: "disable-collapse",
                    onpress: move |_| collapsible.set(false),
                    text { "DisableCollapse" }
                }
                BottomSheet {
                    test_id: "drift-bs",
                    open: true,
                    detents: vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
                    initial_detent: 1,
                    viewport_height: 800.0,
                    dismissible: dismissible(),
                    text { "Body" }
                }
                pressable {
                    test_id: "disable-dismiss",
                    onpress: move |_| dismissible.set(false),
                    text { "DisableDismiss" }
                }
            }
        }
    }
}

#[test]
fn split_pane_and_bottom_sheet_are_drift_free_and_sync_props() {
    let mut h = UiHarness::new(DriftAndPropSyncApp);

    // SplitPane starts at 400px (max 500px). Drag +200px past max (cursor at 600),
    // then drag back -50px (cursor at 550): must stay pinned at 500px (zero drift!),
    // NOT immediately drop to 450px!
    h.pointer_event("drift-sp-divider", InteractionEvent::PointerDown, 400.0, 20.0, 1, true);
    h.pointer_event("drift-sp-divider", InteractionEvent::PointerMove, 600.0, 20.0, 1, true);
    assert_eq!(h.raw_str(h.find("drift-sp-divider"), "ariaValueNow"), Some("63")); // 500/800 = 62.5 -> 63
    h.pointer_event("drift-sp-divider", InteractionEvent::PointerMove, 550.0, 20.0, 1, true);
    assert_eq!(
        h.raw_str(h.find("drift-sp-divider"), "ariaValueNow"),
        Some("63"),
        "dragging back while still past max_primary must remain clamped without drift"
    );
    h.pointer_event("drift-sp-divider", InteractionEvent::PointerUp, 550.0, 20.0, 0, true);

    // Collapse then flip `collapsible` prop to `false` -> sync_config uncollapses immediately!
    h.keydown("drift-sp-divider", "Enter", false);
    assert_eq!(h.raw_str(h.find("drift-sp-primary"), "data-collapsed"), Some("true"));
    h.press("disable-collapse");
    assert_eq!(h.raw_str(h.find("drift-sp-primary"), "data-collapsed"), Some("false"));

    // BottomSheet: drag upward past Full (0.92) by -500px, then back +80px -> stays at 0.92 (zero drift!).
    h.pointer_event("drift-bs-handle", InteractionEvent::PointerDown, 100.0, 400.0, 1, true);
    h.pointer_event("drift-bs-handle", InteractionEvent::PointerMove, 100.0, -100.0, 1, true);
    assert_eq!(h.raw_str(h.find("drift-bs"), "data-detent-fraction"), Some("0.92"));
    h.pointer_event("drift-bs-handle", InteractionEvent::PointerMove, 100.0, -20.0, 1, true);
    assert_eq!(
        h.raw_str(h.find("drift-bs"), "data-detent-fraction"),
        Some("0.92"),
        "BottomSheet drag must remain clamped at Full without drift while cursor stays above top"
    );
    // Uncaptured move with buttons == 0 must end drag cleanly without getting stuck!
    h.pointer_event("drift-bs-handle", InteractionEvent::PointerMove, 100.0, -20.0, 0, false);

    // Flipping `dismissible` prop to `false` syncs into state so Escape does NOT dismiss.
    h.press("disable-dismiss");
    h.keydown("drift-bs-handle", "Escape", false);
    assert!(
        h.maybe_find("drift-bs").is_some(),
        "disabling `dismissible` prop must sync into BottomSheetState"
    );
}

// ---------------------------------------------------------------------------
// 5. VirtualList scroll_seq 1 -> 0 -> 1 reset
// ---------------------------------------------------------------------------

#[component]
fn VirtualListSeqResetApp() -> Element {
    let heights = use_signal(|| RowHeights::uniform(200, 40));
    let mut seq = use_signal(|| 0u32);
    let mut target = use_signal(|| 0.0f32);
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            Col {
                pressable {
                    test_id: "vl-seq-1",
                    onpress: move |_| {
                        target.set(800.0);
                        seq.set(1);
                    },
                    text { "Seq1" }
                }
                pressable {
                    test_id: "vl-seq-0",
                    onpress: move |_| seq.set(0),
                    text { "Seq0" }
                }
                VirtualList {
                    test_id: "reset-vl",
                    heights: heights,
                    viewport_height: 200.0,
                    scroll_to_offset: Some(target()),
                    scroll_seq: seq(),
                    render_row: Callback::new(|(idx, _): (usize, bool)| rsx! { text { "R{idx}" } }),
                }
            }
        }
    }
}

#[test]
fn virtual_list_scroll_seq_resets_when_zero_so_one_zero_one_retriggers_jump() {
    let mut h = UiHarness::new(VirtualListSeqResetApp);
    // 1. Trigger seq=1 -> jumps to y=800 (Row 20 visible).
    h.press("vl-seq-1");
    assert!(h.maybe_find("reset-vl-row-20").is_some());
    // 2. Simulate user scrolling back to 0 and parent resetting scroll_seq to 0.
    h.scroll("reset-vl", 0.0);
    assert!(h.maybe_find("reset-vl-row-0").is_some());
    h.press("vl-seq-0");
    // 3. Re-trigger seq=1 -> MUST jump to y=800 again!
    h.press("vl-seq-1");
    assert!(
        h.maybe_find("reset-vl-row-20").is_some(),
        "VirtualList scroll_seq 1 -> 0 -> 1 must re-trigger programmatic scroll jump"
    );
}
