//! Web DOM & SSR adapter for `nativeview-blur` (`WebTableSystem`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use core::fmt::Write as _;

use nativeview_backend_web::{WebTableCaps, WebTableSystem};
use nativeview_blur::BlurSurface;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

/// `WebTableSystem` plugin for [`BlurSurface`] (`nv.blur_surface`).
#[derive(Debug, Default, Clone, Copy)]
pub struct BlurWebSystem;

impl BlurWebSystem {
    fn format_css(store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<BlurSurface>(node) else {
            return;
        };
        let px = row.material().blur_radius_px(row.intensity());
        let _ = write!(out, "backdrop-filter:blur({px}px);-webkit-backdrop-filter:blur({px}px);");
        if let Some(t) = row.tint().filter(|c| c.a() > 0) {
            let a = f32::from(t.a()) / 255.0;
            let _ = write!(out, "background-color:rgba({},{},{},{a});", t.r(), t.g(), t.b());
        }
    }
}

impl WebTableSystem for BlurWebSystem {
    fn slot(&self) -> TableSlot {
        BlurSurface::slot()
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::INLINE_CSS
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        Self::format_css(store, node, out);
    }
}

#[cfg(test)]
mod tests {
    use nativeview_blur::BlurMaterial;
    use nativeview_store::{ChangeSet, Rgba};

    use super::*;

    #[test]
    fn zero_alpha_tint_does_not_emit_background_color_override() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        tx.edit::<BlurSurface>(node)
            .material(BlurMaterial::Regular)
            .intensity(1.0)
            .tint(Some(Rgba::new(255, 255, 255, 0)));
        tx.commit_into(&mut ChangeSet::default());

        let mut css = String::new();
        BlurWebSystem.write_inline_css(&store, node, &mut css);
        assert!(css.contains("backdrop-filter:blur(16px);"));
        assert!(
            !css.contains("background-color:"),
            "zero-alpha tint must not clobber Visual::background, got: {css}"
        );
    }

    #[test]
    fn non_zero_alpha_tint_emits_rgba_background_color() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        tx.edit::<BlurSurface>(node)
            .material(BlurMaterial::Thick)
            .intensity(0.5)
            .tint(Some(Rgba::new(20, 40, 60, 128)));
        tx.commit_into(&mut ChangeSet::default());

        let mut css = String::new();
        BlurWebSystem.write_inline_css(&store, node, &mut css);
        assert!(css.contains("backdrop-filter:blur(12px);"));
        assert!(css.contains("background-color:rgba(20,40,60,"));
    }
}
