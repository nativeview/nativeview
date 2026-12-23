//! Web DOM & Canvas2D [`WebTableSystem`] adapter for `nativeview-particles` (`nv.particles`).
//!
//! Attaches a non-interactive `<canvas data-nv-decoration>` overlay (`pointer-events: none;
//! position: absolute; inset: 0; width: 100%; height: 100%`) driven by `requestAnimationFrame`
//! **only** while particles are active or streaming (**0 Hz at rest**), supporting DPR scaling,
//! 3D confetti tumble, stars/sparkles/circles/rings, and `prefers-reduced-motion`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

#[cfg(target_arch = "wasm32")]
mod canvas_driver;

use core::fmt::Write as _;
#[cfg(target_arch = "wasm32")]
use core::sync::atomic::{AtomicU64, Ordering};

use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_particles::{EmissionMode, ParticleShape, Particles};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

#[cfg(target_arch = "wasm32")]
static NEXT_SYSTEM_ID: AtomicU64 = AtomicU64::new(1);

/// [`WebTableSystem`] plugin for [`Particles`] (`nv.particles`).
#[derive(Debug, Clone)]
pub struct ParticlesWebSystem {
    #[cfg(target_arch = "wasm32")]
    system_id: u64,
}

impl Default for ParticlesWebSystem {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl ParticlesWebSystem {
    /// Creates a new [`ParticlesWebSystem`].
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            #[cfg(target_arch = "wasm32")]
            system_id: NEXT_SYSTEM_ID.fetch_add(1, Ordering::Relaxed),
        }
    }
}

#[inline]
const fn shape_str(shape: ParticleShape) -> &'static str {
    match shape {
        ParticleShape::Confetti => "confetti",
        ParticleShape::Circle => "circle",
        ParticleShape::Star => "star",
        ParticleShape::Sparkle => "sparkle",
        ParticleShape::Ring => "ring",
    }
}

#[inline]
const fn mode_str(mode: EmissionMode) -> &'static str {
    match mode {
        EmissionMode::Burst => "burst",
        EmissionMode::Stream => "stream",
    }
}

impl WebTableSystem for ParticlesWebSystem {
    fn slot(&self) -> TableSlot {
        Particles::slot()
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::DECORATION
            | WebTableCaps::INLINE_CSS
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::REMOVE_NODE
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<Particles>(node) else {
            return;
        };
        if (row.particle_flags() & nativeview_particles::PARTICLE_FLAG_CLIP_TO_BOUNDS) != 0 {
            out.push_str("overflow:hidden;");
        }
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<Particles>(node) else {
            return;
        };
        let _ = write!(
            out,
            " data-nv-particles=\"{}\" data-nv-particles-shape=\"{}\"",
            mode_str(row.mode()),
            shape_str(row.shape())
        );
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Particles>(node) else {
            let _ = ctx.clear_decoration(node);
            ctx.remove_attr(node, "data-nv-particles");
            ctx.remove_attr(node, "data-nv-particles-shape");
            ctx.remove_attr(node, "data-nv-particles-active");
            #[cfg(target_arch = "wasm32")]
            canvas_driver::remove_node(self.system_id, node);
            return;
        };

        ctx.set_attr(node, "data-nv-particles", mode_str(row.mode()));
        ctx.set_attr(node, "data-nv-particles-shape", shape_str(row.shape()));

        #[cfg(target_arch = "wasm32")]
        {
            if let Some(cfg) = nativeview_particles::read_particle_config(store, node) {
                let existing = ctx.current_decoration_element(node);
                let canvas = canvas_driver::ensure_canvas(existing);
                if let Some(canvas_el) = canvas {
                    ctx.set_styled_decoration_element(
                        node,
                        "canvas",
                        canvas_el.clone().into(),
                        "position:absolute;inset:0;width:100%;height:100%;pointer-events:none;display:block;",
                    );
                    canvas_driver::sync_node(self.system_id, node, canvas_el, cfg);
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            ctx.set_decoration_mirror(node, "canvas");
        }
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {
        #[cfg(target_arch = "wasm32")]
        canvas_driver::remove_node(self.system_id, _node);
    }

    fn reset(&self) {
        #[cfg(target_arch = "wasm32")]
        canvas_driver::clear_system(self.system_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_particles::ParticleSpec;
    use nativeview_store::ChangeSet;

    #[test]
    fn ssr_emits_particle_attributes() {
        let sys = ParticlesWebSystem::new();
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        ParticleSpec::sparkles().burst_seq(1).apply_to(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let mut attrs = String::new();
        sys.write_ssr_attrs(&store, n, None, &mut attrs);
        assert!(attrs.contains("data-nv-particles=\"burst\""), "{attrs}");
        assert!(attrs.contains("data-nv-particles-shape=\"sparkle\""), "{attrs}");
    }
}
