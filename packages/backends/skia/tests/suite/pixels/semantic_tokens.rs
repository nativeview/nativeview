//! Live CPU Skia pixel-buffer verification for Slice S7 store-native semantic token palettes
//! (`TokenTable`): verifies O(1) root palette flip (Light -> Dark) and nested `ScopedTheme`
//! palette updates repaint exact RGB pixels with zero per-node `Visual` writes and zero relayout.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{
    ChangeSet, Length, NodeId, NodeStore, Rgba, SemanticColorBindings, SemanticColorSlot,
    TokenPaletteId, SEMANTIC_COLOR_COUNT,
};
use nativeview_tables::style::semantic::SemanticColor;
use nativeview_tables::tables::{FlexDirection, Layout, Visual};

fn make_palette(bg: ColorRgba, primary: ColorRgba) -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    let mut colors = [ColorRgba::BLACK; SEMANTIC_COLOR_COUNT];
    colors[SemanticColor::Background.index()] = bg;
    colors[SemanticColor::Primary.index()] = primary;
    colors
}

#[test]
fn skia_o1_token_palette_flip_updates_light_dark_and_nested_scoped_pixels() {
    let light_bg = ColorRgba::rgb(240, 244, 248);
    let dark_bg = ColorRgba::rgb(24, 28, 36);
    let light_primary = ColorRgba::rgb(37, 99, 235);
    let scoped_primary = ColorRgba::rgb(220, 38, 38);
    let updated_scoped_primary = ColorRgba::rgb(16, 185, 129);

    let light = make_palette(light_bg, light_primary);
    let dark = make_palette(dark_bg, light_primary);
    let scoped_v1 = make_palette(light_bg, scoped_primary);
    let scoped_v2 = make_palette(light_bg, updated_scoped_primary);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scoped_pid = {
        let mut tx = store.tx();
        let root_pid = tx.set_root_token_palette(light);
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row);

        // Left half (0..100, 0..100): bound to root `Background`.
        let left = tx.create();
        tx.edit::<Layout>(left)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(left).background(Rgba::WHITE);
        tx.set_semantic_colors(
            left,
            SemanticColorBindings {
                background: SemanticColorSlot::role(SemanticColor::Background.index() as u8),
                ..SemanticColorBindings::EMPTY
            },
        );

        // Right half (100..200, 0..100): nested scoped theme bound to `Primary`.
        let right = tx.create();
        tx.edit::<Layout>(right)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(right).background(Rgba::WHITE);
        let spid = tx.alloc_scoped_token_palette(Some(root_pid), Some("card-red"), scoped_v1);
        tx.bind_node_token_palette(right, spid);
        tx.set_semantic_colors(
            right,
            SemanticColorBindings {
                background: SemanticColorSlot::role(SemanticColor::Primary.index() as u8),
                ..SemanticColorBindings::EMPTY
            },
        );

        tx.set_children(NodeId::ROOT, &[left, right]);
        tx.commit_into(&mut changes);
        spid
    };

    let mut backend = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("initial commit");

    let mut buf = PixelBuffer::new(200, 100);
    backend.rasterize(&mut buf, ColorRgba::BLACK);
    assert_eq!(buf.get_rgb(50, 50), Some((light_bg.r, light_bg.g, light_bg.b)));
    assert_eq!(
        buf.get_rgb(150, 50),
        Some((scoped_primary.r, scoped_primary.g, scoped_primary.b))
    );

    // O(1) root palette flip (Light -> Dark): 0 per-node writes, 0 relayout!
    {
        let mut tx = store.tx();
        assert!(tx.update_token_palette(TokenPaletteId::ROOT, dark));
        tx.commit_into(&mut changes);
    }
    assert!(changes.tokens_changed);
    assert!(changes.touched.is_empty());
    assert!(!changes.needs_layout());
    backend.commit(&store, &changes).expect("dark flip commit");
    backend.rasterize(&mut buf, ColorRgba::BLACK);
    assert_eq!(buf.get_rgb(50, 50), Some((dark_bg.r, dark_bg.g, dark_bg.b)));
    assert_eq!(
        buf.get_rgb(150, 50),
        Some((scoped_primary.r, scoped_primary.g, scoped_primary.b))
    );

    // O(1) nested scoped palette update: right half flips to emerald while left stays dark!
    {
        let mut tx = store.tx();
        assert!(tx.update_token_palette(scoped_pid, scoped_v2));
        tx.commit_into(&mut changes);
    }
    assert!(changes.tokens_changed);
    assert!(changes.touched.is_empty());
    backend.commit(&store, &changes).expect("scoped update commit");
    backend.rasterize(&mut buf, ColorRgba::BLACK);
    assert_eq!(buf.get_rgb(50, 50), Some((dark_bg.r, dark_bg.g, dark_bg.b)));
    assert_eq!(
        buf.get_rgb(150, 50),
        Some((
            updated_scoped_primary.r,
            updated_scoped_primary.g,
            updated_scoped_primary.b
        ))
    );
}
