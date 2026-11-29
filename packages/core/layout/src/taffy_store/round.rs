//! The post-layout commit walk: fused cumulative rounding, absolute origin accumulation, and the
//! committed `@container` env of every box (honoring containing-block hoisting for
//! `position: absolute | fixed`, whose `@container` env still follows the flat-tree ancestor).

use nve_engine::LayoutRect;
use nve_store::{NodeId, NodeStore};
use nve_tables::container::ContainerEnv;
use nve_tables::tables::{
    ContainerType, Display as NveDisplay, Layout as NveLayout, Position as NvePosition,
    is_display_contents, is_node_display_none,
};

use crate::{MAX_TREE_DEPTH, ResolvedBoxEdges};

use super::responsive::{content_box_env, resolve_effective_box_flags};
use super::{TaffyStoreLayout, UnroundedBox, is_out_of_flow};

/// One pending node of the commit walk.
#[derive(Debug, Clone, Copy)]
pub(super) struct RoundFrame {
    id: NodeId,
    /// Absolute origin of the parent box (unrounded).
    px: f32,
    py: f32,
    ancestor_hidden: bool,
    /// `@container` env inherited from the in-flow parent.
    cenv: ContainerEnv,
    /// Hoisted to a containing block: resolve the env from the flat-tree ancestor instead.
    hoisted: bool,
}

impl TaffyStoreLayout {
    /// Nearest flat-tree ancestor container's env recorded by this pass.
    fn dom_ancestor_container_env(&self, store: &NodeStore, id: NodeId) -> ContainerEnv {
        let mut cur = store.parent(id).filter(|&p| p != id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(anc) = cur else { break };
            if let Some(&(g, env)) = self.container_env_by_node.get(anc.index())
                && g == anc.generation()
                && !env.is_none()
            {
                return env;
            }
            cur = store.parent(anc).filter(|&p| p != anc);
        }
        ContainerEnv::NONE
    }

    /// `(display: contents, hidden, effective container-type)` of `id` under `cenv`.
    #[inline]
    fn box_flags(
        &self,
        store: &NodeStore,
        id: NodeId,
        root: NodeId,
        cenv: ContainerEnv,
    ) -> (bool, bool, ContainerType) {
        if self.responsive_node_count > 0 {
            let (disp, _, ct, show_hidden) =
                resolve_effective_box_flags(store, id, &self.media_env, cenv);
            return (
                id != root && disp == NveDisplay::Contents && !show_hidden,
                show_hidden || disp == NveDisplay::None,
                ct,
            );
        }
        let ct = if self.container_node_count > 0 {
            store
                .try_row::<NveLayout>(id)
                .map_or(ContainerType::Normal, |l| l.container_type())
        } else {
            ContainerType::Normal
        };
        (
            id != root && is_display_contents(store, id),
            is_node_display_none(store, id),
            ct,
        )
    }

    #[inline]
    fn child_is_out_of_flow(&self, store: &NodeStore, child: NodeId, cenv: ContainerEnv) -> bool {
        if self.responsive_node_count == 0 {
            return is_out_of_flow(store, child);
        }
        let (d, p, _, hidden) = resolve_effective_box_flags(store, child, &self.media_env, cenv);
        !hidden
            && d != NveDisplay::None
            && d != NveDisplay::Contents
            && matches!(p, NvePosition::Absolute | NvePosition::Fixed)
    }

    /// Rounds every box of `root`'s tree into `rects` and commits each box's `@container` env.
    pub(super) fn commit_round_pass(&mut self, store: &NodeStore, root: NodeId) {
        self.layout_gen = self.layout_gen.wrapping_add(1).max(1);
        let cur_gen = self.layout_gen;
        let any_cont = self.container_node_count > 0;
        self.round_stack.clear();
        self.round_stack.push(RoundFrame {
            id: root,
            px: 0.0,
            py: 0.0,
            ancestor_hidden: false,
            cenv: ContainerEnv::NONE,
            hoisted: false,
        });
        while let Some(f) = self.round_stack.pop() {
            let id = f.id;
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let idx = id.index();
            let cenv = if f.hoisted && any_cont {
                self.dom_ancestor_container_env(store, id)
            } else {
                f.cenv
            };
            if any_cont && idx < self.resolved_container_env.len() {
                self.resolved_container_env[idx] = (id.generation(), cenv);
            }
            let (is_contents, is_hidden_self, ct) = self.box_flags(store, id, root, cenv);

            // `display: contents` generates no box: a zero rect at the parent origin, which its
            // children (laid out by Taffy as the parent's) inherit unchanged.
            let b = if is_contents {
                if self.capture_box_edges && idx < self.box_edges.len() {
                    self.box_edges[idx] = ResolvedBoxEdges::default();
                }
                UnroundedBox::default()
            } else {
                self.boxes[idx]
            };
            let cx = f.px + b.x;
            let cy = f.py + b.y;
            let rx = cx.round();
            let ry = cy.round();
            self.rects[idx] = LayoutRect {
                x: rx,
                y: ry,
                width: (cx + b.w).round() - rx,
                height: (cy + b.h).round() - ry,
            };
            self.rect_gen[idx] = cur_gen;
            self.node_gens[idx] = id.generation();

            let hidden = f.ancestor_hidden || is_hidden_self;
            // A box-generating container's committed env is its final content box: final
            // border box minus the padding + border its layout recorded.
            let child_cenv = if any_cont && idx < self.container_env_by_node.len() {
                if !hidden && !is_contents && ct != ContainerType::Normal {
                    let env = content_box_env(ct, b.w, b.h, self.container_padding_border[idx]);
                    self.container_env_by_node[idx] = (id.generation(), env);
                    env
                } else {
                    self.container_env_by_node[idx] = (0, ContainerEnv::NONE);
                    cenv
                }
            } else {
                cenv
            };

            if !hidden {
                for &child in self.hoisted.get(idx).iter().rev() {
                    if store.is_live(child) {
                        self.round_stack.push(RoundFrame {
                            id: child,
                            px: cx,
                            py: cy,
                            ancestor_hidden: false,
                            cenv: child_cenv,
                            hoisted: true,
                        });
                    }
                }
            }
            if !store.is_inline_context_root(id) {
                for &child in store.children(id).iter().rev() {
                    // Open overlays hoisted to the root are reached through the root's hoisted
                    // list (their origin is the viewport, not this parent).
                    let hoisted_overlay = self.has_hoisted_overlays
                        && self
                            .was_hoisted_overlay
                            .get(child.index())
                            .copied()
                            .unwrap_or(false);
                    if hoisted_overlay
                        || (!hidden && self.child_is_out_of_flow(store, child, child_cenv))
                    {
                        continue;
                    }
                    self.round_stack.push(RoundFrame {
                        id: child,
                        px: cx,
                        py: cy,
                        ancestor_hidden: hidden,
                        cenv: child_cenv,
                        hoisted: false,
                    });
                }
            }
        }
    }
}
