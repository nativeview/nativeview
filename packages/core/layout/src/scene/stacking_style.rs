//! Style inputs and stacking-context classification shared by [`super::StackingPlan`] and
//! backend `COMPOSITE` fast paths.

use nve_engine::InteractionTracker;
use nve_store::{NodeId, NodeStore};
use nve_tables::interaction::visit_state_rules_in_cascade;
use nve_tables::snapshots::transform_from_patch_view;
use nve_tables::tables::{
    Display, Interaction, Isolation, Layout as NveLayout, Overflow, Position, Scroll, StateRules,
    StateRulesView, Transform as TransformTable, Visual, is_closed_overlay, is_hidden_text_input,
    is_node_display_none, is_translucent_opacity,
};
use nve_tables::transform::Transform2D;

use crate::MAX_TREE_DEPTH;

use super::stacking::StackingBucket;

/// Effective style inputs consulted by [`super::StackingPlan::build`] (allowing backends to layer
/// `StateRules` and live animation overrides such as `MotionDriver` opacity/transform).
pub trait StackingStyleSource {
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool;
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool;
    fn display_of(&self, store: &NodeStore, id: NodeId) -> Display;
    fn position_of(&self, store: &NodeStore, id: NodeId) -> Position;
    fn z_index_of(&self, store: &NodeStore, id: NodeId) -> Option<i32>;
    fn opacity_of(&self, store: &NodeStore, id: NodeId) -> f32;
    fn isolation_of(&self, store: &NodeStore, id: NodeId) -> Isolation;
    fn has_transform(&self, store: &NodeStore, id: NodeId) -> bool;
    fn visibility_hidden(&self, store: &NodeStore, id: NodeId, inherited_hidden: bool) -> bool;
    fn clips_overflow(&self, store: &NodeStore, id: NodeId) -> bool;
    fn is_scrollable(&self, store: &NodeStore, id: NodeId) -> bool;
}

/// Direct `NodeStore` + [`InteractionTracker`] `StateRules` + optional animated transform source.
pub struct SceneStackingStyleSource<'a, F> {
    pub interaction: &'a InteractionTracker,
    pub resolve_transform: F,
}

impl<F> SceneStackingStyleSource<'_, F> {
    #[inline]
    fn state_rules_if_active<'s>(
        &self,
        store: &'s NodeStore,
        id: NodeId,
    ) -> Option<(StateRulesView<'s>, nve_tables::interaction::InteractionState)> {
        let state = self.interaction.state(id);
        if state.is_empty() {
            return None;
        }
        let inter = store.try_row::<Interaction>(id)?;
        let rid = inter.state_rules();
        if rid.is_none() {
            return None;
        }
        let rules = store.resource::<StateRules>(rid)?;
        Some((rules, state))
    }

    #[inline]
    fn raw_transform(store: &NodeStore, id: NodeId) -> Option<Transform2D> {
        let t = store.try_row::<TransformTable>(id)?;
        let tf = Transform2D {
            translate_x: t.translate_x(),
            translate_y: t.translate_y(),
            scale_x: t.scale_x(),
            scale_y: t.scale_y(),
            rotate_deg: t.rotate_deg(),
            origin_x: t.origin_x(),
            origin_y: t.origin_y(),
        };
        (!tf.is_identity()).then_some(tf)
    }
}

impl<F: Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>> StackingStyleSource
    for SceneStackingStyleSource<'_, F>
{
    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        if !store.is_live(id) || is_hidden_text_input(store, id) || is_closed_overlay(store, id) {
            return true;
        }
        if let Some((rules, state)) = self.state_rules_if_active(store, id) {
            let mut patched: Option<Display> = None;
            visit_state_rules_in_cascade(rules, state, |pv| {
                if let Some(d) = pv.get_prop(NveLayout::DISPLAY) {
                    patched = Some(d);
                }
            });
            if let Some(d) = patched {
                return d == Display::None;
            }
        }
        is_node_display_none(store, id)
    }

    #[inline]
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        id != NodeId::ROOT
            && !is_hidden_text_input(store, id)
            && !is_closed_overlay(store, id)
            && self.display_of(store, id) == Display::Contents
    }

    #[inline]
    fn display_of(&self, store: &NodeStore, id: NodeId) -> Display {
        if let Some((rules, state)) = self.state_rules_if_active(store, id) {
            let mut patched: Option<Display> = None;
            visit_state_rules_in_cascade(rules, state, |pv| {
                if let Some(d) = pv.get_prop(NveLayout::DISPLAY) {
                    patched = Some(d);
                }
            });
            if let Some(d) = patched {
                return d;
            }
        }
        store
            .try_row::<NveLayout>(id)
            .map_or(Display::Flex, |l| l.display())
    }

    #[inline]
    fn position_of(&self, store: &NodeStore, id: NodeId) -> Position {
        if let Some((rules, state)) = self.state_rules_if_active(store, id) {
            let mut patched: Option<Position> = None;
            visit_state_rules_in_cascade(rules, state, |pv| {
                if let Some(p) = pv.get_prop(NveLayout::POSITION) {
                    patched = Some(p);
                }
            });
            if let Some(p) = patched {
                return p;
            }
        }
        store
            .try_row::<NveLayout>(id)
            .map_or(Position::Static, |l| l.position())
    }

    #[inline]
    fn z_index_of(&self, store: &NodeStore, id: NodeId) -> Option<i32> {
        let mut z = store.try_row::<Visual>(id).and_then(|v| v.z_index());
        if let Some((rules, state)) = self.state_rules_if_active(store, id) {
            visit_state_rules_in_cascade(rules, state, |pv| {
                if let Some(pz) = pv.get_prop(Visual::Z_INDEX) {
                    z = pz;
                }
            });
        }
        z
    }

    #[inline]
    fn opacity_of(&self, store: &NodeStore, id: NodeId) -> f32 {
        let mut op = store.try_row::<Visual>(id).map_or(1.0, |v| v.opacity());
        if let Some((rules, state)) = self.state_rules_if_active(store, id) {
            visit_state_rules_in_cascade(rules, state, |pv| {
                if let Some(p) = pv.get_prop(Visual::OPACITY) {
                    op = p;
                }
            });
        }
        op
    }

    #[inline]
    fn isolation_of(&self, store: &NodeStore, id: NodeId) -> Isolation {
        let mut iso = store
            .try_row::<Visual>(id)
            .map_or(Isolation::Auto, |v| v.isolation());
        if let Some((rules, state)) = self.state_rules_if_active(store, id) {
            visit_state_rules_in_cascade(rules, state, |pv| {
                if let Some(p) = pv.get_prop(Visual::ISOLATION) {
                    iso = p;
                }
            });
        }
        iso
    }

    #[inline]
    fn has_transform(&self, store: &NodeStore, id: NodeId) -> bool {
        let mut base = Self::raw_transform(store, id);
        if let Some((rules, state)) = self.state_rules_if_active(store, id) {
            visit_state_rules_in_cascade(rules, state, |pv| {
                if let Some(tf) = transform_from_patch_view(pv) {
                    base = (!tf.is_identity()).then_some(tf);
                }
            });
        }
        (self.resolve_transform)(id, base).is_some_and(|t| !t.is_identity())
    }

    #[inline]
    fn visibility_hidden(&self, store: &NodeStore, id: NodeId, inherited_hidden: bool) -> bool {
        let mut vis = store.try_row::<Visual>(id).map(|v| v.visibility());
        if let Some((rules, state)) = self.state_rules_if_active(store, id) {
            visit_state_rules_in_cascade(rules, state, |pv| {
                if let Some(v) = pv.get_prop(Visual::VISIBILITY) {
                    vis = Some(v);
                }
            });
        }
        vis.map_or(inherited_hidden, |v| v.resolve(inherited_hidden))
    }

    #[inline]
    fn clips_overflow(&self, store: &NodeStore, id: NodeId) -> bool {
        if store.has::<Scroll>(id) {
            return true;
        }
        let mut ox = store.try_row::<Visual>(id).map(|v| v.overflow_x());
        let mut oy = store.try_row::<Visual>(id).map(|v| v.overflow_y());
        if let Some((rules, state)) = self.state_rules_if_active(store, id) {
            visit_state_rules_in_cascade(rules, state, |pv| {
                if let Some(x) = pv.get_prop(Visual::OVERFLOW_X) {
                    ox = Some(x);
                }
                if let Some(y) = pv.get_prop(Visual::OVERFLOW_Y) {
                    oy = Some(y);
                }
            });
        }
        if ox.is_none() && oy.is_none() {
            return false;
        }
        let clips = |o: Overflow| {
            matches!(o, Overflow::Hidden | Overflow::Scroll | Overflow::Auto)
        };
        ox.is_some_and(clips) || oy.is_some_and(clips)
    }

    #[inline]
    fn is_scrollable(&self, store: &NodeStore, id: NodeId) -> bool {
        if store.has::<Scroll>(id) {
            return true;
        }
        let mut ox = store.try_row::<Visual>(id).map(|v| v.overflow_x());
        let mut oy = store.try_row::<Visual>(id).map(|v| v.overflow_y());
        if let Some((rules, state)) = self.state_rules_if_active(store, id) {
            visit_state_rules_in_cascade(rules, state, |pv| {
                if let Some(x) = pv.get_prop(Visual::OVERFLOW_X) {
                    ox = Some(x);
                }
                if let Some(y) = pv.get_prop(Visual::OVERFLOW_Y) {
                    oy = Some(y);
                }
            });
        }
        let scrollable = |o: Overflow| matches!(o, Overflow::Scroll | Overflow::Auto);
        ox.is_some_and(scrollable) || oy.is_some_and(scrollable)
    }
}

/// Maps a real stacking context's effective `z_index` to its CSS 2.1 Appendix E bucket.
#[inline]
pub const fn bucket_for_sc_z(z: i32) -> StackingBucket {
    if z < 0 {
        StackingBucket::NegSc
    } else if z == 0 {
        StackingBucket::Step8
    } else {
        StackingBucket::PosSc
    }
}

/// Classifies stacking-context creation and effective `z_index` for `id` given its nearest box
/// ancestor's `Display` mode. Single source of truth shared by `StackingPlan::build` and Skia's
/// `COMPOSITE` fast path.
#[inline]
pub fn classify_node_sc_with_parent_display<S: StackingStyleSource>(
    store: &NodeStore,
    style: &S,
    id: NodeId,
    box_parent_display: Display,
    is_top_layer_root: bool,
) -> (bool, i32, bool, Position, Display) {
    let pos = style.position_of(store, id);
    let display = style.display_of(store, id);
    let is_positioned = pos != Position::Static;
    let parent_is_flex_or_grid = matches!(
        box_parent_display,
        Display::Flex | Display::InlineFlex | Display::Grid
    );
    let z_applies = is_positioned || parent_is_flex_or_grid;
    let eff_z = if z_applies {
        style.z_index_of(store, id)
    } else {
        None
    };
    let has_transform = style.has_transform(store, id);
    let creates_sc = id == NodeId::ROOT
        || is_top_layer_root
        || eff_z.is_some()
        || matches!(pos, Position::Fixed | Position::Sticky)
        || is_translucent_opacity(style.opacity_of(store, id))
        || has_transform
        || style.isolation_of(store, id) == Isolation::Isolate
        || store
            .node_tables(id)
            .intersects(store.stacking_context_tables());
    (creates_sc, eff_z.unwrap_or(0), has_transform, pos, display)
}

/// Resolves `(creates_sc, sc_z, has_transform)` for `id` by walking past any `display: contents`
/// ancestors to obtain `box_parent_display`.
pub fn resolve_node_sc_state<S: StackingStyleSource>(
    store: &NodeStore,
    style: &S,
    id: NodeId,
    is_top_layer_root: bool,
) -> (bool, i32, bool) {
    let box_parent_display = if id == NodeId::ROOT || is_top_layer_root {
        Display::Block
    } else {
        let mut cur = store.parent(id);
        let mut parent_display = Display::Block;
        for _ in 0..MAX_TREE_DEPTH {
            let Some(p) = cur else {
                break;
            };
            if !style.is_display_contents(store, p) {
                parent_display = style.display_of(store, p);
                break;
            }
            cur = store.parent(p).filter(|&gp| gp != p);
        }
        parent_display
    };
    let (creates_sc, sc_z, has_transform, _, _) = classify_node_sc_with_parent_display(
        store,
        style,
        id,
        box_parent_display,
        is_top_layer_root,
    );
    (creates_sc, sc_z, has_transform)
}
