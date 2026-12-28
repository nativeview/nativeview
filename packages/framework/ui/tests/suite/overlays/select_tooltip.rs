//! Headless end-to-end coverage for `Select` (listbox popup, Unicode typeahead, focus-safe
//! options) and `Tooltip` (`aria-describedby` on the real focusable control, disabled triggers).

use crate::common;

use common::UiHarness;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_tables::tables::PointerEvents;
use nativeview_ui::{
    Button, Checkbox, HoverCardGroup, Input, ListOption, Select, Theme, ThemeProvider, Tooltip,
    TooltipGroup, TooltipTrigger,
};
use nativeview_view::{component, view, Text, View};

#[component]
fn SelectApp() -> impl View {
    let lang = LocalSignal::new(Option::<String>::None);
    let changes = Signal::new(0u32);
    let options = vec![
        ListOption::new("rust", "Rust"),
        ListOption::new("ruby", "Ruby"),
        ListOption::new("ru", "Русский"),
        ListOption::new("el", "Ελληνικά"),
        ListOption::new("zig", "Zig").disabled(true),
        ListOption::new("swift", "Swift"),
    ];
    let lang_out = Text(move || lang.get().unwrap_or_default()).test_id("lang-out");
    let lang_changes = Text(move || changes.get().to_string()).test_id("lang-changes");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            {lang_out}
            {lang_changes}
            Select(
                test_id: "lang",
                label: "Language",
                options: options,
                value: move || lang.get(),
                on_change: move |v: String| {
                    lang.set(Some(v));
                    changes.update(|c| *c += 1);
                },
            )
            Button(test_id: "set-swift", on_press: move |()| lang.set(Some("swift".into()))) { "swift" }
            Button(test_id: "set-zig", on_press: move |()| lang.set(Some("zig".into()))) { "zig" }
        }
    }
}

fn active_descendant(h: &UiHarness) -> Option<String> {
    h.raw_str(h.find("lang-trigger"), "ariaActiveDescendant")
        .map(str::to_owned)
}

#[test]
fn select_listbox_popup_typeahead_and_selection() {
    let mut h = UiHarness::new(|| SelectApp::builder().build());
    let trigger = h.find("lang-trigger");
    assert_eq!(h.raw_str(trigger, "accessibilityRole"), Some("combobox"));
    assert_eq!(h.raw_str(trigger, "ariaHasPopup"), Some("listbox"));
    assert_eq!(h.raw_str(trigger, "ariaExpanded"), Some("false"));
    assert_eq!(
        h.raw_str(trigger, "ariaControls"),
        None,
        "no dangling IDREF while closed"
    );
    assert!(
        h.maybe_find("lang-option-rust").is_none(),
        "closed listbox renders no options"
    );

    h.keydown("lang-trigger", "ArrowDown", false);
    assert_eq!(
        h.raw_str(h.find("lang-trigger"), "ariaExpanded"),
        Some("true")
    );
    assert_eq!(
        h.raw_str(h.find("lang-trigger"), "ariaControls"),
        Some("lang-listbox")
    );
    assert_eq!(
        h.raw_str(h.find("lang-listbox"), "accessibilityRole"),
        Some("listbox")
    );
    let rust = h.find("lang-option-rust");
    assert_eq!(h.raw_str(rust, "accessibilityRole"), Some("option"));
    assert_eq!(
        h.raw_str(rust, "id"),
        Some("lang-opt0"),
        "DOM ids are index-based, value-safe"
    );
    assert!(h
        .surface
        .store()
        .row::<nativeview_tables::tables::Interaction>(rust)
        .keep_focus_on_press());

    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt0"));
    h.keydown("lang-trigger", "r", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt1"));
    h.keydown("lang-trigger", "r", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt0"));
    h.keydown("lang-trigger", "Escape", false);
    assert!(!h.last_close_request);
    h.keydown("lang-trigger", "Escape", false);
    assert!(h.last_close_request);
    h.keydown("lang-trigger", "ArrowDown", false);
    h.keydown("lang-trigger", "s", false);
    h.keydown("lang-trigger", "w", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt5"));
    h.keydown("lang-trigger", "Escape", false);
    h.keydown("lang-trigger", "ArrowDown", false);
    h.keydown("lang-trigger", "ε", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt3"));
    h.keydown("lang-trigger", "Escape", false);
    h.keydown("lang-trigger", "ArrowDown", false);
    h.keydown("lang-trigger", "р", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt2"));
    h.pointer_event(
        "lang-option-zig",
        nativeview_abi::InteractionEvent::PointerEnter,
        1.0,
        1.0,
        0,
        false,
    );
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt2"));
    h.pointer_event(
        "lang-option-swift",
        nativeview_abi::InteractionEvent::PointerEnter,
        1.0,
        1.0,
        0,
        false,
    );
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt5"));
    h.pointer_event(
        "lang-option-ru",
        nativeview_abi::InteractionEvent::PointerEnter,
        1.0,
        1.0,
        0,
        false,
    );
    h.keydown("lang-trigger", "Shift", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt2"));
    h.keydown("lang-trigger", "Tab", false);
    assert_eq!(h.text_of("lang-out"), "ru");
    assert_eq!(
        h.raw_str(h.find("lang-trigger"), "ariaExpanded"),
        Some("false")
    );

    h.keydown("lang-trigger", "ArrowDown", false);
    h.keydown("lang-trigger", "ArrowDown", false);
    h.keydown("lang-trigger", "Escape", false);
    assert_eq!(
        h.raw_str(h.find("lang-trigger"), "ariaExpanded"),
        Some("false")
    );
    assert_eq!(h.text_of("lang-out"), "ru", "Escape never commits");
    h.keydown("lang-trigger", "ArrowDown", false);
    h.keydown("lang-trigger", "End", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt5"));
    h.keydown("lang-trigger", "ArrowUp", false);
    assert_eq!(
        active_descendant(&h).as_deref(),
        Some("lang-opt3"),
        "skips disabled zig"
    );
    h.keydown("lang-trigger", "Enter", false);
    assert_eq!(h.text_of("lang-out"), "el");
    h.keydown("lang-trigger", "s", false);
    assert_eq!(h.text_of("lang-out"), "swift");
    assert_eq!(
        h.raw_str(h.find("lang-trigger"), "ariaExpanded"),
        Some("false")
    );

    h.press("lang-trigger");
    assert_eq!(
        h.raw_str(h.find("lang-trigger"), "ariaExpanded"),
        Some("true")
    );
    h.press("lang-option-zig");
    assert_eq!(h.text_of("lang-out"), "swift");
    h.press("lang-option-el");
    assert_eq!(h.text_of("lang-out"), "el");
    assert_eq!(
        h.raw_str(h.find("lang-trigger"), "ariaExpanded"),
        Some("false")
    );

    let before = h.text_of("lang-changes");
    h.keydown("lang-trigger", "Enter", false);
    h.keydown("lang-trigger", "Enter", false);
    assert_eq!(h.text_of("lang-changes"), before);

    h.press("set-swift");
    assert_eq!(h.text_of("lang-value"), "Swift");
    h.press("set-zig");
    assert_eq!(h.text_of("lang-value"), "Zig");
}

#[component]
fn TooltipApp() -> impl View {
    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Tooltip(test_id: "tip", content: "Copies the ABI hash") {
                Button(test_id: "copy") { "Copy" }
            }
            Tooltip(test_id: "tip-input", content: "Lowercase only") {
                Input(test_id: "name", label: "Name", helper_text: "Shown publicly", value: "")
            }
            Tooltip(
                test_id: "tip-off",
                content: "Unavailable offline",
                trigger: TooltipTrigger::Wrapper,
            ) {
                Button(test_id: "sync", disabled: true) { "Sync" }
            }
            Checkbox(test_id: "lonely", disabled: true, label: "Standalone disabled")
        }
    }
}

fn described_by(h: &UiHarness, tid: &str) -> Option<String> {
    h.raw_str(h.find(tid), "ariaDescribedBy").map(str::to_owned)
}

/// `[INV:tooltip-focusable-describedby]`: the open tooltip describes the real focusable control
/// (merged with its own descriptions), never a non-focusable wrapper.
#[test]
fn tooltip_describes_the_focusable_control_and_handles_disabled_triggers() {
    let mut h = UiHarness::new(|| TooltipApp::builder().build());
    assert_eq!(described_by(&h, "copy"), None);
    assert!(h.maybe_find("tip-bubble").is_none());

    h.focus("copy");
    assert_eq!(described_by(&h, "copy").as_deref(), Some("tip-bubble"));
    assert_eq!(
        h.raw_str(h.find("tip-bubble"), "accessibilityRole"),
        Some("tooltip")
    );
    assert_eq!(
        described_by(&h, "tip-trigger"),
        None,
        "wrapper is not a tab stop"
    );

    h.keydown("copy", "Escape", false);
    assert!(h.maybe_find("tip-bubble").is_none());
    h.blur("copy");
    assert_eq!(described_by(&h, "copy"), None);

    h.focus("name");
    let desc = described_by(&h, "name").expect("input describedby");
    let ids: Vec<&str> = desc.split_whitespace().collect();
    assert!(ids.contains(&"tip-input-bubble"), "{desc}");
    assert!(
        ids.iter().any(|id| id.ends_with("-helper")),
        "helper id preserved: {desc}"
    );
    h.blur("name");

    let wrapper = h.find("tip-off-trigger");
    assert_eq!(h.raw_str(wrapper, "tabIndex"), Some("0"));
    assert_eq!(h.pointer_events(h.find("sync")), Some(PointerEvents::None));
    h.focus("tip-off-trigger");
    assert_eq!(
        described_by(&h, "tip-off-trigger").as_deref(),
        Some("tip-off-bubble")
    );
    assert_eq!(described_by(&h, "sync"), None);

    assert_ne!(
        h.pointer_events(h.find("lonely")),
        Some(PointerEvents::None)
    );
    h.blur("tip-off-trigger");

    // IME composing or modified Escape (Ctrl/Alt/Meta/Shift) must NOT dismiss the open tooltip
    // or call `stop_propagation()` in `Tooltip`'s key handler.
    h.focus("copy");
    assert!(h.maybe_find("tip-bubble").is_some());
    let copy_id = h.find("copy");
    let guarded_flags = [
        nativeview_abi::EventFlags::COMPOSING,
        nativeview_abi::EventFlags::MOD_CTRL,
        nativeview_abi::EventFlags::MOD_ALT,
        nativeview_abi::EventFlags::MOD_META,
        nativeview_abi::EventFlags::MOD_SHIFT,
    ];
    for flags in guarded_flags {
        let ts = nativeview_abi::TimestampUs(h.next_ts());
        let mut batch = nativeview_abi::EventBatchBuf::new();
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: nativeview_abi::SurfaceId::ROOT, node: copy_id, timestamp: ts, key: "Escape", code: "", flags, key_code: 0 });
        let _ = h.surface.dispatch_events(batch.as_validated());
        let _ = h.surface.take_close_request();
        assert!(
            h.surface.take_key_outcome().is_unconsumed(),
            "guarded Escape ({flags:?}) must not call stop_propagation"
        );
        h.render();
        assert!(
            h.maybe_find("tip-bubble").is_some(),
            "guarded Escape ({flags:?}) must not dismiss tooltip"
        );
    }
    h.keydown("copy", "Escape", false);
    assert!(!h.last_close_request, "plain Escape consumed by tooltip");
    assert!(h.maybe_find("tip-bubble").is_none());
}

#[component]
fn TooltipToolbarApp() -> impl View {
    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            TooltipGroup(open_delay_ms: 500u32, hover_grace_ms: 100u32, warm_window_ms: 400u32) {
                Tooltip(test_id: "tb-select", content: "Select") {
                    Button(test_id: "btn-select") { "Select" }
                }
                Tooltip(test_id: "tb-frame", content: "Frame") {
                    Button(test_id: "btn-frame") { "Frame" }
                }
                Tooltip(test_id: "tb-rect", content: "Rectangle") {
                    Button(test_id: "btn-rect") { "Rect" }
                }
            }
        }
    }
}

#[test]
fn tooltip_group_handoff_skips_delay_and_marks_instant_while_dismissing_peer() {
    nativeview_primitives::hover_intent::reset_warm_group();
    let mut h = UiHarness::new(|| TooltipToolbarApp::builder().build());

    // Cold hover on first tool: does NOT open immediately (inherits 500ms group delay).
    h.pointer_event(
        "tb-select-trigger",
        nativeview_abi::InteractionEvent::PointerEnter,
        0.0,
        0.0,
        0,
        false,
    );
    assert!(
        h.maybe_find("tb-select-bubble").is_none(),
        "cold hover must wait for open_delay_ms"
    );

    // Open first tool via focus (cold -> Delayed, no data-instant).
    h.focus("btn-select");
    let first = h.find("tb-select-bubble");
    assert_eq!(
        h.raw_str(first, "data-instant"),
        None,
        "cold open must animate (no data-instant)"
    );

    // Leave Select trigger (still open in close grace / active peer) and enter Frame trigger:
    // Frame must open immediately with data-instant="true" and Select must close immediately.
    h.pointer_event(
        "tb-select-trigger",
        nativeview_abi::InteractionEvent::PointerLeave,
        0.0,
        0.0,
        0,
        false,
    );
    h.pointer_event(
        "tb-frame-trigger",
        nativeview_abi::InteractionEvent::PointerEnter,
        0.0,
        0.0,
        0,
        false,
    );
    assert!(
        h.maybe_find("tb-select-bubble").is_none(),
        "previous sibling tooltip must dismiss immediately on handoff"
    );
    let second = h.find("tb-frame-bubble");
    assert_eq!(
        h.raw_str(second, "data-instant"),
        Some("true"),
        "neighbor handoff must skip entrance animation (data-instant=true)"
    );

    // Move directly from Frame to Rectangle without leaving Frame first (enter-before-leave order):
    h.pointer_event(
        "tb-rect-trigger",
        nativeview_abi::InteractionEvent::PointerEnter,
        0.0,
        0.0,
        0,
        false,
    );
    h.pointer_event(
        "tb-frame-trigger",
        nativeview_abi::InteractionEvent::PointerLeave,
        0.0,
        0.0,
        0,
        false,
    );
    assert!(h.maybe_find("tb-frame-bubble").is_none());
    let third = h.find("tb-rect-bubble");
    assert_eq!(h.raw_str(third, "data-instant"), Some("true"));

    // Escape dismisses Rectangle AND cools the group so re-hovering Select waits for open_delay_ms.
    h.keydown("tb-rect-trigger", "Escape", false);
    assert!(h.maybe_find("tb-rect-bubble").is_none());
    h.pointer_event(
        "tb-select-trigger",
        nativeview_abi::InteractionEvent::PointerEnter,
        0.0,
        0.0,
        0,
        false,
    );
    assert!(
        h.maybe_find("tb-select-bubble").is_none(),
        "hover after Escape must start cold again"
    );
}

#[component]
fn NestedGroupAndVetoApp() -> impl View {
    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            TooltipGroup(open_delay_ms: 500u32, warm_window_ms: 400u32) {
                Tooltip(test_id: "outer-tip", content: "Outer") {
                    Button(test_id: "btn-outer") { "Outer" }
                }
                HoverCardGroup(open_delay_ms: 250u32) {
                    Tooltip(test_id: "inner-tip", content: "Inner") {
                        Button(test_id: "btn-inner") { "Inner" }
                    }
                }
                Tooltip(test_id: "vetoed-tip", content: "Vetoed", open: false) {
                    Button(test_id: "btn-vetoed") { "Vetoed" }
                }
            }
        }
    }
}

#[test]
fn nested_hover_card_group_does_not_shadow_tooltip_group_and_vetoed_open_rolls_back() {
    nativeview_primitives::hover_intent::reset_warm_group();
    let mut h = UiHarness::new(|| NestedGroupAndVetoApp::builder().build());

    // Vetoed controlled tooltip (`open: false`): focusing it must NOT leave it active in the group.
    h.focus("btn-vetoed");
    assert!(h.maybe_find("vetoed-tip-bubble").is_none());
    h.pointer_event(
        "outer-tip-trigger",
        nativeview_abi::InteractionEvent::PointerEnter,
        0.0,
        0.0,
        0,
        false,
    );
    assert!(
        h.maybe_find("outer-tip-bubble").is_none(),
        "vetoed controlled open must not warm sibling triggers"
    );

    // Nested HoverCardGroup must not shadow the outer TooltipGroup: opening outer-tip warms inner-tip.
    h.focus("btn-outer");
    assert!(h.maybe_find("outer-tip-bubble").is_some());
    h.pointer_event(
        "inner-tip-trigger",
        nativeview_abi::InteractionEvent::PointerEnter,
        0.0,
        0.0,
        0,
        false,
    );
    assert!(
        h.maybe_find("outer-tip-bubble").is_none(),
        "outer tooltip dismissed by nested-context sibling in same TooltipGroup"
    );
    let inner = h.find("inner-tip-bubble");
    assert_eq!(h.raw_str(inner, "data-instant"), Some("true"));
}

#[test]
fn pending_tooltip_escape_cancels_timer_without_stopping_propagation_or_cooling_idle_group() {
    use std::cell::Cell;
    use std::rc::Rc;

    nativeview_primitives::hover_intent::reset_warm_group();
    let calls = Rc::new(Cell::new(0u32));
    let calls_cb = Rc::clone(&calls);

    let mut h = UiHarness::new(move || {
        let on_change_calls = Rc::clone(&calls_cb);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                TooltipGroup(open_delay_ms: 40u32, hover_grace_ms: 40u32, warm_window_ms: 400u32) {
                    Tooltip(
                        test_id: "pend-tip",
                        content: "Pending hint",
                        trigger: TooltipTrigger::Wrapper,
                        on_open_change: move |_: bool| on_change_calls.set(on_change_calls.get() + 1),
                    ) {
                        "One"
                    }
                    Tooltip(
                        test_id: "peer-tip",
                        content: "Peer hint",
                        trigger: TooltipTrigger::Wrapper,
                    ) {
                        "Two"
                    }
                }
            }
        }
    });

    let enter = nativeview_abi::InteractionEvent::PointerEnter;
    let leave = nativeview_abi::InteractionEvent::PointerLeave;
    let trig_id = h.find("pend-tip-trigger");

    // 1. Shift+Escape on a pending tooltip must NOT cancel the open timer or consume the key.
    h.pointer_event("pend-tip-trigger", enter, 10.0, 10.0, 0, false);
    let ts = nativeview_abi::TimestampUs(h.next_ts());
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_key_down(nativeview_abi::KeyEventInput {
        surface: nativeview_abi::SurfaceId::ROOT,
        node: trig_id,
        timestamp: ts,
        key: "Escape",
        code: "",
        flags: nativeview_abi::EventFlags::MOD_SHIFT,
        key_code: 0,
    });
    let _ = h.surface.dispatch_events(batch.as_validated());
    assert!(h.surface.take_key_outcome().is_unconsumed());
    let _ = h.surface.take_close_request();
    h.advance_real_time(80);
    assert!(
        h.maybe_find("pend-tip-bubble").is_some(),
        "Shift+Escape must not cancel a pending open timer"
    );

    // Close naturally to warm the TooltipGroup (1 open + 1 close = 2 calls).
    h.pointer_event("pend-tip-trigger", leave, 50.0, 50.0, 0, false);
    h.advance_real_time(80);
    assert!(h.maybe_find("pend-tip-bubble").is_none());
    let calls_before_idle_esc = calls.get();

    // 2. Plain Escape while closed & idle must NOT invoke on_open_change or cool the warm group.
    h.keydown("pend-tip-trigger", "Escape", false);
    assert!(h.last_close_request, "idle tooltip does not consume Escape");
    assert_eq!(calls.get(), calls_before_idle_esc, "idle Escape must not emit spurious close");
    h.pointer_event("peer-tip-trigger", enter, 10.0, 10.0, 0, false);
    assert!(
        h.maybe_find("peer-tip-bubble").is_some(),
        "warm group must stay warm after idle Escape on sibling"
    );
    h.keydown("peer-tip-trigger", "Escape", false);
    assert!(!h.last_close_request, "visible peer tooltip consumes Escape");
    assert!(h.maybe_find("peer-tip-bubble").is_none());

    // 3. Plain Escape on a pending tooltip cancels the timer without stopping propagation.
    h.pointer_event("pend-tip-trigger", enter, 10.0, 10.0, 0, false);
    let ts2 = nativeview_abi::TimestampUs(h.next_ts());
    let mut batch2 = nativeview_abi::EventBatchBuf::new();
    batch2.push_key_down(nativeview_abi::KeyEventInput {
        surface: nativeview_abi::SurfaceId::ROOT,
        node: trig_id,
        timestamp: ts2,
        key: "Escape",
        code: "",
        flags: nativeview_abi::EventFlags::EMPTY,
        key_code: 0,
    });
    let _ = h.surface.dispatch_events(batch2.as_validated());
    assert!(
        h.surface.take_key_outcome().is_unconsumed(),
        "pending Escape must not stop propagation"
    );
    assert!(
        h.surface.take_close_request(),
        "pending Escape must raise enclosing close request"
    );
    h.advance_real_time(80);
    assert!(
        h.maybe_find("pend-tip-bubble").is_none(),
        "plain Escape must cancel the pending open timer"
    );
    assert_eq!(
        calls.get(),
        calls_before_idle_esc,
        "cancelling a pending timer must not invoke spurious on_open_change(false)"
    );
}
