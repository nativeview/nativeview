//! Every labelled control shows its label, helper and error text whether it draws itself or
//! mounts an OS-native leaf, and keeps one accessible name: the control carries the name and
//! points `aria-labelledby` at the visible label, which assistive technology skips.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_interop::traits::{HostToolkit, PlatformOs, RealizedTables, TraitOverrides};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeId;
use nativeview_engine::semantics::query::SemanticTree;
use nativeview_tables::tables::{Accessibility, AriaRole};
use nativeview_ui::prelude::*;
use nativeview_ui::{
    CheckboxValue, DatePickerValue, ListOption, SelectValue, SliderValue, ToggleValue,
};
use nativeview_view::{AnyView, Node, TraitScope};

use super::{all_leaf_keys, has_leaf};
use crate::common::UiHarness;

/// A labelled control under test: its test id, visible label, the test id of the element that
/// carries its role when drawn, and its `aria-describedby` message (`helper` / `error`).
struct Case {
    tid: &'static str,
    label: &'static str,
    drawn_control: &'static str,
    message: Option<(&'static str, &'static str)>,
    is_native: fn(&UiHarness, NodeId) -> bool,
}

/// An OS-native leaf: the control's table on a child-free node (the drawn `Switch` also writes
/// `nv.toggle`, under its track and thumb).
fn leaf<V: nativeview_store::TableValue>(h: &UiHarness, node: NodeId) -> bool {
    let store = h.surface.store();
    has_leaf::<V>(store, node) && store.children(node).is_empty()
}

const CASES: [Case; 6] = [
    Case { tid: "cb", label: "Agree to terms", drawn_control: "cb", message: None, is_native: leaf::<CheckboxValue> },
    Case { tid: "sw", label: "Notifications", drawn_control: "sw", message: None, is_native: leaf::<ToggleValue> },
    Case {
        tid: "sl",
        label: "Volume",
        drawn_control: "sl-track",
        message: Some(("helper", "Output gain")),
        is_native: leaf::<SliderValue>,
    },
    Case {
        tid: "sel",
        label: "Region",
        drawn_control: "sel-trigger",
        message: Some(("helper", "Where we ship")),
        is_native: leaf::<SelectValue>,
    },
    Case {
        tid: "sel-err",
        label: "Country",
        drawn_control: "sel-err-trigger",
        message: Some(("error", "Pick a country")),
        is_native: leaf::<SelectValue>,
    },
    Case { tid: "date", label: "Start date", drawn_control: "date-trigger", message: None, is_native: leaf::<DatePickerValue> },
];

#[derive(Clone, Copy)]
struct Toggles {
    checkbox: LocalSignal<CheckboxState>,
    switch: LocalSignal<bool>,
    disabled: LocalSignal<bool>,
}

fn controls(t: Toggles) -> Node {
    let opts = vec![ListOption::new("eu", "Europe"), ListOption::new("us", "Americas")];
    Node::new()
        .child(
            Checkbox::builder()
                .test_id("cb")
                .label("Agree to terms")
                .checked(move || t.checkbox.get())
                .disabled(move || t.disabled.get())
                .on_change(move |next: bool| t.checkbox.set(next.into()))
                .build(),
        )
        .child(
            Switch::builder()
                .test_id("sw")
                .label("Notifications")
                .checked(move || t.switch.get())
                .disabled(move || t.disabled.get())
                .on_change(move |next: bool| t.switch.set(next))
                .build(),
        )
        .child(
            Slider::builder()
                .test_id("sl")
                .label("Volume")
                .value(40.0)
                .show_value(true)
                .helper_text("Output gain")
                .build(),
        )
        .child(
            Select::builder()
                .test_id("sel")
                .label("Region")
                .helper_text("Where we ship")
                .options(opts.clone())
                .value("eu")
                .build(),
        )
        .child(
            Select::builder()
                .test_id("sel-err")
                .label("Country")
                .helper_text("Hidden while the error shows")
                .error("Pick a country")
                .options(opts)
                .build(),
        )
        .child(DatePicker::builder().test_id("date").label("Start date").build())
}

fn mount(toolkit: HostToolkit) -> (UiHarness, Toggles) {
    let slot: Rc<Cell<Option<Toggles>>> = Rc::default();
    let out = Rc::clone(&slot);
    let h = UiHarness::new(move || {
        let t = Toggles {
            checkbox: LocalSignal::new(CheckboxState::Unchecked),
            switch: LocalSignal::new(false),
            disabled: LocalSignal::new(false),
        };
        out.set(Some(t));
        TraitScope::new(
            TraitOverrides::new()
                .with::<PlatformOs>(PlatformOs::MacOs)
                .with::<HostToolkit>(toolkit)
                .with::<RealizedTables>(RealizedTables::from_keys(all_leaf_keys())),
            AnyView::new(controls(t)),
        )
    });
    (h, slot.get().expect("the view ran"))
}

/// The label, name and description contract shared by drawn and native controls.
fn assert_labelled(h: &UiHarness, native: bool) {
    let store = h.surface.store();
    let tree = SemanticTree::new(store);
    let mode = if native { "native" } else { "drawn" };
    for case in &CASES {
        let Case { tid, label, .. } = *case;
        let control = h.find(if native { tid } else { case.drawn_control });
        assert_eq!((case.is_native)(h, h.find(tid)), native, "{mode} {tid}: presentation");

        // The visible label exists, shows the text and is hidden from assistive technology.
        let label_tid = format!("{tid}-label");
        let label_node = h.find(&label_tid);
        assert_eq!(h.text_of(&label_tid), label, "{mode} {tid}: visible label text");
        assert!(
            store.try_row::<Accessibility>(label_node).is_some_and(|a| a.hidden()),
            "{mode} {tid}: the visible label is aria-hidden"
        );

        // The control names itself and points at the visible label: one name, read once.
        assert_eq!(h.raw_str(control, "ariaLabelledBy"), Some(label_tid.as_str()), "{mode} {tid}");
        assert_eq!(tree.accessible_name(control), label, "{mode} {tid}: accessible name");
        assert_eq!(tree.find_by_label(label), Some(control), "{mode} {tid}: found by its label");
        assert_eq!(tree.find_by_text(label), None, "{mode} {tid}: label text is not announced twice");

        // Helper or error text sits below and describes the control.
        match case.message {
            Some((kind, text)) => {
                let msg_tid = format!("{tid}-{kind}");
                assert_eq!(h.text_of(&msg_tid), text, "{mode} {tid}: {kind} text");
                assert_eq!(h.raw_str(control, "ariaDescribedBy"), Some(msg_tid.as_str()), "{mode} {tid}");
                assert!(tree.find_by_text(text).is_some(), "{mode} {tid}: {kind} stays readable");
                let is_status = h.raw_str(h.find(&msg_tid), "accessibilityRole") == Some("status");
                assert_eq!(is_status, kind == "error", "{mode} {tid}: only the error is a polite status");
            }
            None => assert_eq!(h.raw_str(control, "ariaDescribedBy"), None, "{mode} {tid}"),
        }
    }

    // The error replaces the helper.
    assert!(h.maybe_find("sel-err-helper").is_none(), "{mode}: helper hidden while the error shows");
    // The slider's value readout is visible and hidden from assistive technology like its label.
    assert_eq!(h.text_of("sl-value"), "40", "{mode}: slider value readout");
    assert!(store.try_row::<Accessibility>(h.find("sl-value")).is_some_and(|a| a.hidden()));
}

#[test]
fn native_leaves_compose_the_visible_label_helper_and_error() {
    let (h, _) = mount(HostToolkit::AppKit);
    assert_labelled(&h, true);

    // Stacked fields put the label above the leaf and the message below it; checkable controls
    // put the leaf first and the label after it.
    let store = h.surface.store();
    let order = |tid: &str| {
        let parent = store.parent(h.find(tid)).expect("the leaf has a field wrapper");
        let mut ids = Vec::new();
        let mut stack = vec![parent];
        while let Some(n) = stack.pop() {
            ids.extend(h.raw_str(n, "testID").filter(|_| n != parent).map(str::to_owned));
            stack.extend(store.children(n).iter().rev());
        }
        ids.join(",")
    };
    assert_eq!(order("sl"), "sl-label,sl-value,sl,sl-helper");
    assert_eq!(order("sel"), "sel-label,sel,sel-helper");
    assert_eq!(order("date"), "date-label,date");
    assert_eq!(order("cb"), "cb,cb-label");
    assert_eq!(order("sw"), "sw,sw-label");
}

#[test]
fn drawn_controls_compose_the_same_label_contract() {
    let (h, _) = mount(HostToolkit::Skia);
    assert_labelled(&h, false);
}

/// Pressing the visible label of a checkable control toggles it, like an HTML `<label>`, for the
/// native leaf (a sibling) as for the drawn control (an ancestor), and does nothing while disabled.
#[test]
fn pressing_the_label_toggles_checkable_controls() {
    for toolkit in [HostToolkit::AppKit, HostToolkit::Skia] {
        let (mut h, t) = mount(toolkit);
        h.press("cb-label");
        h.press("sw-label");
        h.render();
        assert_eq!(h.surface.in_root_scope(|| t.checkbox.get()), CheckboxState::Checked, "{toolkit:?}");
        assert!(h.surface.in_root_scope(|| t.switch.get()), "{toolkit:?}");
        assert_eq!(h.raw_str(h.find("cb"), "ariaChecked"), Some("true"), "{toolkit:?}");

        h.surface.in_root_scope(|| t.disabled.set(true));
        h.render();
        // A disabled drawn control leaves the press unhandled: dispatch without asserting.
        for tid in ["cb-label", "sw-label"] {
            let mut batch = nativeview_abi::EventBatchBuf::new();
            h.push_press(&mut batch, tid);
            h.dispatch_events(batch.as_validated());
        }
        h.render();
        assert_eq!(h.surface.in_root_scope(|| t.checkbox.get()), CheckboxState::Checked, "{toolkit:?}");
        assert!(h.surface.in_root_scope(|| t.switch.get()), "{toolkit:?}: disabled ignores the label");
    }
}

/// A disabled checkable control dims its label once; the native leaf dims itself, so the row
/// around it stays undimmed.
#[test]
fn disabled_native_row_dims_only_the_label() {
    let (mut h, t) = mount(HostToolkit::AppKit);
    h.surface.in_root_scope(|| t.disabled.set(true));
    h.render();
    for tid in ["cb", "sw"] {
        let leaf = h.find(tid);
        let row = h.surface.store().parent(leaf).unwrap();
        assert!((h.opacity(row) - 1.0).abs() < 1e-3, "{tid}: row");
        assert!((h.opacity(leaf) - 1.0).abs() < 1e-3, "{tid}: leaf");
        assert!((h.opacity(h.find(&format!("{tid}-label"))) - 0.5).abs() < 1e-3, "{tid}: label");
    }
}

/// An explicit `accessibility_label` names the control instead of the visible label, which then
/// no longer labels it.
#[test]
fn accessibility_label_overrides_the_visible_label() {
    let h = UiHarness::new(|| {
        TraitScope::new(
            TraitOverrides::new()
                .with::<PlatformOs>(PlatformOs::MacOs)
                .with::<HostToolkit>(HostToolkit::AppKit)
                .with::<RealizedTables>(RealizedTables::from_keys(all_leaf_keys())),
            AnyView::new(
                Slider::builder()
                    .test_id("sl")
                    .label("Volume")
                    .accessibility_label("Master volume")
                    .value(10.0)
                    .build(),
            ),
        )
    });
    let sl = h.find("sl");
    assert_eq!(h.text_of("sl-label"), "Volume");
    assert_eq!(h.raw_str(sl, "ariaLabelledBy"), None);
    assert_eq!(SemanticTree::new(h.surface.store()).accessible_name(sl), "Master volume");
    assert_eq!(h.raw_str(sl, "accessibilityRole"), Some(AriaRole::Slider.as_aria_str()));
}

