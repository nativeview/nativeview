//! W3C "process pending pointer capture" runs before `pointercancel` like before every other
//! pointer event. Whatever ends a contact (a scroll drag, a long press, a host drag, the OS or a
//! window blur), the capture the app asked for since the last sample decides who hears of it, once.

use super::{Fx, S};
use nativeview_abi::{
    EventFlags, InteractionEvent, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN,
    NV_POINTER_TYPE_TOUCH, NodeId, TimestampUs,
};
use nativeview_engine::tracker::{PointerCaptureRequest, PointerKey, PointerType};
use nativeview_layout::PointerOutcomeFlags as O;
use nativeview_store::ChangeSet;
use nativeview_tables::tables::Interaction;

use InteractionEvent::{
    ContextMenu, GotPointerCapture as Got, LostPointerCapture as Lost, PointerCancel as Cancel,
    PointerDown as Down, PointerLeave as Leave, PointerMove as Move, PointerUp as Up,
};

/// What ends a contact before its first settled sample.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Scroll,
    LongPress,
    HostDrag,
    Os,
    WindowBlur,
}

const ENDS: [End; 5] = [End::Scroll, End::LongPress, End::HostDrag, End::Os, End::WindowBlur];
const DEVICES: [(u8, PointerType); 2] =
    [(NV_POINTER_TYPE_TOUCH, PointerType::Touch), (NV_POINTER_TYPE_PEN, PointerType::Pen)];

fn ask(f: &mut Fx, key: PointerKey, node: NodeId, capture: bool) {
    f.scene
        .request_pointer_capture(&f.store, PointerCaptureRequest { key, node, capture, after_down: false })
        .expect("the contact is active");
}

/// Ends the contact `key`, down at `(50, 250)`, leaving the resolved events in `f.out`.
fn end(f: &mut Fx, how: End, device: u8, key: PointerKey) {
    match how {
        End::Scroll => {
            let r = f.send(Move, device, key.id, 16, 50.0, 220.0);
            assert!(r.scrolled && r.outcome.contains(O::CONSUMED), "{r:?}");
        }
        End::LongPress => {
            f.tick(16);
            assert!(f.tick(1_000).outcome.contains(O::CONSUMED));
        }
        End::HostDrag => {
            f.out.clear();
            f.scene.take_over_pointer(&f.store, key, S, TimestampUs(16_000), &mut f.out);
        }
        End::Os => {
            f.send(Cancel, device, key.id, 16, 50.0, 250.0);
        }
        End::WindowBlur => {
            f.send(Cancel, NV_POINTER_TYPE_MOUSE, NV_POINTER_ID_ALL, 16, 0.0, 0.0);
        }
    }
}

/// The contact is over for the app: neither its later samples nor the next contact see anything of
/// the old capture.
fn assert_nothing_stale(f: &mut Fx, device: u8, key: PointerKey) {
    f.send(Move, device, key.id, 1_100, 50.0, 252.0);
    let hover_only = |k: &(Option<InteractionEvent>, NodeId)| !matches!(k.0, Some(Got | Lost | Cancel));
    assert!(f.kinds().iter().all(hover_only), "{:?}", f.kinds());
    f.send(Up, device, key.id, 1_110, 50.0, 252.0);
    assert!(f.kinds().iter().all(hover_only), "{:?}", f.kinds());
    f.send(Down, device, key.id + 1, 2_000, 450.0, 50.0);
    let next: Vec<_> = f.kinds().into_iter().filter(|k| matches!(k.0, Some(Down | Got | Lost | Cancel))).collect();
    assert_eq!(next, [(Some(Down), f.outside), (Some(Got), f.outside)]);
}

fn capture_and_cancel(f: &Fx) -> Vec<(Option<InteractionEvent>, NodeId, bool)> {
    let kept = |k| matches!(k, Some(Got | Lost | Cancel));
    f.out
        .as_validated()
        .iter()
        .filter(|e| kept(e.interaction()))
        .map(|e| (e.interaction(), e.node(), e.flags().contains(EventFlags::NO_BUBBLE)))
        .collect()
}

#[test]
fn a_release_requested_on_down_lets_the_cancel_bubble() {
    for (device, kind) in DEVICES {
        for how in ENDS {
            let mut f = Fx::new();
            let key = PointerKey::new(kind, 10);
            f.send(Down, device, key.id, 0, 50.0, 250.0);
            let hit = f.menu;
            ask(&mut f, key, hit, false);
            end(&mut f, how, device, key);
            assert_eq!(
                capture_and_cancel(&f),
                [(Some(Lost), hit, false), (Some(Cancel), hit, false)],
                "{how:?}, device {device}"
            );
            let menus = f.kinds().iter().filter(|k| k.0 == Some(ContextMenu)).count();
            assert_eq!(menus, usize::from(how == End::LongPress));
            assert_nothing_stale(&mut f, device, key);
        }
    }
}

fn drag_after_claim(transfer: bool) {
    for (device, kind) in DEVICES {
        let mut f = Fx::new();
        let key = PointerKey::new(kind, 10);
        f.send(Down, device, key.id, 0, 50.0, 80.0);
        let owner = if transfer { f.outside } else { f.button };
        ask(&mut f, key, owner, true);
        let r = f.send(Move, device, key.id, 16, 50.0, 20.0);
        assert_eq!(f.offset(f.list).1, 0.0, "{kind:?}: {:?}", f.kinds());
        assert!(r.outcome.contains(O::CLAIMED) && !r.outcome.contains(O::CONSUMED));
        let mut expected = Vec::new();
        if transfer {
            expected.extend([(Some(Lost), f.button, false), (Some(Got), owner, false)]);
        }
        assert_eq!(capture_and_cancel(&f), expected);
        assert!(f.kinds().contains(&(Some(Move), owner)));
        f.send(Up, device, key.id, 32, 50.0, 20.0);
        assert!(f.kinds().contains(&(Some(Up), owner)));
        assert_eq!(capture_and_cancel(&f), [(Some(Lost), owner, false)]);
        assert_nothing_stale(&mut f, device, key);
    }
}

#[test]
fn claiming_implicit_capture_keeps_the_drag_with_the_app() {
    drag_after_claim(false);
}

#[test]
fn transferring_capture_keeps_the_drag_with_the_new_owner() {
    drag_after_claim(true);
}

#[test]
fn withdrawing_a_claim_before_it_settles_leaves_scroll_pending() {
    let mut f = Fx::new();
    let key = PointerKey::new(PointerType::Touch, 10);
    f.send(Down, NV_POINTER_TYPE_TOUCH, key.id, 0, 50.0, 250.0);
    let owner = f.outside;
    ask(&mut f, key, owner, true);
    ask(&mut f, key, owner, false);
    end(&mut f, End::Scroll, NV_POINTER_TYPE_TOUCH, key);
    assert_eq!(capture_and_cancel(&f), [(Some(Lost), f.menu, false), (Some(Cancel), f.menu, false)]);
}

#[test]
fn a_transfer_requested_on_down_moves_the_cancel_to_the_new_owner() {
    for (device, kind) in DEVICES {
        for how in ENDS.into_iter().filter(|&how| how != End::Scroll) {
            let mut f = Fx::new();
            let key = PointerKey::new(kind, 10);
            f.send(Down, device, key.id, 0, 50.0, 250.0);
            let (hit, owner) = (f.menu, f.outside);
            ask(&mut f, key, owner, true);
            end(&mut f, how, device, key);
            assert_eq!(
                capture_and_cancel(&f),
                [
                    (Some(Lost), hit, false),
                    (Some(Got), owner, false),
                    (Some(Cancel), owner, true),
                    (Some(Lost), owner, false),
                ],
                "{how:?}, device {device}"
            );
            assert_nothing_stale(&mut f, device, key);
        }
    }
}

#[test]
fn an_unchanged_or_confirmed_capture_is_cancelled_once() {
    for (device, kind) in DEVICES {
        for how in ENDS {
            // Only implicit capture can still be taken by a scroll drag.
            for claim in [false, true].into_iter().filter(|&claim| !claim || how != End::Scroll) {
                let mut f = Fx::new();
                let key = PointerKey::new(kind, 10);
                f.send(Down, device, key.id, 0, 50.0, 250.0);
                let hit = f.menu;
                if claim {
                    ask(&mut f, key, hit, true);
                }
                end(&mut f, how, device, key);
                assert_eq!(
                    capture_and_cancel(&f),
                    [(Some(Cancel), hit, claim), (Some(Lost), hit, false)],
                    "{how:?}, device {device}, claim {claim}"
                );
                assert_nothing_stale(&mut f, device, key);
            }
        }
    }
}

#[test]
fn a_disabled_capture_target_loses_its_capture_once_before_the_cancel() {
    for how in [End::HostDrag, End::Os, End::WindowBlur] {
        let mut f = Fx::new();
        let key = PointerKey::new(PointerType::Touch, 10);
        f.send(Down, NV_POINTER_TYPE_TOUCH, key.id, 0, 50.0, 250.0);
        let (hit, owner) = (f.menu, f.outside);
        ask(&mut f, key, owner, true);
        f.send(Move, NV_POINTER_TYPE_TOUCH, key.id, 8, 51.0, 250.0);
        assert!(f.kinds().contains(&(Some(Got), owner)));
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(owner).disabled(true);
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
        end(&mut f, how, NV_POINTER_TYPE_TOUCH, key);
        assert_eq!(
            capture_and_cancel(&f),
            [(Some(Lost), owner, false), (Some(Cancel), hit, false)],
            "{how:?}"
        );
        let leaves = f.kinds().iter().filter(|k| **k == (Some(Leave), hit)).count();
        assert_eq!(leaves, 1);
    }
}

/// Finger 10 scrolls the list, finger 11 rests on a button in it and `answer`s its press.
fn second_finger(answer: impl Fn(&mut Fx, PointerKey)) -> (Fx, bool) {
    let mut f = Fx::new();
    f.send(Down, NV_POINTER_TYPE_TOUCH, 10, 0, 50.0, 80.0);
    f.send(Move, NV_POINTER_TYPE_TOUCH, 10, 16, 50.0, 60.0);
    f.send(Down, NV_POINTER_TYPE_TOUCH, 11, 24, 50.0, 50.0);
    answer(&mut f, PointerKey::new(PointerType::Touch, 11));
    f.send(Up, NV_POINTER_TYPE_TOUCH, 10, 32, 50.0, 60.0);
    let cancelled = f.kinds().iter().any(|(kind, _)| *kind == Some(Cancel));
    let before = f.offset(f.list).1;
    f.send(Move, NV_POINTER_TYPE_TOUCH, 11, 48, 50.0, 30.0);
    let scrolls = f.offset(f.list).1 > before;
    assert_eq!(scrolls, cancelled, "the finger scrolls exactly when the app lost it");
    (f, scrolls)
}

#[test]
fn a_released_capture_leaves_the_second_finger_free_to_go_on_scrolling() {
    let (_, scrolls) = second_finger(|f, key| {
        let hit = f.button;
        ask(f, key, hit, false);
    });
    assert!(scrolls, "a pending release is no claim");
    let (_, scrolls) = second_finger(|f, key| {
        let other = f.outside;
        ask(f, key, other, true);
        ask(f, key, other, false);
    });
    assert!(scrolls, "a claim taken back before the next sample is none");
    let (_, scrolls) = second_finger(|f, key| {
        let hit = f.button;
        ask(f, key, hit, true);
    });
    assert!(!scrolls, "a pending claim keeps the finger with the app");
}

#[test]
fn disabling_the_old_owner_does_not_hand_a_pending_transfer_to_scroll() {
    let (f, scrolls) = second_finger(|f, key| {
        let other = f.outside;
        ask(f, key, other, true);
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(f.button).disabled(true);
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
    });
    assert!(!scrolls);
    assert_eq!(
        capture_and_cancel(&f),
        [(Some(Lost), f.button, false), (Some(Got), f.outside, false)]
    );
    assert!(f.kinds().contains(&(Some(Move), f.outside)));
}

#[test]
fn removing_the_hit_preserves_the_surviving_press_chain_on_cancel() {
    for how in [End::Os, End::WindowBlur, End::HostDrag, End::Scroll] {
        let mut f = Fx::new();
        let key = PointerKey::new(PointerType::Touch, 10);
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(f.list).listeners(super::listeners());
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
        f.send(Down, NV_POINTER_TYPE_TOUCH, key.id, 0, 50., 250.);
        assert!(f.kinds().contains(&(Some(Down), f.menu)));
        let children: Vec<_> = f.store.children(f.list).iter().copied().filter(|&n| n != f.menu).collect();
        let mut tx = f.store.tx();
        tx.set_children(f.list, &children);
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
        end(&mut f, how, NV_POINTER_TYPE_TOUCH, key);
        let terminal: Vec<_> = f.kinds().into_iter()
            .filter(|(k, _)| matches!(k, Some(Cancel | Leave))).collect();
        assert_eq!(terminal, [(Some(Cancel), f.list), (Some(Leave), f.list)], "{how:?}");
    }
}

#[test]
fn a_removed_secondary_hit_never_cancels_the_primary_press() {
    for (x, y) in [(50., 250.), (900., 650.)] {
        let mut f = Fx::new();
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(NodeId::ROOT).listeners(super::listeners());
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
        f.send(Down, NV_POINTER_TYPE_TOUCH, 10, 0, 50., 50.);
        f.send(Down, NV_POINTER_TYPE_TOUCH, 11, 1, 450., 50.);
        let hit = f.outside;
        ask(&mut f, PointerKey::new(PointerType::Touch, 11), hit, false);
        let mut tx = f.store.tx();
        tx.set_children(NodeId::ROOT, &[f.list]);
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
        f.send(Cancel, NV_POINTER_TYPE_TOUCH, 11, 2, x, y);
        let expected = if x < 800. { f.menu } else { NodeId::ROOT };
        let cancelled: Vec<_> = f.out.as_validated().iter()
            .filter(|ev| ev.interaction() == Some(Cancel))
            .map(|ev| (ev.node(), ev.pointer_id(), ev.bubbles())).collect();
        assert_eq!(cancelled, [(expected, 11, true)]);
        assert!(f.active(f.button));
        assert_eq!(f.send(Up, NV_POINTER_TYPE_TOUCH, 10, 3, 50., 50.).clicked, Some(f.button));
    }
}

#[test]
fn removing_a_captured_hit_reports_one_bubbling_loss_to_its_surviving_parent() {
    for device in [NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH] {
        let mut f = Fx::new();
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        tx.edit::<Interaction>(f.list).listeners(super::listeners());
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
        f.send(Down, device, 10, 0, 50., 50.);
        let key = PointerKey::new(PointerType::try_from_u8(device).expect("known device"), 10);
        let hit = f.button;
        ask(&mut f, key, hit, true);
        f.send(Move, device, 10, 16, 51., 50.);
        let others = f.store.children(f.list)[1..].to_vec();
        let mut tx = f.store.tx();
        tx.set_children(f.list, &others);
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
        f.send(Move, device, 10, 32, 900., 650.);
        assert_eq!(capture_and_cancel(&f), [(Some(Lost), f.list, false)], "device {device}");
        f.send(Up, device, 10, 48, 900., 650.);
        assert!(capture_and_cancel(&f).is_empty());
    }
}

#[test]
fn a_touch_claim_after_down_retires_the_menu_before_its_deadline() {
    for transfer in [false, true] {
        for moved in [false, true] {
            let mut f = Fx::new();
            f.touch(Down, 0, 50., 250.);
            f.tick(100);
            let owner = if transfer { f.list } else { f.menu };
            let key = PointerKey::new(PointerType::Touch, 3);
            f.scene.request_pointer_capture(&f.store, PointerCaptureRequest {
                key, node: owner, capture: true, after_down: true,
            }).expect("active contact");
            if moved {
                f.touch(Move, 420, 51., 250.);
            }
            assert!(!f.tick(600).outcome.contains(O::CONSUMED), "{transfer} {moved}: {:?}", f.kinds());
            assert!(!f.kinds().iter().any(|(kind, _)| matches!(kind, Some(ContextMenu | Cancel))));
            let up = f.touch(Up, 610, 51., 250.);
            assert_eq!(up.capture, Some(owner));
            assert_eq!(up.clicked, None);
        }
    }
}

#[test]
fn a_withdrawn_or_invalidated_late_claim_leaves_the_menu_available() {
    for withdrawn in [false, true] {
        let mut f = Fx::new();
        let key = PointerKey::new(PointerType::Touch, 3);
        f.touch(Down, 0, 50., 250.);
        f.tick(100);
        let other = f.outside;
        f.scene.request_pointer_capture(&f.store, PointerCaptureRequest {
            key, node: other, capture: true, after_down: true,
        }).expect("active contact");
        if withdrawn {
            ask(&mut f, key, other, false);
        } else {
            let mut changes = ChangeSet::default();
            let mut tx = f.store.tx();
            tx.remove(other);
            tx.commit_into(&mut changes);
            f.scene.commit_frame(&f.store, &changes);
        }
        f.tick(600);
        assert!(f.kinds().contains(&(Some(ContextMenu), f.menu)), "{withdrawn}: {:?}", f.kinds());
    }
}
