//! Direct unit tests for [`nativeview_ui::TextInput`] and [`nativeview_ui::Input`] edge cases:
//! - `InputKind::Hidden <-> InputKind::Text` toggle clearing `Display::None`, `Interaction`,
//!   `tab_index`, and `accessibility_role`
//! - `value_gen` propagation on both `TextInput` and `Input`
//! - `on_composition_start` / `on_composition_update` / `on_composition_end` listeners and dispatch
//! - `disabled`, `read_only`, and `secure && multiline`
//! - `with: ModifierList` chaining onto the exact same node with zero wrapper views

use crate::common;

use std::sync::Mutex;

use common::UiHarness;
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::NvTable;
use nativeview_tables::tables::{Accessibility, AriaRole, Display, Interaction, Layout};
use nativeview_text_input::{
    effective_multiline, is_password_input, InputKind, TextInput as TextInputTable, TextInputEvent,
    TextInputEventBufExt, TextInputSpans,
};
use nativeview_ui::{AutoResizeTextarea, Button, Input, ModifierList, NativeTextInput, Theme, ThemeProvider};
use nativeview_view::{component, table_fn, view, View};

#[test]
fn text_input_hidden_and_text_toggle_clears_display_interaction_tab_index_and_role() {
    #[component]
    fn ToggleKindApp() -> impl View {
        let kind = LocalSignal::new(InputKind::Text);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Button(
                    test_id: "toggle-btn",
                    on_press: move |()| {
                        let next = match kind.peek() {
                            InputKind::Text => InputKind::Hidden,
                            _ => InputKind::Text,
                        };
                        kind.set(next);
                    },
                ) {
                    "Toggle"
                }
                NativeTextInput(
                    test_id: "toggle-ti",
                    input_kind: kind,
                    value: "v",
                )
            }
        }
    }

    let mut h = UiHarness::new(|| ToggleKindApp::builder().build());
    let id = h.find("toggle-ti");

    {
        let store = h.surface.store();
        assert_eq!(
            store.try_row::<TextInputTable>(id).unwrap().input_kind(),
            InputKind::Text
        );
        assert_ne!(
            store.try_row::<Layout>(id).map(|l| l.display()),
            Some(Display::None)
        );
        let inter = store.try_row::<Interaction>(id).expect("Interaction row");
        assert!(inter.focusable());
        assert!(inter.captures_text_keys());
        assert_eq!(inter.tab_index(), Some(0));
        assert_eq!(
            store.try_row::<Accessibility>(id).and_then(|a| a.role()),
            Some(AriaRole::TextBox)
        );
    }

    h.press("toggle-btn");
    {
        let store = h.surface.store();
        assert_eq!(
            store.try_row::<TextInputTable>(id).unwrap().input_kind(),
            InputKind::Hidden
        );
        assert_eq!(
            store.try_row::<Layout>(id).map(|l| l.display()),
            Some(Display::None)
        );
        let inter = store.try_row::<Interaction>(id).expect("Interaction row");
        assert!(!inter.focusable(), "Hidden must clear focusable");
        assert!(
            !inter.captures_text_keys(),
            "Hidden must clear captures_text_keys"
        );
        assert_eq!(inter.tab_index(), None, "Hidden must clear tab_index");
        assert_eq!(
            store.try_row::<Accessibility>(id).and_then(|a| a.role()),
            None,
            "Hidden must clear accessibility_role"
        );
    }

    h.press("toggle-btn");
    {
        let store = h.surface.store();
        assert_eq!(
            store.try_row::<TextInputTable>(id).unwrap().input_kind(),
            InputKind::Text
        );
        assert_ne!(
            store.try_row::<Layout>(id).map(|l| l.display()),
            Some(Display::None),
            "Switching Hidden -> Text must clear Display::None"
        );
        let inter = store.try_row::<Interaction>(id).expect("Interaction row");
        assert!(inter.focusable());
        assert!(inter.captures_text_keys());
        assert_eq!(inter.tab_index(), Some(0));
        assert_eq!(
            store.try_row::<Accessibility>(id).and_then(|a| a.role()),
            Some(AriaRole::TextBox)
        );
    }
}

#[test]
fn text_input_and_input_propagate_value_gen() {
    #[component]
    fn ValueGenApp() -> impl View {
        let vgen = Signal::new(3u32);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Button(test_id: "bump-gen", on_press: move |()| vgen.set(42)) { "Bump" }
                NativeTextInput(test_id: "raw-ti", value: "a", value_gen: vgen)
                Input(test_id: "wrapped-input", value: "b", value_gen: move || vgen.get() + 10)
            }
        }
    }

    let mut h = UiHarness::new(|| ValueGenApp::builder().build());
    let raw_id = h.find("raw-ti");
    let wrapped_id = h.find("wrapped-input");
    assert_eq!(
        h.surface
            .store()
            .try_row::<TextInputTable>(raw_id)
            .unwrap()
            .value_gen(),
        3
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<TextInputTable>(wrapped_id)
            .unwrap()
            .value_gen(),
        13
    );

    h.press("bump-gen");
    assert_eq!(
        h.surface
            .store()
            .try_row::<TextInputTable>(raw_id)
            .unwrap()
            .value_gen(),
        42
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<TextInputTable>(wrapped_id)
            .unwrap()
            .value_gen(),
        52
    );
}

#[test]
fn text_input_composition_listeners_subscribe_and_dispatch_all_three_events() {
    static LOG: Mutex<Vec<(&'static str, String)>> = Mutex::new(Vec::new());
    LOG.lock().unwrap().clear();

    #[component]
    fn ImeApp() -> impl View {
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                NativeTextInput(
                    test_id: "ime-ti",
                    on_composition_start: move |s: String| {
                        LOG.lock().unwrap().push(("start", s));
                    },
                    on_composition_update: move |s: String| {
                        LOG.lock().unwrap().push(("update", s));
                    },
                    on_composition_end: move |s: String| {
                        LOG.lock().unwrap().push(("end", s));
                    },
                )
            }
        }
    }

    let mut h = UiHarness::new(|| ImeApp::builder().build());
    let id = h.find("ime-ti");
    let mask = h
        .surface
        .store()
        .node_events_mask(TextInputTable::slot(), id);
    assert_ne!(mask & TextInputEvent::CompositionStart.bit(), 0);
    assert_ne!(mask & TextInputEvent::CompositionUpdate.bit(), 0);
    assert_ne!(mask & TextInputEvent::CompositionEnd.bit(), 0);
    assert_eq!(mask & TextInputEvent::Change.bit(), 0);
    assert_eq!(mask & TextInputEvent::Submit.bit(), 0);

    let mut batch = EventBatchBuf::new();
    batch.push_composition(
        SurfaceId::ROOT,
        id,
        TimestampUs(1),
        TextInputEvent::CompositionStart,
        "",
    );
    batch.push_composition(
        SurfaceId::ROOT,
        id,
        TimestampUs(2),
        TextInputEvent::CompositionUpdate,
        "にほ",
    );
    batch.push_composition(
        SurfaceId::ROOT,
        id,
        TimestampUs(3),
        TextInputEvent::CompositionEnd,
        "日本",
    );
    h.surface.dispatch_events(batch.as_validated());

    assert_eq!(
        LOG.lock().unwrap().as_slice(),
        &[
            ("start", String::new()),
            ("update", "にほ".to_owned()),
            ("end", "日本".to_owned()),
        ]
    );
}

#[test]
fn text_input_disabled_read_only_secure_multiline_and_modifier_chaining() {
    #[component]
    fn FlagsAndChainingApp() -> impl View {
        let chained = ModifierList::new().with(table_fn(|tx, node| {
            let row = nativeview_image::ImageValue {
                alt: "chained-icon".to_owned(),
                ..Default::default()
            };
            row.write(tx, node);
        }));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                NativeTextInput(
                    test_id: "disabled-ti",
                    disabled: true,
                    read_only: true,
                    value: "locked",
                )
                NativeTextInput(
                    test_id: "secure-multi-ti",
                    secure: true,
                    multiline: true,
                    value: "secret",
                    with: chained,
                )
            }
        }
    }

    let h = UiHarness::new(|| FlagsAndChainingApp::builder().build());
    let store = h.surface.store();

    let dis_id = h.find("disabled-ti");
    let dis_ti = store
        .try_row::<TextInputTable>(dis_id)
        .expect("disabled TextInput row");
    assert!(dis_ti.read_only());
    let dis_inter = store
        .try_row::<Interaction>(dis_id)
        .expect("disabled Interaction row");
    assert!(
        !dis_inter.focusable(),
        "disabled TextInput must not be focusable"
    );
    assert!(dis_inter.disabled());
    assert_eq!(dis_inter.tab_index(), Some(-1));

    let sec_id = h.find("secure-multi-ti");
    let sec_ti = store
        .try_row::<TextInputTable>(sec_id)
        .expect("secure+multiline TextInput row");
    assert!(sec_ti.secure());
    assert!(sec_ti.multiline());
    assert!(is_password_input(sec_ti));
    assert!(
        !effective_multiline(sec_ti),
        "secure && multiline must resolve to single-line password"
    );
    let chained_img = store
        .try_row::<nativeview_image::Image>(sec_id)
        .expect("chained modifier must land on the exact same TextInput node");
    assert_eq!(chained_img.alt(), "chained-icon");
}

/// Whether a field may show formatted text is settled when it is built: on Web that decides which
/// element it is. Only a field that was never given `spans` is a plain one.
#[test]
fn a_field_is_rich_exactly_when_it_was_given_spans() {
    #[component]
    fn RichApp() -> impl View {
        let none = || None::<TextInputSpans>;
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                NativeTextInput(test_id: "plain", value: "a")
                NativeTextInput(test_id: "rich", value: "a", spans: none)
                Input(test_id: "input-plain", value: "a")
                Input(test_id: "input-rich", value: "a", spans: none)
                AutoResizeTextarea(test_id: "grows-plain", value: "a")
                AutoResizeTextarea(test_id: "grows-rich", value: "a", spans: none)
            }
        }
    }

    let h = UiHarness::new(|| RichApp::builder().build());
    for (field, rich) in [
        ("plain", false),
        ("rich", true),
        ("input-plain", false),
        ("input-rich", true),
        ("grows-plain", false),
        ("grows-rich", true),
    ] {
        let row = h.surface.store().try_row::<TextInputTable>(h.find(field));
        assert_eq!(row.expect("field").rich(), rich, "{field}");
    }
}
