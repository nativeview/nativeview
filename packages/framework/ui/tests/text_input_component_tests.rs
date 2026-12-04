//! Direct unit tests for [`nativeview_ui::TextInput`] and [`nativeview_ui::Input`] edge cases:
//! - `InputKind::Hidden <-> InputKind::Text` toggle clearing `Display::None`, `Interaction`,
//!   `tab_index`, and `accessibility_role`
//! - `value_gen` propagation on both `TextInput` and `Input`
//! - `on_composition_start` / `on_composition_update` / `on_composition_end` listeners and dispatch
//! - `disabled`, `read_only`, and `secure && multiline`
//! - `nv_table` chaining onto the exact same node with zero wrapper views

mod common;

use std::sync::Mutex;

use common::UiHarness;
use dioxus_signals::WritableExt;
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_dioxus::prelude::*;
use nativeview_store::NvTable;
use nativeview_tables::tables::{Accessibility, AriaRole, Display, Interaction, Layout};
use nativeview_text_input::{
    effective_multiline, is_password_input, InputKind, TextInput as TextInputTable,
    TextInputEvent, TextInputEventBufExt,
};
use nativeview_ui::{Button, Input, TextInput, Theme, ThemeProvider};

#[test]
fn text_input_hidden_and_text_toggle_clears_display_interaction_tab_index_and_role() {
    #[component]
    fn ToggleKindApp() -> Element {
        let mut kind = use_signal(|| InputKind::Text);
        rsx! {
            ThemeProvider {
                theme: Theme::LIGHT,
                Button {
                    test_id: Some("toggle-btn".to_owned()),
                    on_press: move |_| {
                        let next = match *kind.read() {
                            InputKind::Text => InputKind::Hidden,
                            _ => InputKind::Text,
                        };
                        kind.set(next);
                    },
                    "Toggle"
                }
                TextInput {
                    test_id: Some("toggle-ti".to_owned()),
                    input_kind: Some(*kind.read()),
                    value: "v".to_owned(),
                }
            }
        }
    }

    let mut h = UiHarness::new(ToggleKindApp);
    let id = h.find("toggle-ti");

    // 1. Initial `InputKind::Text`: visible, focusable, captures_text_keys, tab_index=0, role=TextBox.
    {
        let store = h.surface.store();
        assert_eq!(store.try_row::<TextInputTable>(id).unwrap().input_kind(), InputKind::Text);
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

    // 2. Switch to `InputKind::Hidden`: Display::None, Interaction cleared, tab_index=None, role=None.
    h.press("toggle-btn");
    {
        let store = h.surface.store();
        assert_eq!(store.try_row::<TextInputTable>(id).unwrap().input_kind(), InputKind::Hidden);
        assert_eq!(
            store.try_row::<Layout>(id).map(|l| l.display()),
            Some(Display::None)
        );
        let inter = store.try_row::<Interaction>(id).expect("Interaction row");
        assert!(!inter.focusable(), "Hidden must clear focusable");
        assert!(!inter.captures_text_keys(), "Hidden must clear captures_text_keys");
        assert_eq!(inter.tab_index(), None, "Hidden must clear tab_index");
        assert_eq!(
            store.try_row::<Accessibility>(id).and_then(|a| a.role()),
            None,
            "Hidden must clear accessibility_role"
        );
    }

    // 3. Switch back to `InputKind::Text`: Display::None cleared, Interaction/tab_index/role restored.
    h.press("toggle-btn");
    {
        let store = h.surface.store();
        assert_eq!(store.try_row::<TextInputTable>(id).unwrap().input_kind(), InputKind::Text);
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
    fn ValueGenApp() -> Element {
        let mut vgen = use_signal(|| 3u32);
        let g = *vgen.read();
        rsx! {
            ThemeProvider {
                theme: Theme::LIGHT,
                Button {
                    test_id: Some("bump-gen".to_owned()),
                    on_press: move |_| vgen.set(42),
                    "Bump"
                }
                TextInput {
                    test_id: Some("raw-ti".to_owned()),
                    value: "a".to_owned(),
                    value_gen: g,
                }
                Input {
                    test_id: Some("wrapped-input".to_owned()),
                    value: "b".to_owned(),
                    value_gen: g + 10,
                }
            }
        }
    }

    let mut h = UiHarness::new(ValueGenApp);
    let raw_id = h.find("raw-ti");
    let wrapped_id = h.find("wrapped-input");
    assert_eq!(h.surface.store().try_row::<TextInputTable>(raw_id).unwrap().value_gen(), 3);
    assert_eq!(h.surface.store().try_row::<TextInputTable>(wrapped_id).unwrap().value_gen(), 13);

    h.press("bump-gen");
    assert_eq!(h.surface.store().try_row::<TextInputTable>(raw_id).unwrap().value_gen(), 42);
    assert_eq!(h.surface.store().try_row::<TextInputTable>(wrapped_id).unwrap().value_gen(), 52);
}

#[test]
fn text_input_composition_listeners_subscribe_and_dispatch_all_three_events() {
    static LOG: Mutex<Vec<(&'static str, String)>> = Mutex::new(Vec::new());
    LOG.lock().unwrap().clear();

    #[component]
    fn ImeApp() -> Element {
        rsx! {
            ThemeProvider {
                theme: Theme::LIGHT,
                TextInput {
                    test_id: Some("ime-ti".to_owned()),
                    on_composition_start: move |s: String| {
                        LOG.lock().unwrap().push(("start", s));
                    },
                    on_composition_update: move |s: String| {
                        LOG.lock().unwrap().push(("update", s));
                    },
                    on_composition_end: move |s: String| {
                        LOG.lock().unwrap().push(("end", s));
                    },
                }
            }
        }
    }

    let mut h = UiHarness::new(ImeApp);
    let id = h.find("ime-ti");
    let mask = h.surface.store().node_events_mask(TextInputTable::slot(), id);
    assert_ne!(mask & TextInputEvent::CompositionStart.bit(), 0);
    assert_ne!(mask & TextInputEvent::CompositionUpdate.bit(), 0);
    assert_ne!(mask & TextInputEvent::CompositionEnd.bit(), 0);
    assert_eq!(mask & TextInputEvent::Change.bit(), 0);
    assert_eq!(mask & TextInputEvent::Submit.bit(), 0);

    let mut batch = EventBatchBuf::new();
    batch.push_composition(SurfaceId::ROOT, id, TimestampUs(1), TextInputEvent::CompositionStart, "");
    batch.push_composition(SurfaceId::ROOT, id, TimestampUs(2), TextInputEvent::CompositionUpdate, "にほ");
    batch.push_composition(SurfaceId::ROOT, id, TimestampUs(3), TextInputEvent::CompositionEnd, "日本");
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
fn text_input_disabled_read_only_secure_multiline_and_nv_table_chaining() {
    #[component]
    fn FlagsAndChainingApp() -> Element {
        let chained = table_attr::<nativeview_image::Image, _>(
            nativeview_image::ImageRow {
                alt: "chained-icon".to_owned(),
                ..Default::default()
            },
            nativeview_image::ImageRow::write,
        );
        rsx! {
            ThemeProvider {
                theme: Theme::LIGHT,
                TextInput {
                    test_id: Some("disabled-ti".to_owned()),
                    disabled: true,
                    read_only: true,
                    value: "locked".to_owned(),
                }
                TextInput {
                    test_id: Some("secure-multi-ti".to_owned()),
                    secure: true,
                    multiline: true,
                    value: "secret".to_owned(),
                    nv_table: Some(chained),
                }
            }
        }
    }

    let h = UiHarness::new(FlagsAndChainingApp);
    let store = h.surface.store();

    let dis_id = h.find("disabled-ti");
    let dis_ti = store.try_row::<TextInputTable>(dis_id).expect("disabled TextInput row");
    assert!(dis_ti.read_only());
    let dis_inter = store.try_row::<Interaction>(dis_id).expect("disabled Interaction row");
    assert!(!dis_inter.focusable(), "disabled TextInput must not be focusable");
    assert!(dis_inter.disabled());
    assert_eq!(dis_inter.tab_index(), Some(-1));

    let sec_id = h.find("secure-multi-ti");
    let sec_ti = store.try_row::<TextInputTable>(sec_id).expect("secure+multiline TextInput row");
    assert!(sec_ti.secure());
    assert!(sec_ti.multiline());
    assert!(is_password_input(sec_ti));
    assert!(
        !effective_multiline(sec_ti),
        "secure && multiline must resolve to single-line password"
    );
    let chained_img = store
        .try_row::<nativeview_image::Image>(sec_id)
        .expect("chained nv_table must land on the exact same TextInput node");
    assert_eq!(chained_img.alt(), "chained-icon");
}
