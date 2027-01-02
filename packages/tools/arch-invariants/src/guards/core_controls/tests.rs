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

    let leaf = "#[component]\npub fn Toggle(tab_index: OptProp<i16>) {\nbuild_native_toggle_leaf(tab_index.into_copy())\n}\n";
    let beside = leaf.replace("build_native", "Node::new().with(InteractionProps::new().tab_index(0));\nbuild_native");
    for (src, leaks) in [(leaf, 0), (&*beside, 1)] {
        let mut out = Vec::new();
        assert_eq!(scan_tooltip_components(rel, src, &mut out), 1);
        assert_eq!(out.len().min(1), leaks, "{src}: {out:?}");
    }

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
    let mut out = Vec::new();
    scan_docs_handrolled_controls(rel, bad, &mut out);
    assert_eq!(out.len(), 2, "expected Switch + RadioGroup violations: {out:?}");
}
