use nativeview_abi::ColorRgba;

use crate::{
    sanitize_theme_attr_id, ChangeSet, NodeId, NodeStore, SemanticColorBindings, SemanticColorSlot,
    TokenPaletteId, MAX_THEME_ATTR_ID_LEN, SEMANTIC_COLOR_COUNT,
};

fn solid_palette(base: ColorRgba) -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    let mut out = [base; SEMANTIC_COLOR_COUNT];
    for (i, slot) in out.iter_mut().enumerate() {
        slot.g = (i as u8).saturating_mul(5);
    }
    out
}

#[test]
fn root_and_nested_palette_resolution_update_and_node_cleanup() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let light = solid_palette(ColorRgba::rgb(0xFA, 0x00, 0x10));
    let dark = solid_palette(ColorRgba::rgb(0x12, 0x00, 0x20));
    let custom = solid_palette(ColorRgba::rgb(0xEE, 0x00, 0x88));

    let (outer, inner_scope, inner_child, scoped_pid) = {
        let mut tx = store.tx();
        let root_pid = tx.set_root_token_palette(light);
        let outer = tx.create();
        let inner_scope = tx.create();
        let inner_child = tx.create();
        tx.set_children(NodeId::ROOT, &[outer, inner_scope]);
        tx.set_children(inner_scope, &[inner_child]);

        let scoped_pid = tx.alloc_scoped_token_palette(
            Some(root_pid),
            Some("card-dark!\"<script>}"),
            custom,
        );
        tx.bind_node_token_palette(inner_scope, scoped_pid);
        tx.set_semantic_colors(
            outer,
            SemanticColorBindings {
                background: SemanticColorSlot::role(0),
                text_color: SemanticColorSlot::role_alpha(1, 0.5),
                ..SemanticColorBindings::EMPTY
            },
        );
        tx.set_semantic_colors(
            inner_child,
            SemanticColorBindings {
                background: SemanticColorSlot::role(13),
                ..SemanticColorBindings::EMPTY
            },
        );
        tx.commit_into(&mut changes);
        (outer, inner_scope, inner_child, scoped_pid)
    };

    assert!(changes.tokens_changed);
    assert_eq!(store.tokens().node_theme_attr(inner_scope), Some("card-darkscript"));
    assert_eq!(
        store.resolve_semantic_color(outer, SemanticColorSlot::role(0)),
        Some(light[0])
    );
    let half = store
        .resolve_semantic_color(outer, SemanticColorSlot::role_alpha(1, 0.5))
        .expect("resolved alpha");
    assert_eq!((half.r, half.g, half.b), (light[1].r, light[1].g, light[1].b));
    assert!((i16::from(half.a) - 128).abs() <= 1);
    assert_eq!(
        store.resolve_semantic_color(inner_child, SemanticColorSlot::role(13)),
        Some(custom[13])
    );

    // O(1) root palette update: flips `outer` without touching `inner_child`.
    {
        let mut tx = store.tx();
        assert!(tx.update_token_palette(TokenPaletteId::ROOT, dark));
        assert!(!tx.update_token_palette(TokenPaletteId::ROOT, dark));
        tx.commit_into(&mut changes);
    }
    assert!(changes.tokens_changed);
    assert!(changes.touched.is_empty());
    assert!(!changes.needs_layout());
    assert_eq!(
        store.resolve_semantic_color(outer, SemanticColorSlot::role(0)),
        Some(dark[0])
    );
    assert_eq!(
        store.resolve_semantic_color(inner_child, SemanticColorSlot::role(13)),
        Some(custom[13])
    );

    // Removing the scoped anchor cleans up `node_scopes` and `bindings`.
    {
        let mut tx = store.tx();
        tx.remove(inner_scope);
        tx.remove_token_palette(scoped_pid);
        tx.commit_into(&mut changes);
    }
    assert!(!store.tokens().has_scoped_nodes());
    assert!(store.semantic_color_bindings(inner_child).is_none());
    assert!(store.tokens().palette(scoped_pid).is_none());
}

#[test]
fn sanitize_theme_attr_id_blocks_injection_and_clamps_length() {
    assert_eq!(
        sanitize_theme_attr_id("dark\"];}body{display:none}<script>"),
        Some("darkbodydisplaynonescript".to_string())
    );
    assert_eq!(sanitize_theme_attr_id("!!!\"\"<>"), None);
    let long = "a".repeat(120);
    assert_eq!(
        sanitize_theme_attr_id(&long).map(|s| s.len()),
        Some(MAX_THEME_ATTR_ID_LEN)
    );
}
