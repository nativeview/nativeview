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
//! `view!` bodies are token streams `syn` cannot see into, so these guards scan comment-stripped
//! source lines of non-test component files.

use crate::{RepoIndex, Violation};

const COMPONENTS_DIR: &str = "packages/framework/ui/src/components";
/// The draft-safe sync (`use_form_value`, restored-draft claiming).
const FORM_SYNC_FILE: &str = "packages/framework/ui/src/parts/form/bindings.rs";
/// The form's own field components (`FormField`), whose value is read from the controller, so their
/// writes are the controller's state rather than a control clobbering a restored draft.
const FORM_FIELD_FILE: &str = "packages/framework/ui/src/components/inputs/form_view.rs";
/// The ways a component reaches a `FormController`; a file naming none of them cannot write one
/// (`CodeEditorHandle::set_text` replaces an editor buffer, not a form field).
const FORM_ACCESS: &[&str] = &["FormController", "use_form_context", "FormSubmitContext"];
const SKIA_A11Y_FILE: &str = "packages/backends/skia-desktop/src/a11y.rs";

/// Component files whose focusable `#[component]`s must consume `TooltipTriggerContext`.
const TOOLTIP_CONSUMERS: &[&str] = &[
    "date/native_date_picker.rs",
    "date/native_time_picker.rs",
    "inputs/actions/pressable.rs",
    "inputs/actions/native_button.rs",
    "inputs/input.rs",
    "inputs/native/checkbox.rs",
    "inputs/native/color_picker.rs",
    "inputs/native/slider.rs",
    "inputs/native/stepper.rs",
    "inputs/native/switch.rs",
    "selection/native_segmented_control.rs",
    "selection/native_select.rs",
    "selection/select.rs",
    "inputs/slider/mod.rs",
    "inputs/range_slider.rs",
];

/// Tokens identifying a slider role in `nativeview-view` sources.
const SLIDER_ROLE_MARKERS: &[&str] = &[
    "accessibility_role: \"slider\"",
    "AriaRole::Slider",
    "AccessibilityRole::Slider",
    "Role::Slider",
    "role: \"slider\"",
    "role(\"slider\")",
];

/// Tokens satisfying the AT numeric-value update handler in sliders.
const SLIDER_NUMERIC_HANDLERS: &[&str] = &[
    "onsetnumericvalue",
    "on_set_numeric_value",
    "\"setnumericvalue\"",
];

const SLIDER_BANNED: &[&str] = &[
    "textinput {",
    "textinput(",
    "FormHiddenField",
    "ontextchange",
    "on_text_change",
    "oninput",
    "on_input",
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

fn contains_any_code(src: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| contains_code(src, n))
}

fn is_slider_source(src: &str) -> bool {
    contains_any_code(src, SLIDER_ROLE_MARKERS)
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
    if !is_slider_source(src) {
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
    if !contains_any_code(src, SLIDER_NUMERIC_HANDLERS) {
        out.push(Violation::new(
            rel,
            1,
            "",
            "slider component lacks `onsetnumericvalue` / `on_set_numeric_value` / `\"setnumericvalue\"` handler ([INV:slider-no-text-input])",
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
        sliders += usize::from(is_slider_source(&src));
        scan_slider_source(&rel, &src, &mut out);
    }
    assert!(sliders >= 2, "expected Slider + RangeSlider sources, found {sliders}");
    let a11y = idx.read_text(SKIA_A11Y_FILE).expect("skia-shell a11y.rs");
    scan_set_numeric_value_arm(SKIA_A11Y_FILE, &a11y, &mut out);
    out
}

/// `FieldText::described_by(own, tip)` merges through `merge_aria_describedby`; it counts as the
/// merge only when the call forwards the tooltip context (`described_by(own, None)` drops it).
fn forwards_tip_to_described_by(src: &str) -> bool {
    code_lines(src).any(|(_, l)| {
        l.split(".described_by(").skip(1).any(|rest| {
            // The last top-level argument, up to the call's closing parenthesis.
            let (mut depth, mut last_arg) = (0usize, 0usize);
            for (i, c) in rest.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' if depth == 0 => return rest[last_arg..i].contains("tip"),
                    ')' => depth -= 1,
                    ',' if depth == 0 => last_arg = i + 1,
                    _ => {}
                }
            }
            false
        })
    })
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
    if !contains_any_code(src, &["merge_aria_describedby(", "merge_aria_ids("]) && !forwards_tip_to_described_by(src) {
        out.push(Violation::new(
            rel,
            1,
            "",
            "tooltip consumer must merge the tooltip id into its own aria-describedby ([INV:tooltip-focusable-describedby])",
        ));
    }
    let needs: &[(&[&str], &str)] = &[
        (
            &[
                "notify_focus(",
                "notify_focus_target(",
                "tip.on_focus.call(",
                "tip.on_focus.try_call(",
                "(tip.on_focus)(",
                "tip.on_focus.run(",
                "tip.on_focus_target.call(",
                "tip.on_focus_target.try_call(",
                "(tip.on_focus_target)(",
                "tip.on_focus_target.run(",
            ],
            "report focus via `TooltipTriggerContext::notify_focus` or `notify_focus_target`",
        ),
        (
            &[
                "notify_blur(",
                "tip.on_blur.call(",
                "tip.on_blur.try_call(",
                "(tip.on_blur)(",
                "tip.on_blur.run(",
            ],
            "report blur via `TooltipTriggerContext::notify_blur`",
        ),
    ];
    for (needles, what) in needs {
        if !contains_any_code(src, needles) {
            out.push(Violation::new(
                rel,
                1,
                "",
                format!("tooltip consumer must {what} ([INV:tooltip-focusable-describedby])"),
            ));
        }
    }
}

/// `#[component]` / `#[...::component]` bodies of `src` (from each attribute to the next).
fn component_chunks(src: &str) -> Vec<&str> {
    let mut starts = Vec::new();
    let mut offset = 0usize;
    for line in src.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed == "#[component]"
            || (trimmed.starts_with("#[") && trimmed.ends_with("::component]"))
        {
            starts.push(offset);
        }
        offset += line.len();
    }
    starts
        .iter()
        .enumerate()
        .map(|(n, &s)| &src[s..starts.get(n + 1).copied().unwrap_or(src.len())])
        .collect()
}

fn is_focusable_chunk(chunk: &str) -> bool {
    contains_any_code(chunk, &["tab_index:", ".tab_index("])
}

fn delegates_to_pressable(chunk: &str) -> bool {
    // `nativeview-ui`'s own `Pressable` wraps `nativeview_primitives::Pressable` (which does not
    // wire `TooltipTriggerContext`), so `fn Pressable` itself and direct primitive calls must
    // never be exempted from tooltip-consumer verification.
    if code_lines(chunk).any(|(_, line)| {
        let t = line.trim_start();
        t.starts_with("pub fn Pressable(")
            || t.starts_with("pub fn Pressable<")
            || t.starts_with("fn Pressable(")
            || t.starts_with("fn Pressable<")
    }) {
        return false;
    }
    code_lines(chunk).any(|(_, line)| {
        !line.contains("nativeview_primitives::Pressable")
            && (line.contains("Pressable {")
                || line.contains("Pressable(")
                || line.contains("Pressable::"))
    })
}

/// Scans every focusable `#[component]` of a tooltip-aware file: a component rendering a
/// `tab_index` must consume the tooltip context itself, unless it delegates to the shared
/// `Pressable` (which does).
pub fn scan_tooltip_components(rel: &str, src: &str, out: &mut Vec<Violation>) -> usize {
    let mut focusable = 0;
    for chunk in component_chunks(src) {
        if !is_focusable_chunk(chunk) || delegates_to_pressable(chunk) {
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
    if rel == FORM_SYNC_FILE || rel == FORM_FIELD_FILE || !contains_any_code(src, FORM_ACCESS) {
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
    let sync = idx
        .read_text(FORM_SYNC_FILE)
        .expect("parts/form/bindings.rs");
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

const DOCS_SRC_DIR: &str = "packages/framework/docs/src";
const HANDROLLED_CONTROL_ROLES: &[&str] = &[
    "AriaRole::Switch",
    "AriaRole::Checkbox",
    "AriaRole::Slider",
    "AriaRole::RadioGroup",
];

/// Scans one `packages/framework/docs/src/` source for hand-rolled UI control roles.
pub fn scan_docs_handrolled_controls(rel: &str, src: &str, out: &mut Vec<Violation>) {
    let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
    for (ln, line) in code_lines(prod) {
        if let Some(role) = HANDROLLED_CONTROL_ROLES.iter().find(|r| line.contains(**r)) {
            out.push(Violation::new(
                rel,
                ln,
                line,
                format!(
                    "docs hand-rolls `{role}` on raw Node::new(); use nativeview-ui controls (Switch, Checkbox, Slider, SegmentedControl, Select) ([INV:no-handrolled-ui-controls])"
                ),
            ));
        }
    }
}

/// Enforces `[INV:no-handrolled-ui-controls]`: `packages/framework/docs/src/` must compose
/// `nativeview-ui` controls rather than hand-rolling `AriaRole::{Switch,Checkbox,Slider,RadioGroup}`.
pub fn check_no_handrolled_ui_controls(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    for rel in idx.rs_files_under(DOCS_SRC_DIR) {
        if idx.is_test_tooling(&rel) {
            continue;
        }
        if let Some(src) = idx.read_text(&rel) {
            scan_docs_handrolled_controls(&rel, &src, &mut out);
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
        let good_target = "let t = use_tooltip_trigger();\nmerge_aria_describedby(d, t);\nTooltipTriggerContext::notify_focus_target(t, d, id);\nTooltipTriggerContext::notify_blur(t);\n";
        let mut out = Vec::new();
        scan_tooltip_consumer(rel, good, true, &mut out);
        scan_tooltip_consumer(rel, good_target, true, &mut out);
        assert!(out.is_empty(), "{out:?}");

        scan_tooltip_consumer(rel, "let t = use_tooltip_trigger();\n", true, &mut out);
        assert_eq!(out.len(), 3, "{out:?}");

        // The shared `FieldText::described_by` wrapper merges only when handed the context.
        let focus = "TooltipTriggerContext::notify_focus(t, d);\nTooltipTriggerContext::notify_blur(t);\n";
        let mut out = Vec::new();
        scan_tooltip_consumer(rel, &format!("let tip_ctx = use_tooltip_trigger();\n.aria_describedby(field.described_by(None, tip_ctx))\n{focus}"), true, &mut out);
        scan_tooltip_consumer(rel, &format!("let tip_ctx = use_tooltip_trigger();\nlet d = field.described_by(Some(own_copy), tip_ctx);\n{focus}"), true, &mut out);
        assert!(out.is_empty(), "{out:?}");
        scan_tooltip_consumer(rel, &format!("let tip_ctx = use_tooltip_trigger();\n.aria_describedby(field.described_by(Some(d), None))\n{focus}"), true, &mut out);
        assert_eq!(out.len(), 1, "{out:?}");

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
            "#[component]\npub fn Good() {{\n{consumer}tab_index: 0,\n}}\n#[component]\nfn Leaky() {{\ntab_index: 0,\n}}\n#[component]\nfn Delegates() {{\nPressable {{ tab_index: 0 }}\n}}\n#[component]\nfn Static() {{\ntext {{}}\n}}\n"
        );
        let mut out = Vec::new();
        assert_eq!(scan_tooltip_components(rel, &src, &mut out), 2);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].reason.starts_with("`Leaky`"), "{out:?}");
    }

    #[test]
    fn draft_scan_flags_direct_controller_writes_outside_form_view() {
        let rel = "packages/framework/ui/src/components/radio.rs";
        let ctx = "let ctrl = use_form_context();\n";
        let mut out = Vec::new();
        scan_form_draft_writes(rel, &format!("{ctx}ctrl.write().register_text_field(n, v);\n"), &mut out);
        scan_form_draft_writes(rel, &format!("{ctx}ctrl.write().set_text(n, v);\n"), &mut out);
        assert_eq!(out.len(), 2);
        let mut out = Vec::new();
        scan_form_draft_writes(FORM_SYNC_FILE, &format!("{ctx}ctrl.write().set_text(n, v);\n"), &mut out);
        scan_form_draft_writes(FORM_FIELD_FILE, &format!("{ctx}ctrl.with_mut(|fc| fc.set_text(n, v));\n"), &mut out);
        scan_form_draft_writes(rel, &format!("{ctx}// ctrl.set_text(n, v);\n"), &mut out);
        // No form controller in reach: an editor buffer's `set_text` is not form state.
        scan_form_draft_writes(rel, "self.with_state_mut(|s| s.set_text(next));\n", &mut out);
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn slider_scan_covers_view_macro_aria_role_and_custom_numeric_handlers() {
        let good_aria = "view! {\n Node(aria: AriaProps::new().role(AriaRole::Slider), on_custom: (\"setnumericvalue\", move |ev| {})) {}\n}\n";
        let good_handler = "view! {\n Node(role: \"slider\", on_set_numeric_value: move |v| {}) {}\n}\n";
        let good_role_enum = "let r = AccessibilityRole::Slider;\nlet h = on_set_numeric_value;\n";
        let good_short_role = "let r = Role::Slider;\non_custom(\"setnumericvalue\", move |_| {});\n";
        for src in [good_aria, good_handler, good_role_enum, good_short_role] {
            let mut out = Vec::new();
            scan_slider_source(SLIDER, src, &mut out);
            assert!(out.is_empty(), "expected clean view! slider, got: {out:?}");
        }

        let bad_missing_handler = "view! { Node(aria: AriaProps::new().role(AriaRole::Slider)) {} }\n";
        let mut out = Vec::new();
        scan_slider_source(SLIDER, bad_missing_handler, &mut out);
        assert_eq!(out.len(), 1, "missing numeric handler: {out:?}");

        let bad_text_input = "view! {\n Node(aria: AriaProps::new().role(AriaRole::Slider), on_custom: (\"setnumericvalue\", move |_| {})) {\n  TextInput(value: v)\n }\n}\n";
        let mut out = Vec::new();
        scan_slider_source(SLIDER, bad_text_input, &mut out);
        assert_eq!(out.len(), 1, "TextInput leak in view! slider: {out:?}");

        let bad_on_text_change = "view! {\n Node(role: \"slider\", on_text_change: move |_| {}, on_input: move |_| {}) {}\n}\n";
        let mut out = Vec::new();
        scan_slider_source(SLIDER, bad_on_text_change, &mut out);
        assert_eq!(out.len(), 2, "banned text handler + missing numeric listener: {out:?}");
    }

    #[test]
    fn tooltip_scan_covers_view_macro_merge_aria_ids_and_button_pressable() {
        let rel = "packages/framework/ui/src/components/inputs/actions.rs";
        let good_view = "\
#[nativeview_view::component]
pub fn Pressable() -> impl View {
    let tip = use_tooltip_trigger();
    let desc = merge_aria_ids(aria_describedby.as_deref(), tip.map(|t| t.id));
    view! {
        Node(
            tab_index: 0,
            aria: AriaProps::new().described_by(desc),
            on_focus: move |_| TooltipTriggerContext::notify_focus(tip, false),
            on_blur: move |_| TooltipTriggerContext::notify_blur(tip),
        )
    }
}
#[nativeview_view::component]
pub fn ViewSwitch() -> impl View {
    let tip = use_tooltip_trigger();
    let desc = merge_aria_ids(aria_describedby.as_deref(), tip.map(|t| t.id));
    view! {
        Node(
            with: table_fn(|tx, n| { tx.edit::<Interaction>(n).tab_index(Some(0)); }),
            aria: AriaProps::new().described_by(desc),
            on_focus: move |_| TooltipTriggerContext::notify_focus(tip, false),
            on_blur: move |_| TooltipTriggerContext::notify_blur(tip),
        )
    }
}
#[nativeview_view::component]
pub fn ViewDelegatedButton() -> impl View {
    view! {
        Pressable(tab_index: 0) { Text(\"Go\") }
    }
}
#[component]
pub fn LeakyViewControl() -> impl View {
    view! {
        Node(with: table_fn(|tx, n| { tx.edit::<Interaction>(n).tab_index(Some(0)); }))
    }
}
";
        let mut out = Vec::new();
        assert_eq!(scan_tooltip_components(rel, good_view, &mut out), 3);
        assert_eq!(out.len(), 1, "expected only LeakyViewControl violation: {out:?}");
        assert!(out[0].reason.starts_with("`LeakyViewControl`"), "{out:?}");

        // Tooltip consumer missing merge_aria_ids / focus / blur.
        let partial = "let tip = use_tooltip_trigger();\nlet _ = merge_aria_ids(a, b);\n";
        let mut out = Vec::new();
        scan_tooltip_consumer(rel, partial, true, &mut out);
        assert_eq!(out.len(), 2, "missing focus + blur reporting: {out:?}");
    }

    #[test]
    fn draft_scan_covers_view_macro_signal_update_and_use_form_value() {
        let rel = "packages/framework/ui/src/components/inputs/slider.rs";
        let bad_view = "let form_ctrl = use_form_context();\nform_ctrl.update(|c| { c.register_text_field(n, v); c.set_value(n, v); });\n";
        let mut out = Vec::new();
        scan_form_draft_writes(rel, bad_view, &mut out);
        assert_eq!(out.len(), 1, "line with direct FormController write flagged: {out:?}");

        let good_view = "let draft = use_form_value(name.as_deref(), &formatted, false);\napply_restored_draft(draft, on_change);\n";
        let mut out = Vec::new();
        scan_form_draft_writes(rel, good_view, &mut out);
        assert!(out.is_empty(), "expected clean use_form_value view! control: {out:?}");
    }

    #[test]
    fn docs_handrolled_controls_scan_flags_raw_roles_and_ignores_comments_and_tests() {
        let rel = "packages/framework/docs/src/shell/workbench.rs";
        let good = "// AriaRole::Switch in a comment is fine\nSwitch::builder().build();\n#[cfg(test)]\nmod tests { fn t() { let _ = AriaRole::Switch; } }\n";
        let mut out = Vec::new();
        scan_docs_handrolled_controls(rel, good, &mut out);
        assert!(out.is_empty(), "{out:?}");

        let bad = "Node::new().aria(AriaProps::new().role(AriaRole::Switch))\nNode::new().aria(AriaProps::new().role(AriaRole::RadioGroup))\n";
        scan_docs_handrolled_controls(rel, bad, &mut out);
        assert_eq!(out.len(), 2, "expected Switch + RadioGroup violations: {out:?}");
    }
}
