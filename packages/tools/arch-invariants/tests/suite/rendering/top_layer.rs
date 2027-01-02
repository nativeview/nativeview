//! `[INV:top-layer-single-definition]`: one effective-display cascade and one top-layer / modal
//! predicate. Structural guard (no second resolver of `StateRules` / responsive `display`, one
//! `topmost_open_modal`, the index applies the shared predicate) plus a behavioral cross-check
//! that the shared predicate, the layout scene and focus recovery agree.

use nativeview_abi::InteractionEvent;
use nativeview_arch_invariants::repo_index;
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_engine::semantics::topmost_open_modal;
use nativeview_tables::tables::{
    Display, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, Responsive,
};

/// [INV:top-layer-single-definition] structural guard.
#[test]
fn effective_display_and_top_layer_have_one_definition() {
    let idx = repo_index();
    let mut display_resolvers = Vec::new();
    let mut modal_definitions = Vec::new();
    for path in &idx.tracked {
        let production = path.ends_with(".rs")
            && (path.starts_with("packages/") || path.starts_with("hosts/"))
            && !path.contains("/tests/")
            && !path.ends_with("_tests.rs")
            && !path.ends_with("/tests.rs")
            && !path.contains("/benches/")
            && !path.starts_with("packages/tools/");
        if !production {
            continue;
        }
        let Some(text) = idx.read_text(path) else {
            continue;
        };
        // Binding a patched `display` value (as opposed to detecting that a rule patches it, or
        // patches it to a given value) is the shared cascade's job only.
        for (i, line) in text.lines().enumerate() {
            let resolves = line.contains("if let Some(")
                && (line.contains("get_prop(Layout::DISPLAY)")
                    || line.contains("get_prop(NvLayout::DISPLAY)"));
            if resolves {
                display_resolvers.push((path.clone(), i + 1));
            }
        }
        if text.contains("fn topmost_open_modal") {
            modal_definitions.push(path.clone());
        }
    }
    assert!(
        matches!(&*display_resolvers, [(path, _)] if path == "packages/core/layout/src/scene/style_cascade/effective_box.rs"),
        "[INV:top-layer-single-definition] effective display resolved outside the shared cascade, or twice: {display_resolvers:?}"
    );
    assert_eq!(
        modal_definitions,
        ["packages/core/engine/src/semantics/mod.rs"],
        "[INV:top-layer-single-definition] exactly one topmost-modal definition"
    );
    let index_src = idx
        .read_text("packages/core/layout/src/top/mod.rs")
        .expect("top_layer.rs");
    assert!(
        index_src.contains("walk_top_layer_chain("),
        "[INV:top-layer-single-definition] TopLayerIndex must apply the shared nativeview-tables predicate"
    );
}

/// [INV:top-layer-single-definition] behavioral guard: two open modals, the later one under a
/// wrapper with `:hover { display: none }`. Before and after hovering, the shared predicate (with
/// the scene's `DisplayEnv`), the resolved overlays, inertness and focus recovery name the same
/// topmost modal.
#[test]
fn predicate_scene_and_focus_agree_on_the_topmost_modal() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let [bg, first, first_btn, wrap, second, second_btn] = {
        let mut tx = store.tx();
        let ids = [(); 6].map(|_| tx.create());
        let [bg, first, first_btn, wrap, second, second_btn] = ids;
        for (modal, btn) in [(first, first_btn), (second, second_btn)] {
            tx.edit::<Overlay>(modal)
                .layer(OverlayLayer::Modal)
                .options(OverlayFlags::OPEN);
            tx.edit::<Layout>(btn)
                .width(Length::points(40.0))
                .height(Length::points(20.0));
            tx.edit::<Interaction>(btn)
                .listen(InteractionEvent::Press)
                .focusable(true);
            tx.set_children(modal, &[btn]);
        }
        let mut hide = RowPatch::new();
        hide.set(Layout::DISPLAY, Display::None);
        tx.set_resource(
            wrap,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                hide,
            )])),
        );
        tx.set_children(wrap, &[second]);
        tx.set_children(NodeId::ROOT, &[bg, first, wrap]);
        tx.commit_into(&mut changes);
        ids
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);

    let agree = |scene: &LaidOutScene<TaffyStoreLayout>, expected: NodeId, focus_in: NodeId| {
        let predicate = topmost_open_modal(&store, &scene.style_cascade(), &mut Vec::new());
        assert_eq!(
            predicate,
            Some(expected),
            "[INV:top-layer-single-definition] predicate"
        );
        assert_eq!(scene.topmost_modal(), Some(expected), "resolved overlays");
        assert!(scene.is_inert_under_modal(&store, bg));
        assert_eq!(
            scene.interaction_tracker().focus_anchor().active_modal,
            Some(expected),
            "focus recovery"
        );
        assert_eq!(scene.interaction_tracker().focused(), Some(focus_in));
    };
    agree(&scene, second, second_btn);

    // Hover `wrap` through its hoisted modal through the core pointer stage.
    let r = scene.visual_rect_of(&store, second_btn).expect("second modal's button box");
    let _ = scene.resolve_mouse(&store, InteractionEvent::PointerMove, r.x + r.width / 2.0, r.y + r.height / 2.0, &mut nativeview_abi::EventBatchBuf::new());
    assert!(scene.interaction_tracker().hovered_chain().contains(&wrap));
    scene.commit_frame(&store, &ChangeSet::default());
    let predicate = topmost_open_modal(&store, &scene.style_cascade(), &mut Vec::new());
    assert_eq!(predicate, Some(first));
    assert_eq!(scene.topmost_modal(), Some(first));
    assert!(scene.is_inert_under_modal(&store, bg));
    assert!(!scene.is_inert_under_modal(&store, first_btn));
    assert_eq!(
        scene.interaction_tracker().focus_anchor().active_modal,
        Some(first),
        "[INV:top-layer-single-definition] focus recovery follows the shared predicate"
    );
}
