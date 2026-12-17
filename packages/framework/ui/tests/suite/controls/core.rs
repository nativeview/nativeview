//! Headless end-to-end coverage for Tier-1 Core Controls Slice C: tri-state `Checkbox` with
//! draft-safe `<Form>` sync, roving-tabindex `RadioGroup`, and `Slider` / `RangeSlider` driven by
//! keyboard, capture-owner normalized pointer coordinates and AccessKit `SetNumericValue`.

use crate::common;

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

    // Disabled items detach Press listeners and ignore activation.
    let mut dis_batch = nativeview_abi::EventBatchBuf::new();
    h.push_press(&mut dis_batch, "r-web");
    assert!(!h.dispatch_events(dis_batch.as_validated()));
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
    let commits = Signal::new((0u32, 0.0_f64));
    let vol_out = Text(move || v.get().to_string()).test_id("vol-out");
    let commit_out = Text(move || {
        let (n, last) = commits.get();
        format!("{n}@{last}")
    })
    .test_id("vol-commits");
    let rtl_out = Text(move || rtl.get().to_string()).test_id("rtl-out");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            {vol_out}
            {rtl_out}
            {commit_out}
            Slider(
                test_id: "vol",
                label: "Volume",
                value: v,
                min: 0.0,
                max: 10.0,
                step: 3.0,
                page_steps: 2i32,
                on_change: move |x: f64| v.set(x),
                on_commit: move |x: f64| commits.update(|(n, last)| { *n += 1; *last = x; }),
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
    assert_eq!(h.text_of("vol-commits"), "1@3", "a key step is a finished interaction");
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
    let before_release = h.text_of("vol-commits");
    h.pointer_event_norm("vol-track", InteractionEvent::PointerUp, 0.0, 0.0, -0.3, 0.5, 1, true);
    assert_ne!(h.text_of("vol-commits"), before_release, "releasing the drag commits");
    assert!(h.text_of("vol-commits").ends_with("@0"), "the drag commits its final value");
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

#[derive(Clone)]
struct RecordingDraftStorage {
    inner: std::rc::Rc<std::cell::RefCell<(MemoryFormDraftStorage, usize, usize)>>,
}

impl RecordingDraftStorage {
    fn new(key: &str, fields: &[(&str, &str)]) -> Self {
        let mut mem = MemoryFormDraftStorage::new();
        let map = fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let bytes = encode_form_draft(&map).expect("encode draft");
        mem.save_draft(key, &bytes).expect("seed draft");
        Self {
            inner: std::rc::Rc::new(std::cell::RefCell::new((mem, 0, 0))),
        }
    }

    fn writes(&self) -> usize {
        self.inner.borrow().1
    }

    fn clears(&self) -> usize {
        self.inner.borrow().2
    }

    fn load(&self, key: &str) -> Option<Vec<u8>> {
        self.inner.borrow().0.load_draft(key)
    }
}

impl FormDraftStorage for RecordingDraftStorage {
    fn load_draft(&self, key: &str) -> Option<Vec<u8>> {
        self.inner.borrow().0.load_draft(key)
    }
    fn save_draft(&mut self, key: &str, bytes: &[u8]) -> Result<(), nativeview_ui::FormDraftError> {
        let mut st = self.inner.borrow_mut();
        st.1 += 1;
        st.0.save_draft(key, bytes)
    }
    fn clear_draft(&mut self, key: &str) {
        let mut st = self.inner.borrow_mut();
        st.2 += 1;
        st.0.clear_draft(key);
    }
}

#[test]
fn mounting_controls_with_restored_draft_preserves_flag_storage_and_skips_unchanged_pair_writes() {
    let storage = RecordingDraftStorage::new(
        "restore-keep",
        &[("agree", "yes"), ("vol", "70"), ("lo", "20"), ("hi", "80")],
    );
    let initial_bytes = storage.load("restore-keep").expect("seeded bytes");
    let storage_clone = storage.clone();
    let ctrl_notifications = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let ctrl_notifications_app = std::rc::Rc::clone(&ctrl_notifications);

    let mut h = UiHarness::new(move || {
        let agree = LocalSignal::new(CheckboxState::Unchecked);
        let vol = Signal::new(0.0_f64);
        let pair = LocalSignal::new((0.0_f64, 100.0_f64));
        let unrelated = Signal::new(0u32);
        let ctrl: LocalSignal<FormController> = LocalSignal::new({
            let mut c = FormController::with_persistence("restore-keep", storage_clone);
            assert!(c.restore_draft());
            c
        });

        let notif_counter = std::rc::Rc::clone(&ctrl_notifications_app);
        nativeview_reactive::create_effect(move || {
            let _ = ctrl.with(|c| c.has_restored_draft());
            notif_counter.set(notif_counter.get() + 1);
        });

        let has_draft_txt =
            Text(move || ctrl.with(|c| c.has_restored_draft().to_string())).test_id("has-draft");
        let vol_txt = Text(move || vol.get().to_string()).test_id("restored-vol");
        let pair_txt =
            Text(move || format!("{}-{}", pair.get().0, pair.get().1)).test_id("restored-pair");
        let tick_txt = Text(move || unrelated.get().to_string()).test_id("tick");

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(test_id: "f", controller: ctrl) {
                    {has_draft_txt}
                    {vol_txt}
                    {pair_txt}
                    {tick_txt}
                    Checkbox(
                        test_id: "r-cb",
                        name: "agree",
                        value: "yes",
                        checked: agree,
                        on_change: move |v: bool| agree.set(v.into()),
                    )
                    Slider(
                        test_id: "r-sl",
                        name: "vol",
                        value: vol,
                        on_change: move |v: f64| vol.set(v),
                    )
                    RangeSlider(
                        test_id: "r-rs",
                        low_name: "lo",
                        high_name: "hi",
                        low: move || {
                            let _ = unrelated.get();
                            pair.get().0
                        },
                        high: move || pair.get().1,
                        on_change: move |p: (f64, f64)| pair.set(p),
                    )
                    Button(test_id: "bump", on_press: move |()| unrelated.update(|n| *n += 1)) {
                        "bump"
                    }
                }
            }
        }
    });
    h.render();

    assert_eq!(h.text_of("has-draft"), "true", "has_restored_draft must survive mount");
    assert_eq!(h.raw_str(h.find("r-cb"), "ariaChecked"), Some("true"));
    assert_eq!(h.text_of("restored-vol"), "70");
    assert_eq!(h.text_of("restored-pair"), "20-80");
    assert_eq!(storage.writes(), 0, "persisted draft must not be overwritten on mount");
    assert_eq!(storage.clears(), 0, "persisted draft must not be cleared on mount");
    assert_eq!(storage.load("restore-keep").as_deref(), Some(initial_bytes.as_slice()));

    // Triggering `RangeSlider`'s pair effect with unchanged formatted values must NOT notify `ctrl`.
    let before = ctrl_notifications.get();
    h.press("bump");
    assert_eq!(h.text_of("tick"), "1");
    assert_eq!(
        ctrl_notifications.get(),
        before,
        "use_form_value_pair must not call ctrl.with_mut when pair values are unchanged"
    );
}

#[test]
fn aria_label_is_not_clobbered_by_aria_labelledby_on_controls() {
    let h = UiHarness::new(|| {
        let opts = vec![ListOption::new("a", "Alpha"), ListOption::new("b", "Beta")];
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                RangeSlider(
                    test_id: "rs-labeled",
                    label: "Price",
                    low_label: "Min",
                    high_label: "Max",
                    low: 10.0,
                    high: 90.0,
                )
                RangeSlider(
                    test_id: "rs-bare",
                    low: 10.0,
                    high: 90.0,
                )
                Slider(
                    test_id: "sl-label-only",
                    label: "Volume",
                    value: 50.0,
                )
                Slider(
                    test_id: "sl-a11y",
                    label: "Volume",
                    accessibility_label: "Master volume",
                    value: 50.0,
                )
                nativeview_ui::Select(
                    test_id: "sel-label-only",
                    label: "Lang",
                    options: opts.clone(),
                )
                nativeview_ui::Select(
                    test_id: "sel-a11y",
                    label: "Lang",
                    accessibility_label: "Preferred language",
                    options: opts.clone(),
                )
                RadioGroup(
                    test_id: "rg-label-only",
                    label: "Mode",
                    options: opts.clone(),
                )
                RadioGroup(
                    test_id: "rg-a11y",
                    label: "Mode",
                    accessibility_label: "Render mode",
                    options: opts,
                )
            }
        }
    });

    // RangeSlider thumbs compose group + thumb label and never emit clobbering aria-labelledby.
    assert_eq!(h.raw_str(h.find("rs-labeled-low"), "accessibilityLabel"), Some("Price — Min"));
    assert_eq!(h.raw_str(h.find("rs-labeled-low"), "ariaLabelledBy"), None);
    assert_eq!(h.raw_str(h.find("rs-labeled-high"), "accessibilityLabel"), Some("Price — Max"));
    assert_eq!(h.raw_str(h.find("rs-labeled-high"), "ariaLabelledBy"), None);
    assert_eq!(h.raw_str(h.find("rs-bare-low"), "accessibilityLabel"), Some("Minimum"));
    assert_eq!(h.raw_str(h.find("rs-bare-low"), "ariaLabelledBy"), None);

    // Explicit `accessibility_label` suppresses `aria-labelledby`; visible-label-only keeps it.
    assert_eq!(h.raw_str(h.find("sl-label-only-track"), "ariaLabelledBy"), Some("sl-label-only-label"));
    assert_eq!(h.raw_str(h.find("sl-a11y-track"), "accessibilityLabel"), Some("Master volume"));
    assert_eq!(h.raw_str(h.find("sl-a11y-track"), "ariaLabelledBy"), None);

    assert_eq!(h.raw_str(h.find("sel-label-only-trigger"), "ariaLabelledBy"), Some("sel-label-only-label"));
    assert_eq!(h.raw_str(h.find("sel-a11y-trigger"), "accessibilityLabel"), Some("Preferred language"));
    assert_eq!(h.raw_str(h.find("sel-a11y-trigger"), "ariaLabelledBy"), None);

    assert_eq!(h.raw_str(h.find("rg-label-only"), "ariaLabelledBy"), Some("rg-label-only-label"));
    assert_eq!(h.raw_str(h.find("rg-a11y"), "accessibilityLabel"), Some("Render mode"));
    assert_eq!(h.raw_str(h.find("rg-a11y"), "ariaLabelledBy"), None);
}

#[test]
fn range_slider_pan_drag_works_on_overflowing_span() {
    let mut h = UiHarness::new(|| {
        let pair = LocalSignal::new((-0.5e308_f64, 0.5e308_f64));
        let out = Text(move || {
            let (lo, hi) = pair.get();
            format!("{:.1}:{:.1}", lo / 1e307, hi / 1e307)
        })
        .test_id("huge-out");
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                {out}
                RangeSlider(
                    test_id: "huge",
                    min: -1e308,
                    max: 1e308,
                    step: 0.0,
                    low: move || pair.get().0,
                    high: move || pair.get().1,
                    on_change: move |next: (f64, f64)| pair.set(next),
                )
            }
        }
    });
    // Grab near norm_x = 0.9 (0.8e308) -> picks high thumb (0.5e308), not blocked by `eps = inf`.
    h.pointer_event_norm("huge-track", InteractionEvent::PointerDown, 0.0, 0.0, 0.9, 0.5, 1, true);
    assert_eq!(h.text_of("huge-out"), "-5.0:8.0");
    h.pointer_event_norm("huge-track", InteractionEvent::PointerMove, 0.0, 0.0, 0.75, 0.5, 1, true);
    assert_eq!(h.text_of("huge-out"), "-5.0:5.0");
}

#[test]
fn vertical_slider_honors_explicit_height_with_value_and_helper_without_sibling_overlap() {
    use nativeview_style::TypedStyle;
    use nativeview_ui::Orientation;

    let mut h = UiHarness::new(|| {
        let v_short = LocalSignal::new(50.0_f64);
        let v_tall = LocalSignal::new(25.0_f64);
        let v_default = LocalSignal::new(75.0_f64);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Node(style: TypedStyle::new().flex_col().gap(8.0).width_px(320.0)) {
                    Slider(
                        test_id: "vs-short",
                        label: "Gain",
                        show_value: true,
                        error: "Out of range",
                        orientation: Orientation::Vertical,
                        value: v_short,
                        nv_style: TypedStyle::new().height_px(140.0),
                    )
                    Text("Sibling below short slider", test_id: "vs-sibling")
                    Slider(
                        test_id: "vs-tall",
                        label: "Trim",
                        show_value: true,
                        helper_text: "Fine dB trim",
                        orientation: Orientation::Vertical,
                        value: v_tall,
                        nv_style: TypedStyle::new().height_px(260.0),
                    )
                    Slider(
                        test_id: "vs-default",
                        label: "Default",
                        orientation: Orientation::Vertical,
                        value: v_default,
                    )
                }
            }
        }
    });
    h.render();

    let short_root = h.backend.layout_of(h.find("vs-short")).expect("vs-short rect");
    let short_track = h.backend.layout_of(h.find("vs-short-track")).expect("vs-short-track rect");
    let short_err = h.backend.layout_of(h.find("vs-short-error")).expect("vs-short-error rect");
    let sibling = h.backend.layout_of(h.find("vs-sibling")).expect("vs-sibling rect");
    let tall_root = h.backend.layout_of(h.find("vs-tall")).expect("vs-tall rect");
    let tall_track = h.backend.layout_of(h.find("vs-tall-track")).expect("vs-tall-track rect");
    let def_track = h.backend.layout_of(h.find("vs-default-track")).expect("vs-default-track rect");

    assert!(
        (short_root.height - 140.0).abs() <= 1.0,
        "explicit height_px(140.0) vertical slider root must be 140px, got {short_root:?}"
    );
    assert!(
        short_track.height >= 32.0 && short_track.height < 140.0,
        "explicit 140px vertical slider track must shrink below 140px while >= hit target, got {short_track:?}"
    );
    assert!(
        short_err.y + short_err.height <= short_root.y + short_root.height + 1.0,
        "error text must stay inside explicit 140px root (err={short_err:?}, root={short_root:?})"
    );
    assert!(
        sibling.y >= short_root.y + short_root.height + 7.0,
        "sibling below short vertical slider must not overlap (root={short_root:?}, sibling={sibling:?})"
    );
    assert!(
        (tall_root.height - 260.0).abs() <= 1.0 && tall_track.height > 180.0,
        "explicit 260px vertical slider must grow track above 180px (root={tall_root:?}, track={tall_track:?})"
    );
    assert!(
        (def_track.height - 180.0).abs() <= 1.0,
        "default auto-height vertical slider track must remain 180px, got {def_track:?}"
    );
}
