//! `TopLayerIndex` through `LaidOutScene` (R2 review): engine swap / replace with overlays open,
//! `@media` display rules re-evaluated on viewport changes, and `StateRules` display patches
//! re-hoisting on pseudo-state changes outside a commit — with layout, `OverlayState`,
//! hit-testing, scroll-latching inertness and the published local rects agreeing.

use nativeview_abi::InteractionEvent;
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::interaction::{FocusModality, InteractionState};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    Display, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, Responsive,
    core_realization_order,
};

fn vp(width: f32) -> Viewport {
    Viewport {
        width,
        height: 600.0,
        scale_factor: 1.0,
    }
}

fn display_patch(display: Display) -> RowPatch {
    let mut patch = RowPatch::new();
    patch.set(Layout::DISPLAY, display);
    patch
}

/// `root > [background(200x100), wrap > [modal(open, 300x200)], after(200x50)]`.
struct Fixture {
    store: NodeStore,
    scene: LaidOutScene<TaffyStoreLayout>,
    background: NodeId,
    wrap: NodeId,
    modal: NodeId,
    after: NodeId,
}

impl Fixture {
    fn new(width: f32, wrap_style: impl FnOnce(&mut Transaction<'_>, NodeId)) -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let (background, wrap, modal, after) = {
            let mut tx = store.tx();
            let [background, wrap, modal, after] = [(); 4].map(|_| tx.create());
            tx.edit::<Layout>(after)
                .width(Length::points(200.0))
                .height(Length::points(50.0));
            tx.edit::<Layout>(background)
                .width(Length::points(200.0))
                .height(Length::points(100.0));
            tx.edit::<Interaction>(background)
                .listen(InteractionEvent::Press);
            tx.edit::<Layout>(modal)
                .width(Length::points(300.0))
                .height(Length::points(200.0));
            tx.edit::<Overlay>(modal)
                .layer(OverlayLayer::Modal)
                .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
            // A pointer target, so hovering it (and its chain up to `wrap`) goes through hit testing.
            tx.edit::<Interaction>(modal).listen(InteractionEvent::Press);
            wrap_style(&mut tx, wrap);
            tx.set_children(wrap, &[modal]);
            tx.set_children(NodeId::ROOT, &[background, wrap, after]);
            tx.commit_into(&mut changes);
            (background, wrap, modal, after)
        };
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(vp(width));
        scene.commit_frame(&store, &changes);
        Self {
            store,
            scene,
            background,
            wrap,
            modal,
            after,
        }
    }

    /// The in-flow layout never contains the modal: hoisted it sizes against the viewport, and
    /// hidden (with its hidden ancestor) it takes no space, so `after` never moves.
    fn assert_rects(&self, modal_active: bool) {
        let after = self.scene.layout_of(self.after).expect("after laid out");
        assert_eq!(after.y, 100.0, "the wrapper's subtree never takes in-flow space");
        let modal = self.scene.layout_of(self.modal);
        if modal_active {
            let r = modal.expect("hoisted modal laid out");
            assert_eq!((r.width, r.height), (300.0, 200.0));
        } else {
            assert!(
                modal.is_none_or(|r| r.width == 0.0 && r.height == 0.0),
                "a hidden modal has no box ({modal:?})"
            );
        }
    }

    /// Moves the mouse to the center of `node`'s box through the core pointer stage.
    fn hover(&mut self, node: NodeId) -> nativeview_layout::PointerResolution {
        let r = self.scene.visual_rect_of(&self.store, node).expect("hovered node has a box");
        let (x, y) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
        self.scene.resolve_mouse(&self.store, InteractionEvent::PointerMove, x, y, &mut nativeview_abi::EventBatchBuf::new())
    }

    /// Every consumer agrees on whether the modal is in the top layer.
    fn assert_modal_active(&self, active: bool) {
        let s = &self.scene;
        assert_eq!(s.top_layer().is_hoisted(self.modal), active, "index");
        assert_eq!(s.topmost_modal(), active.then_some(self.modal));
        assert_eq!(
            s.resolved_overlay(self.modal).is_some(),
            active,
            "OverlayState"
        );
        assert_eq!(
            s.is_inert_under_modal(&self.store, self.background),
            active,
            "scroll latching / focus / a11y inertness"
        );
        let bg_hit = s.hit_test(&self.store, 10.0, 10.0);
        assert_eq!(
            bg_hit.is_none(),
            active,
            "hit-testing: a modal blocks the background, a hidden one does not ({bg_hit:?})"
        );
    }
}

#[test]
fn swapping_or_replacing_the_engine_drops_and_re_resolves_open_overlays() {
    let f = Fixture::new(800.0, |_, _| {});
    f.assert_modal_active(true);
    let Fixture {
        store,
        scene,
        modal,
        ..
    } = f;
    let before = scene.resolved_overlay(modal).expect("resolved");

    let mut swapped = scene.swap_layout_engine(TaffyStoreLayout::new());
    assert!(
        swapped.open_overlays().is_empty(),
        "old engine's overlays are dropped"
    );
    swapped.commit_frame(&store, &ChangeSet::default());
    assert_eq!(swapped.resolved_overlay(modal), Some(before));

    swapped.replace_layout_engine(TaffyStoreLayout::new());
    assert!(swapped.open_overlays().is_empty());
    swapped.commit_frame(&store, &ChangeSet::default());
    assert_eq!(swapped.resolved_overlay(modal), Some(before));
}

#[test]
fn media_display_rule_on_an_ancestor_follows_the_viewport() {
    let mut f = Fixture::new(1000.0, |tx, wrap| {
        tx.edit::<Responsive>(wrap)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(800)),
                display_patch(Display::None),
            )])));
    });
    f.assert_modal_active(false);

    f.scene.set_viewport(vp(600.0));
    f.scene.commit_frame(&f.store, &ChangeSet::default());
    f.assert_modal_active(true);
    let rect = f.scene.layout_of(f.modal).expect("hoisted modal laid out");
    assert_eq!((rect.width, rect.height), (300.0, 200.0));

    f.scene.set_viewport(vp(900.0));
    f.scene.commit_frame(&f.store, &ChangeSet::default());
    f.assert_modal_active(false);
}

fn hide_wrap_on(state: InteractionState) -> impl FnOnce(&mut Transaction<'_>, NodeId) {
    move |tx, wrap| {
        tx.set_resource(
            wrap,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(state),
                display_patch(Display::None),
            )])),
        );
    }
}

#[test]
fn hover_state_rule_display_reflows_and_rehoists_outside_a_commit() {
    let mut f = Fixture::new(800.0, hide_wrap_on(InteractionState::HOVER));
    f.assert_modal_active(true);
    f.assert_rects(true);

    // Hovering `wrap` through its hoisted modal (its `:hover` rule hides it) takes the modal out
    // of the top layer now.
    let change = f.hover(f.modal);
    assert!(f.scene.interaction_tracker().hovered_chain().contains(&f.wrap));
    assert!(change.relayout, "layout and overlays re-ran in the scene");
    f.assert_modal_active(false);
    f.assert_rects(false);

    let change = f.hover(f.background);
    assert!(change.relayout);
    f.assert_modal_active(true);
    f.assert_rects(true);

    // A pseudo-state change that touches no box patch does not re-run layout.
    let change = f.hover(f.after);
    assert!(!change.relayout);
}

#[test]
fn focus_state_rule_display_reflows_and_rehoists() {
    let mut f = Fixture::new(800.0, hide_wrap_on(InteractionState::FOCUS));
    let change = f
        .scene
        .set_focus_in_store(&f.store, Some(f.wrap), FocusModality::Keyboard);
    assert!(change.relayout);
    f.assert_modal_active(false);
    f.assert_rects(false);

    let change = f
        .scene
        .set_focus_in_store(&f.store, None, FocusModality::Keyboard);
    assert!(change.relayout);
    f.assert_modal_active(true);
    f.assert_rects(true);
}

/// `root > [popover(open), modal(open) > [ok], tooltip(open)]`: the modal inerts the background
/// and overlays painted below it, never its own subtree or overlays painted above it.
#[test]
fn modal_inertness_spares_its_subtree_and_overlays_painted_above_it() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let ids = {
        let mut tx = store.tx();
        let ids = [(); 5].map(|_| tx.create());
        let [bg, popover, modal, ok, tooltip] = ids;
        for (id, layer) in [
            (popover, OverlayLayer::Popover),
            (modal, OverlayLayer::Modal),
            (tooltip, OverlayLayer::Hint),
        ] {
            tx.edit::<Overlay>(id).layer(layer).options(OverlayFlags::OPEN);
        }
        tx.set_children(modal, &[ok]);
        tx.set_children(NodeId::ROOT, &[bg, popover, modal, tooltip]);
        tx.commit_into(&mut changes);
        ids
    };
    let [bg, popover, modal, ok, tooltip] = ids;
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp(800.0));
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.topmost_modal(), Some(modal));
    assert!(scene.is_inert_under_modal(&store, bg), "background");
    assert!(scene.is_inert_under_modal(&store, popover), "painted below the modal");
    assert!(!scene.is_inert_under_modal(&store, modal));
    assert!(!scene.is_inert_under_modal(&store, ok), "inside the modal");
    assert!(!scene.is_inert_under_modal(&store, tooltip), "painted above the modal");
}
