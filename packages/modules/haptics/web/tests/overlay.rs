//! Comprehensive tests for `HapticWebSystem` (iOS Safari `<input type="checkbox" switch>`
//! overlay eligibility, excluded tags, interactive descendants, static-only `.nv-haptic-host`,
//! disabled mirroring, SSR omission / clean hydration, non-iOS zero overhead, and 10k-node scale).

use nativeview_abi::InteractionEvent;
use nativeview_backend_web::{
    WebBackend, WebStoreRenderer, WebTableSystem, DECORATION_ATTR,
};
use nativeview_engine::StoreBackend;
use nativeview_haptics::{
    pack_haptic_trigger, Haptic, HapticTrigger, ImpactStyle, PressHaptic,
};
use nativeview_haptics_web::{
    is_node_layout_static, HapticWebSystem, HAPTIC_DECORATION_TAG,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{
    Accessibility, AriaRole, DragDrop, Interaction, Layout, Position, TextContent,
};

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "haptics.test.link_tag", storage = "sparse")]
struct TestAnchor {
    #[effect(realize)]
    active: bool,
}

struct TestAnchorSys;
impl WebTableSystem for TestAnchorSys {
    fn slot(&self) -> TableSlot {
        TestAnchor::slot()
    }
    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        store.try_row::<TestAnchor>(node).filter(|r| r.active()).map(|_| "a")
    }
}

#[test]
fn non_ios_engine_attaches_zero_overlays_and_emits_zero_haptic_host_css() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let btn = {
        let mut tx = store.tx();
        let btn = tx.create();
        tx.edit::<Interaction>(btn).listeners(InteractionEvent::Press.into());
        tx.edit::<Haptic>(btn).packed(pack_haptic_trigger(
            0,
            HapticTrigger::PressActivate,
            Some(PressHaptic::Selection),
        ));
        tx.set_children(NodeId::ROOT, &[btn]);
        tx.commit_into(&mut changes);
        btn
    };

    let mut backend = WebBackend::new();
    backend.register_table_system(HapticWebSystem::with_ios_overlay_forced(false));
    backend.commit(&store, &changes).unwrap();
    assert!(!backend.renderer().has_plugin_decorations(btn));
    let html = backend.render_ssr_document(&store, &Default::default());
    assert!(!html.contains("nv-haptic-host"), "non-iOS must not emit .nv-haptic-host: {html}");
    assert!(!html.contains(DECORATION_ATTR));
}

#[test]
fn ios_overlay_eligibility_exclusions_descendants_disabled_and_static_position() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (
        eligible_btn,
        down_only,
        long_only,
        snap_only,
        anchor_node,
        draggable_node,
        card_with_child_btn,
        positioned_btn,
    ) = {
        let mut tx = store.tx();
        let eligible_btn = tx.create();
        let label = tx.create();
        tx.edit::<TextContent>(label).text("Save");
        tx.edit::<Accessibility>(eligible_btn).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(eligible_btn).listeners(InteractionEvent::Press.into());
        tx.edit::<Haptic>(eligible_btn).packed(pack_haptic_trigger(
            0,
            HapticTrigger::PressActivate,
            Some(PressHaptic::Impact(ImpactStyle::Medium)),
        ));
        tx.set_children(eligible_btn, &[label]);

        let down_only = tx.create();
        tx.edit::<Haptic>(down_only).packed(pack_haptic_trigger(
            0,
            HapticTrigger::PressDown,
            Some(PressHaptic::Impact(ImpactStyle::Light)),
        ));

        let long_only = tx.create();
        tx.edit::<Haptic>(long_only).packed(pack_haptic_trigger(
            0,
            HapticTrigger::LongPress,
            Some(PressHaptic::LongPress),
        ));

        let snap_only = tx.create();
        tx.edit::<Haptic>(snap_only).packed(pack_haptic_trigger(
            0,
            HapticTrigger::Snap,
            Some(PressHaptic::Selection),
        ));

        let anchor_node = tx.create();
        tx.edit::<TestAnchor>(anchor_node).active(true);
        tx.edit::<Haptic>(anchor_node).packed(pack_haptic_trigger(
            0,
            HapticTrigger::PressActivate,
            Some(PressHaptic::Selection),
        ));

        let draggable_node = tx.create();
        tx.edit::<DragDrop>(draggable_node).draggable(true);
        tx.edit::<Haptic>(draggable_node).packed(pack_haptic_trigger(
            0,
            HapticTrigger::PressActivate,
            Some(PressHaptic::Selection),
        ));

        let card_with_child_btn = tx.create();
        let inner_btn = tx.create();
        tx.edit::<Interaction>(inner_btn).listeners(InteractionEvent::Press.into());
        tx.edit::<Haptic>(card_with_child_btn).packed(pack_haptic_trigger(
            0,
            HapticTrigger::PressActivate,
            Some(PressHaptic::Selection),
        ));
        tx.set_children(card_with_child_btn, &[inner_btn]);

        let positioned_btn = tx.create();
        tx.edit::<Layout>(positioned_btn).position(Position::Absolute);
        tx.edit::<Haptic>(positioned_btn).packed(pack_haptic_trigger(
            0,
            HapticTrigger::PressActivate,
            Some(PressHaptic::ToggleOn),
        ));

        tx.set_children(
            NodeId::ROOT,
            &[
                eligible_btn,
                down_only,
                long_only,
                snap_only,
                anchor_node,
                draggable_node,
                card_with_child_btn,
                positioned_btn,
            ],
        );
        tx.commit_into(&mut changes);
        (
            eligible_btn,
            down_only,
            long_only,
            snap_only,
            anchor_node,
            draggable_node,
            card_with_child_btn,
            positioned_btn,
        )
    };

    let mut renderer = WebStoreRenderer::new()
        .with_table_system(TestAnchorSys)
        .with_table_system(HapticWebSystem::with_ios_overlay_forced(true));
    renderer.commit(&store, &changes).unwrap();

    // Eligible button (with non-interactive TextContent child) gets the overlay.
    assert_eq!(renderer.plugin_decoration_tags(eligible_btn), vec![HAPTIC_DECORATION_TAG]);
    assert!(is_node_layout_static(&store, eligible_btn));

    // Positioned button also gets overlay, but does NOT need `.nv-haptic-host` (already non-static).
    assert_eq!(renderer.plugin_decoration_tags(positioned_btn), vec![HAPTIC_DECORATION_TAG]);
    assert!(!is_node_layout_static(&store, positioned_btn));

    // Down-only, LongPress-only, Snap-only degrade cleanly to silent (0 overlays).
    assert!(!renderer.has_plugin_decorations(down_only));
    assert!(!renderer.has_plugin_decorations(long_only));
    assert!(!renderer.has_plugin_decorations(snap_only));

    // Excluded native tag (`<a>`), draggable, and node with interactive descendant stay overlay-free.
    assert!(!renderer.has_plugin_decorations(anchor_node));
    assert!(!renderer.has_plugin_decorations(draggable_node));
    assert!(!renderer.has_plugin_decorations(card_with_child_btn));

    // Mirroring `disabled` via watched `Interaction` table updates the overlay immediately.
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(eligible_btn).disabled(true);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    assert_eq!(
        renderer.plugin_decoration_tags(eligible_btn),
        vec!["label[data-nv-haptic][disabled]"]
    );

    // Re-enabling clears disabled state; detaching `Haptic` removes the overlay completely.
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(eligible_btn).disabled(false);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    assert_eq!(renderer.plugin_decoration_tags(eligible_btn), vec![HAPTIC_DECORATION_TAG]);

    {
        let mut tx = store.tx();
        tx.detach::<Haptic>(eligible_btn);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    assert!(!renderer.has_plugin_decorations(eligible_btn));
}

#[test]
fn ssr_omits_overlay_and_post_hydration_attaches_cleanly_with_static_only_css() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (static_btn, abs_btn) = {
        let mut tx = store.tx();
        let static_btn = tx.create();
        tx.edit::<Haptic>(static_btn).packed(pack_haptic_trigger(
            0,
            HapticTrigger::PressActivate,
            Some(PressHaptic::Selection),
        ));
        let abs_btn = tx.create();
        tx.edit::<Layout>(abs_btn).position(Position::Absolute);
        tx.edit::<Haptic>(abs_btn).packed(pack_haptic_trigger(
            0,
            HapticTrigger::PressActivate,
            Some(PressHaptic::Selection),
        ));
        tx.set_children(NodeId::ROOT, &[static_btn, abs_btn]);
        tx.commit_into(&mut changes);
        (static_btn, abs_btn)
    };

    let mut ssr = WebBackend::new();
    ssr.register_table_system(HapticWebSystem::with_ios_overlay_forced(true));
    ssr.commit(&store, &changes).unwrap();
    let html = ssr.render_ssr_document(&store, &Default::default());
    assert!(!html.contains(DECORATION_ATTR), "SSR must never emit haptic overlay DOM");
    assert!(html.contains("nv-haptic-host"), "static haptic host must receive .nv-haptic-host");
    // Only static_btn gets `nv-haptic-host`, not abs_btn.
    let abs_tag = format!(r#"data-nv-id="{}" class=""#, abs_btn.raw());
    let abs_start = html.find(&abs_tag).expect("abs_btn in SSR");
    let abs_end = html[abs_start..].find('>').expect("close tag") + abs_start;
    assert!(
        !html[abs_start..abs_end].contains("nv-haptic-host"),
        "non-static node must not receive .nv-haptic-host: {}",
        &html[abs_start..abs_end]
    );

    let mut hydrated = WebBackend::hydrate_from_streaming_html(&html);
    hydrated.register_table_system(HapticWebSystem::with_ios_overlay_forced(true));
    hydrated.commit(&store, &changes).unwrap();
    assert!(
        hydrated.hydration_report().is_clean(),
        "post-hydration overlay attach must produce 0 mismatches: {:?}",
        hydrated.hydration_report().mismatches
    );
    assert!(hydrated.renderer().has_plugin_decorations(static_btn));
    assert!(hydrated.renderer().has_plugin_decorations(abs_btn));
}

#[test]
fn ten_thousand_haptic_nodes_commit_and_teardown_cleanly() {
    const N: usize = 10_000;
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let ids = {
        let mut tx = store.tx();
        let mut ids = Vec::with_capacity(N);
        for _ in 0..N {
            let n = tx.create();
            tx.edit::<Haptic>(n).packed(pack_haptic_trigger(
                0,
                HapticTrigger::PressActivate,
                Some(PressHaptic::Selection),
            ));
            ids.push(n);
        }
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
        ids
    };

    let mut renderer = WebStoreRenderer::new()
        .with_table_system(HapticWebSystem::with_ios_overlay_forced(true));
    renderer.commit(&store, &changes).unwrap();
    assert!(renderer.has_plugin_decorations(ids[0]));
    assert!(renderer.has_plugin_decorations(ids[N - 1]));

    // Remove all 10k nodes cleanly.
    {
        let mut tx = store.tx();
        for &id in &ids {
            tx.remove(id);
        }
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    assert!(!renderer.has_plugin_decorations(ids[0]));
    assert!(!renderer.has_plugin_decorations(ids[N - 1]));
}
