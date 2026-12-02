//! Web DOM & SSR adapter for `nve-camera` (`WebTableSystem`).
//!
//! Lives as a thin leaf crate in `packages/modules/camera/web/` so `nve-backend-web` has
//! ZERO dependency on `nve-camera`. Full browser `MediaDevices` runtime lands in Slice 1.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use core::fmt::Write as _;

use nve_backend_web::{WebSystemCommitCtx, WebTableSystem};
use nve_camera::table::CameraPreviewTable;
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};

/// `WebTableSystem` plugin for [`CameraPreviewTable`] (`nve.camera.preview`).
#[derive(Debug, Default, Clone, Copy)]
pub struct CameraWebSystem;

impl WebTableSystem for CameraWebSystem {
    fn slot(&self) -> TableSlot {
        CameraPreviewTable::slot()
    }

    fn priority(&self) -> u8 {
        110
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("video")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<CameraPreviewTable>(node) else {
            return;
        };
        let _ = write!(
            out,
            " autoplay playsinline muted data-nve-camera=\"1\" data-nve-camera-session=\"{}\" data-nve-camera-fit=\"{}\" data-nve-camera-mirror=\"{}\" data-nve-camera-orientation=\"{}\"",
            row.session_id(),
            row.fit().as_str(),
            row.mirror().as_str(),
            row.orientation_lock().as_str(),
        );
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<CameraPreviewTable>(node) else {
            return;
        };
        let session_str = row.session_id().to_string();
        ctx.set_attr(node, "data-nve-camera", "1");
        ctx.set_attr(node, "data-nve-camera-session", &session_str);
        ctx.set_attr(node, "data-nve-camera-fit", row.fit().as_str());
        ctx.set_attr(node, "data-nve-camera-mirror", row.mirror().as_str());
        ctx.set_attr(
            node,
            "data-nve-camera-orientation",
            row.orientation_lock().as_str(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_backend_web::WebBackend;
    use nve_camera::{CameraMirrorMode, CameraOrientationLock, CameraResizeMode};
    use nve_store::ChangeSet;

    #[test]
    fn camera_web_system_renders_slim_presentation_attrs() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<CameraPreviewTable>(n)
            .session_id(7)
            .fit(CameraResizeMode::Contain)
            .mirror(CameraMirrorMode::Never)
            .orientation_lock(CameraOrientationLock::Portrait);
        tx.set_children(NodeId::ROOT, &[n]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.table_registry_mut().register(CameraWebSystem);
        let html = web.render_html(&store);
        assert!(html.contains("<video"), "expected <video> tag: {html}");
        assert!(html.contains("data-nve-camera=\"1\""), "{html}");
        assert!(html.contains("data-nve-camera-session=\"7\""), "{html}");
        assert!(html.contains("data-nve-camera-fit=\"contain\""), "{html}");
        assert!(html.contains("data-nve-camera-mirror=\"never\""), "{html}");
        assert!(
            html.contains("data-nve-camera-orientation=\"portrait\""),
            "{html}"
        );
    }
}
