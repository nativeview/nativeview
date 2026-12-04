//! Mechanical source guards for the Tier-1 Core Controls (`nativeview-ui` Slice C):
//!
//! - `[INV:slider-no-text-input]`: every `role="slider"` component exposes zero `TextInput` rows
//!   to assistive tech (no `textinput`, no text change listeners; its form value is the
//!   a11y-pruned `HiddenInput`) and takes AT numeric updates through `onsetnumericvalue`; the
//!   Skia host routes AccessKit `SetNumericValue` as a `setnumericvalue` custom event, never a
//!   `TextChange`.
//! - `[INV:tooltip-focusable-describedby]`: every focusable `#[component]` of the tooltip-aware
//!   control files consumes the enclosing `TooltipTriggerContext`, merges its bubble id onto its
//!   OWN `aria-describedby`, and reports focus/blur, so the description lands on the real
//!   focusable element (not a wrapper).
//! - `[INV:controls-form-draft-safe]`: controls never write `FormController` fields directly;
//!   they sync through `use_form_value` (the prop is the single source of truth; a restored
//!   `<Form persist_key>` draft is claimed once and applied through the control's `on_change`).
//!
//! `rsx!` bodies are token streams `syn` cannot see into, so these guards scan comment-stripped
//! source lines of non-test component files.

use crate::{RepoIndex, Violation};

const COMPONENTS_DIR: &str = "packages/framework/ui/src/components";
const FORM_SYNC_FILE: &str = "packages/framework/ui/src/components/inputs/form_view.rs";
const SKIA_A11Y_FILE: &str = "packages/backends/skia-desktop/src/a11y.rs";

/// Component files whose focusable `#[component]`s must consume `TooltipTriggerContext`.
const TOOLTIP_CONSUMERS: &[&str] = &[
    "inputs/actions.rs",
    "inputs/forms.rs",
    "inputs/radio.rs",
    "selection/select.rs",
    "inputs/slider.rs",
    "inputs/range_slider.rs",
];

const SLIDER_BANNED: &[&str] = &[
    "textinput {",
    "FormHiddenField",
    "ontextchange",
    "oninput",
    "TextInput",
];
/// Draft-safe sync primitives `form_view.rs` must keep.
const DRAFT_SYNC_NEEDLES: &[&str] = &[
    "fn use_form_value",
    "take_restored_draft(",
    "fn apply_restored_draft",
];
const DRAFT_BANNED: &[&str] = &["register_text_field(", ".set_text(", ".set_value("];

/// `(1-based line, line)` pairs of `src`, skipping `//` comment lines.
fn code_lines(src: &str) -> impl Iterator<Item = (usize, &str)> {
    src.lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l))
        .filter(|(_, l)| !l.trim_start().starts_with("//"))
}

fn contains_code(src: &str, needle: &str) -> bool {
    code_lines(src).any(|(_, l)| l.contains(needle))
}

fn component_sources(idx: &RepoIndex) -> Vec<(String, String)> {
    let files = idx.rs_files_under(COMPONENTS_DIR);
    assert!(!files.is_empty(), "expected component sources under {COMPONENTS_DIR}");
    files
        .into_iter()
        .filter(|rel| !idx.is_test_tooling(rel))
        .filter_map(|rel| idx.read_text(&rel).map(|src| (rel, src)))
        .collect()
}

/// Scans one component source for slider text-input leaks.
pub fn scan_slider_source(rel: &str, src: &str, out: &mut Vec<Violation>) {
    if !contains_code(src, "accessibility_role: \"slider\"") {
        return;
    }
    for (ln, line) in code_lines(src) {
        if let Some(tok) = SLIDER_BANNED.iter().find(|t| line.contains(**t)) {
            out.push(Violation::new(
                rel,
                ln,
                line,
                format!("slider component uses `{tok}` ([INV:slider-no-text-input])"),
            ));
        }
    }
    if !contains_code(src, "onsetnumericvalue") {
        out.push(Violation::new(
            rel,
            1,
            "",
            "slider component lacks `onsetnumericvalue` ([INV:slider-no-text-input])",
        ));
    }
}

/// Scans the host AccessKit `SetNumericValue` arm (up to the next `A11yAction::` arm).
pub fn scan_set_numeric_value_arm(rel: &str, src: &str, out: &mut Vec<Violation>) {
    let lines: Vec<(usize, &str)> = code_lines(src).collect();
    let Some(start) = lines
        .iter()
        .position(|(_, l)| l.contains("A11yAction::SetNumericValue"))
    else {
        out.push(Violation::new(
            rel,
            1,
            "",
            "missing `A11yAction::SetNumericValue` arm ([INV:slider-no-text-input])",
        ));
        return;
    };
    let arm = lines[start + 1..]
        .iter()
        .take_while(|(_, l)| !l.contains("A11yAction::"));
    let mut routes_custom = false;
    for &(ln, line) in arm {
        routes_custom |= line.contains("\"setnumericvalue\"");
        if line.contains("push_text_change") {
            out.push(Violation::new(
                rel,
                ln,
                line,
                "SetNumericValue must not emit TextChange ([INV:slider-no-text-input])",
            ));
        }
    }
    if !routes_custom {
        out.push(Violation::new(
            rel,
            lines[start].0,
            lines[start].1,
            "SetNumericValue must dispatch the `setnumericvalue` custom event ([INV:slider-no-text-input])",
        ));
    }
}

pub fn check_slider_no_text_input(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut sliders = 0;
    for (rel, src) in component_sources(idx) {
        sliders += usize::from(contains_code(&src, "accessibility_role: \"slider\""));
        scan_slider_source(&rel, &src, &mut out);
    }
    assert!(sliders >= 2, "expected Slider + RangeSlider sources, found {sliders}");
    let a11y = idx.read_text(SKIA_A11Y_FILE).expect("skia-shell a11y.rs");
    scan_set_numeric_value_arm(SKIA_A11Y_FILE, &a11y, &mut out);
    out
}

/// Scans one tooltip-consuming component source.
pub fn scan_tooltip_consumer(rel: &str, src: &str, required: bool, out: &mut Vec<Violation>) {
    let consumes = contains_code(src, "use_tooltip_trigger()");
    if !consumes {
        if required {
            out.push(Violation::new(
                rel,
                1,
                "",
                "focusable control must consume `use_tooltip_trigger()` ([INV:tooltip-focusable-describedby])",
            ));
        }
        return;
    }
    let needs = [
        ("merge_aria_describedby(", "merge the tooltip id into its own aria-describedby"),
        ("notify_focus(", "report focus via `TooltipTriggerContext::notify_focus`"),
        ("notify_blur(", "report blur via `TooltipTriggerContext::notify_blur`"),
    ];
    for (needle, what) in needs {
        // `ButtonPressable` attaches tooltip listeners only inside a tooltip (`tip.on_focus`).
        let alt = match needle {
            "notify_focus(" => "tip.on_focus.call(",
            "notify_blur(" => "tip.on_blur.call(",
            _ => needle,
        };
        if !contains_code(src, needle) && !contains_code(src, alt) {
            out.push(Violation::new(
                rel,
                1,
                "",
                format!("tooltip consumer must {what} ([INV:tooltip-focusable-describedby])"),
            ));
        }
    }
}

/// `#[component]` bodies of `src` (from each marker to the next).
fn component_chunks(src: &str) -> Vec<&str> {
    let starts: Vec<usize> = src.match_indices("#[component]").map(|(i, _)| i).collect();
    starts
        .iter()
        .enumerate()
        .map(|(n, &s)| &src[s..starts.get(n + 1).copied().unwrap_or(src.len())])
        .collect()
}

/// Scans every focusable `#[component]` of a tooltip-aware file: a component rendering a
/// `tab_index` must consume the tooltip context itself, unless it delegates to the shared
/// `ButtonPressable` (which does).
pub fn scan_tooltip_components(rel: &str, src: &str, out: &mut Vec<Violation>) -> usize {
    let mut focusable = 0;
    for chunk in component_chunks(src) {
        if !contains_code(chunk, "tab_index:") || contains_code(chunk, "ButtonPressable {") {
            continue;
        }
        focusable += 1;
        let before = out.len();
        scan_tooltip_consumer(rel, chunk, true, out);
        let name = chunk
            .lines()
            .find_map(|l| l.trim_start().strip_prefix("pub fn ").or(l.trim_start().strip_prefix("fn ")))
            .and_then(|l| l.split('(').next())
            .unwrap_or("?");
        for v in &mut out[before..] {
            v.reason = format!("`{name}`: {}", v.reason);
        }
    }
    focusable
}

pub fn check_tooltip_focusable_describedby(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut seen = 0;
    for (rel, src) in component_sources(idx) {
        if !TOOLTIP_CONSUMERS.iter().any(|f| rel == format!("{COMPONENTS_DIR}/{f}")) {
            continue;
        }
        seen += 1;
        let focusable = scan_tooltip_components(&rel, &src, &mut out);
        assert!(focusable > 0, "{rel} lists no focusable component; tooltip consumer list is stale");
    }
    assert_eq!(seen, TOOLTIP_CONSUMERS.len(), "tooltip consumer file list is stale");
    out
}

/// Scans one component source for direct `FormController` writes.
pub fn scan_form_draft_writes(rel: &str, src: &str, out: &mut Vec<Violation>) {
    if rel == FORM_SYNC_FILE {
        return;
    }
    for (ln, line) in code_lines(src) {
        if let Some(tok) = DRAFT_BANNED.iter().find(|t| line.contains(**t)) {
            out.push(Violation::new(
                rel,
                ln,
                line,
                format!(
                    "control writes form state via `{tok}`; use `use_form_value` ([INV:controls-form-draft-safe])"
                ),
            ));
        }
    }
}

pub fn check_controls_form_draft_safe(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    for (rel, src) in component_sources(idx) {
        scan_form_draft_writes(&rel, &src, &mut out);
    }
    let sync = idx.read_text(FORM_SYNC_FILE).expect("form_view.rs");
    for needle in DRAFT_SYNC_NEEDLES {
        if !contains_code(&sync, needle) {
            out.push(Violation::new(
                FORM_SYNC_FILE,
                1,
                "",
                format!("draft-safe sync lost `{needle}` ([INV:controls-form-draft-safe])"),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLIDER: &str = "packages/framework/ui/src/components/slider.rs";

    #[test]
    fn slider_scan_flags_text_input_and_missing_numeric_listener() {
        let good = "accessibility_role: \"slider\",\nonsetnumericvalue: move |ev| {},\n// textinput { in a comment is fine\n";
        let mut out = Vec::new();
        scan_slider_source(SLIDER, good, &mut out);
        assert!(out.is_empty(), "{out:?}");

        let bad = "accessibility_role: \"slider\",\ntextinput { value: v }\n";
        scan_slider_source(SLIDER, bad, &mut out);
        assert_eq!(out.len(), 2, "textinput + missing onsetnumericvalue: {out:?}");

        let not_slider = "textinput { value: v }\n";
        let mut out = Vec::new();
        scan_slider_source(SLIDER, not_slider, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn set_numeric_value_arm_scan_is_scoped_to_its_arm() {
        let good = "A11yAction::SetNumericValue(v) => {\n push_custom(\"setnumericvalue\")\n}\nA11yAction::ReplaceSelectedText(t) => { push_text_change() }\n";
        let mut out = Vec::new();
        scan_set_numeric_value_arm(SKIA_A11Y_FILE, good, &mut out);
        assert!(out.is_empty(), "{out:?}");

        let bad = "A11yAction::SetNumericValue(v) => {\n events.push_text_change(t)\n}\n";
        scan_set_numeric_value_arm(SKIA_A11Y_FILE, bad, &mut out);
        assert_eq!(out.len(), 2, "text change + missing custom event: {out:?}");

        let mut out = Vec::new();
        scan_set_numeric_value_arm(SKIA_A11Y_FILE, "fn x() {}", &mut out);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn tooltip_scan_requires_merge_and_focus_reporting() {
        let rel = "packages/framework/ui/src/components/forms.rs";
        let good = "let t = use_tooltip_trigger();\nmerge_aria_describedby(d, t);\nTooltipTriggerContext::notify_focus(t, d);\nTooltipTriggerContext::notify_blur(t);\n";
        let mut out = Vec::new();
        scan_tooltip_consumer(rel, good, true, &mut out);
        assert!(out.is_empty(), "{out:?}");

        scan_tooltip_consumer(rel, "let t = use_tooltip_trigger();\n", true, &mut out);
        assert_eq!(out.len(), 3, "{out:?}");

        let mut out = Vec::new();
        scan_tooltip_consumer(rel, "fn x() {}", true, &mut out);
        assert_eq!(out.len(), 1);
        let mut out = Vec::new();
        scan_tooltip_consumer(rel, "fn x() {}", false, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn tooltip_component_scan_is_per_component() {
        let rel = "packages/framework/ui/src/components/forms.rs";
        let consumer = "let t = use_tooltip_trigger();\nmerge_aria_describedby(d, t);\nTooltipTriggerContext::notify_focus(t, d);\nTooltipTriggerContext::notify_blur(t);\n";
        // One compliant and one non-consuming focusable component in the same file.
        let src = format!(
            "#[component]\npub fn Good() {{\n{consumer}tab_index: 0,\n}}\n#[component]\nfn Leaky() {{\ntab_index: 0,\n}}\n#[component]\nfn Delegates() {{\nButtonPressable {{ tab_index: 0 }}\n}}\n#[component]\nfn Static() {{\ntext {{}}\n}}\n"
        );
        let mut out = Vec::new();
        assert_eq!(scan_tooltip_components(rel, &src, &mut out), 2);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].reason.starts_with("`Leaky`"), "{out:?}");
    }

    #[test]
    fn draft_scan_flags_direct_controller_writes_outside_form_view() {
        let rel = "packages/framework/ui/src/components/radio.rs";
        let mut out = Vec::new();
        scan_form_draft_writes(rel, "ctrl.write().register_text_field(n, v);\n", &mut out);
        scan_form_draft_writes(rel, "ctrl.write().set_text(n, v);\n", &mut out);
        assert_eq!(out.len(), 2);
        let mut out = Vec::new();
        scan_form_draft_writes(FORM_SYNC_FILE, "ctrl.write().set_text(n, v);\n", &mut out);
        scan_form_draft_writes(rel, "// ctrl.set_text(n, v);\n", &mut out);
        assert!(out.is_empty());
    }
}
