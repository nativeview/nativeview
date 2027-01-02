//! Layout-backed diagnostics adapter plugging [`crate::inspector`] (`ResolvedBoxEdges`,
//! `compute_layout_warnings`, `compute_stacking_reasons`) into [`nativeview_engine::devtools::DevToolsAgent`].

use nativeview_abi::{NodeId, ZIndex};
use nativeview_engine::devtools::{BoxEdgesWire, NodeDiagnostics};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{
    Display, Isolation, Layout as NvLayout, Position, Scroll, Transform, Visual, is_closed_overlay,
};

pub use nativeview_engine::devtools::{
    DevToolsAgent, DevToolsContext, DevToolsEffects, DevToolsStore, NodeHeatInfo,
};

use super::{
    ResolvedBoxEdges, compute_layout_warnings, compute_stacking_reasons,
    resolve_fallback_box_edges,
};
use crate::scene::StackingStyleSource;

/// Computes [`NodeDiagnostics`] (box edges, `LayoutWarningFlags`, `StackingReasonFlags`, and
/// effective `z-index`) for a laid-out node using the shared layout inspector rules.
pub fn compute_node_diagnostics(
    store: &NodeStore,
    id: NodeId,
    rect: Option<LayoutRect>,
    viewport: Viewport,
    exact_edges: Option<ResolvedBoxEdges>,
) -> NodeDiagnostics {
    let style = DirectStoreStyle;
    let (_, z_order, sc_reasons) = compute_stacking_reasons(store, &style, id, false);
    let (box_edges, warnings) = match rect {
        Some(r) => {
            let edges = exact_edges.unwrap_or_else(|| resolve_fallback_box_edges(store, id, r));
            let w = compute_layout_warnings(
                store,
                id,
                r,
                r,
                edges,
                viewport,
                style.clips_overflow(store, id),
                style.is_scrollable(store, id),
            )
            .bits();
            (
                Some(BoxEdgesWire {
                    margin: edges.margin,
                    border: edges.border,
                    padding: edges.padding,
                    content_w: edges.content_w,
                    content_h: edges.content_h,
                }),
                w,
            )
        }
        None => (None, 0),
    };
    NodeDiagnostics {
        box_edges,
        warnings,
        stacking_reasons: sc_reasons.bits(),
        z_index: z_order.map(|z| ZIndex(z.0)),
    }
}

struct DirectStoreStyle;

impl StackingStyleSource for DirectStoreStyle {
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        !store.is_live(id)
            || is_closed_overlay(store, id)
            || store
                .try_row::<NvLayout>(id)
                .is_some_and(|l| l.display() == Display::None)
    }

    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        id != NodeId::ROOT
            && store
                .try_row::<NvLayout>(id)
                .is_some_and(|l| l.display() == Display::Contents)
    }

    fn display_of(&self, store: &NodeStore, id: NodeId) -> Display {
        store.row::<NvLayout>(id).display()
    }

    fn position_of(&self, store: &NodeStore, id: NodeId) -> Position {
        store.row::<NvLayout>(id).position()
    }

    fn z_index_of(&self, store: &NodeStore, id: NodeId) -> Option<i32> {
        store.try_row::<Visual>(id).and_then(|v| v.z_index())
    }

    fn opacity_of(&self, store: &NodeStore, id: NodeId) -> f32 {
        store.row::<Visual>(id).opacity()
    }

    fn isolation_of(&self, store: &NodeStore, id: NodeId) -> Isolation {
        store.row::<Visual>(id).isolation()
    }

    fn has_transform(&self, store: &NodeStore, id: NodeId) -> bool {
        store.try_row::<Transform>(id).is_some()
    }

    fn visibility_hidden(&self, store: &NodeStore, id: NodeId, inherited_hidden: bool) -> bool {
        store
            .try_row::<Visual>(id)
            .map_or(inherited_hidden, |v| {
                v.visibility() == nativeview_tables::tables::Visibility::Hidden
            })
    }

    fn clips_overflow(&self, store: &NodeStore, id: NodeId) -> bool {
        store.has::<Scroll>(id)
            || store
                .try_row::<Visual>(id)
                .is_some_and(|v| v.overflow_x().clips() || v.overflow_y().clips())
    }

    fn is_scrollable(&self, store: &NodeStore, id: NodeId) -> bool {
        store.has::<Scroll>(id)
            || store
                .try_row::<Visual>(id)
                .is_some_and(|v| v.overflow_x().is_scrollable() || v.overflow_y().is_scrollable())
    }

    fn order_of(&self, store: &NodeStore, id: NodeId) -> i32 {
        store.try_row::<NvLayout>(id).map_or(0, |l| l.order())
    }
}

#[cfg(all(test, feature = "taffy"))]
mod tests {
    use super::*;
    use crate::{LaidOutScene, TaffyStoreLayout};
    use nativeview_engine::devtools::{
        ComponentUse, DevToolsRequest, DevToolsResponse, NodeOrigin, OverlayFlags, WireValue,
    };
    use nativeview_store::{ChangeSet, Length, Rgba, Transaction};
    use nativeview_tables::tables::{DebugId, FlexDirection, register_core_tables};

    #[test]
    fn devtools_agent_handles_tree_detail_hit_test_and_live_override() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let card = {
            let mut tx = store.tx();
            tx.edit::<NvLayout>(NodeId::ROOT)
                .width(Length::points(400.0))
                .height(Length::points(300.0))
                .flex_direction(FlexDirection::Column)
                .padding_top(Length::points(10.0))
                .padding_left(Length::points(10.0));
            let card = tx.create();
            tx.append_child(NodeId::ROOT, card);
            tx.edit::<NvLayout>(card)
                .width(Length::points(180.0))
                .height(Length::points(60.0));
            tx.edit::<Visual>(card).background(Rgba::rgb(20, 40, 60));
            tx.edit::<DebugId>(card).test_id("hero-card");
            tx.commit_into(&mut changes);
            card
        };

        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        let vp = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
        scene.set_viewport(vp);
        scene.commit_frame(&store, &changes);

        struct TestStore<'a>(&'a mut NodeStore, &'a mut ChangeSet);
        impl DevToolsStore for TestStore<'_> {
            fn store(&self) -> &NodeStore { self.0 }
            fn edit(&mut self, f: &mut dyn FnMut(&mut Transaction<'_>)) -> Result<(), String> {
                let mut tx = self.0.tx();
                f(&mut tx);
                tx.commit_into(self.1);
                Ok(())
            }
        }

        let mut agent = DevToolsAgent::new();
        let ctx = DevToolsContext {
            viewport: vp,
            overlay_flags: OverlayFlags::EMPTY,
            selected_node: None,
            hovered_node: None,
            layout_of: &|id| scene.layout_of(id),
            styles: &scene.style_cascade(),
            background_of: &|store, id| Some(scene.style_cascade().scalar(
                store, id, nativeview_tables::tables::Visual::BACKGROUND,
            )),
            diagnostics_of: &|s, id, rect| compute_node_diagnostics(s, id, rect, vp, None),
            hit_test: &|s, x, y| scene.hit_test_painted(s, x, y),
            heat_of: &|_| NodeHeatInfo::default(),
            origins_of: &|ids, _| {
                let uses = |name: &str| ComponentUse { name: name.into(), ..ComponentUse::default() };
                ids.iter()
                    .map(|&id| NodeOrigin {
                        components: if id == card { vec![uses("App"), uses("HeroCard")] } else { Vec::new() },
                        ..NodeOrigin::default()
                    })
                    .collect()
            },
            ..DevToolsContext::noop(vp)
        };
        let mut host = TestStore(&mut store, &mut changes);

        let (tree_resp, _) = agent.handle(
            &DevToolsRequest::GetTree { root: None, max_depth: 0 },
            &mut host,
            &ctx,
        );
        let DevToolsResponse::Tree(tree) = tree_resp else { panic!("expected Tree") };
        assert_eq!(tree.nodes.len(), 2);
        assert_eq!(tree.nodes[1].test_id.as_deref(), Some("hero-card"));
        assert_eq!(tree.nodes[1].component.as_deref(), Some("HeroCard"));

        let (hit_resp, hit_fx) = agent.handle(
            &DevToolsRequest::HitTest { x: 25.0, y: 25.0, select: true },
            &mut host,
            &ctx,
        );
        let DevToolsResponse::HitTest(hit) = hit_resp else { panic!("expected HitTest") };
        assert_eq!(hit.hit_node, Some(card.raw()));
        assert_eq!(hit_fx.selected_node, Some(Some(card)));

        let (_, set_fx) = agent.handle(
            &DevToolsRequest::SetFieldOverride {
                node_id: card.raw(),
                table: "nv.visual".into(),
                field: "background".into(),
                value: WireValue::None,
                raw_text: Some("#ff0055".into()),
            },
            &mut host,
            &ctx,
        );
        assert!(set_fx.mutated_store);
        assert_eq!(host.store().row::<Visual>(card).background(), Rgba::rgb(255, 0, 85));

        let (_, reset_fx) = agent.handle(
            &DevToolsRequest::ResetOverrides { node_id: Some(card.raw()) },
            &mut host,
            &ctx,
        );
        assert!(reset_fx.mutated_store);
        assert_eq!(host.store().row::<Visual>(card).background(), Rgba::rgb(20, 40, 60));
    }
}
