use super::*;

#[test]
fn right_click_and_context_menu_keys_synthesize_context_menu_and_respect_modal() {
    let mut f = Fx::new(None);
    {
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(f.a).listeners(all_pointer_events().with(InteractionEvent::ContextMenu));
        tx.commit_into(&mut changes);
    }
    let send_btn2 = |f: &mut Fx, phase: InteractionEvent, x: f32, y: f32, buttons: u16| -> PointerResolution {
        f.raw.clear();
        f.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(10_000), event: phase, x, y, pointer_id: 1, buttons, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY.with_pointer_button(2) });
        f.out.clear();
        f.scene.resolve_pointer(&f.store, &f.raw.as_validated().get(0).expect("ev"), &mut f.out).expect("resolved")
    };
    let send_btn = |f: &mut Fx, phase: InteractionEvent, button: u8, buttons: u16| {
        f.raw.clear();
        f.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(15_000), event: phase, x: 20.0, y: 25.0, pointer_id: 1, buttons, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY.with_pointer_button(button) });
        f.out.clear();
        f.scene.resolve_pointer(&f.store, &f.raw.as_validated().get(0).expect("ev"), &mut f.out).expect("resolved")
    };

    // Button-down convention (macOS, Linux): ContextMenu synthesizes on secondary Down, not Up.
    f.scene.set_context_menu_on_secondary_down(true);
    let r_down = send_btn2(&mut f, Down, 20.0, 25.0, 2);
    assert!(r_down.outcome.contains(O::CONSUMED));
    let cm = f.out.as_validated().iter().find(|e| e.interaction() == Some(InteractionEvent::ContextMenu));
    assert_eq!(cm.map(|e| (e.node(), e.x(), e.y())), Some((f.a, 20.0, 25.0)));
    assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(Press)), "right-click never emits Press");
    let _ = send_btn2(&mut f, Up, 20.0, 25.0, 0);
    assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(InteractionEvent::ContextMenu)), "Up must not re-emit ContextMenu");

    // Chorded Left+Right (Left already held) must NOT synthesize ContextMenu on Down or Up.
    let _ = send_btn(&mut f, Down, 0, 1);
    let r_chord_down = send_btn(&mut f, Down, 2, 3);
    assert!(!r_chord_down.outcome.contains(O::CONSUMED));
    assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(InteractionEvent::ContextMenu)));
    let _ = send_btn(&mut f, Up, 0, 2);
    let r_chord_up = send_btn(&mut f, Up, 2, 0);
    assert!(!r_chord_up.outcome.contains(O::CONSUMED));
    assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(InteractionEvent::ContextMenu)));

    // Button-up convention (Windows): ContextMenu synthesizes on secondary Up; both chord orders suppress it.
    f.scene.set_context_menu_on_secondary_down(false);
    let r_win_down = send_btn2(&mut f, Down, 20.0, 25.0, 2);
    assert!(!r_win_down.outcome.contains(O::CONSUMED));
    assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(InteractionEvent::ContextMenu)));
    let r_win_up = send_btn2(&mut f, Up, 20.0, 25.0, 0);
    assert!(r_win_up.outcome.contains(O::CONSUMED));
    let cm = f.out.as_validated().iter().find(|e| e.interaction() == Some(InteractionEvent::ContextMenu));
    assert_eq!(cm.map(|e| (e.node(), e.x(), e.y())), Some((f.a, 20.0, 25.0)));
    assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(Press)), "right-click never emits Press");

    let _ = send_btn(&mut f, Down, 0, 1);
    let _ = send_btn(&mut f, Down, 2, 3);
    let _ = send_btn(&mut f, Up, 0, 2);
    let r_chord1 = send_btn(&mut f, Up, 2, 0);
    assert!(!r_chord1.outcome.contains(O::CONSUMED));
    assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(InteractionEvent::ContextMenu)));

    let _ = send_btn(&mut f, Down, 2, 2);
    let _ = send_btn(&mut f, Down, 0, 3);
    let _ = send_btn(&mut f, Up, 0, 2);
    let r_chord2 = send_btn(&mut f, Up, 2, 0);
    assert!(!r_chord2.outcome.contains(O::CONSUMED));
    assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(InteractionEvent::ContextMenu)));

    // Right-click over a disabled subtree must NOT synthesize ContextMenu under either convention.
    {
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(f.a).disabled(true);
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
    }
    for on_down in [true, false] {
        f.scene.set_context_menu_on_secondary_down(on_down);
        let r_d = send_btn2(&mut f, Down, 20.0, 25.0, 2);
        assert!(!r_d.outcome.contains(O::CONSUMED));
        assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(InteractionEvent::ContextMenu)));
        let r_u = send_btn2(&mut f, Up, 20.0, 25.0, 0);
        assert!(!r_u.outcome.contains(O::CONSUMED));
        assert!(f.out.as_validated().iter().all(|e| e.interaction() != Some(InteractionEvent::ContextMenu)));
    }
    {
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(f.a).disabled(false);
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
    }

    // Keyboard ContextMenu / Shift+F10 targets focused node at its layout box center.
    let _ = f.scene.set_focus_in_store(&f.store, Some(f.a), nativeview_tables::interaction::FocusModality::Keyboard);
    let mut key_buf = EventBatchBuf::with_capacity(2, 16);
    key_buf.push_key_down(nativeview_abi::KeyEventInput { surface: S, node: NodeId::ROOT, timestamp: TimestampUs(20_000), key: "ContextMenu", code: "ContextMenu", flags: EventFlags::EMPTY, key_code: 0 });
    key_buf.push_key_down(nativeview_abi::KeyEventInput { surface: S, node: NodeId::ROOT, timestamp: TimestampUs(21_000), key: "F10", code: "F10", flags: EventFlags::MOD_SHIFT, key_code: 0 });
    for key in key_buf.as_validated().iter() {
        assert!(f.scene.synthesize_context_menu_key(&f.store, &key, &mut f.out));
        let ev = f.out.as_validated().get(0).expect("cm key ev");
        assert_eq!((ev.interaction(), ev.node(), ev.x(), ev.y()), (Some(InteractionEvent::ContextMenu), f.a, 50.0, 25.0));
    }

    // Right-click outside an open modal is blocked by MODAL_BARRIER (no background ContextMenu).
    let mut fm = Fx::new(Some((OverlayLayer::Modal, OverlayFlags::OPEN)));
    {
        let mut changes = ChangeSet::default();
        let mut tx = fm.store.tx();
        tx.edit::<Interaction>(fm.a).listeners(all_pointer_events().with(InteractionEvent::ContextMenu));
        tx.commit_into(&mut changes);
    }
    let r_down = send_btn2(&mut fm, Down, 20.0, 25.0, 2);
    assert_eq!((r_down.outcome, fm.out.len()), (O::MODAL_BARRIER, 0));
    let r_up = send_btn2(&mut fm, Up, 20.0, 25.0, 0);
    assert_eq!((r_up.outcome, fm.out.len()), (O::MODAL_BARRIER, 0));
}
