//! Dialogs and sheets on a phone: they keep their padding beside the safe area, and open no keyboard that nobody asked for.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::EdgeInsets;
use nativeview_engine::pick_modal_initial_focus;
use nativeview_engine::semantics::ModalAwareSemanticOracle;
use nativeview_interop::traits::{ContainerSize, PointerKind, SafeAreaInsets, SizeClass};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::FocusModality;
use nativeview_ui::prelude::*;
use nativeview_view::{KeyedRemount, Text, view};

use crate::common::UiHarness;

fn on(h: &mut UiHarness, size: SizeClass, pointer: PointerKind, safe: SafeAreaInsets) {
    let traits = h.traits.clone();
    h.surface.run_in_runtime(|| {
        traits.set::<SizeClass>(size);
        traits.set::<ContainerSize>(if size == SizeClass::Compact { ContainerSize::new(390.0, 844.0) } else { ContainerSize::new(1024.0, 768.0) });
        traits.set::<PointerKind>(pointer);
        traits.set::<SafeAreaInsets>(safe);
    });
    h.render();
}

/// The element that gets the focus when `modal` opens.
fn initial_focus(h: &UiHarness, modal: &str) -> Option<NodeId> {
    pick_modal_initial_focus(h.surface.store(), &ModalAwareSemanticOracle, h.find(modal), &mut Vec::new())
}

fn insets(top: f32, right: f32, bottom: f32, left: f32) -> EdgeInsets {
    EdgeInsets { top, right, bottom, left }
}

#[test]
fn a_dialog_at_the_bottom_adds_the_safe_area_to_its_padding() {
    let mut h = UiHarness::new(|| view! { Dialog(open: true, test_id: "dialog", title: "Settings") { Text("Body") } });
    on(&mut h, SizeClass::Expanded, PointerKind::Fine, SafeAreaInsets::new(0.0, 0.0, 0.0, 0.0));
    let own = h.padding(h.find("dialog"));
    assert!(own.left > 0.0 && own.top > 0.0, "{own:?}");

    // Without a safe area, as in a narrow browser window, and with one, upright and on its side.
    for (top, right, bottom, left) in [(0.0, 0.0, 0.0, 0.0), (59.0, 0.0, 34.0, 0.0), (0.0, 59.0, 21.0, 59.0)] {
        on(&mut h, SizeClass::Compact, PointerKind::Coarse, SafeAreaInsets::new(top, right, bottom, left));
        assert_eq!(h.padding(h.find("dialog")), insets(own.top, own.right + right, own.bottom + bottom, own.left + left));
    }
    // Wide again: nothing of it stays.
    on(&mut h, SizeClass::Expanded, PointerKind::Fine, SafeAreaInsets::new(0.0, 20.0, 20.0, 20.0));
    assert_eq!(h.padding(h.find("dialog")), own);
}

#[test]
fn a_padding_of_the_app_still_counts_at_the_bottom() {
    let mut h = UiHarness::new(|| view! {
        Dialog(open: true, test_id: "dialog", nv_style: TypedStyle::new().padding(7.0)) { Text("Body") }
    });
    on(&mut h, SizeClass::Compact, PointerKind::Coarse, SafeAreaInsets::new(0.0, 0.0, 34.0, 0.0));
    assert_eq!(h.padding(h.find("dialog")), insets(7.0, 7.0, 7.0, 7.0));
}

#[test]
fn a_finger_opens_no_keyboard_with_a_dialog_or_a_sheet() {
    let mut h = UiHarness::new(|| view! {
        Dialog(open: true, test_id: "modal", title: "Rename") { Input(test_id: "field") Button(test_id: "save") { Text("Save") } }
    });
    let none = SafeAreaInsets::new(0.0, 0.0, 0.0, 0.0);
    on(&mut h, SizeClass::Expanded, PointerKind::Fine, none);
    let at_a_mouse = initial_focus(&h, "modal");
    assert!(at_a_mouse.is_some() && at_a_mouse != Some(h.find("modal")), "the first field, as before");
    for size in [SizeClass::Compact, SizeClass::Expanded] {
        on(&mut h, size, PointerKind::Coarse, none);
        assert_eq!(initial_focus(&h, "modal"), Some(h.find("modal")));
    }

    let mut h = UiHarness::new(|| view! {
        Sheet(open: true, test_id: "modal", title: "Rename") { Input(test_id: "field") }
    });
    on(&mut h, SizeClass::Compact, PointerKind::Coarse, none);
    assert_eq!(initial_focus(&h, "modal"), Some(h.find("modal")));
}

/// The point of the dialog is to write: the field asks for the focus and gets it, also with a finger.
#[test]
fn a_field_that_asks_for_the_focus_gets_it_in_every_dialog() {
    let mut h = UiHarness::new(|| view! {
        Dialog(open: true, test_id: "modal", title: "Rename") {
            Button(test_id: "help") { Text("Help") }
            Input(test_id: "field", autofocus: true)
        }
    });
    for pointer in [PointerKind::Fine, PointerKind::Coarse] {
        on(&mut h, SizeClass::Compact, pointer, SafeAreaInsets::new(0.0, 0.0, 34.0, 0.0));
        assert_eq!(initial_focus(&h, "modal"), Some(h.find("field")), "{pointer:?}");
    }
}

/// Not only the rule: a real tap opens a real dialog, whose content is only made then.
#[test]
fn a_dialog_opened_with_a_tap_has_the_focus_itself() {
    let kept = Rc::new(Cell::new(None));
    let out = Rc::clone(&kept);
    let mut h = UiHarness::new(move || {
        let shown: LocalSignal<Option<bool>> = LocalSignal::new(None);
        out.set(Some(shown));
        view! {
            Col {
                Button(test_id: "opener", on_press: move |()| shown.set(Some(false))) { Text("Check") }
                Dialog(open: move || shown.with(Option::is_some), test_id: "modal", title: "Check") {
                    {KeyedRemount::new(move || shown.get(), move |writes: &Option<bool>| {
                        writes.map(|writes| view! { Input(test_id: "field", autofocus: writes) })
                    })}
                }
            }
        }
    });
    let shown = kept.get().expect("the view was built");
    on(&mut h, SizeClass::Compact, PointerKind::Coarse, SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0));
    let opener = h.find("opener");
    h.backend.set_focus(h.surface.store(), Some(opener), FocusModality::Pointer);
    for writes in [false, true, false] {
        h.surface.run_in_runtime(|| shown.set(Some(writes)));
        h.render();
        let has_it = h.backend.interaction_tracker().focused();
        assert_eq!(has_it, Some(h.find(if writes { "field" } else { "modal" })), "writes: {writes}");
        h.surface.run_in_runtime(|| shown.set(None));
        h.render();
        assert_eq!(h.backend.interaction_tracker().focused(), Some(opener), "and it goes back");
    }
}
