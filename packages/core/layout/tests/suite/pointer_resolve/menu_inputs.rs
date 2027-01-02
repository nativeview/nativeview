//! A request for a context menu says how it was made, and goes to the nearest listener that takes it.

use nativeview_abi::{MenuInput, NV_POINTER_TYPE_PEN};
use nativeview_tables::tables::MenuInputs;

use super::*;

const MENU: InteractionEvent = InteractionEvent::ContextMenu;

/// `f.a` takes `inputs`, and the root all if `around`.
fn listening(inputs: MenuInputs, around: bool) -> Fx {
    let mut f = Fx::new(None);
    f.scene.set_context_menu_on_secondary_down(true);
    let mut changes = ChangeSet::default();
    let mut tx = f.store.tx();
    tx.edit::<Interaction>(f.a).listeners(all_pointer_events().with(MENU)).menu_inputs(inputs);
    if around {
        tx.edit::<Interaction>(NodeId::ROOT).listen(MENU);
    }
    tx.commit_into(&mut changes);
    f.scene.commit_frame(&f.store, &changes);
    f
}

fn send(f: &mut Fx, event: InteractionEvent, pointer_type: u8, button: u8, buttons: u16, at_ms: u64) {
    let flags = EventFlags::MOD_ALT.with_pointer_button(button);
    f.raw.clear();
    f.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(at_ms * 1_000), event, x: 20.0, y: 25.0, pointer_id: 1, buttons, pointer_type, flags });
    f.out.clear();
    let _ = f.scene.resolve_pointer(&f.store, &f.raw.as_validated().get(0).expect("a sample"), &mut f.out);
}

fn menus(f: &Fx) -> Vec<(NodeId, MenuInput, u8, bool)> {
    let menus = f.out.as_validated();
    menus.iter().filter(|e| e.interaction() == Some(MENU)).map(|e| (e.node(), e.menu_input(), e.pointer_type(), e.alt())).collect()
}

fn right_click(f: &mut Fx, on_down: bool) -> Vec<(NodeId, MenuInput, u8, bool)> {
    f.scene.set_context_menu_on_secondary_down(on_down);
    send(f, Down, NV_POINTER_TYPE_MOUSE, 2, 2, 10);
    let mut heard = menus(f);
    send(f, Up, NV_POINTER_TYPE_MOUSE, 2, 0, 20);
    heard.extend(menus(f));
    heard
}

fn long_press(f: &mut Fx, pointer_type: u8) -> Vec<(NodeId, MenuInput, u8, bool)> {
    send(f, Down, pointer_type, 0, 1, 1_000);
    f.out.clear();
    for at_ms in [1_000, 1_000 + 2 * u64::from(nativeview_abi::runtime::LONG_PRESS_MS)] {
        let _ = f.scene.tick_gestures(&f.store, S, at_ms, &mut f.out);
    }
    let heard = menus(f);
    send(f, Cancel, pointer_type, 0, 0, 3_000);
    heard
}

fn menu_key(f: &mut Fx) -> Vec<(NodeId, MenuInput, u8, bool)> {
    let focus = nativeview_tables::interaction::FocusModality::Keyboard;
    let _ = f.scene.set_focus_in_store(&f.store, Some(f.a), focus);
    f.raw.clear();
    f.raw.push_key_down(nativeview_abi::KeyEventInput { surface: S, node: NodeId::ROOT, timestamp: TimestampUs(20_000), key: "ContextMenu", code: "ContextMenu", flags: EventFlags::EMPTY, key_code: 0 });
    let _ = f.scene.synthesize_context_menu_key(&f.store, &f.raw.as_validated().get(0).expect("a key"), &mut f.out);
    menus(f)
}

#[test]
fn each_request_says_how_it_was_made() {
    let mut f = listening(MenuInputs::ALL, false);
    for on_down in [true, false] {
        assert_eq!(right_click(&mut f, on_down), [(f.a, MenuInput::Pointer, NV_POINTER_TYPE_MOUSE, true)]);
    }
    for kind in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN] {
        assert_eq!(long_press(&mut f, kind), [(f.a, MenuInput::Touch, kind, false)]);
    }
    assert_eq!(menu_key(&mut f), [(f.a, MenuInput::Keyboard, NV_POINTER_TYPE_MOUSE, false)]);
}

#[test]
fn a_request_goes_to_the_nearest_listener_that_takes_it() {
    for around in [false, true] {
        let others = if around { vec![NodeId::ROOT] } else { vec![] };
        let who = |heard: Vec<(NodeId, MenuInput, u8, bool)>| heard.into_iter().map(|(node, ..)| node).collect::<Vec<_>>();

        let mut f = listening(MenuInputs::TOUCH, around);
        assert_eq!(who(right_click(&mut f, true)), others);
        assert_eq!(who(right_click(&mut f, false)), others);
        assert_eq!(who(menu_key(&mut f)), others, "the menu key goes with the mouse");
        assert_eq!(who(long_press(&mut f, NV_POINTER_TYPE_TOUCH)), [f.a]);

        let mut f = listening(MenuInputs::POINTER, around);
        assert_eq!(who(right_click(&mut f, true)), [f.a]);
        assert_eq!(who(menu_key(&mut f)), [f.a]);
        assert_eq!(who(long_press(&mut f, NV_POINTER_TYPE_TOUCH)), others);
    }
}
