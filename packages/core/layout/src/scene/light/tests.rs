//! The light-dismiss rule table every host port (C++ `top_layer_policy.cpp`, Swift
//! `TopLayerPolicyTests`) pins with the same scenarios.

use nativeview_abi::ColorRgba;
use nativeview_store::NodeId;
use nativeview_tables::tables::{OverlayLayer, OverlayPlacement};

use super::{PressOutcome, ResolvedOverlay, TopLayerPress, top_layer_press};

const MODAL: u8 = 1;
const LIGHT: u8 = 2;

fn n(id: u32) -> NodeId {
    NodeId::new(id, 0)
}

/// Overlay `id` at `x..x + 50` (y `0..50`) anchored on `anchor` (0: none).
fn ov(id: u32, flags: u8, x: f32, anchor: u32) -> ResolvedOverlay {
    ResolvedOverlay {
        node: n(id),
        origin_x: x,
        origin_y: 0.0,
        width: 50.0,
        height: 50.0,
        placement: OverlayPlacement::Bottom,
        layer: OverlayLayer::Popover,
        presentation: nativeview_tables::tables::OverlayPresentation::Inline,
        is_modal: flags & MODAL != 0,
        has_backdrop_scrim: false,
        light_dismiss: flags & LIGHT != 0,
        close_on_escape: false,
        backdrop_color: ColorRgba::BLACK,
        anchor: if anchor == 0 { NodeId::NULL } else { n(anchor) },
        fallback: nativeview_tables::tables::ResolvedAnchorFallback::default(),
    }
}

/// Tree: 1 root; overlays 10, 20, 30 and anchors 2, 3 are root children; 21 lies within 20
/// (an item of menu 20), 31 within 30.
fn parent(id: usize) -> usize {
    match id {
        21 => 20,
        31 => 30,
        1 => 0,
        _ => 1,
    }
}

fn press(overlays: &[ResolvedOverlay], x: f32, hit: u32) -> (TopLayerPress, Vec<usize>) {
    let is_within = |node: NodeId, ancestor: NodeId| {
        let mut id = node.index();
        while id != 0 {
            if id == ancestor.index() {
                return true;
            }
            id = parent(id);
        }
        false
    };
    let modal = crate::scene::topmost_modal_index(overlays).map(|i| overlays[i].node);
    let r = top_layer_press(overlays, modal, (hit != 0).then(|| n(hit)), is_within, |ro| {
        x >= ro.origin_x && x <= ro.origin_x + ro.width
    });
    let dismissed = r.light_dismissed(overlays).map(|id| id.index()).collect();
    (r, dismissed)
}

#[test]
fn light_dismiss_closes_the_backmost_outside_overlay_and_everything_above() {
    use PressOutcome::{BlockedByModal, Inside, LightDismiss, None};
    struct Row {
        name: &'static str,
        overlays: Vec<ResolvedOverlay>,
        x: f32,
        hit: u32,
        outcome: PressOutcome,
        barrier: bool,
        dismissed: &'static [usize],
    }
    let menu = ov(20, LIGHT, 0.0, 2);
    let submenu = ov(30, LIGHT, 100.0, 21);
    let rows = [
        Row { name: "no overlays", overlays: vec![], x: 500.0, hit: 0, outcome: None, barrier: false, dismissed: &[] },
        Row { name: "inside the box", overlays: vec![menu], x: 10.0, hit: 0, outcome: Inside, barrier: false, dismissed: &[] },
        Row { name: "outside", overlays: vec![menu], x: 500.0, hit: 0, outcome: LightDismiss, barrier: false, dismissed: &[20] },
        Row { name: "outside menu and submenu: both", overlays: vec![menu, submenu], x: 500.0, hit: 0, outcome: LightDismiss, barrier: false, dismissed: &[30, 20] },
        Row { name: "inside the menu: only the submenu", overlays: vec![menu, submenu], x: 10.0, hit: 0, outcome: LightDismiss, barrier: false, dismissed: &[30] },
        Row { name: "on the submenu's anchor item: nothing", overlays: vec![menu, submenu], x: 500.0, hit: 21, outcome: Inside, barrier: false, dismissed: &[] },
        Row { name: "on the menu's anchor: the submenu only", overlays: vec![menu, submenu], x: 500.0, hit: 2, outcome: LightDismiss, barrier: false, dismissed: &[30] },
        Row { name: "manual overlay between is skipped and stays", overlays: vec![menu, ov(25, 0, 200.0, 0), submenu], x: 500.0, hit: 0, outcome: LightDismiss, barrier: false, dismissed: &[30, 20] },
        Row { name: "a press inside a manual toast stops nothing", overlays: vec![menu, ov(25, 0, 200.0, 0), submenu], x: 210.0, hit: 0, outcome: LightDismiss, barrier: false, dismissed: &[30, 20] },
        Row { name: "inside a manual toast alone", overlays: vec![ov(25, 0, 200.0, 0)], x: 210.0, hit: 0, outcome: Inside, barrier: false, dismissed: &[] },
        Row { name: "a manual toast above a modal is no barrier", overlays: vec![ov(10, MODAL, 0.0, 0), ov(25, 0, 200.0, 0)], x: 210.0, hit: 0, outcome: Inside, barrier: false, dismissed: &[] },
        Row { name: "a toast press still closes a light-dismiss modal below", overlays: vec![ov(10, MODAL | LIGHT, 0.0, 0), ov(25, 0, 200.0, 0)], x: 210.0, hit: 0, outcome: LightDismiss, barrier: false, dismissed: &[10] },
        Row { name: "modal blocks", overlays: vec![ov(10, MODAL, 0.0, 0)], x: 500.0, hit: 0, outcome: BlockedByModal, barrier: true, dismissed: &[] },
        Row { name: "light-dismiss modal closes", overlays: vec![ov(10, MODAL | LIGHT, 0.0, 0)], x: 500.0, hit: 0, outcome: LightDismiss, barrier: true, dismissed: &[10] },
        Row { name: "popover above a modal closes, the press stays blocked", overlays: vec![ov(10, MODAL, 0.0, 0), submenu], x: 500.0, hit: 0, outcome: LightDismiss, barrier: true, dismissed: &[30] },
        Row { name: "backdrop closes a light-dismiss modal and its nested popover", overlays: vec![ov(10, MODAL | LIGHT, 0.0, 0), submenu], x: 500.0, hit: 0, outcome: LightDismiss, barrier: true, dismissed: &[30, 10] },
        Row { name: "inside the modal closes its nested popover only", overlays: vec![ov(10, MODAL | LIGHT, 0.0, 0), submenu], x: 10.0, hit: 0, outcome: LightDismiss, barrier: false, dismissed: &[30] },
        Row { name: "overlays below the modal are inert", overlays: vec![menu, ov(10, MODAL, 200.0, 0)], x: 500.0, hit: 0, outcome: BlockedByModal, barrier: true, dismissed: &[] },
        Row { name: "inert anchor under the modal is no anchor", overlays: vec![ov(10, MODAL, 200.0, 0), ov(30, LIGHT, 100.0, 3)], x: 500.0, hit: 3, outcome: LightDismiss, barrier: true, dismissed: &[30] },
        Row { name: "active anchor inside the modal keeps its popover", overlays: vec![ov(20, MODAL, 200.0, 0), submenu], x: 500.0, hit: 21, outcome: Inside, barrier: false, dismissed: &[] },
        Row { name: "hit within an overlay counts as inside", overlays: vec![menu, submenu], x: 500.0, hit: 31, outcome: Inside, barrier: false, dismissed: &[] },
        Row { name: "unanchored overlay: no anchor exclusion", overlays: vec![ov(20, LIGHT, 0.0, 0)], x: 500.0, hit: 2, outcome: LightDismiss, barrier: false, dismissed: &[20] },
    ];
    for r in rows {
        let (got, dismissed) = press(&r.overlays, r.x, r.hit);
        assert_eq!((got.outcome, got.modal_barrier), (r.outcome, r.barrier), "{}", r.name);
        assert_eq!(dismissed, r.dismissed, "{}", r.name);
    }
}

#[test]
fn dismissed_is_empty_unless_light_dismiss() {
    let overlays = [ov(20, LIGHT, 0.0, 0)];
    for outcome in [PressOutcome::None, PressOutcome::Inside, PressOutcome::BlockedByModal] {
        let r = TopLayerPress { outcome, dismiss_from: 0, modal_barrier: false };
        assert_eq!(r.light_dismissed(&overlays).count(), 0, "{outcome:?}");
    }
}
