//! `TransitionText` end to end through `ReactiveSurface` and the native
//! `DeclarativeMotionTickHook`: which characters roll, which way, with which delays, what
//! assistive technology reads, rapid retargeting, reduced motion, and a zero-allocation frame path.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::NodeId;
use nativeview_engine::{LayoutRect, OVERRIDE_OPACITY, OVERRIDE_TRANSFORM};
use nativeview_motion::content::{ContentTransition, NumericDirection, TransitionText};
use nativeview_motion::{read_presence_motion, MotionPreference, SpringSpec};
use nativeview_reactive::Signal;
use nativeview_store::NodeStore;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Accessibility, TextContent, Typography, VerticalAlign};
use nativeview_test_support::count_allocs;
use nativeview_interop::traits::ReducedMotion;
use nativeview_view::{Node, TraitValueScope};

use crate::presence::view::Harness;

const LINE: f32 = 40.0;

struct Balance {
    h: Harness,
    pence: Signal<u32>,
}

/// `£<pounds>` + superscript `.<cents>`, numeric transition, linear 100 ms, 20 ms stagger.
fn balance(pref: MotionPreference, initial: u32, transition: ContentTransition, with_value: bool) -> Balance {
    let out: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let cap = Rc::clone(&out);
    let reduced = pref == MotionPreference::Reduce;
    let mut h = Harness::new(pref, move || {
        let pence = Signal::new(initial);
        cap.set(Some(pence));
        let mut text = TransitionText::new(move || format!("£{}", pence.get() / 100), transition)
            .segment(move || format!(".{:02}", pence.get() % 100), TypedStyle::new().superscript())
            .test_id("balance");
        if with_value {
            text = text.value(move || f64::from(pence.get()));
        }
        Node::new().child(TraitValueScope::<ReducedMotion, _>::new(reduced, text))
    });
    let row = container(h.store());
    h.surface.set_node_rect(row, LayoutRect { x: 0.0, y: 0.0, width: 200.0, height: LINE });
    h.reconcile();
    Balance { h, pence: out.get().expect("signal") }
}

fn linear() -> ContentTransition {
    ContentTransition::numeric().duration_ms(100).easing(nativeview_motion::EasingCurve::Linear).stagger_ms(20)
}

/// The `TransitionText` row.
fn container(store: &NodeStore) -> NodeId {
    let root = store.children(NodeId::ROOT)[0];
    store.children(root)[0]
}

/// Slot boxes in order.
fn slots(store: &NodeStore) -> Vec<NodeId> {
    store.children(container(store)).to_vec()
}

/// Glyph rollers of a slot (exiting ones first).
fn rollers(store: &NodeStore, slot: NodeId) -> Vec<NodeId> {
    store.children(slot).to_vec()
}

/// The glyph text under a roller.
fn glyph(store: &NodeStore, roller: NodeId) -> String {
    let fader = store.children(roller)[0];
    let text = store.children(fader)[0];
    store.try_row::<TextContent>(text).map(|t| t.text().to_owned()).unwrap_or_default()
}

/// What each slot currently shows (its last, entering, glyph).
fn shown(store: &NodeStore) -> String {
    slots(store).iter().map(|&s| glyph(store, *rollers(store, s).last().expect("glyph"))).collect()
}

fn label(store: &NodeStore) -> String {
    store.try_row::<Accessibility>(container(store)).map(|a| a.label().to_owned()).unwrap_or_default()
}

/// `(exit translate y, exit delay)` of an exiting roller.
fn exit_roll(store: &NodeStore, roller: NodeId) -> (f32, u32) {
    let p = read_presence_motion(store, roller).expect("presence motion");
    assert!(p.exiting.is_some(), "roller is exiting");
    let (pose, spec) = p.exit.expect("exit pose");
    (pose.transform.expect("roll").translate_y, spec.delay_ms.0)
}

/// `(enter delay)` of an entering roller.
fn enter_delay(store: &NodeStore, roller: NodeId) -> u32 {
    read_presence_motion(store, roller).and_then(|p| p.enter).expect("enter spec").delay_ms.0
}

#[test]
fn first_render_shows_the_text_without_animating() {
    let b = balance(MotionPreference::Full, 3250, linear(), false);
    let s = b.h.store();
    assert_eq!(shown(s), "£32.50");
    assert_eq!(label(s), "£32.50");
    for slot in slots(s) {
        assert!(s.try_row::<Accessibility>(slot).is_some_and(|a| a.hidden()), "characters are hidden from assistive technology");
        let roller = rollers(s, slot)[0];
        assert!(read_presence_motion(s, roller).and_then(|p| p.enter).is_none(), "no entry on first render");
    }
}

#[test]
fn changed_digits_roll_up_with_a_stagger_from_the_right() {
    let mut b = balance(MotionPreference::Full, 3250, linear(), false);
    let before = slots(b.h.store());
    b.h.set(b.pence, 4725);
    let s = b.h.store();
    assert_eq!(slots(s), before, "same slots: same length");
    assert_eq!(label(s), "£47.25", "the label is the final value at once");
    assert_eq!(shown(s), "£47.25");
    // £ 3→4 2→7 . 5→2 0→5: four rolling slots, the rightmost first.
    let rolling: Vec<(usize, f32, u32, u32)> = before
        .iter()
        .enumerate()
        .filter_map(|(i, &slot)| {
            let r = rollers(s, slot);
            (r.len() == 2).then(|| {
                let (y, exit_delay) = exit_roll(s, r[0]);
                (i, y, exit_delay, enter_delay(s, r[1]))
            })
        })
        .collect();
    assert_eq!(
        rolling,
        [(1, -LINE, 60, 60), (2, -LINE, 40, 40), (4, -LINE, 20, 20), (5, -LINE, 0, 0)],
        "old digits leave upwards, new ones follow, units first"
    );
    b.h.frames(30);
    assert!(slots(b.h.store()).iter().all(|&slot| rollers(b.h.store(), slot).len() == 1), "exits settled");
    assert_eq!(shown(b.h.store()), "£47.25");
}

#[test]
fn decreasing_rolls_down_and_explicit_directions_win() {
    let mut b = balance(MotionPreference::Full, 4725, linear(), false);
    b.h.set(b.pence, 3250);
    let s = b.h.store();
    let slot = slots(s)[1];
    assert_eq!(exit_roll(s, rollers(s, slot)[0]).0, LINE, "old digits leave downwards");

    let mut b = balance(MotionPreference::Full, 3250, linear().direction(NumericDirection::Down), false);
    b.h.set(b.pence, 4725);
    let s = b.h.store();
    assert_eq!(exit_roll(s, rollers(s, slots(s)[1])[0]).0, LINE, "counting down");
}

#[test]
fn value_decides_the_direction_when_digits_mislead() {
    // 9.99 → 10.5 as text: by digits 999 > 105 (down); by value it grows.
    let out: Rc<Cell<Option<Signal<f64>>>> = Rc::default();
    let cap = Rc::clone(&out);
    let mut h = Harness::new(MotionPreference::Full, move || {
        let v = Signal::new(9.99f64);
        cap.set(Some(v));
        Node::new().child(TransitionText::new(move || format!("{}", v.get()), linear()).value(v))
    });
    h.surface.set_node_rect(container(h.store()), LayoutRect { x: 0.0, y: 0.0, width: 100.0, height: LINE });
    h.reconcile();
    let v = out.get().expect("signal");
    h.set(v, 10.5);
    let s = h.store();
    let exiting = slots(s).iter().find_map(|&slot| {
        let r = rollers(s, slot);
        (r.len() == 2).then(|| r[0])
    });
    assert_eq!(exit_roll(s, exiting.expect("a rolling digit")).0, -LINE, "rolls up");
}

#[test]
fn grouping_separator_slots_appear_and_leave_with_their_digits() {
    let mut b = balance(MotionPreference::Full, 99_900, linear(), false);
    assert_eq!(shown(b.h.store()), "£999.00");
    let units = slots(b.h.store())[3];
    b.h.set(b.pence, 100_000);
    assert_eq!(shown(b.h.store()), "£1000.00", "no grouping in this format: one new slot");
    assert_eq!(slots(b.h.store())[4], units, "the units digit keeps its slot");
    b.h.frames(30);
    b.h.set(b.pence, 99_900);
    let s = b.h.store();
    assert_eq!(slots(s).len(), 8, "the leaving slot stays until its exit settles");
    assert!(read_presence_motion(s, slots(s)[1]).and_then(|p| p.exiting).is_some(), "the leading 1 fades out");
    b.h.frames(30);
    assert_eq!(shown(b.h.store()), "£999.00");
}

#[test]
fn retargeting_mid_roll_brings_the_old_glyph_back() {
    let mut b = balance(MotionPreference::Full, 3250, linear(), false);
    b.h.set(b.pence, 3350);
    b.h.frames(2);
    let slot = slots(b.h.store())[2];
    let [three, four] = rollers(b.h.store(), slot)[..] else { panic!("two glyphs") };
    b.h.set(b.pence, 3250);
    let s = b.h.store();
    let now = rollers(s, slot);
    assert!(now.contains(&three), "the leaving 3 is the same node, returning");
    assert!(read_presence_motion(s, three).and_then(|p| p.exiting).is_none(), "its exit is cancelled");
    assert_eq!(exit_roll(s, four).0, LINE, "the 4 leaves downwards (counting down now)");
    b.h.frames(30);
    assert_eq!(rollers(b.h.store(), slot), [three]);
    assert_eq!(shown(b.h.store()), "£32.50");
}

#[test]
fn cents_are_a_superscript_paragraph_per_glyph() {
    let b = balance(MotionPreference::Full, 3250, linear(), false);
    let s = b.h.store();
    let cents = slots(s)[4];
    let fader = s.children(rollers(s, cents)[0])[0];
    assert!(s.try_row::<TextContent>(fader).is_some(), "each glyph is its own paragraph root");
    let text = s.children(fader)[0];
    assert_eq!(
        s.try_row::<Typography>(text).map(|t| t.vertical_align()),
        Some(VerticalAlign::Super),
        "the segment style is on the inline glyph"
    );
}

#[test]
fn reduced_motion_cross_fades_in_place() {
    let mut b = balance(MotionPreference::Reduce, 3250, ContentTransition::numeric().spring(SpringSpec::gentle()), false);
    b.h.set(b.pence, 3350);
    b.h.frames(1);
    let s = b.h.store();
    let r = rollers(s, slots(s)[2]);
    assert_eq!(r.len(), 2, "both glyphs on screen while fading");
    let entering_fader = s.children(r[1])[0];
    let moved = b.h.published_entries().iter().any(|o| o.mask & OVERRIDE_TRANSFORM != 0 && o.transform.translate_y != 0.0);
    assert!(!moved, "nothing moves under reduced motion");
    let fade = b.h.published_entries().iter().find(|o| o.node == entering_fader && o.mask & OVERRIDE_OPACITY != 0);
    assert!(fade.is_some_and(|o| o.opacity > 0.0 && o.opacity < 1.0), "the new glyph fades in: {fade:?}");
}

#[test]
fn identity_replaces_without_animating() {
    let mut b = balance(MotionPreference::Full, 3250, ContentTransition::identity(), false);
    b.h.set(b.pence, 4725);
    let s = b.h.store();
    assert!(slots(s).iter().all(|&slot| rollers(s, slot).len() == 1), "old glyphs are gone at once");
    assert_eq!(shown(s), "£47.25");
}

#[test]
fn rolling_frames_allocate_nothing() {
    let mut b = balance(MotionPreference::Full, 3250, ContentTransition::numeric().duration_ms(2_000), false);
    b.h.set(b.pence, 9_999);
    // Warm: the first frames start the channels and grow the publish buffers.
    for _ in 0..3 {
        b.h.tick(1.0 / 60.0);
    }
    let (_, allocs) = count_allocs(|| {
        for _ in 0..30 {
            b.h.tick(1.0 / 60.0);
        }
    });
    assert!(b.h.published_entries().iter().any(|o| o.mask & OVERRIDE_TRANSFORM != 0), "digits are rolling");
    assert_eq!(allocs, 0, "a rolling frame (tick + publish) allocates");
}
