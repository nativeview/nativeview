//! A press says which modifier keys were held, as the pointer events around it do.

use super::*;

fn press_flags(f: &mut Fx, down: EventFlags, up: EventFlags) -> EventFlags {
    for (event, buttons, flags) in [(Down, 1, down), (Up, 0, up)] {
        f.raw.clear();
        f.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(10_000), event, x: 10.0, y: 10.0, pointer_id: 1, buttons, pointer_type: NV_POINTER_TYPE_MOUSE, flags });
        f.out.clear();
        let _ = f.scene.resolve_pointer(&f.store, &f.raw.as_validated().get(0).expect("a sample"), &mut f.out);
    }
    f.out.as_validated().iter().find(|e| e.interaction() == Some(Press)).expect("a press").flags()
}

#[test]
fn a_press_has_the_modifiers_of_the_release_as_a_click_of_the_browser() {
    let mut f = Fx::new(None);
    let (none, alt) = (EventFlags::EMPTY, EventFlags::MOD_ALT);
    assert_eq!(press_flags(&mut f, none, none), none);
    assert_eq!(press_flags(&mut f, alt, alt), alt);
    assert_eq!(press_flags(&mut f, none, alt), alt, "pressed while the button was down");
    assert_eq!(press_flags(&mut f, alt, none), none, "let go before the button");
    for modifier in [EventFlags::MOD_META, EventFlags::MOD_CTRL, EventFlags::MOD_SHIFT] {
        assert_eq!(press_flags(&mut f, modifier | alt, modifier | alt), modifier | alt);
    }
}
