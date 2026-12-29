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

/// One-second linear rolls, long enough to outlast a loaded test machine's frame times.
fn slow() -> ContentTransition {
    ContentTransition::numeric().duration_ms(1000).easing(nativeview_motion::EasingCurve::Linear).stagger_ms(35)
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
fn reduced_motion_width_change_drops_rtl_stagger_so_digits_cross_fade_in_unison() {
    // £999.99 -> £1000.00 changes slot count (width change): under reduced motion every
    // changed/inserted glyph must fade with 0ms stagger delay instead of staggering RTL.
    let mut b = balance(
        MotionPreference::Reduce,
        99_999,
        ContentTransition::numeric().duration_ms(200).stagger_ms(40),
        false,
    );
    b.h.set(b.pence, 100_000);
    let s = b.h.store();
    for &slot in &slots(s) {
        for &roller in &rollers(s, slot) {
            let fader = s.children(roller)[0];
            if let Some(pm) = read_presence_motion(s, fader) {
                if let Some(enter) = pm.enter {
                    assert_eq!(enter.delay_ms.0, 0, "entering fade delay must be 0 under reduced-motion width change");
                }
                if let Some((_, exit)) = pm.exit {
                    assert_eq!(exit.delay_ms.0, 0, "exiting fade delay must be 0 under reduced-motion width change");
                }
            }
        }
    }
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

#[test]
fn c_abi_runtime_keeps_leaving_glyphs_until_their_exit_settles() {
    c_abi_leaving_glyphs(0);
}

#[test]
fn c_abi_runtime_with_compositor_offload_keeps_leaving_glyphs() {
    c_abi_leaving_glyphs(nativeview_abi::NV_COMP_ANIM_CAP_ALL);
}

fn c_abi_leaving_glyphs(caps: u32) {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_store::wire::WireEncoder;
    use nativeview_view::ReactiveSurface;

    let rt = crate::common::CAbiRuntime::new();
    let _hook = rt.install_motion();
    if caps != 0 {
        rt.set_compositor_anim_caps(caps);
    }
    let out: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let cap = Rc::clone(&out);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let pence = Signal::new(3250u32);
        cap.set(Some(pence));
        Node::new()
            .child(TransitionText::new(move || format!("£{}", pence.get() / 100), slow()))
            .child(Node::new().style(move || TypedStyle::new().opacity(if pence.get() % 2 == 0 { 0.5 } else { 1.0 })))
    });
    let (mut enc, mut buf) = (WireEncoder::default(), Vec::new());
    let mut frame = 0u64;
    // Host time follows the wall clock, as a display link does.
    let start = std::time::Instant::now();
    let mut commit = |surface: &mut ReactiveSurface, tick: bool| {
        frame += 1;
        let _ = surface.reconcile(FrameId(frame));
        rt.submit_delta(surface.store(), surface.last_changes(), &mut enc, &mut buf);
        // The host draws the committed scene before its next display-link tick.
        rt.with_scene(|_| ());
        if tick {
            std::thread::sleep(std::time::Duration::from_millis(16));
            let now = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
            let _ = rt.tick_ex(0.016, now);
        }
    };
    commit(&mut surface, true);
    let pence = out.get().expect("signal");
    // A first change runs and settles, so the motion hook has ticked before.
    surface.in_root_scope(|| pence.set(3350));
    for _ in 0..200 {
        commit(&mut surface, true);
        if rollers(surface.store(), slots(surface.store())[2]).len() == 1 {
            break;
        }
    }
    // The host stops ticking the idle surface, longer than a roll, then the amount
    // changes again: the hook must not count the idle time into the new roll.
    std::thread::sleep(std::time::Duration::from_millis(1200));
    surface.in_root_scope(|| pence.set(4150));
    commit(&mut surface, true);
    let slot = slots(surface.store())[1];
    let leaving = rollers(surface.store(), slot)[0];
    // Its fade (the roll has no distance here: this harness reports no layout).
    let fading = surface.store().children(leaving)[0];
    let host_runs = |rt: &crate::common::CAbiRuntime| {
        rt.with_scene(|v| {
            if v.compositor_animations.is_null() {
                return false;
            }
            // SAFETY: the runtime keeps `compositor_animation_count` tracks readable until release.
            let anims = unsafe { core::slice::from_raw_parts(v.compositor_animations, v.compositor_animation_count as usize) };
            anims.iter().any(|a| a.node_id == fading)
        })
    };
    // An unrelated commit published without a tick (a host commits on input, ticks on vsync).
    surface.in_root_scope(|| pence.set(4151));
    commit(&mut surface, false);
    commit(&mut surface, true);
    if caps != 0 {
        assert!(host_runs(&rt), "the host still runs the leaving glyph's fade after the first tick");
    }
    assert!(surface.store().is_live(leaving), "the 3 is still leaving early in its 1 s exit");
    for _ in 0..400 {
        if !surface.store().is_live(leaving) {
            break;
        }
        commit(&mut surface, true);
    }
    assert!(!surface.store().is_live(leaving), "the 3 is gone once its exit settled");
}

#[test]
fn default_spring_rolls_with_a_stagger_settle_every_exit() {
    let mut b = balance(MotionPreference::Full, 3250, ContentTransition::numeric(), false);
    let before = slots(b.h.store());
    b.h.set(b.pence, 3500);
    b.h.frames(120);
    let s = b.h.store();
    for slot in &before {
        assert_eq!(rollers(s, *slot).len(), 1, "every leaving glyph is gone");
    }
    assert_eq!(shown(s), "£35.00");
}

#[test]
fn styled_numeric_and_non_numeric_transition_text_attach_zero_layout_observers() {
    use nativeview_abi::LayoutEvent;
    use nativeview_tables::tables::Layout;

    // 1. Styled numeric TransitionText derives roll distance from font_size (zero Layout observers).
    let pence_slot: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let cap = Rc::clone(&pence_slot);
    let mut h = Harness::new(MotionPreference::Full, move || {
        let pence = Signal::new(3250u32);
        cap.set(Some(pence));
        Node::new().child(
            TransitionText::new(move || format!("£{}", pence.get() / 100), linear())
                .style(TypedStyle::new().font_size(40.0).line_height_ratio(1.2)),
        )
    });
    let row = container(h.store());
    assert!(
        h.store().try_row::<Layout>(row).is_none_or(|l| !l.listeners().contains(LayoutEvent::Layout)),
        "styled numeric TransitionText must not attach a Layout observer"
    );
    h.set(pence_slot.get().unwrap(), 4725);
    let s = h.store();
    let slot = slots(s)[1];
    assert_eq!(exit_roll(s, rollers(s, slot)[0]).0, -48.0, "40px * 1.2 ratio roll distance");

    // 2. Reactive typography switching from explicit font_size+line_height to inherited typography:
    //    (a) simultaneous style switch + number change must NOT collapse to 0px while awaiting
    //        measurement (uses last known 50px line height),
    //    (b) delayed measurement updates subsequent rolls to the measured rect height (24px),
    //    (c) repeated explicit <-> inherited switches dynamically detach/re-attach the observer
    //        and clear stale rects so re-entering inherited mode never reuses stale geometry.
    let style_sig: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let pence_sig: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let cap_style = Rc::clone(&style_sig);
    let cap_pence = Rc::clone(&pence_sig);
    let mut h_dyn = Harness::new(MotionPreference::Full, move || {
        let explicit = Signal::new(true);
        let pence = Signal::new(1000u32);
        cap_style.set(Some(explicit));
        cap_pence.set(Some(pence));
        Node::new().child(
            TransitionText::new(move || format!("£{}", pence.get() / 100), linear()).style(move || {
                if explicit.get() {
                    TypedStyle::new().font_size(40.0).line_height_px(50.0)
                } else {
                    TypedStyle::new()
                }
            }),
        )
    });
    let row_dyn = container(h_dyn.store());
    assert!(
        h_dyn.store().try_row::<Layout>(row_dyn).is_none_or(|l| !l.listeners().contains(LayoutEvent::Layout)),
        "explicit reactive typography starts with zero Layout observers"
    );
    // Simultaneous explicit -> inherited switch AND number change in one update before layout arrives.
    h_dyn.surface.in_root_scope(|| {
        style_sig.get().unwrap().set(false);
        pence_sig.get().unwrap().set(2000);
    });
    h_dyn.reconcile();
    assert!(
        h_dyn.store().try_row::<Layout>(row_dyn).is_some_and(|l| l.listeners().contains(LayoutEvent::Layout)),
        "switching to inherited typography must dynamically attach Layout observer"
    );
    {
        let s_sim = h_dyn.store();
        let slot_sim = slots(s_sim)[1];
        assert_eq!(
            exit_roll(s_sim, rollers(s_sim, slot_sim)[0]).0,
            -50.0,
            "simultaneous explicit->inherited + number change must keep non-zero fallback roll"
        );
    }
    h_dyn.frames(20);
    // Delayed measurement arrives -> subsequent roll uses the exact measured height (24.0).
    h_dyn.surface.set_node_rect(row_dyn, LayoutRect { x: 0.0, y: 0.0, width: 200.0, height: 24.0 });
    h_dyn.reconcile();
    h_dyn.set(pence_sig.get().unwrap(), 3500);
    {
        let s_dyn = h_dyn.store();
        let slot_dyn = slots(s_dyn)[1];
        assert_eq!(exit_roll(s_dyn, rollers(s_dyn, slot_dyn)[0]).0, -24.0, "inherited typography rolls by measured rect height");
    }
    h_dyn.frames(20);
    // Repeated explicit <-> inherited switch: detach clears observer, re-attach picks up new height (30.0).
    h_dyn.set(style_sig.get().unwrap(), true);
    assert!(
        h_dyn.store().try_row::<Layout>(row_dyn).is_none_or(|l| !l.listeners().contains(LayoutEvent::Layout)),
        "returning to explicit typography must detach Layout observer"
    );
    h_dyn.set(style_sig.get().unwrap(), false);
    assert!(
        h_dyn.store().try_row::<Layout>(row_dyn).is_some_and(|l| l.listeners().contains(LayoutEvent::Layout)),
        "re-entering inherited typography must re-attach Layout observer"
    );
    h_dyn.surface.set_node_rect(row_dyn, LayoutRect { x: 0.0, y: 0.0, width: 200.0, height: 30.0 });
    h_dyn.reconcile();
    h_dyn.set(pence_sig.get().unwrap(), 4500);
    {
        let s_again = h_dyn.store();
        let slot_again = slots(s_again)[1];
        assert_eq!(exit_roll(s_again, rollers(s_again, slot_again)[0]).0, -30.0);
    }

    // 3. Same-reconcile race: delivering a 24px rect for the committed 20px font and mutating
    //    font_size -> 48px + value BEFORE calling `reconcile()` must NOT mislabel 24px as 48px.
    {
        let fs_sig: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
        let val_sig: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
        let (cap_fs, cap_val) = (Rc::clone(&fs_sig), Rc::clone(&val_sig));
        let mut h_fs = Harness::new(MotionPreference::Full, move || {
            let fs = Signal::new(20.0f32);
            let val = Signal::new(1000u32);
            cap_fs.set(Some(fs));
            cap_val.set(Some(val));
            Node::new().child(
                TransitionText::new(move || format!("£{}", val.get() / 100), linear())
                    .style(move || TypedStyle::new().font_size(fs.get())),
            )
        });
        let row_fs = container(h_fs.store());
        // First animation attaches observer lazily while DOM has 20px font committed.
        h_fs.set(val_sig.get().unwrap(), 2000);
        h_fs.frames(20);
        // Deliver 20px rect AND jump font_size 20 -> 48 + value 20 -> 30 BEFORE reconciling!
        h_fs.surface.set_node_rect(row_fs, LayoutRect { x: 0.0, y: 0.0, width: 200.0, height: 24.0 });
        h_fs.surface.in_root_scope(|| {
            fs_sig.get().unwrap().set(48.0);
            val_sig.get().unwrap().set(3000);
        });
        h_fs.reconcile();
        {
            let s_fs = h_fs.store();
            let slot_fs = slots(s_fs)[1];
            assert_eq!(
                exit_roll(s_fs, rollers(s_fs, slot_fs)[0]).0,
                -60.0,
                "same-reconcile 20px rect + 20px->48px font jump must use 48*1.25=60px estimate, not mislabeled 24px"
            );
        }
        h_fs.frames(20);
        // Once fresh layout (58.0) arrives for the now-committed 48px font, next roll uses 58.0.
        h_fs.surface.set_node_rect(row_fs, LayoutRect { x: 0.0, y: 0.0, width: 200.0, height: 58.0 });
        h_fs.reconcile();
        h_fs.set(val_sig.get().unwrap(), 4000);
        let s_fs2 = h_fs.store();
        let slot_fs2 = slots(s_fs2)[1];
        assert_eq!(exit_roll(s_fs2, rollers(s_fs2, slot_fs2)[0]).0, -58.0);
    }

    // 3b. Measured height (24.0) for a font_size-only (20px, est 25.0) style must NOT be
    //     overwritten by the 25.0 estimate when switching to inherited typography + value change.
    {
        let inherited_sig: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
        let val_sig: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
        let (cap_inh, cap_val) = (Rc::clone(&inherited_sig), Rc::clone(&val_sig));
        let mut h_inh = Harness::new(MotionPreference::Full, move || {
            let inh = Signal::new(false);
            let val = Signal::new(1000u32);
            cap_inh.set(Some(inh));
            cap_val.set(Some(val));
            Node::new().child(
                TransitionText::new(move || format!("£{}", val.get() / 100), linear()).style(move || {
                    if inh.get() { TypedStyle::new() } else { TypedStyle::new().font_size(20.0) }
                }),
            )
        });
        let row_inh = container(h_inh.store());
        h_inh.set(val_sig.get().unwrap(), 2000);
        h_inh.frames(20);
        // Deliver real measured 24.0 for 20px font (must beat 20 * 1.25 = 25.0 estimate).
        h_inh.surface.set_node_rect(row_inh, LayoutRect { x: 0.0, y: 0.0, width: 200.0, height: 24.0 });
        h_inh.reconcile();
        // Switch to inherited + value change in one update before new layout arrives.
        h_inh.surface.in_root_scope(|| {
            inherited_sig.get().unwrap().set(true);
            val_sig.get().unwrap().set(3000);
        });
        h_inh.reconcile();
        let s_inh = h_inh.store();
        let slot_inh = slots(s_inh)[1];
        assert_eq!(
            exit_roll(s_inh, rollers(s_inh, slot_inh)[0]).0,
            -24.0,
            "switching 20px (measured 24.0) -> inherited must keep measured 24.0, not clobbered 25.0 estimate"
        );
    }

    // 4. Non-numeric TransitionText without style also attaches zero Layout observers.
    let h_op = Harness::new(MotionPreference::Full, || {
        Node::new().child(TransitionText::new("Hello", ContentTransition::opacity()))
    });
    let row_op = container(h_op.store());
    assert!(
        h_op.store().try_row::<Layout>(row_op).is_none_or(|l| !l.listeners().contains(LayoutEvent::Layout)),
        "non-numeric TransitionText must never attach a Layout observer"
    );
}
