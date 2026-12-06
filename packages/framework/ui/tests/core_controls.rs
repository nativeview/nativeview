//! Headless end-to-end coverage for Tier-1 Core Controls Slice C: tri-state `Checkbox` with
//! draft-safe `<Form>` sync, roving-tabindex `RadioGroup`, and `Slider` / `RangeSlider` driven by
//! keyboard, capture-owner normalized pointer coordinates and AccessKit `SetNumericValue`.

mod common;

use common::UiHarness;
use nativeview_abi::{InteractionEvent, NodeId};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_tables::LayoutDirection;
use nativeview_text_input::TextInput;
use nativeview_ui::{
    encode_form_draft, Button, Checkbox, CheckboxState, Form, FormController, FormDraftStorage,
    ListOption, MemoryFormDraftStorage, RadioGroup, RangeSlider, Slider, Theme, ThemeProvider,
};
use nativeview_view::{component, view, Text, View};

fn text_input_rows_under(h: &UiHarness, root: NodeId) -> usize {
    let store = h.surface.store();
    let mut stack = vec![root];
    let mut rows = 0;
    while let Some(id) = stack.pop() {
        rows += usize::from(store.try_row::<TextInput>(id).is_some());
        stack.extend_from_slice(store.children(id));
    }
    rows
}

#[component]
fn CheckboxFormApp() -> impl View {
    let state = LocalSignal::new(CheckboxState::Indeterminate);
    // A restored `<Form persist_key>` draft where "agree" was checked.
    let ctrl: LocalSignal<FormController> = LocalSignal::new({
        let mut storage = MemoryFormDraftStorage::new();
        let fields = [("agree".to_owned(), "yes".to_owned())]
            .into_iter()
            .collect();
        let bytes = encode_form_draft(&fields).expect("encode draft");
        storage.save_draft("cb-form", &bytes).expect("save draft");
        let mut c = FormController::with_persistence("cb-form", storage);
        assert!(c.restore_draft());
        c
    });

    let draft_txt = Text(move || ctrl.with(|c| c.text_value("agree"))).test_id("draft");
    let submitted_txt = Text(move || {
        ctrl.with(|c| {
            c.field_values()
                .get("agree")
                .cloned()
                .unwrap_or_else(|| "<omitted>".into())
        })
    })
    .test_id("submitted");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Form(test_id: "form", controller: ctrl) {
                {draft_txt}
                {submitted_txt}
                Checkbox(
                    test_id: "cb",
                    name: "agree",
                    value: "yes",
                    checked: state,
                    label: "Agree",
                    on_change: move |v: bool| state.set(v.into()),
                )
            }
        }
    }
}

/// `[INV:controls-form-draft-safe]`: the prop is the single source of truth; a restored draft is
/// applied once through `on_change` on mount, and a native unchecked checkbox is omitted from
/// the submission while a checked one submits its `value`.
#[test]
fn checkbox_restores_draft_through_on_change_and_submits_natively() {
    let mut h = UiHarness::new(|| CheckboxFormApp::builder().build());
    h.render();
    let cb = h.find("cb");
    assert_eq!(h.raw_str(cb, "accessibilityRole"), Some("checkbox"));
    assert_eq!(
        h.raw_str(cb, "ariaChecked"),
        Some("true"),
        "restored draft applied via on_change"
    );
    assert_eq!(h.text_of("draft"), "yes");
    assert_eq!(h.text_of("submitted"), "yes");

    h.press("cb");
    assert_eq!(h.raw_str(h.find("cb"), "ariaChecked"), Some("false"));
    assert_eq!(h.text_of("draft"), "", "prop change writes through");
    assert_eq!(
        h.text_of("submitted"),
        "<omitted>",
        "unchecked is omitted like HTML"
    );

    h.keydown("cb", " ", false);
    assert_eq!(h.raw_str(h.find("cb"), "ariaChecked"), Some("true"));
    assert_eq!(h.text_of("submitted"), "yes");
    // Remounting never re-applies the (already claimed) draft.
    h.press("cb");
    h.render();
    assert_eq!(h.raw_str(h.find("cb"), "ariaChecked"), Some("false"));

    // Non-activation keys are ignored.
    h.keydown("cb", "Enter", false);
    h.keydown("cb", "a", false);
    assert_eq!(h.raw_str(h.find("cb"), "ariaChecked"), Some("false"));
}

#[test]
fn indeterminate_checkbox_activates_to_checked() {
    assert_eq!(
        CheckboxState::Indeterminate.toggled(),
        CheckboxState::Checked
    );
}

#[test]
fn checkbox_state_transitions_are_total() {
    assert_eq!(CheckboxState::Unchecked.toggled(), CheckboxState::Checked);
    assert_eq!(
        CheckboxState::Indeterminate.toggled(),
        CheckboxState::Checked
    );
    assert_eq!(CheckboxState::Checked.toggled(), CheckboxState::Unchecked);
    assert_eq!(CheckboxState::from(true), CheckboxState::Checked);
    assert_eq!(CheckboxState::Indeterminate.as_aria_str(), "mixed");
}

#[component]
fn RadioApp() -> impl View {
    let sel = LocalSignal::new(Option::<String>::None);
    let reversed = Signal::new(false);

    let val_txt = Text(move || sel.get().unwrap_or_default()).test_id("rg-value");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            {val_txt}
            RadioGroup(
                test_id: "r",
                label: "Backend",
                options: move || {
                    let mut opts = vec![
                        ListOption::new("skia", "Skia"),
                        ListOption::new("web", "Web").disabled(true),
                        ListOption::new("headless", "Headless"),
                    ];
                    if reversed.get() {
                        opts.reverse();
                    }
                    opts
                },
                value: move || sel.get(),
                on_change: move |v: String| sel.set(Some(v)),
            )
            Button(test_id: "flip", on_press: move |()| reversed.update(|v| *v = !*v)) { "flip" }
        }
    }
}

fn tab_indexes(h: &UiHarness) -> [Option<String>; 3] {
    ["r-skia", "r-web", "r-headless"].map(|t| h.raw_str(h.find(t), "tabIndex").map(str::to_owned))
}

#[test]
fn radio_group_roving_tabindex_wraps_skips_disabled_and_follows_reorder() {
    let mut h = UiHarness::new(|| RadioApp::builder().build());
    assert_eq!(
        h.raw_str(h.find("r"), "accessibilityRole"),
        Some("radiogroup")
    );
    assert_eq!(h.raw_str(h.find("r-web"), "ariaDisabled"), Some("true"));
    assert_eq!(
        h.raw_str(h.find("r-skia"), "accessibilityRole"),
        Some("radio")
    );
    // Nothing checked: first enabled item is the single tab stop.
    let s = |v: &str| Some(v.to_owned());
    assert_eq!(tab_indexes(&h), [s("0"), s("-1"), s("-1")]);

    // ArrowDown skips disabled "web" and selects + moves the tab stop.
    h.keydown("r-skia", "ArrowDown", false);
    assert_eq!(h.text_of("rg-value"), "headless");
    assert_eq!(h.raw_str(h.find("r-headless"), "ariaChecked"), Some("true"));
    assert_eq!(h.raw_str(h.find("r-skia"), "ariaChecked"), Some("false"));
    assert_eq!(tab_indexes(&h), [s("-1"), s("-1"), s("0")]);

    // Wraps forward and backward; ArrowRight/Left mirror Down/Up.
    h.keydown("r-headless", "ArrowRight", false);
    assert_eq!(h.text_of("rg-value"), "skia");
    h.keydown("r-skia", "ArrowUp", false);
    assert_eq!(h.text_of("rg-value"), "headless");
    h.keydown("r-headless", "Home", false);
    assert_eq!(h.text_of("rg-value"), "skia");
    h.keydown("r-skia", "End", false);
    assert_eq!(h.text_of("rg-value"), "headless");

    // Disabled items ignore activation.
    h.press("r-web");
    assert_eq!(h.text_of("rg-value"), "headless");

    // Reordering rebuilds navigation order (no append-only roster): Home is now "headless".
    h.press("flip");
    h.keydown("r-headless", "End", false);
    assert_eq!(h.text_of("rg-value"), "skia");
    h.keydown("r-skia", "Home", false);
    assert_eq!(h.text_of("rg-value"), "headless");
    h.keydown("r-headless", "ArrowDown", false);
    assert_eq!(
        h.text_of("rg-value"),
        "skia",
        "reversed order skips disabled web"
    );
}

#[component]
fn SliderApp() -> impl View {
    let v = Signal::new(0.0_f64);
    let rtl = Signal::new(50.0_f64);
    let vol_out = Text(move || v.get().to_string()).test_id("vol-out");
    let rtl_out = Text(move || rtl.get().to_string()).test_id("rtl-out");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            {vol_out}
            {rtl_out}
            Slider(
                test_id: "vol",
                label: "Volume",
                value: v,
                min: 0.0,
                max: 10.0,
                step: 3.0,
                page_steps: 2i32,
                on_change: move |x: f64| v.set(x),
            )
            Slider(
                test_id: "rtl",
                value: rtl,
                direction: LayoutDirection::Rtl,
                on_change: move |x: f64| rtl.set(x),
            )
        }
    }
}

/// `[INV:slider-no-text-input]`: the focusable `role=slider` is the capturing track itself (as
/// with a native range input), the slider owns zero `TextInput` rows and AT numeric updates
/// arrive as a target-only `setnumericvalue` custom event.
#[test]
fn slider_keyboard_pointer_and_set_numeric_value_quantize_without_text_input() {
    let mut h = UiHarness::new(|| SliderApp::builder().build());
    let thumb = h.find("vol-track");
    assert_eq!(h.raw_str(thumb, "accessibilityRole"), Some("slider"));
    assert_eq!(
        h.raw_str(h.find("vol-thumb"), "accessibilityRole"),
        None,
        "thumb is visual only"
    );
    assert_eq!(h.raw_str(thumb, "ariaValueMin"), Some("0"));
    assert_eq!(h.raw_str(thumb, "ariaValueMax"), Some("10"));
    assert_eq!(h.raw_str(thumb, "ariaValueNow"), Some("0"));
    assert_eq!(h.raw_str(thumb, "ariaOrientation"), Some("horizontal"));
    assert_eq!(text_input_rows_under(&h, h.find("vol")), 0);

    // step=3 on 0..10: non-dividing max is reachable and steps back symmetrically.
    h.keydown("vol-track", "ArrowRight", false);
    assert_eq!(h.text_of("vol-out"), "3");
    h.keydown("vol-track", "End", false);
    assert_eq!(h.text_of("vol-out"), "10");
    h.keydown("vol-track", "ArrowLeft", false);
    assert_eq!(h.text_of("vol-out"), "9");
    h.keydown("vol-track", "PageDown", false);
    assert_eq!(h.text_of("vol-out"), "3");
    h.keydown("vol-track", "Home", false);
    assert_eq!(h.text_of("vol-out"), "0");
    h.keydown("vol-track", "PageUp", false);
    assert_eq!(h.text_of("vol-out"), "6");
    assert_eq!(h.raw_str(h.find("vol-track"), "ariaValueNow"), Some("6"));

    // AccessKit SetNumericValue quantizes and clamps; NaN payloads are dropped.
    h.set_numeric_value("vol-track", 7.6);
    assert_eq!(h.text_of("vol-out"), "9");
    h.set_numeric_value("vol-track", -42.0);
    assert_eq!(h.text_of("vol-out"), "0");
    h.set_numeric_value("vol-track", f64::NAN);
    assert_eq!(h.text_of("vol-out"), "0");
    assert_eq!(text_input_rows_under(&h, h.find("vol")), 0);

    // Captured pointer drags use capture-owner norm coordinates, including outside the track.
    let down = InteractionEvent::PointerDown;
    let mv = InteractionEvent::PointerMove;
    h.pointer_event_norm("vol-track", down, 0.0, 0.0, 0.5, 0.5, 1, true);
    assert_eq!(h.text_of("vol-out"), "6");
    h.pointer_event_norm("vol-track", mv, 0.0, 0.0, 1.4, 0.5, 1, true);
    assert_eq!(h.text_of("vol-out"), "10");
    h.pointer_event_norm("vol-track", mv, 0.0, 0.0, -0.3, 0.5, 1, true);
    assert_eq!(h.text_of("vol-out"), "0");
    // Uncaptured hover moves never change the value.
    h.pointer_event_norm("vol-track", mv, 0.0, 0.0, 0.9, 0.5, 0, false);
    assert_eq!(h.text_of("vol-out"), "0");

    // RTL mirrors horizontal arrows and pointer axis.
    h.keydown("rtl-track", "ArrowRight", false);
    assert_eq!(h.text_of("rtl-out"), "49");
    h.keydown("rtl-track", "ArrowLeft", false);
    h.keydown("rtl-track", "ArrowLeft", false);
    assert_eq!(h.text_of("rtl-out"), "51");
    h.pointer_event_norm("rtl-track", down, 0.0, 0.0, 0.25, 0.5, 1, true);
    assert_eq!(h.text_of("rtl-out"), "75");
}

#[component]
fn RangeApp() -> impl View {
    let range = LocalSignal::new((50.0_f64, 50.0_f64));
    let out = Text(move || {
        let (lo, hi) = range.get();
        format!("{lo}-{hi}")
    })
    .test_id("price-out");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            {out}
            RangeSlider(
                test_id: "price",
                low: move || range.get().0,
                high: move || range.get().1,
                step: 10.0,
                on_change: move |r: (f64, f64)| range.set(r),
            )
        }
    }
}

#[test]
fn range_slider_resolves_stacked_thumbs_and_keeps_order() {
    let mut h = UiHarness::new(|| RangeApp::builder().build());
    assert_eq!(
        h.raw_str(h.find("price-low"), "accessibilityRole"),
        Some("slider")
    );
    assert_eq!(
        h.raw_str(h.find("price-high"), "accessibilityRole"),
        Some("slider")
    );
    assert_eq!(text_input_rows_under(&h, h.find("price")), 0);

    let down = InteractionEvent::PointerDown;
    let mv = InteractionEvent::PointerMove;
    let up = InteractionEvent::PointerUp;
    // Stacked at 50/50: grabbing to the right moves the high thumb, never deadlocks.
    h.pointer_event_norm("price-track", down, 0.0, 0.0, 0.7, 0.5, 1, true);
    assert_eq!(h.text_of("price-out"), "50-70");
    // The grabbed thumb stays locked while dragging across the other thumb.
    h.pointer_event_norm("price-track", mv, 0.0, 0.0, 0.2, 0.5, 1, true);
    let out = h.text_of("price-out");
    assert!(
        out == "20-50" || out == "50-50",
        "high thumb must not cross low: {out}"
    );
    h.pointer_event_norm("price-track", up, 0.0, 0.0, 0.2, 0.5, 0, true);

    // Keyboard: thumbs clamp against each other.
    h.keydown("price-low", "End", false);
    let (lo, hi) = h
        .text_of("price-out")
        .split_once('-')
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
        .unwrap();
    assert!(lo.parse::<f64>().unwrap() <= hi.parse::<f64>().unwrap());
    h.keydown("price-high", "Home", false);
    let out = h.text_of("price-out");
    let (lo, hi) = out.split_once('-').unwrap();
    assert!(lo.parse::<f64>().unwrap() <= hi.parse::<f64>().unwrap(), "{out}");
}
