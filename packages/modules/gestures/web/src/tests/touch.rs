//! CSS `touch-action` from `nv.gesture` flags: the derivation table, explicit
//! `Interaction::touch_action` precedence, and the emitted `style` across updates and detach.

use nativeview_gestures::{
    GestureNodeFlags as F, GestureSpec, GestureTable, LongPressConfig, ManualConfig, NodeGestures,
    PanConfig, PinchConfig, RotateConfig, SwipeConfig, SwipeDirection, TapConfig,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Interaction, TouchAction};

use super::Fx;
use crate::gesture_touch_action;

fn action_of(g: NodeGestures) -> Option<&'static str> {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    g.compile().unwrap().write(&mut tx, n);
    tx.commit_into(&mut Default::default());
    gesture_touch_action(&store, n)
}

fn one(g: impl Into<GestureSpec>) -> Option<&'static str> {
    action_of(NodeGestures::new().gesture(g))
}

#[test]
fn every_recognizer_maps_to_the_minimal_touch_action() {
    assert_eq!(one(PanConfig::free()), Some("none"), "free pan");
    assert_eq!(
        one(PanConfig::horizontal()),
        Some("pan-y"),
        "vertical scrolling stays native"
    );
    assert_eq!(
        one(PanConfig::vertical()),
        Some("pan-x"),
        "horizontal scrolling stays native"
    );
    assert_eq!(
        one(SwipeConfig::new(SwipeDirection::HORIZONTAL)),
        Some("pan-y")
    );
    assert_eq!(one(SwipeConfig::new(SwipeDirection::UP)), Some("pan-x"));
    assert_eq!(one(PinchConfig::new()), Some("none"));
    assert_eq!(one(RotateConfig::new()), Some("none"));
    assert_eq!(
        one(GestureSpec::manual(ManualConfig::default())),
        Some("none")
    );
    assert_eq!(
        one(TapConfig::new()),
        Some("manipulation"),
        "no double-tap zoom"
    );
    assert_eq!(one(TapConfig::new().count(2)), Some("manipulation"));
    assert_eq!(one(LongPressConfig::new()), Some("manipulation"));
    // Composition unions the claims: a horizontal pan plus a vertical swipe claims both axes.
    let both = NodeGestures::new()
        .gesture(PanConfig::horizontal())
        .simultaneous_gesture(SwipeConfig::new(SwipeDirection::VERTICAL));
    assert_eq!(action_of(both), Some("none"));
    let tap_and_pan = NodeGestures::new()
        .gesture(TapConfig::new())
        .simultaneous_gesture(PanConfig::horizontal());
    assert_eq!(
        action_of(tap_and_pan),
        Some("pan-y"),
        "the pan's claim wins over manipulation"
    );
    // `manual_touch_action` opts out: the app decides.
    assert_eq!(
        action_of(
            NodeGestures::new()
                .gesture(PinchConfig::new())
                .manual_touch_action()
        ),
        None
    );
}

#[test]
fn an_explicit_interaction_touch_action_wins_and_rows_without_auto_flag_write_nothing() {
    let mut f = Fx::new();
    assert_eq!(gesture_touch_action(&f.store, f.card), Some("none"));
    assert_eq!(gesture_touch_action(&f.store, f.plain), None, "no row");
    let card = f.card;
    f.commit(|tx| {
        tx.edit::<Interaction>(card)
            .touch_action(TouchAction::PAN_Y);
    });
    assert_eq!(
        gesture_touch_action(&f.store, card),
        None,
        "the core writes `pan-y` itself"
    );
    f.commit(|tx| {
        tx.edit::<Interaction>(card).touch_action(TouchAction::AUTO);
    });
    assert_eq!(
        gesture_touch_action(&f.store, card),
        Some("none"),
        "`auto` is the default"
    );
    // A row whose flags lost `AUTO_TOUCH_ACTION`.
    f.commit(|tx| {
        tx.edit::<GestureTable>(card).flags(F::HAS_PINCH);
    });
    assert_eq!(gesture_touch_action(&f.store, card), None);
}

/// The `style` attribute the SSR / mirror path emits for `node` (`data-nv-id` match).
fn style_of(f: &Fx, node: NodeId) -> String {
    let html = f.backend.render_html(&f.store);
    let marker = format!("data-nv-id=\"{}\"", node.raw());
    let tag_start = html
        .find(&marker)
        .map(|at| html[..at].rfind('<').unwrap())
        .expect("node html");
    let tag = &html[tag_start..tag_start + html[tag_start..].find('>').unwrap()];
    tag.split("style=\"")
        .nth(1)
        .map(|s| s[..s.find('"').unwrap()].to_owned())
        .unwrap_or_default()
}

#[test]
fn the_emitted_style_follows_row_updates_and_detach() {
    let mut f = Fx::new();
    assert!(
        style_of(&f, f.card).contains("touch-action:none"),
        "{}",
        style_of(&f, f.card)
    );
    assert!(style_of(&f, f.button).contains("touch-action:manipulation"));
    assert!(style_of(&f, f.row).contains("touch-action:pan-y"));
    assert!(!style_of(&f, f.plain).contains("touch-action"));
    // Replacing the card's gestures with a vertical pan changes the value.
    let card = f.card;
    f.commit(|tx| {
        NodeGestures::new()
            .gesture(PanConfig::vertical())
            .compile()
            .unwrap()
            .write(tx, card)
    });
    assert!(
        style_of(&f, card).contains("touch-action:pan-x"),
        "{}",
        style_of(&f, card)
    );
    // An explicit core value is the core's (a class rule), never repeated inline.
    f.commit(|tx| {
        tx.edit::<Interaction>(card).touch_action(TouchAction::NONE);
    });
    assert!(
        !style_of(&f, card).contains("touch-action"),
        "{}",
        style_of(&f, card)
    );
    assert!(
        f.backend
            .render_ssr(&f.store)
            .style_css
            .contains("touch-action:none")
    );
    // Detaching the row restores the default.
    f.commit(|tx| {
        tx.edit::<Interaction>(card).touch_action(TouchAction::AUTO);
        tx.detach::<GestureTable>(card);
    });
    assert!(
        !style_of(&f, card).contains("touch-action"),
        "{}",
        style_of(&f, card)
    );
}
