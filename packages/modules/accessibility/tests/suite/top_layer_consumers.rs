//! One modal rule across consumers (`[INV:top-layer-single-definition]`): for a visible modal, a
//! modal under a `StateRules`-hidden ancestor, and a modal under an `aria-hidden` ancestor, the
//! shared predicate (`nativeview_engine::semantics::topmost_open_modal` with the scene's `DisplayEnv`),
//! focus recovery, semantic queries, the accessibility tree (`A11yGeometryProvider::topmost_modal`),
//! hit-testing and scroll-latching inertness (`LaidOutScene::is_inert_under_modal`) agree.

use accesskit::{NodeId as AkNodeId, TreeUpdate};
use nativeview_abi::InteractionEvent;
use nativeview_accessibility::{A11yGeometryProvider, A11yOverlayInfo, AccessKitTreeBridge};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{
    LaidOutScene, ResolvedOverlay, TaffyStoreLayout,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
use nativeview_engine::semantics_query::SemanticTree;
use nativeview_engine::semantics::{SemanticStyleOracle, topmost_open_modal};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    Accessibility, Display, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, Responsive,
    TextContent, core_realization_order,
};

/// Accessibility geometry backed by a real `LaidOutScene` (as Skia-shell's `SkiaA11yGeometry`).
struct SceneGeo<'a> {
    scene: &'a LaidOutScene<TaffyStoreLayout>,
}

fn info(ro: ResolvedOverlay) -> A11yOverlayInfo {
    A11yOverlayInfo {
        node: ro.node,
        origin_x: ro.origin_x,
        origin_y: ro.origin_y,
        width: ro.width,
        height: ro.height,
        is_modal: ro.is_modal,
    }
}

impl A11yGeometryProvider for SceneGeo<'_> {
    fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.scene.layout_of(id)
    }

    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        self.scene.style_cascade().is_display_none(store, id)
    }

    fn open_overlay_count(&self) -> usize {
        self.scene.open_overlays().len()
    }

    fn open_overlay_at(&self, index: usize) -> Option<A11yOverlayInfo> {
        self.scene.open_overlays().get(index).copied().map(info)
    }

    fn resolved_overlay(&self, id: NodeId) -> Option<A11yOverlayInfo> {
        self.scene.resolved_overlay(id).map(info)
    }

    fn topmost_modal(&self) -> Option<NodeId> {
        self.scene.topmost_modal()
    }
}

struct Fixture {
    store: NodeStore,
    scene: LaidOutScene<TaffyStoreLayout>,
    background: NodeId,
    wrap: NodeId,
    modal: NodeId,
}

/// `root > [background("Background", pressable), wrap > [modal(open) > ["OK"]]]`; `wrap` hides
/// itself on `:hover`, and is `aria-hidden` when `aria_hidden_wrap`.
fn fixture(aria_hidden_wrap: bool) -> Fixture {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (background, wrap, modal) = {
        let mut tx = store.tx();
        let [background, wrap, modal, ok] = [(); 4].map(|_| tx.create());
        tx.edit::<Layout>(background)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        tx.edit::<TextContent>(background).text("Background");
        tx.edit::<Interaction>(background)
            .listen(InteractionEvent::Press);
        tx.edit::<Layout>(modal)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
        tx.edit::<TextContent>(ok).text("OK");
        tx.edit::<Interaction>(ok)
            .listen(InteractionEvent::Press)
            .focusable(true);
        let mut hide = RowPatch::new();
        hide.set(Layout::DISPLAY, Display::None);
        tx.set_resource(
            wrap,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::state(
                InteractionState::HOVER,
                hide,
            )])),
        );
        if aria_hidden_wrap {
            tx.edit::<Accessibility>(wrap).hidden(true);
        }
        tx.set_children(modal, &[ok]);
        tx.set_children(wrap, &[modal]);
        tx.set_children(NodeId::ROOT, &[background, wrap]);
        tx.commit_into(&mut changes);
        (background, wrap, modal)
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    Fixture {
        store,
        scene,
        background,
        wrap,
        modal,
    }
}

fn root_children(f: &Fixture) -> Vec<AkNodeId> {
    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let geo = SceneGeo { scene: &f.scene };
    let update: TreeUpdate = bridge.build_full_tree_update(&f.store, &geo, "Consumers");
    let root = bridge.encode_store_node_id(NodeId::ROOT);
    update
        .nodes
        .iter()
        .find(|(id, _)| *id == root)
        .map(|(_, n)| n.children().to_vec())
        .expect("root node")
}

/// The shared predicate and the semantic query agree with the scene's resolved modal.
fn assert_predicate_and_query(f: &Fixture, modal_active: bool) {
    let env = f.scene.style_cascade();
    let topmost = topmost_open_modal(&f.store, &env, &mut Vec::new());
    assert_eq!(topmost, f.scene.topmost_modal(), "focus predicate == resolved overlays");
    assert_eq!(topmost.is_some(), modal_active);
    let query = SemanticTree::with_oracle(&f.store, env);
    assert_eq!(
        query.find_by_text("Background").is_some(),
        !modal_active,
        "semantic queries see only the modal scope while a modal is active"
    );
}

fn id_of(f: &Fixture, id: NodeId) -> AkNodeId {
    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let geo = SceneGeo { scene: &f.scene };
    let _ = bridge.build_full_tree_update(&f.store, &geo, "Consumers");
    bridge.encode_store_node_id(id)
}

#[test]
fn visible_modal_inerts_the_background_for_every_consumer() {
    let f = fixture(false);
    assert_predicate_and_query(&f, true);
    assert!(
        f.scene
            .interaction_tracker()
            .focused()
            .is_some_and(|id| f.scene.top_layer().is_hoisted(id) || f.store.parent(id) == Some(f.modal)),
        "focus recovery moved focus into the modal"
    );
    assert_eq!(
        f.scene.interaction_tracker().focus_anchor().active_modal,
        Some(f.modal)
    );
    assert_eq!(f.scene.topmost_modal(), Some(f.modal));
    assert!(f.scene.is_inert_under_modal(&f.store, f.background));
    assert_eq!(
        f.scene.hit_test(&f.store, 10.0, 10.0),
        None,
        "modal blocks the background"
    );
    assert_eq!(
        root_children(&f),
        vec![id_of(&f, f.modal)],
        "a11y: only the modal"
    );
}

#[test]
fn modal_under_a_state_rule_hidden_ancestor_inerts_nothing_for_every_consumer() {
    let mut f = fixture(false);
    // Hover `wrap` through the hoisted modal's `OK` button (its first line, top-left) via the
    // core pointer stage.
    let r = f.scene.visual_rect_of(&f.store, f.modal).expect("modal box");
    let _ = f.scene.resolve_mouse(&f.store, InteractionEvent::PointerMove, r.x + 2.0, r.y + 2.0, &mut nativeview_abi::EventBatchBuf::new());
    assert!(f.scene.interaction_tracker().hovered_chain().contains(&f.wrap));
    f.scene.commit_frame(&f.store, &ChangeSet::default());
    assert_predicate_and_query(&f, false);
    assert_eq!(
        f.scene.interaction_tracker().focus_anchor().active_modal,
        None,
        "focus recovery closed the hidden modal's scope"
    );
    assert_eq!(f.scene.topmost_modal(), None);
    assert!(!f.scene.is_inert_under_modal(&f.store, f.background));
    assert_eq!(f.scene.hit_test(&f.store, 10.0, 10.0), Some(f.background));
    assert_eq!(
        root_children(&f),
        vec![id_of(&f, f.background)],
        "a11y: the background stays, the hidden modal and its wrap are gone"
    );
}

/// `aria-hidden` hides the modal from assistive tech but not from layout: it is still painted,
/// still blocks pointers, and still inerts the background (an authoring error, as on the Web).
#[test]
fn modal_under_an_aria_hidden_ancestor_inerts_the_background_but_is_not_exposed() {
    let f = fixture(true);
    assert_eq!(f.scene.topmost_modal(), Some(f.modal));
    let env = f.scene.style_cascade();
    assert_eq!(topmost_open_modal(&f.store, &env, &mut Vec::new()), Some(f.modal));
    assert!(
        SemanticTree::with_oracle(&f.store, env)
            .find_by_text("Background")
            .is_none(),
        "the aria-hidden modal scope is hidden and the background stays inert"
    );
    assert!(f.scene.is_inert_under_modal(&f.store, f.background));
    assert_eq!(f.scene.hit_test(&f.store, 10.0, 10.0), None);
    assert!(root_children(&f).is_empty());
}
