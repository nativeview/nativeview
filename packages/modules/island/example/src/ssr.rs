//! Server-side rendering helpers and native unit tests for `nativeview-island` +
//! `nativeview-island-web`.

use std::sync::Arc;

use nativeview_backend_web::WebBackend;
use nativeview_backend_web::html::push_text_escaped;
use nativeview_island::{IslandRegionValue, IslandValue};
use nativeview_island_web::{IslandWebSystem, register_island_systems};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_view::ReactiveSurface;

use crate::app::IslandShowcaseApp;

/// Renders an explicit `Island` + `IslandRegion` tree with a server-side Frame-0 callback.
pub fn render_island_ssr(
    island: &IslandValue,
    region: &IslandRegionValue,
    frame0_html: &str,
) -> String {
    let mut store = NodeStore::new();
    let mut tx = store.tx();

    let island_node = tx.create();
    tx.append_child(NodeId::ROOT, island_node);
    island.write(&mut tx, island_node);

    let region_node = tx.create();
    tx.append_child(NodeId::ROOT, region_node);
    region.write(&mut tx, region_node);

    let region_child = tx.create();
    tx.append_child(region_node, region_child);

    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    let frame0 = frame0_html.to_owned();
    let system = IslandWebSystem::new()
        .with_frame0(Arc::new(move |_app, _instance| Some(frame0.clone())));
    register_island_systems(web.renderer_mut().registry_mut(), system);
    web.render_ssr(&store).html
}

/// Mounts [`IslandShowcaseApp`] into a fresh `NodeStore` and renders its SSR HTML through
/// `WebBackend` with `IslandWebSystem` + `IslandRegionWebSystem` registered.
pub fn render_showcase_ssr() -> String {
    let store = ReactiveSurface::render_to_store(|| IslandShowcaseApp::builder().build());
    let mut web = WebBackend::new();
    let system = IslandWebSystem::new().with_frame0(Arc::new(|app, instance| {
        let mut out = String::from("<p class=\"frame0\">SSR Frame-0 for ");
        push_text_escaped(app, &mut out);
        out.push('@');
        push_text_escaped(instance, &mut out);
        out.push_str("</p>");
        Some(out)
    }));
    register_island_systems(web.renderer_mut().registry_mut(), system);
    web.render_ssr(&store).html
}

#[cfg(test)]
mod tests {
    use nativeview_island::{
        IslandAction, IslandCommand, IslandConfig, IslandState, IslandTrigger, attr,
        island_storage_key,
    };

    use super::*;
    use crate::app::{
        EXTERNAL_ISLAND_APP, EXTERNAL_ISLAND_INSTANCE, INTERACTION_REGION_ID, LOAD_REGION_ID,
        RoomPreset,
    };

    #[test]
    fn showcase_ssr_emits_frame0_mount_root_and_both_regions() {
        let html = render_showcase_ssr();
        assert!(
            html.contains(&format!(
                "{}=\"{EXTERNAL_ISLAND_INSTANCE}\" {}=\"load\"",
                attr::ISLAND,
                attr::HYDRATE
            )),
            "external island attrs missing: {html}"
        );
        assert!(
            html.contains(&format!(
                "<div data-nv-root id=\"{EXTERNAL_ISLAND_INSTANCE}\" data-nv-scope=\"{EXTERNAL_ISLAND_INSTANCE}\" data-nv-app=\"{EXTERNAL_ISLAND_APP}\"><p class=\"frame0\">SSR Frame-0 for {EXTERNAL_ISLAND_APP}@{EXTERNAL_ISLAND_INSTANCE}</p></div>"
            )),
            "unadopted mount root + Frame-0 missing: {html}"
        );
        assert!(
            html.contains(&format!(
                "{}=\"{LOAD_REGION_ID}\" {}=\"load\"",
                attr::ISLAND,
                attr::HYDRATE
            )),
            "load region missing: {html}"
        );
        assert!(
            html.contains(&format!(
                "{}=\"{INTERACTION_REGION_ID}\" {}=\"interaction\"",
                attr::ISLAND,
                attr::HYDRATE
            )),
            "interaction region missing: {html}"
        );
        assert!(
            !html.contains(attr::HYDRATED),
            "SSR must not pre-stamp data-nv-hydrated: {html}"
        );
    }

    #[test]
    fn ssr_escapes_island_attributes_and_preserves_region_children() {
        let html = render_island_ssr(
            &IslandValue {
                app: "studio".into(),
                src: "/island.js".into(),
                instance: "inst-\"quoted\"".into(),
                config: "room=demo".into(),
                trigger: IslandTrigger::Visible,
                generation: 0,
                suspended: false,
            },
            &IslandRegionValue {
                id: "reg-1".into(),
                trigger: IslandTrigger::Idle,
            },
            "<span>frame0</span>",
        );
        assert!(
            html.contains("data-nv-island=\"inst-&quot;quoted&quot;\" data-nv-hydrate=\"visible\""),
            "escaped island attrs missing: {html}"
        );
        let mount_root_tag = "<div data-nv-root id=\"inst-&quot;quoted&quot;\" data-nv-scope=\"inst-&quot;quoted&quot;\" data-nv-app=\"studio\">";
        assert!(
            html.contains(mount_root_tag),
            "escaped unadopted mount root missing: {html}"
        );
        assert!(
            !mount_root_tag.contains("data-nv-id"),
            "mount root must omit data-nv-id"
        );
        let region_marker = "data-nv-island=\"reg-1\" data-nv-hydrate=\"idle\"";
        let region_pos = html
            .find(region_marker)
            .expect("region attrs present in SSR HTML");
        let after_region = &html[region_pos..];
        let region_end = after_region
            .find("</div></div>")
            .expect("region closing tag plus child closing tag present");
        let region_slice = &after_region[..region_end];
        assert!(
            region_slice.contains("<div data-nv-id=\""),
            "host-owned region child must remain inside IslandRegion with data-nv-id: {region_slice}"
        );
        assert!(html.contains("<span>frame0</span>"), "frame0 missing: {html}");
    }

    #[test]
    fn config_storage_key_and_state_machine_contracts_hold() {
        let cfg = IslandConfig::parse(RoomPreset::Design.config_str());
        assert_eq!(cfg.room.as_deref(), Some("design"));
        assert_eq!(
            cfg.effective_ws_url().as_deref(),
            Some("wss://sync.example.test/ws?room=design")
        );
        assert!(!cfg.reset);

        let inj = IslandConfig::parse("sync=wss%3A%2F%2Fsync.example.test%2Fws&room=a%26admin%3D1&reset=1");
        assert_eq!(
            inj.effective_ws_url().as_deref(),
            Some("wss://sync.example.test/ws?room=a%26admin%3D1")
        );
        assert!(inj.reset);

        assert_eq!(
            island_storage_key("counter", Some("showcase-counter")),
            "counter:showcase-counter"
        );
        assert_ne!(
            island_storage_key("a:b", Some("c")),
            island_storage_key("a", Some("b:c"))
        );

        let mut state = IslandState::Active;
        assert_eq!(state.transition(IslandCommand::Suspend), IslandAction::SuspendLive);
        assert_eq!(state.transition(IslandCommand::Reset), IslandAction::ClearAndUnmount);
        assert_eq!(state.transition(IslandCommand::Resume), IslandAction::RemountFresh);
        assert_eq!(state.transition(IslandCommand::Unmount), IslandAction::Unmount);
        assert_eq!(state.transition(IslandCommand::Resume), IslandAction::Noop);
        assert_eq!(state.transition(IslandCommand::Reset), IslandAction::Noop);
    }
}
