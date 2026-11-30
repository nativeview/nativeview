//! The post-layout commit walk: fused cumulative rounding, absolute origin accumulation, and the
//! committed `@container` env of every box (honoring containing-block hoisting for
//! `position: absolute | fixed`, whose `@container` env still follows the flat-tree ancestor).

use nve_engine::{InteractionTracker, LayoutRect};
use nve_store::{NodeId, NodeStore};
use nve_tables::container::ContainerEnv;
use nve_tables::tables::ContainerType;

use crate::ResolvedBoxEdges;
use crate::scene::{EffectiveBox, NoResponsivePatches, StyleCascade};

use super::container_scope::{ContainerRecord, ContainerScope, PaddingBorder, scope_of};
use super::responsive::PassPatches;
use super::{TaffyStoreLayout, UnroundedBox};

/// One pending node of the commit walk.
#[derive(Debug, Clone, Copy)]
pub(super) struct RoundFrame {
    id: NodeId,
    /// Absolute origin of the parent box (unrounded).
    px: f32,
    py: f32,
    ancestor_hidden: bool,
    /// Container scope inherited from the in-flow parent.
    scope: ContainerScope,
    /// Hoisted to a containing block: resolve the env from the flat-tree ancestor instead.
    hoisted: bool,
}

impl TaffyStoreLayout {
    /// `id`'s [`EffectiveBox`] under its in-pass `@container` env `cenv` (the shared
    /// [`StyleCascade`], live pseudo-state included).
    #[inline]
    fn box_of(
        &self,
        store: &NodeStore,
        id: NodeId,
        cenv: ContainerEnv,
        interaction: Option<&InteractionTracker>,
    ) -> EffectiveBox {
        let pass = PassPatches {
            media: &self.media_env,
            container_env: cenv,
        };
        let responsive: &dyn crate::scene::ResponsivePatches = if self.responsive_node_count > 0 {
            &pass
        } else {
            &NoResponsivePatches
        };
        StyleCascade {
            responsive,
            interaction,
            inert: None,
        }
        .effective_box(store, id)
    }

    /// Rounds every box of `root`'s tree into `rects` and commits each box's `@container` env.
    /// Returns whether any committed `@container` env changed.
    pub(super) fn commit_round_pass(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        let mut envs_changed = false;
        self.layout_gen = self.layout_gen.wrapping_add(1).max(1);
        let cur_gen = self.layout_gen;
        let any_cont = self.container_node_count > 0;
        self.round_stack.clear();
        self.round_stack.push(RoundFrame {
            id: root,
            px: 0.0,
            py: 0.0,
            ancestor_hidden: false,
            scope: ContainerScope::default(),
            hoisted: false,
        });
        while let Some(f) = self.round_stack.pop() {
            let id = f.id;
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let idx = id.index();
            let scope = if f.hoisted && any_cont {
                scope_of(store, &self.container_records, id)
            } else {
                f.scope
            };
            let cenv = scope.env;
            if any_cont {
                envs_changed |= self.resolved_container_env.get(id) != Some(cenv);
                self.resolved_container_env.set(id, cenv);
            }
            let effective = self.box_of(store, id, cenv, interaction);
            let is_contents = id != root && effective.is_contents();
            let is_hidden_self = effective.is_none();
            let ct = if any_cont {
                effective.container_type
            } else {
                ContainerType::Normal
            };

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
            let child_scope = if !any_cont {
                scope
            } else if !hidden && !is_contents && ct != ContainerType::Normal {
                let padding_border = self
                    .container_records
                    .get(id)
                    .map_or(PaddingBorder::default(), |r| r.padding_border);
                let inner = scope.nested(ct, b.w, b.h, padding_border);
                self.container_records.set(
                    id,
                    ContainerRecord {
                        inner,
                        padding_border,
                    },
                );
                inner
            } else {
                self.container_records.clear_slot(idx);
                scope
            };

            if !hidden {
                for &child in self.hoisted.get(idx).iter().rev() {
                    if store.is_live(child) {
                        self.round_stack.push(RoundFrame {
                            id: child,
                            px: cx,
                            py: cy,
                            ancestor_hidden: false,
                            scope: child_scope,
                            hoisted: true,
                        });
                    }
                }
            }
            if !store.is_inline_context_root(id) {
                for &child in store.children(id).iter().rev() {
                    // Open overlays hoisted to the root are reached through the root's hoisted
                    // list (their origin is the viewport, not this parent).
                    if self.top_layer.is_hoisted(child)
                        || (!hidden
                            && self
                                .box_of(store, child, child_scope.env, interaction)
                                .is_out_of_flow())
                    {
                        continue;
                    }
                    self.round_stack.push(RoundFrame {
                        id: child,
                        px: cx,
                        py: cy,
                        ancestor_hidden: hidden,
                        scope: child_scope,
                        hoisted: false,
                    });
                }
            }
        }
        envs_changed
    }
}
