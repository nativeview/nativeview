//! Headless end-to-end coverage for `Select` (listbox popup, Unicode typeahead, focus-safe
//! options) and `Tooltip` (`aria-describedby` on the real focusable control, disabled triggers).

mod common;

use common::UiHarness;
use dioxus_core::Element;
use dioxus_core_macro::component;
use dioxus_signals::WritableExt;
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::rsx;
use nativeview_tables::tables::PointerEvents;
use nativeview_ui::{
    Button, Checkbox, Input, ListOption, Select, Theme, ThemeProvider, Tooltip, TooltipTrigger,
};

#[component]
fn SelectApp() -> Element {
    let mut lang = use_signal(|| Option::<String>::None);
    let mut changes = use_signal(|| 0u32);
    let options = vec![
        ListOption::new("rust", "Rust"),
        ListOption::new("ruby", "Ruby"),
        ListOption::new("ru", "Русский"),
        ListOption::new("el", "Ελληνικά"),
        ListOption::new("zig", "Zig").disabled(true),
        ListOption::new("swift", "Swift"),
    ];
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            Select {
                test_id: "lang",
                label: "Language",
                options,
                value: lang(),
                on_change: move |v: String| {
                    lang.set(Some(v));
                    changes += 1;
                },
            }
            text { test_id: "lang-out", "{lang().unwrap_or_default()}" }
            text { test_id: "lang-changes", "{changes}" }
            Button { test_id: "set-swift", on_press: move |_| lang.set(Some("swift".into())), "swift" }
            Button { test_id: "set-zig", on_press: move |_| lang.set(Some("zig".into())), "zig" }
        }
    }
}

fn active_descendant(h: &UiHarness) -> Option<String> {
    h.raw_str(h.find("lang-trigger"), "ariaActiveDescendant").map(str::to_owned)
}

#[test]
fn select_listbox_popup_typeahead_and_selection() {
    let mut h = UiHarness::new(SelectApp);
    let trigger = h.find("lang-trigger");
    assert_eq!(h.raw_str(trigger, "accessibilityRole"), Some("combobox"));
    assert_eq!(h.raw_str(trigger, "ariaHasPopup"), Some("listbox"));
    assert_eq!(h.raw_str(trigger, "ariaExpanded"), Some("false"));
    assert_eq!(h.raw_str(trigger, "ariaControls"), None, "no dangling IDREF while closed");
    assert!(h.maybe_find("lang-option-rust").is_none(), "closed listbox renders no options");

    // Opening exposes a listbox whose options never take focus on press (keep_focus_on_press).
    h.keydown("lang-trigger", "ArrowDown", false);
    assert_eq!(h.raw_str(h.find("lang-trigger"), "ariaExpanded"), Some("true"));
    assert_eq!(h.raw_str(h.find("lang-trigger"), "ariaControls"), Some("lang-listbox"));
    assert_eq!(h.raw_str(h.find("lang-listbox"), "accessibilityRole"), Some("listbox"));
    let rust = h.find("lang-option-rust");
    assert_eq!(h.raw_str(rust, "accessibilityRole"), Some("option"));
    assert_eq!(h.raw_str(rust, "id"), Some("lang-opt0"), "DOM ids are index-based, value-safe");
    assert!(h.surface.store().row::<nativeview_tables::tables::Interaction>(rust).keep_focus_on_press());

    // Typeahead (APG): search starts after the highlight; a repeated char cycles matches.
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt0"));
    h.keydown("lang-trigger", "r", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt1"));
    h.keydown("lang-trigger", "r", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt0"));
    // Multi-char prefix narrows; Unicode labels are case-folded (lowercase ε / р).
    // Escape on an open listbox is consumed: no close request (Web preventDefault, an enclosing
    // dialog stays open)...
    h.keydown("lang-trigger", "Escape", false);
    assert!(!h.last_close_request);
    // ...while Escape on the closed select raises the close request for an enclosing overlay.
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
    // Pointer hover moves the highlight; disabled options ignore it.
    h.pointer_event("lang-option-zig", nativeview_abi::InteractionEvent::PointerEnter, 1.0, 1.0, 0, false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt2"));
    h.pointer_event("lang-option-swift", nativeview_abi::InteractionEvent::PointerEnter, 1.0, 1.0, 0, false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt5"));
    h.pointer_event("lang-option-ru", nativeview_abi::InteractionEvent::PointerEnter, 1.0, 1.0, 0, false);
    // Control keys never enter the typeahead buffer; Tab commits the highlight (APG) and closes.
    h.keydown("lang-trigger", "Shift", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt2"));
    h.keydown("lang-trigger", "Tab", false);
    assert_eq!(h.text_of("lang-out"), "ru");
    assert_eq!(h.raw_str(h.find("lang-trigger"), "ariaExpanded"), Some("false"));

    // ArrowDown skips the disabled option; Enter commits and closes.
    h.keydown("lang-trigger", "ArrowDown", false);
    h.keydown("lang-trigger", "ArrowDown", false);
    h.keydown("lang-trigger", "Escape", false);
    assert_eq!(h.raw_str(h.find("lang-trigger"), "ariaExpanded"), Some("false"));
    assert_eq!(h.text_of("lang-out"), "ru", "Escape never commits");
    h.keydown("lang-trigger", "ArrowDown", false);
    h.keydown("lang-trigger", "End", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt5"));
    h.keydown("lang-trigger", "ArrowUp", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-opt3"), "skips disabled zig");
    h.keydown("lang-trigger", "Enter", false);
    assert_eq!(h.text_of("lang-out"), "el");
    // Closed-state typeahead selects directly (native <select> parity).
    h.keydown("lang-trigger", "s", false);
    assert_eq!(h.text_of("lang-out"), "swift");
    assert_eq!(h.raw_str(h.find("lang-trigger"), "ariaExpanded"), Some("false"));

    // Pointer selection on an option commits; disabled options ignore presses.
    h.press("lang-trigger");
    assert_eq!(h.raw_str(h.find("lang-trigger"), "ariaExpanded"), Some("true"));
    h.press("lang-option-zig");
    assert_eq!(h.text_of("lang-out"), "swift");
    h.press("lang-option-el");
    assert_eq!(h.text_of("lang-out"), "el");
    assert_eq!(h.raw_str(h.find("lang-trigger"), "ariaExpanded"), Some("false"));

    // Re-committing the current value never fires on_change.
    let before = h.text_of("lang-changes");
    h.keydown("lang-trigger", "Enter", false);
    h.keydown("lang-trigger", "Enter", false);
    assert_eq!(h.text_of("lang-changes"), before);

    // The display always follows the value prop (external updates, disabled values).
    h.press("set-swift");
    assert_eq!(h.text_of("lang-value"), "Swift");
    h.press("set-zig");
    assert_eq!(h.text_of("lang-value"), "Zig");
}

#[component]
fn TooltipApp() -> Element {
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            Tooltip {
                test_id: "tip",
                content: "Copies the ABI hash",
                Button { test_id: "copy", "Copy" }
            }
            Tooltip {
                test_id: "tip-input",
                content: "Lowercase only",
                Input { test_id: "name", label: "Name", helper_text: "Shown publicly", value: "" }
            }
            Tooltip {
                test_id: "tip-off",
                content: "Unavailable offline",
                trigger: TooltipTrigger::Wrapper,
                Button { test_id: "sync", disabled: true, "Sync" }
            }
            Checkbox { test_id: "lonely", disabled: true, label: "Standalone disabled" }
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
    let mut h = UiHarness::new(TooltipApp);
    assert_eq!(described_by(&h, "copy"), None);
    assert!(h.maybe_find("tip-bubble").is_none());

    h.focus("copy");
    assert_eq!(described_by(&h, "copy").as_deref(), Some("tip-bubble"));
    assert_eq!(h.raw_str(h.find("tip-bubble"), "accessibilityRole"), Some("tooltip"));
    assert_eq!(described_by(&h, "tip-trigger"), None, "wrapper is not a tab stop");

    // Escape dismisses without moving focus; blur closes.
    h.keydown("copy", "Escape", false);
    assert!(h.maybe_find("tip-bubble").is_none());
    h.blur("copy");
    assert_eq!(described_by(&h, "copy"), None);

    // Input keeps its helper id and appends the tooltip id.
    h.focus("name");
    let desc = described_by(&h, "name").expect("input describedby");
    let ids: Vec<&str> = desc.split_whitespace().collect();
    assert!(ids.contains(&"tip-input-bubble"), "{desc}");
    assert!(ids.iter().any(|id| id.ends_with("-helper")), "helper id preserved: {desc}");
    h.blur("name");

    // Disabled trigger: the wrapper becomes the focusable describer, the control ignores hits.
    let wrapper = h.find("tip-off-trigger");
    assert_eq!(h.raw_str(wrapper, "tabIndex"), Some("0"));
    assert_eq!(h.pointer_events(h.find("sync")), Some(PointerEvents::None));
    h.focus("tip-off-trigger");
    assert_eq!(described_by(&h, "tip-off-trigger").as_deref(), Some("tip-off-bubble"));
    assert_eq!(described_by(&h, "sync"), None);

    // Standalone disabled controls keep hit-testing for the not-allowed cursor.
    assert_ne!(h.pointer_events(h.find("lonely")), Some(PointerEvents::None));
}
