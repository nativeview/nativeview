//! Mount-isolated authored transform caching, matrix-order bound transform composition,
//! and dead-node / surface-reset cleanup for the `wasm32` WAAPI driver.

use std::cell::RefCell;

use nativeview_abi::hash::HashMap;
use nativeview_abi::NodeId;
use nativeview_motion::value::{MotionChannel, MotionValueArena};
use nativeview_motion::MotionValues;
use nativeview_tables::tables::Transform;
use nativeview_tables::transform::Transform2D;
use wasm_bindgen::JsValue;
use web_sys::Element;

use crate::waapi_dom::{element_hold, set};

use super::dom::{Driver, DRIVERS};
use super::{channel_css, TRANSFORM_STYLE};

thread_local! {
    /// Mount root element observed for each `MotionWebSystem` instance (`WebProjection::id`).
    static SURFACE_ROOTS: RefCell<HashMap<u64, Element>> = RefCell::default();
}

/// Drops any cached mount root element for a destroyed `WebProjection` / `MotionWebSystem`.
pub(crate) fn forget_surface(inst: u64) {
    let _ = SURFACE_ROOTS.try_with(|m| {
        if let Ok(mut map) = m.try_borrow_mut() {
            map.remove(&inst);
        }
    });
}

/// Returns `true` when any `MotionValues` driver on surface `inst` controls `MotionChannel::Opacity`
/// on `node`.
pub(crate) fn is_controlling_opacity(inst: u64, node: NodeId) -> bool {
    let surface_root = SURFACE_ROOTS.with(|m| m.borrow().get(&inst).cloned());
    DRIVERS.with(|drivers| {
        let Ok(drivers) = drivers.try_borrow() else { return false };
        drivers.iter().any(|d| {
            driver_belongs_to_surface(d.root.as_ref(), surface_root.as_ref(), None)
                && d.running.contains_key(&(node, MotionChannel::Opacity))
        })
    })
}

fn root_owns_el(driver_root: &Element, el: &Element) -> bool {
    driver_root == el || el.parent_element().as_ref() == Some(driver_root) || driver_root.contains(Some(el))
}

fn driver_belongs_to_surface(
    driver_root: Option<&Element>,
    surface_root: Option<&Element>,
    el: Option<&Element>,
) -> bool {
    let Some(dr) = driver_root else {
        return true;
    };
    if let Some(e) = el && root_owns_el(dr, e) {
        return true;
    }
    surface_root.is_some_and(|sr| root_owns_el(dr, sr))
}

fn driver_matches_commit(
    driver_root: Option<&Element>,
    surface_root: Option<&Element>,
    live: &HashMap<NodeId, Element>,
) -> bool {
    let Some(root) = driver_root else {
        return true;
    };
    if !live.is_empty() {
        match live.get(&NodeId::ROOT) {
            Some(el) => root == el || el.parent_element().as_ref() == Some(root),
            None => live.values().any(|el| root.contains(Some(el))),
        }
    } else {
        surface_root.is_some_and(|sr| root_owns_el(root, sr))
    }
}

/// Reconcile a bound transform with its authored channels after the renderer has
/// committed the style, and prune any nodes removed from `store` (including bound rows).
pub(crate) fn sync_authored(
    inst: u64,
    store: &nativeview_store::NodeStore,
    live: &HashMap<NodeId, Element>,
) {
    if let Some(root_el) = live.get(&NodeId::ROOT) {
        SURFACE_ROOTS.with(|m| {
            m.borrow_mut().insert(inst, root_el.clone());
        });
    }
    let surface_root = SURFACE_ROOTS.with(|m| m.borrow().get(&inst).cloned());
    if live.is_empty() && surface_root.is_none() {
        return;
    }

    // Pass 1: collect dead nodes while `running` still holds `prev_root` so
    // `retain_bound_nodes` -> `Driver::release` can arm fallback `UnboundTimer`s first.
    let mut dead_by_arena: Vec<(MotionValues, Vec<NodeId>)> = Vec::new();
    DRIVERS.with(|drivers| {
        let Ok(drivers) = drivers.try_borrow() else { return };
        for d in drivers.iter() {
            if !driver_matches_commit(d.root.as_ref(), surface_root.as_ref(), live) {
                continue;
            }
            let mut dead: Vec<NodeId> = Vec::new();
            let mut collect_dead = |node: NodeId| {
                if !store.is_live(node) && !dead.contains(&node) {
                    dead.push(node);
                }
            };
            for &node in d.authored.keys() { collect_dead(node); }
            for &(node, _) in d.running.keys() { collect_dead(node); }
            for &(node, _) in d.running_groups.keys() { collect_dead(node); }
            for &(node, _) in d.composers.keys() { collect_dead(node); }
            for &node in d.backdrop_routes.keys() { collect_dead(node); }
            for &(node, _) in &d.pending { collect_dead(node); }
            d.values.with_arena_ref(|arena| {
                for b in arena.bindings() { collect_dead(b.node); }
                for b in arena.param_bindings() { collect_dead(b.node); }
            });
            if !dead.is_empty() {
                dead_by_arena.push((d.values, dead));
            }
        }
    });
    for (values, dead) in &dead_by_arena {
        values.with_arena(|a| a.retain_bound_nodes(|n| !dead.contains(&n)));
    }

    // Pass 2: prune residual unbound authored/composer/pending rows and reconcile live transforms.
    DRIVERS.with(|drivers| {
        let Ok(mut drivers) = drivers.try_borrow_mut() else { return };
        for d in drivers.iter_mut() {
            if !driver_matches_commit(d.root.as_ref(), surface_root.as_ref(), live) {
                continue;
            }
            d.surface_id = inst;
            if let Some((_, dead)) = dead_by_arena.iter().find(|(v, _)| *v == d.values) {
                for &node in dead {
                    d.prune_node(node);
                }
            }
            if live.is_empty() { continue; }

            let owns = |el: &Element| d.root.as_ref().is_none_or(|root| root.contains(Some(el)));
            // Keep the authored sparse row even before an arena binds this node. A
            // late binding can then substitute its axis on the first presented frame.
            d.authored.retain(|node, (tf, mask)| {
                if *mask != 0 { return true; }
                let Some(el) = live.get(node) else { return false };
                if !owns(el) { return true; }
                let Some(next) = crate::authored_transform(store, *node).filter(|v| v.has_transform_ops()) else { return false };
                *tf = next;
                true
            });
            for &node in store.row_owners::<Transform>() {
                if live.get(&node).is_some_and(owns)
                    && let Some(tf) = crate::authored_transform(store, node)
                    && tf.has_transform_ops()
                {
                    d.authored.entry(node).or_insert((tf, 0));
                }
            }
            let values = d.values;
            values.with_arena_ref(|arena| {
                let mut seen_tf: Vec<NodeId> = Vec::new();
                for binding in arena.bindings() {
                    let node = binding.node;
                    let Some(el) = live.get(&node) else { continue };
                    if d.root.as_ref().is_some_and(|root| !root.contains(Some(el))) { continue; }
                    if binding.channel.is_transform() && !seen_tf.contains(&node) {
                        seen_tf.push(node);
                        let tf = crate::authored_transform(store, node).filter(|t| t.has_transform_ops());
                        d.refresh_node_transforms(arena, node, tf);
                    }
                    if binding.channel == MotionChannel::Opacity {
                        let next_plan = crate::backdrop::plan_backdrop_opacity_route(store, node);
                        if d.backdrop_routes.get(&node) != next_plan.as_ref() {
                            match next_plan {
                                Some(plan) => {
                                    d.backdrop_routes.insert(node, plan);
                                }
                                None => {
                                    d.backdrop_routes.remove(&node);
                                }
                            }
                            d.apply_single(arena, node, MotionChannel::Opacity);
                        }
                    }
                }
            });
        }
    });
}

/// Releases arena bindings (handing active finite values off to `UnboundTimer`) and then
/// prunes any residual driver state for a removed `node` on surface `inst`.
pub(crate) fn remove_node(inst: u64, node: NodeId, live_el: Option<&Element>) {
    let surface_root = SURFACE_ROOTS.with(|m| m.borrow().get(&inst).cloned());
    let mut touched: Vec<MotionValues> = Vec::new();
    DRIVERS.with(|drivers| {
        let Ok(drivers) = drivers.try_borrow() else { return };
        for d in drivers.iter() {
            if driver_belongs_to_surface(d.root.as_ref(), surface_root.as_ref(), live_el) {
                touched.push(d.values);
            }
        }
    });
    for &values in &touched {
        values.with_arena(|a| a.retain_bound_nodes(|n| n != node));
    }
    DRIVERS.with(|drivers| {
        let Ok(mut drivers) = drivers.try_borrow_mut() else { return };
        for d in drivers.iter_mut() {
            if touched.contains(&d.values) {
                d.prune_node(node);
            }
        }
    });
}

/// Releases arena bindings (preserving `UnboundTimer` handoff for still-animating values)
/// and clears residual DOM-bound driver state for reset surface `inst`.
pub(crate) fn reset_surface(inst: u64) {
    let surface_root = SURFACE_ROOTS.with(|m| m.borrow_mut().remove(&inst));
    let mut touched: Vec<MotionValues> = Vec::new();
    DRIVERS.with(|drivers| {
        let Ok(drivers) = drivers.try_borrow() else { return };
        for d in drivers.iter() {
            if driver_belongs_to_surface(d.root.as_ref(), surface_root.as_ref(), None) {
                touched.push(d.values);
            }
        }
    });
    for &values in &touched {
        values.with_arena(|a| a.retain_bound_nodes(|_| false));
    }
    DRIVERS.with(|drivers| {
        let Ok(mut drivers) = drivers.try_borrow_mut() else { return };
        for d in drivers.iter_mut() {
            if touched.contains(&d.values) {
                d.clear_bound_dom();
            }
        }
    });
}

impl Driver {
    pub(super) fn clear_composition(&mut self, node: NodeId) {
        self.authored.remove(&node);
        for group in 0..=TRANSFORM_STYLE.len() {
            if let Some(anim) = self.composers.remove(&(node, group)) {
                anim.cancel();
            }
        }
    }

    /// Fallback authored transform composer (`transform: translate(var(--nv-mv-tx),...)`),
    /// used only when incompatible dual-infinite loops cannot merge onto one native track.
    pub(super) fn compose_authored_fallback(
        &mut self,
        arena: &MotionValueArena,
        node: NodeId,
        el: &Element,
        tf: Transform2D,
    ) {
        let mask = arena.bindings_of(node).iter().fold(0, |m, b| m | b.channel.bit())
            & nativeview_motion::TRANSFORM_CHANNEL_BITS;
        self.clear_composition(node);
        if mask == 0 {
            self.authored.insert(node, (tf, 0));
            return;
        }
        let mut css = String::new();
        crate::transform::write_bound_transform(&mut css, tf, |ch| {
            (mask & ch.bit() != 0).then_some(channel_css(ch).property)
        });
        let frame = js_sys::Object::new();
        set(&frame, "transform", &JsValue::from_str(&css));
        if let Some(anim) = element_hold(el, &frame) {
            self.composers.insert((node, TRANSFORM_STYLE.len()), anim);
            self.authored.insert(node, (tf, mask));
        }
    }
}
