//! `TopLayerIndex` through `LaidOutScene` (R2 review): engine swap / replace with overlays open,
//! `@media` display rules re-evaluated on viewport changes, and `StateRules` display patches
//! re-hoisting on pseudo-state changes outside a commit — with layout, `OverlayState`,
//! hit-testing, scroll-latching inertness and the published local rects agreeing.

use nve_abi::InteractionEvent;
use nve_engine::Viewport;
use nve_layout::{LaidOutScene, TaffyStoreLayout};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nve_tables::interaction::{InteractionState, StateStyleRule};
use nve_tables::media::{MediaQuery, ResponsiveRule};
use nve_tables::tables::{
    Display, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, Responsive, ResponsiveRules,
    StateRules, core_realization_order,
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

/// `root > [background(200x100), wrap > [modal(open, 300x200)]]`.
struct Fixture {
    store: NodeStore,
    scene: LaidOutScene<TaffyStoreLayout>,
    background: NodeId,
    wrap: NodeId,
    modal: NodeId,
}

impl Fixture {
    fn new(width: f32, wrap_style: impl FnOnce(&mut Transaction<'_>, NodeId)) -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let (background, wrap, modal) = {
            let mut tx = store.tx();
            let [background, wrap, modal] = [(); 3].map(|_| tx.create());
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
            wrap_style(&mut tx, wrap);
            tx.set_children(wrap, &[modal]);
            tx.set_children(NodeId::ROOT, &[background, wrap]);
            tx.commit_into(&mut changes);
            (background, wrap, modal)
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
        }
    }

    /// Every consumer agrees on whether the modal is in the top layer.
    fn assert_modal_active(&self, active: bool) {
        let s = &self.scene;
        assert_eq!(s.top_layer().is_hoisted(self.modal), active, "index");
        assert_eq!(s.top_layer().topmost_modal(), active.then_some(self.modal));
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
            .rules(Some(ResponsiveRules::new(vec![ResponsiveRule {
                query: MediaQuery::min_width(800),
                patch: display_patch(Display::None),
            }])));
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

#[test]
fn state_rules_display_on_an_ancestor_rehoists_outside_a_commit() {
    let mut f = Fixture::new(800.0, |tx, wrap| {
        tx.set_resource(
            wrap,
            Interaction::STATE_RULES,
            Some(StateRules::new(vec![StateStyleRule::new(
                InteractionState::HOVER,
                display_patch(Display::None),
            )])),
        );
    });
    f.assert_modal_active(true);
    assert!(!f.scene.take_interaction_relayout());

    // Hovering `wrap` (its `:hover` rule hides it) takes the modal out of the top layer now.
    let _ = f.scene.pointer_move_in_store(&f.store, Some(f.wrap));
    assert!(
        f.scene.take_interaction_relayout(),
        "layout and overlays re-ran in the scene"
    );
    f.assert_modal_active(false);

    let _ = f.scene.pointer_move_in_store(&f.store, Some(f.background));
    assert!(f.scene.take_interaction_relayout());
    f.assert_modal_active(true);
}
