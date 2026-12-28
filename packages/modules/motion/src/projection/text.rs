//! Automatic distortion correction for laid-out text under a bounds projection.

use super::{LayoutAnimMode, LayoutProjection, ProjectionEngine, ProjectionSource};

impl ProjectionEngine {
    pub(super) fn sync_text(&mut self, src: &impl ProjectionSource) {
        if self.tracked.is_empty() { return; }
        // Mark implicit leaves for removal first. Only the sparse text owners with a
        // scaling ancestor survive, including when a whole subtree was reparented.
        let mut any_bounds = false;
        for &slot in &self.tracked {
            let Some(n) = self.nodes.get_mut(slot as usize).and_then(Option::as_mut) else { continue };
            any_bounds |= n.spec.mode == LayoutAnimMode::Bounds;
            if n.auto_text { n.spec.mode = LayoutAnimMode::None; }
        }
        if any_bounds {
            for &id in src.text_owners() {
                if self.slot_of(id).and_then(|s| self.node(s)).is_some_and(|n| !n.auto_text) {
                    continue;
                }
                let mut ancestor = id;
                for _ in 0..super::observe::MAX_DEPTH {
                    let Some(parent) = src.box_parent(ancestor) else { break };
                    ancestor = parent;
                    let Some(n) = self.slot_of(parent).and_then(|s| self.node(s)) else { continue };
                    if n.spec.mode == LayoutAnimMode::PreserveAspect { break; }
                    if n.spec.mode != LayoutAnimMode::Bounds { continue; }
                    let spec = LayoutProjection::new(LayoutAnimMode::PreserveAspect);
                    let slot = self.track(id, spec);
                    let Some(n) = self.nodes.get_mut(slot as usize).and_then(Option::as_mut) else { break };
                    n.auto_text = true;
                    n.spec = spec;
                    n.base_tf = src.transform(id).unwrap_or(nativeview_tables::transform::Transform2D::IDENTITY);
                    n.opacity = super::resolve::opacity(src.opacity(id));
                    break;
                }
            }
        }
        for i in (0..self.tracked.len()).rev() {
            let slot = self.tracked[i];
            if self.node(slot).is_some_and(|n| n.auto_text && n.spec.mode == LayoutAnimMode::None) {
                self.untrack(slot, true);
            }
        }
    }
}
