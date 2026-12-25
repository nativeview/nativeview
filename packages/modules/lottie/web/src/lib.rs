//! Web DOM & Canvas2D [`WebTableSystem`] adapter for `nativeview-lottie` (`nv.lottie`).
//!
//! Attaches a DPR-scaled `<canvas data-nv-decoration>` driven by `requestAnimationFrame` **only**
//! while at least one Lottie node is actively playing (**0 Hz at rest** when paused, scrubbed,
//! completed, or under `prefers-reduced-motion`), supports Lottie 2.0 property slots, inherited
//! text color, RTL mirroring, gradients, dashed strokes, and track mattes, and dispatches
//! [`LottieEvent::Complete`] back into the Web runtime's event queue.

#![warn(missing_docs)]

#[cfg(target_arch = "wasm32")]
mod canvas_driver;
#[cfg(target_arch = "wasm32")]
mod canvas_paint;

use core::fmt::Write as _;
#[cfg(target_arch = "wasm32")]
use core::sync::atomic::{AtomicU64, Ordering};

use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_lottie::{Lottie, LottieFit, LottieLoopMode};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{Layout, Position};

#[cfg(target_arch = "wasm32")]
static NEXT_SYSTEM_ID: AtomicU64 = AtomicU64::new(1);

#[cfg(target_arch = "wasm32")]
#[inline]
fn resolve_inherited_text_color(store: &NodeStore, node: NodeId) -> nativeview_abi::ColorRgba {
    let mut cur = Some(node);
    for _ in 0..nativeview_store::MAX_TREE_DEPTH {
        let Some(n) = cur else {
            break;
        };
        if let Some(row) = store.try_row::<nativeview_tables::tables::Typography>(n)
            && row.is_color_explicit()
        {
            return nativeview_abi::ColorRgba::from(row.color());
        }
        cur = store.parent(n).filter(|&p| p != n);
    }
    nativeview_abi::ColorRgba::from(nativeview_store::Rgba::BLACK)
}

/// [`WebTableSystem`] plugin for [`Lottie`] (`nv.lottie`).
#[derive(Debug, Clone)]
pub struct LottieWebSystem {
    #[cfg(target_arch = "wasm32")]
    system_id: u64,
}

impl Default for LottieWebSystem {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl LottieWebSystem {
    /// Creates a new [`LottieWebSystem`].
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
const fn loop_str(mode: LottieLoopMode) -> &'static str {
    match mode {
        LottieLoopMode::Once => "once",
        LottieLoopMode::Loop => "loop",
        LottieLoopMode::PingPong => "pingpong",
    }
}

#[inline]
const fn fit_str(fit: LottieFit) -> &'static str {
    match fit {
        LottieFit::Contain => "contain",
        LottieFit::Cover => "cover",
        LottieFit::Fill => "fill",
    }
}

impl WebTableSystem for LottieWebSystem {
    fn slot(&self) -> TableSlot {
        Lottie::slot()
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::DECORATION
            | WebTableCaps::INLINE_CSS
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::REMOVE_NODE
            | WebTableCaps::ROOT_LISTENERS
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        if store.try_row::<Lottie>(node).is_none() {
            return;
        }
        let has_positioned_layout = store.try_row::<Layout>(node).is_some_and(|l| {
            matches!(
                l.position(),
                Position::Absolute | Position::Fixed | Position::Sticky
            )
        });
        if !has_positioned_layout {
            out.push_str("position:relative;");
        }
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<Lottie>(node) else {
            return;
        };
        let _ = write!(
            out,
            " data-nv-lottie=\"{}\" data-nv-lottie-fit=\"{}\"",
            loop_str(row.loop_mode()),
            fit_str(row.fit())
        );
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Lottie>(node) else {
            let _ = ctx.clear_decoration(node);
            ctx.remove_attr(node, "data-nv-lottie");
            ctx.remove_attr(node, "data-nv-lottie-fit");
            ctx.remove_attr(node, "data-nv-lottie-active");
            ctx.remove_attr(node, "data-nv-lottie-frame");
            #[cfg(target_arch = "wasm32")]
            canvas_driver::remove_node(self.system_id, node);
            return;
        };

        ctx.set_attr(node, "data-nv-lottie", loop_str(row.loop_mode()));
        ctx.set_attr(node, "data-nv-lottie-fit", fit_str(row.fit()));

        #[cfg(target_arch = "wasm32")]
        {
            if let Some((cfg, asset_view, slots_view)) =
                nativeview_lottie::read_lottie_node_with_slots(store, node)
            {
                let existing = ctx.current_decoration_element(node);
                if let Some(canvas_el) = canvas_driver::ensure_canvas(existing) {
                    ctx.set_styled_decoration_element(
                        node,
                        "canvas",
                        canvas_el.clone().into(),
                        "position:absolute;inset:0;width:100%;height:100%;pointer-events:none;display:block;",
                    );
                    if let Some(asset) =
                        nativeview_lottie::LottieAsset::from_words(asset_view.words())
                    {
                        let slots = slots_view.and_then(|v| {
                            nativeview_lottie::LottieSlotOverrides::from_words(v.words())
                        });
                        let primary_color = cfg.tint_color().or_else(|| {
                            if cfg.inherit_text_color() {
                                Some(resolve_inherited_text_color(store, node))
                            } else {
                                None
                            }
                        });
                        let mirror_x = cfg.mirror_directional()
                            && nativeview_tables::tables::is_node_rtl(store, node);
                        canvas_driver::sync_node(
                            self.system_id,
                            node,
                            canvas_el,
                            cfg,
                            asset,
                            slots,
                            primary_color,
                            mirror_x,
                        );
                    }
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

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        canvas_driver::set_event_sinks(self.system_id, Some(ctx.sinks.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_lottie::{LottieAsset, LottieSpec};
    use nativeview_store::ChangeSet;

    #[test]
    fn ssr_emits_lottie_attributes() {
        let json = r#"{"v":"5.9","fr":60,"ip":0,"op":30,"w":80,"h":80,"layers":[]}"#;
        let asset = LottieAsset::from_json(json).expect("parse");
        let sys = LottieWebSystem::new();
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        LottieSpec::new(asset)
            .loop_mode(LottieLoopMode::PingPong)
            .fit(LottieFit::Cover)
            .apply_to(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let mut attrs = String::new();
        sys.write_ssr_attrs(&store, n, None, &mut attrs);
        assert!(attrs.contains("data-nv-lottie=\"pingpong\""), "{attrs}");
        assert!(attrs.contains("data-nv-lottie-fit=\"cover\""), "{attrs}");
    }
}
