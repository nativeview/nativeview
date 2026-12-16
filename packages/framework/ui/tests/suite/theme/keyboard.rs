//! Headless integration tests for keyboard layout & accessory primitives:
//! - [`SuggestionBar`] chips preserving focus (`keep_focus_on_press == true`)
//! - [`KeyboardStickyView`] bottom lift + `offset_closed` / `offset_opened` + safe-area consumption
//! - [`KeyboardAccessoryView`] reactive [`KeyboardAccessoryInset`] coordination across
//!   `WhenKeyboardVisible`, `WhenFocused`, and `Always`
//! - Compound [`KeyboardToolbar`] (`Prev`, `Next`, `Content`, `Done`) non-focus-stealing actions

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_interop::traits::{
    KeyboardInsetFlags, KeyboardInsets, ReactiveTraitStore, SafeAreaInsets, TraitStore,
};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_tables::tables::{Accessibility, AriaRole, Display, Interaction, Layout};
use nativeview_ui::{
    use_effective_bottom_inset, use_focus_scope, use_keyboard_accessory_inset,
    use_safe_area_insets, AccessoryVisibility, AppBrand, Appearance, FocusScope,
    FocusScopeProvider, KeyboardAccessoryView, KeyboardAvoidingView, KeyboardStickyView,
    KeyboardToolbar, KeyboardToolbarContent, KeyboardToolbarDone, KeyboardToolbarNext,
    KeyboardToolbarPrev, SuggestionBar, SuggestionItem, ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, view, AnyView, Node, Text, TraitProvider, View};

use crate::common::UiHarness;

thread_local! {
    static KB_STORE: RefCell<Option<ReactiveTraitStore>> = const { RefCell::new(None) };
    static FOCUS_SIG: RefCell<Option<LocalSignal<FocusScope>>> = const { RefCell::new(None) };
}

fn with_keyboard_store<F, V>(safe_area: SafeAreaInsets, keyboard: KeyboardInsets, body: F) -> impl View
where
    F: FnOnce() -> V,
    V: View + 'static,
{
    let mut raw = TraitStore::new();
    raw.set::<SafeAreaInsets>(safe_area);
    raw.set::<KeyboardInsets>(keyboard);
    let store = ReactiveTraitStore::new_root(raw);
    KB_STORE.with(|slot| *slot.borrow_mut() = Some(store.clone()));
    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    TraitProvider::new(store, ThemeProvider::new().theme(theme).children(body()))
}

#[component]
fn SafeBottomReadout(#[prop(default = "safe-bottom")] test_id: &'static str) -> impl View {
    Text(move || format!("{}", use_safe_area_insets().bottom)).test_id(test_id)
}

#[component]
fn InsetMetricsReadout(#[prop(default = "metrics")] test_id: &'static str) -> impl View {
    Text(move || {
        format!(
            "{}:{}",
            use_keyboard_accessory_inset(),
            use_effective_bottom_inset()
        )
    })
    .test_id(test_id)
}

#[component]
fn CaptureFocusScope() -> impl View {
    let sig = use_focus_scope();
    FOCUS_SIG.with(|slot| *slot.borrow_mut() = sig);
    Node::new()
}

fn inset_bottom_px(h: &UiHarness, id: nativeview_abi::NodeId) -> f32 {
    let layout = h
        .surface
        .store()
        .try_row::<Layout>(id)
        .expect("node must have Layout row");
    let bottom = layout.inset_bottom();
    assert!(!bottom.is_auto(), "expected concrete bottom inset, got AUTO");
    bottom.value()
}

fn display_of(h: &UiHarness, id: nativeview_abi::NodeId) -> Display {
    h.surface
        .store()
        .try_row::<Layout>(id)
        .map_or(Display::Flex, |l| l.display())
}

#[test]
fn suggestion_bar_chips_keep_focus_on_press_and_fire_on_select() {
    let picked: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let picked_cb = Rc::clone(&picked);

    let mut h = UiHarness::new(move || {
        with_keyboard_store(SafeAreaInsets::ZERO, KeyboardInsets::HIDDEN, move || {
            let items = vec![SuggestionItem::new("On my way"), SuggestionItem::new("Sounds good")];
            view! {
                SuggestionBar(
                    test_id: "bar",
                    items: items,
                    on_select: move |item: SuggestionItem| {
                        picked_cb.borrow_mut().push(item.value);
                    },
                )
            }
        })
    });

    for tid in ["suggestion-chip-0", "suggestion-chip-1"] {
        let chip = h.find(tid);
        let inter = h
            .surface
            .store()
            .try_row::<Interaction>(chip)
            .expect("chip must have Interaction row");
        assert!(
            inter.keep_focus_on_press(),
            "{tid} must set keep_focus_on_press(true) so tapping chips never collapses the keyboard"
        );
    }

    h.press("suggestion-chip-1");
    assert_eq!(picked.borrow().as_slice(), &["Sounds good"]);
}

#[test]
fn keyboard_sticky_view_lifts_by_effective_bottom_inset_and_offsets() {
    KB_STORE.with(|s| *s.borrow_mut() = None);
    let enabled_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let inc_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let enabled_cap = Rc::clone(&enabled_slot);
    let inc_cap = Rc::clone(&inc_slot);

    let mut h = UiHarness::new(move || {
        with_keyboard_store(
            SafeAreaInsets::new(47.0, 0.0, 34.0, 0.0),
            KeyboardInsets::HIDDEN,
            move || {
                let enabled = Signal::new(true);
                let include_safe_area = Signal::new(true);
                *enabled_cap.borrow_mut() = Some(enabled);
                *inc_cap.borrow_mut() = Some(include_safe_area);
                view! {
                    KeyboardStickyView(
                        test_id: "sticky",
                        offset_closed: 8.0,
                        offset_opened: 12.0,
                        include_safe_area: include_safe_area,
                        enabled: enabled,
                    ) {
                        SafeBottomReadout(test_id: "sticky-safe-bottom")
                    }
                }
            },
        )
    });
    let enabled = enabled_slot.borrow().expect("enabled signal");
    let include_safe_area = inc_slot.borrow().expect("include_safe_area signal");
    let store = KB_STORE.with(|s| s.borrow().clone()).expect("trait store");
    let sticky = h.find("sticky");

    // 1. Keyboard hidden: safe_area.bottom (34) + offset_closed (8) = 42, bottom safe area consumed.
    assert_eq!(inset_bottom_px(&h, sticky), 42.0);
    assert_eq!(h.text_of("sticky-safe-bottom"), "0");

    // 2. Keyboard opens (300, overlay): effective_bottom_inset (300) + offset_opened (12) = 312.
    h.surface.in_root_scope(|| {
        assert!(store.set::<KeyboardInsets>(KeyboardInsets::new(
            300.0,
            250,
            KeyboardInsetFlags::VISIBLE,
        )));
    });
    h.render();
    assert_eq!(inset_bottom_px(&h, sticky), 312.0);

    // 3. Keyboard opens with OS_ADJUSTS_RESIZE: effective_bottom_inset (0) + offset_opened (12) = 12.
    h.surface.in_root_scope(|| {
        assert!(store.set::<KeyboardInsets>(KeyboardInsets::new(
            300.0,
            250,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
        )));
    });
    h.render();
    assert_eq!(inset_bottom_px(&h, sticky), 12.0);

    // 4. Disabled: bottom drops to 0 and bottom safe area is no longer consumed.
    h.surface.in_root_scope(|| {
        enabled.set(false);
    });
    h.render();
    assert_eq!(inset_bottom_px(&h, sticky), 0.0);
    assert_eq!(h.text_of("sticky-safe-bottom"), "34");

    // 5. Re-enabled with include_safe_area = false & keyboard hidden: 0 + offset_closed (8) = 8.
    h.surface.in_root_scope(|| {
        store.set::<KeyboardInsets>(KeyboardInsets::HIDDEN);
        include_safe_area.set(false);
        enabled.set(true);
    });
    h.render();
    assert_eq!(inset_bottom_px(&h, sticky), 8.0);
    assert_eq!(h.text_of("sticky-safe-bottom"), "34");
}

#[test]
fn keyboard_accessory_view_coordinates_inset_for_when_keyboard_visible() {
    KB_STORE.with(|s| *s.borrow_mut() = None);
    let mut h = UiHarness::new(|| {
        with_keyboard_store(
            SafeAreaInsets::new(47.0, 0.0, 34.0, 0.0),
            KeyboardInsets::HIDDEN,
            || {
                view! {
                    KeyboardAccessoryView(
                        test_id: "acc-root",
                        visibility: AccessoryVisibility::WhenKeyboardVisible,
                        accessory_height: 48.0,
                        accessory: AnyView::new(view! {
                            Node(test_id: "acc-inner") {
                                InsetMetricsReadout(test_id: "acc-self-metrics")
                            }
                        }),
                    ) {
                        Node {
                            InsetMetricsReadout(test_id: "body-metrics")
                            KeyboardAvoidingView(test_id: "kav") {
                                Text("Form")
                            }
                        }
                    }
                }
            },
        )
    });
    let store = KB_STORE.with(|s| s.borrow().clone()).expect("trait store");
    let root = h.find("acc-root");
    let children = h.children_of(root);
    assert_eq!(children.len(), 2, "root holds wrapped body and sticky accessory");
    let sticky_node = children[1];
    let kav = h.find("kav");

    // Sticky container must preserve focus on press.
    let sticky_inter = h
        .surface
        .store()
        .try_row::<Interaction>(sticky_node)
        .expect("sticky accessory must have Interaction row");
    assert!(sticky_inter.keep_focus_on_press());

    // 1. Keyboard hidden: accessory hidden, inset = 0, KAV pads safe area only (34).
    assert_eq!(display_of(&h, sticky_node), Display::None);
    assert_eq!(h.text_of("body-metrics"), "0:34");
    assert_eq!(h.padding(kav).bottom, 34.0);

    // 2. Keyboard visible (300): accessory visible, inset = 48, KAV pads 300 + 48 = 348.
    //    The accessory itself must NOT see its own KeyboardAccessoryInset (reads 0:300).
    h.surface.in_root_scope(|| {
        store.set::<KeyboardInsets>(KeyboardInsets::new(300.0, 250, KeyboardInsetFlags::VISIBLE));
    });
    h.render();
    assert_ne!(display_of(&h, sticky_node), Display::None);
    assert_eq!(inset_bottom_px(&h, sticky_node), 300.0);
    assert_eq!(h.text_of("body-metrics"), "48:348");
    assert_eq!(h.text_of("acc-self-metrics"), "0:300");
    assert_eq!(h.padding(kav).bottom, 348.0);

    // 3. Keyboard visible with OS_ADJUSTS_RESIZE: KAV pads 0 + 48 = 48, sticky sits at 0.
    h.surface.in_root_scope(|| {
        store.set::<KeyboardInsets>(KeyboardInsets::new(
            300.0,
            250,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
        ));
    });
    h.render();
    assert_eq!(inset_bottom_px(&h, sticky_node), 0.0);
    assert_eq!(h.text_of("body-metrics"), "48:48");
    assert_eq!(h.padding(kav).bottom, 48.0);

    // 4. Keyboard dismissed: inset returns to 0 cleanly.
    h.surface.in_root_scope(|| {
        store.set::<KeyboardInsets>(KeyboardInsets::HIDDEN);
    });
    h.render();
    assert_eq!(display_of(&h, sticky_node), Display::None);
    assert_eq!(h.text_of("body-metrics"), "0:34");
    assert_eq!(h.padding(kav).bottom, 34.0);
}

#[test]
fn keyboard_accessory_view_supports_when_focused_and_always_modes() {
    KB_STORE.with(|s| *s.borrow_mut() = None);
    FOCUS_SIG.with(|s| *s.borrow_mut() = None);
    let vis_slot: Rc<RefCell<Option<LocalSignal<AccessoryVisibility>>>> =
        Rc::new(RefCell::new(None));
    let vis_cap = Rc::clone(&vis_slot);

    let mut h = UiHarness::new(move || {
        with_keyboard_store(
            SafeAreaInsets::new(0.0, 0.0, 34.0, 0.0),
            KeyboardInsets::HIDDEN,
            move || {
                let visibility = LocalSignal::new(AccessoryVisibility::WhenFocused);
                *vis_cap.borrow_mut() = Some(visibility);
                view! {
                    FocusScopeProvider {
                        CaptureFocusScope()
                        KeyboardAccessoryView(
                            test_id: "acc-mode",
                            visibility: visibility,
                            accessory_height: 44.0,
                            accessory: AnyView::new(view! {
                                Node(test_id: "acc-bar") { Text("Bar") }
                            }),
                        ) {
                            Node {
                                InsetMetricsReadout(test_id: "mode-metrics")
                                KeyboardAvoidingView(test_id: "kav-mode") {
                                    Text("Form")
                                }
                            }
                        }
                    }
                }
            },
        )
    });
    let visibility = vis_slot.borrow().expect("visibility signal");
    let store = KB_STORE.with(|s| s.borrow().clone()).expect("trait store");
    let focus_sig = FOCUS_SIG.with(|s| *s.borrow()).expect("focus scope signal");
    let sticky_node = h.children_of(h.find("acc-mode"))[1];
    let kav = h.find("kav-mode");

    // 1. WhenFocused with no focus and hidden keyboard -> hidden, inset 0.
    assert_eq!(display_of(&h, sticky_node), Display::None);
    assert_eq!(h.text_of("mode-metrics"), "0:34");
    assert_eq!(h.padding(kav).bottom, 34.0);

    // 2. Focus an input while keyboard stays hidden (desktop / hardware keyboard) -> visible!
    h.surface.in_root_scope(|| {
        focus_sig.with_mut(|scope| {
            scope.register("email");
            scope.focus("email");
        });
    });
    h.render();
    assert_ne!(display_of(&h, sticky_node), Display::None);
    assert_eq!(h.text_of("mode-metrics"), "44:78");
    assert_eq!(h.padding(kav).bottom, 78.0);
    assert_eq!(inset_bottom_px(&h, sticky_node), 34.0);

    // 3. Blur focus -> hidden again, inset returns to 0.
    h.surface.in_root_scope(|| {
        focus_sig.with_mut(FocusScope::blur);
    });
    h.render();
    assert_eq!(display_of(&h, sticky_node), Display::None);
    assert_eq!(h.text_of("mode-metrics"), "0:34");
    assert_eq!(h.padding(kav).bottom, 34.0);

    // 4. Switch to Always (chat composer pattern): visible even with no focus & hidden keyboard.
    h.surface.in_root_scope(|| {
        visibility.set(AccessoryVisibility::Always);
    });
    h.render();
    assert_ne!(display_of(&h, sticky_node), Display::None);
    assert_eq!(inset_bottom_px(&h, sticky_node), 34.0);
    assert_eq!(h.text_of("mode-metrics"), "44:78");
    assert_eq!(h.padding(kav).bottom, 78.0);

    // 5. Open keyboard in Always mode: lifts above keyboard (280) and KAV pads 280 + 44 = 324.
    h.surface.in_root_scope(|| {
        store.set::<KeyboardInsets>(KeyboardInsets::new(280.0, 250, KeyboardInsetFlags::VISIBLE));
    });
    h.render();
    assert_eq!(inset_bottom_px(&h, sticky_node), 280.0);
    assert_eq!(h.text_of("mode-metrics"), "44:324");
    assert_eq!(h.padding(kav).bottom, 324.0);
}

#[test]
fn keyboard_toolbar_compound_controls_keep_focus_and_fire_callbacks() {
    KB_STORE.with(|s| *s.borrow_mut() = None);
    let events: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let prev_disabled_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let prev_disabled_cap = Rc::clone(&prev_disabled_slot);

    let e_prev = Rc::clone(&events);
    let e_next = Rc::clone(&events);
    let e_done = Rc::clone(&events);

    let mut h = UiHarness::new(move || {
        with_keyboard_store(
            SafeAreaInsets::new(0.0, 20.0, 34.0, 16.0),
            KeyboardInsets::HIDDEN,
            move || {
                let prev_disabled = Signal::new(true);
                *prev_disabled_cap.borrow_mut() = Some(prev_disabled);
                view! {
                    KeyboardToolbar(test_id: "kb-toolbar") {
                        KeyboardToolbarPrev(
                            test_id: "kb-prev",
                            disabled: prev_disabled,
                            on_press: move |()| e_prev.borrow_mut().push("prev"),
                        )
                        KeyboardToolbarNext(
                            test_id: "kb-next",
                            on_press: move |()| e_next.borrow_mut().push("next"),
                        )
                        KeyboardToolbarContent(test_id: "kb-content") {
                            SuggestionBar(
                                test_id: "kb-suggestions",
                                items: vec![SuggestionItem::new("Thanks!")],
                            )
                        }
                        KeyboardToolbarDone(
                            test_id: "kb-done",
                            on_press: move |()| e_done.borrow_mut().push("done"),
                        )
                    }
                }
            },
        )
    });

    let prev_disabled = prev_disabled_slot.borrow().expect("prev_disabled signal");
    let toolbar = h.find("kb-toolbar");
    let prev = h.find("kb-prev");
    let next = h.find("kb-next");
    let done = h.find("kb-done");

    // Horizontal safe area padding applied on KeyboardToolbar (base sm + left=16 / right=20).
    let pad = h.padding(toolbar);
    assert!(pad.left >= 16.0, "left padding should include 16px safe area, got {}", pad.left);
    assert!(pad.right >= 20.0, "right padding should include 20px safe area, got {}", pad.right);
    assert!(
        pad.right > pad.left,
        "asymmetric safe area (right=20 > left=16) must reflect in toolbar padding"
    );

    // Toolbar and all action buttons must set keep_focus_on_press(true).
    for (name, id) in [
        ("toolbar", toolbar),
        ("prev", prev),
        ("next", next),
        ("done", done),
    ] {
        let inter = h
            .surface
            .store()
            .try_row::<Interaction>(id)
            .expect("toolbar node must have Interaction row");
        assert!(inter.keep_focus_on_press(), "{name} must keep focus on press");
    }

    // Buttons have Button ARIA role and default Done label is "Done".
    for id in [prev, next, done] {
        let aria = h
            .surface
            .store()
            .try_row::<Accessibility>(id)
            .expect("button must have Accessibility row");
        assert_eq!(aria.role(), Some(AriaRole::Button));
    }
    assert_eq!(h.text_of("kb-done"), "Done");

    // Disabled Prev ignores press; enabled Next and Done fire callbacks.
    h.press("kb-prev");
    h.press("kb-next");
    h.press("kb-done");
    assert_eq!(events.borrow().as_slice(), &["next", "done"]);

    // Enable Prev -> fires callback cleanly.
    h.surface.in_root_scope(|| prev_disabled.set(false));
    h.render();
    h.press("kb-prev");
    assert_eq!(events.borrow().as_slice(), &["next", "done", "prev"]);
}
