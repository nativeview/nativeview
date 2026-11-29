//! Headless end-to-end coverage for `Select` (listbox popup, Unicode typeahead, focus-safe
//! options) and `Tooltip` (`aria-describedby` on the real focusable control, disabled triggers).

mod common;

use common::UiHarness;
use dioxus_core::Element;
use dioxus_core_macro::component;
use dioxus_signals::WritableExt;
use nve_dioxus::prelude::*;
use nve_dioxus::rsx;
use nve_tables::tables::PointerEvents;
use nve_ui::{Button, Checkbox, Input, ListOption, Select, Theme, ThemeProvider, Tooltip};

#[component]
fn SelectApp() -> Element {
    let mut lang = use_signal(|| Option::<String>::None);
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
                on_change: move |v: String| lang.set(Some(v)),
            }
            text { test_id: "lang-out", "{lang().unwrap_or_default()}" }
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
    assert_eq!(h.raw_str(trigger, "ariaControls"), Some("lang-listbox"));

    // Opening exposes a listbox whose options never take focus (tabIndex -1).
    h.keydown("lang-trigger", "ArrowDown", false);
    assert_eq!(h.raw_str(h.find("lang-trigger"), "ariaExpanded"), Some("true"));
    assert_eq!(h.raw_str(h.find("lang-listbox"), "accessibilityRole"), Some("listbox"));
    assert_eq!(h.raw_str(h.find("lang-option-rust"), "accessibilityRole"), Some("option"));
    assert_eq!(h.raw_str(h.find("lang-option-rust"), "tabIndex"), Some("-1"));
    assert!(active_descendant(&h).is_some());

    // Typeahead (APG): search starts after the highlight; a repeated char cycles matches.
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-option-rust"));
    h.keydown("lang-trigger", "r", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-option-ruby"));
    h.keydown("lang-trigger", "r", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-option-rust"));
    // Multi-char prefix narrows; Unicode labels are case-folded (lowercase ε / р).
    h.keydown("lang-trigger", "Escape", false);
    h.keydown("lang-trigger", "ArrowDown", false);
    h.keydown("lang-trigger", "s", false);
    h.keydown("lang-trigger", "w", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-option-swift"));
    h.keydown("lang-trigger", "Escape", false);
    h.keydown("lang-trigger", "ArrowDown", false);
    h.keydown("lang-trigger", "ε", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-option-el"));
    h.keydown("lang-trigger", "Escape", false);
    h.keydown("lang-trigger", "ArrowDown", false);
    h.keydown("lang-trigger", "р", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-option-ru"));
    // Control keys never enter the typeahead buffer; Tab commits the highlight (APG) and closes.
    h.keydown("lang-trigger", "Shift", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-option-ru"));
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
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-option-swift"));
    h.keydown("lang-trigger", "ArrowUp", false);
    assert_eq!(active_descendant(&h).as_deref(), Some("lang-option-el"), "skips disabled zig");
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
                disabled_trigger: true,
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
