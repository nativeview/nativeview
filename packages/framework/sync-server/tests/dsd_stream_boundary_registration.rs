//! Regression test verifying `HtmlDsdProjection::with_live_flag` auto-registration of
//! `StreamBoundaryWebSystem` is idempotent whether the caller passed a bare `WebBackend` or one
//! that already registered `nativeview-web-html-web` systems.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use nativeview_backend_web::WebBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_sync_server::{HtmlDsdConfig, HtmlDsdProjection, ProjectionOutput, UiProjection};
use nativeview_tables::tables::TextContent;
use nativeview_web_html::{StreamBoundary, StreamSlotRole};
use nativeview_web_html_web::register_web_html_systems;

fn build_slot_store() -> NodeStore {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let slot = tx.create();
    let label = tx.create();
    tx.set_children(NodeId::ROOT, &[slot]);
    tx.set_children(slot, &[label]);
    tx.edit::<StreamBoundary>(slot)
        .stream_slot("status")
        .slot_role(Some(StreamSlotRole::Output));
    tx.edit::<TextContent>(label).text("Ready");
    tx.commit_into(&mut ChangeSet::default());
    store
}

#[test]
fn html_dsd_projection_with_live_flag_auto_registration_is_idempotent() {
    let store = build_slot_store();

    // 1. Bare WebBackend: `with_live_flag` auto-registers `StreamBoundaryWebSystem`.
    let bare = WebBackend::new();
    assert!(bare.table_registry().get(StreamBoundary::slot()).is_none());
    let mut proj_bare = HtmlDsdProjection::with_live_flag(
        bare,
        HtmlDsdConfig::default(),
        Arc::new(AtomicBool::new(true)),
    );
    assert!(!proj_bare.is_live_active(), "live flag resets to false until emit_initial");

    // 2. Pre-registered WebBackend: `with_live_flag` does not panic or alter slot registration.
    let mut pre = WebBackend::new();
    register_web_html_systems(pre.table_registry_mut());
    assert!(pre.table_registry().get(StreamBoundary::slot()).is_some());
    let mut proj_pre = HtmlDsdProjection::with_live_flag(
        pre,
        HtmlDsdConfig::default(),
        Arc::new(AtomicBool::new(true)),
    );

    let bare_out = proj_bare
        .emit_initial(&store)
        .expect("bare emit_initial")
        .expect("initial HTML output");
    let pre_out = proj_pre
        .emit_initial(&store)
        .expect("pre emit_initial")
        .expect("initial HTML output");
    assert!(matches!(bare_out, ProjectionOutput::Initial(_)));
    assert!(matches!(pre_out, ProjectionOutput::Initial(_)));
    let bare_html = std::str::from_utf8(bare_out.as_bytes()).expect("UTF-8 HTML");
    let pre_html = std::str::from_utf8(pre_out.as_bytes()).expect("UTF-8 HTML");

    assert!(bare_html.contains(r#"<slot name="nv-slot-status""#), "{bare_html}");
    assert!(bare_html.contains("Ready"), "{bare_html}");
    assert_eq!(bare_html, pre_html);
}
