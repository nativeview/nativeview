//! Skia layout-neutral `outline` pixel, bounds/damage inflation, clip-culling, and 0-alloc
//! steady-state focus-ring tests.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{FocusModality, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::tables::{
    register_core_tables, Interaction, Layout, Overflow, StateRules, Visual,
};
use nativeview_tables::StylePatchExt;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn make_backend(vw: f32, vh: f32) -> SkiaBackend<nativeview_layout::TaffyStoreLayout> {
    let mut backend = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: vw,
            height: vh,
            scale_factor: 1.0,
        },
    );
    backend
}

#[test]
fn outline_pixels_cover_positive_rounded_and_negative_offsets_without_shifting_layout() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (vw, vh) = (120.0, 120.0);

    // 1. Square box at (20, 20) 40x40 with outline(2.0, white) + outline_offset(2.0).
    let node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vw))
            .height(Length::points(vh))
            .padding_left(Length::points(20.0))
            .padding_top(Length::points(20.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(n)
            .background(Rgba::rgb(0, 0, 255))
            .outline_width(2.0)
            .outline_color(Rgba::WHITE)
            .outline_offset(2.0);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = make_backend(vw, vh);
    backend.commit(&store, &changes).expect("commit");
    let layout_rect = backend.layout_of(node).expect("layout rect");
    assert_eq!((layout_rect.x, layout_rect.y, layout_rect.width, layout_rect.height), (20.0, 20.0, 40.0, 40.0));

    // Visual/damage bounds must inflate by `offset + width = 4px` on every side.
    let vbounds = backend.scene().chunk_visual_bounds(node).expect("visual bounds");
    assert_eq!((vbounds.x, vbounds.y, vbounds.width, vbounds.height), (16.0, 16.0, 48.0, 48.0));

    let mut buf = PixelBuffer::new(vw as u32, vh as u32);
    backend.rasterize(&mut buf, ColorRgba::BLACK);
    // Outer ring spans [16..18) and [62..64); gap [18..20) stays black; interior [20..60) is blue.
    assert_eq!(buf.get_rgb(15, 40), Some((0, 0, 0)), "outside outline");
    assert_eq!(buf.get_rgb(16, 40), Some((255, 255, 255)), "outer edge of outline");
    assert_eq!(buf.get_rgb(17, 40), Some((255, 255, 255)), "inner edge of outline");
    assert_eq!(buf.get_rgb(18, 40), Some((0, 0, 0)), "2px offset gap stays black");
    assert_eq!(buf.get_rgb(19, 40), Some((0, 0, 0)), "2px offset gap stays black");
    assert_eq!(buf.get_rgb(20, 40), Some((0, 0, 255)), "box interior starts at x=20");
    assert_eq!(buf.get_rgb(63, 40), Some((255, 255, 255)), "right outline edge");
    assert_eq!(buf.get_rgb(64, 40), Some((0, 0, 0)), "beyond right outline");

    // 2. Negative offset (`offset = -2`, `width = 2`): sits flush inside [20..22), zero bounds inflation.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(node).outline_offset(-2.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit neg");
    assert_eq!(backend.layout_of(node), Some(layout_rect), "outline offset never shifts layout");
    let vbounds_neg = backend.scene().chunk_visual_bounds(node).expect("neg visual bounds");
    assert_eq!(
        (vbounds_neg.x, vbounds_neg.y, vbounds_neg.width, vbounds_neg.height),
        (20.0, 20.0, 40.0, 40.0),
        "fully inset outline must not inflate outward bounds"
    );
    backend.rasterize(&mut buf, ColorRgba::BLACK);
    assert_eq!(buf.get_rgb(17, 40), Some((0, 0, 0)), "old outward ring cleared completely");
    assert_eq!(buf.get_rgb(20, 40), Some((255, 255, 255)), "inset ring covers outer 2px of box");
    assert_eq!(buf.get_rgb(21, 40), Some((255, 255, 255)), "inset ring covers 2nd px of box");
    assert_eq!(buf.get_rgb(22, 40), Some((0, 0, 255)), "interior remains blue");

    // 3. Rounded corners (`radius = 12`, `offset = 2`, `width = 4`): concentric outer radius 18.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(node)
            .border_radius(12.0)
            .outline_width(4.0)
            .outline_offset(2.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit rounded");
    backend.rasterize(&mut buf, ColorRgba::BLACK);
    // Outer box is (14, 14, 52, 52), outer_radius = 18 -> top-left corner (14, 14) is outside the arc!
    assert_eq!(buf.get_rgb(14, 14), Some((0, 0, 0)), "rounded outline corner stays clipped to arc");
    assert_eq!(buf.get_rgb(15, 40), Some((255, 255, 255)), "straight edge of 4px rounded outline");
}

#[test]
fn focus_visible_outline_toggle_has_zero_layout_shift_zero_dirty_trails_and_zero_allocs() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (vw, vh) = (100.0, 100.0);

    let (btn, sibling) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vw))
            .height(Length::points(vh))
            .padding_left(Length::points(12.0))
            .padding_top(Length::points(12.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);
        let a = tx.create();
        let b = tx.create();
        tx.edit::<Layout>(a)
            .width(Length::points(40.0))
            .height(Length::points(24.0));
        tx.edit::<Visual>(a)
            .background(Rgba::rgb(30, 30, 30))
            .border_width(1.0)
            .border_color(Rgba::rgb(120, 120, 120));
        let rules = StateRules(Arc::from([StateStyleRule::new(
            InteractionState::FOCUS_VISIBLE,
            RowPatch::new()
                .outline(2.0, ColorRgba::WHITE)
                .outline_offset(2.0),
        )]));
        tx.edit::<Interaction>(a)
            .focusable(true)
            .state_rules(Some(&rules));
        tx.edit::<Layout>(b)
            .width(Length::points(40.0))
            .height(Length::points(24.0));
        tx.edit::<Visual>(b).background(Rgba::rgb(0, 128, 0));
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
        (a, b)
    };

    let mut backend = make_backend(vw, vh);
    backend.commit(&store, &changes).expect("commit");
    let base_btn = backend.layout_of(btn).expect("btn rect");
    let base_sib = backend.layout_of(sibling).expect("sibling rect");

    let mut buf = PixelBuffer::new(vw as u32, vh as u32);
    backend.rasterize(&mut buf, ColorRgba::BLACK);
    assert_eq!(buf.get_rgb(8, 24), Some((0, 0, 0)), "unfocused has no outline");

    // Focus with keyboard (focus-visible active).
    backend.set_focused_node_with_modality(&store, Some(btn), FocusModality::Keyboard);
    assert_eq!(backend.layout_of(btn), Some(base_btn), "focus-visible must not shift button");
    assert_eq!(backend.layout_of(sibling), Some(base_sib), "focus-visible must not shift sibling");
    backend.rasterize(&mut buf, ColorRgba::BLACK);
    assert_eq!(buf.get_rgb(8, 24), Some((255, 255, 255)), "focus-visible outline paints at x=8");

    // Blur clears focus ring cleanly (no dirty trails).
    backend.set_focused_node_with_modality(&store, None, FocusModality::Programmatic);
    backend.rasterize(&mut buf, ColorRgba::BLACK);
    assert_eq!(buf.get_rgb(8, 24), Some((0, 0, 0)), "blur clears outline pixels with zero trail");

    // Warm one toggle so op_cap is reserved, then assert 0 heap allocations in steady state.
    backend.set_focused_node_with_modality(&store, Some(btn), FocusModality::Keyboard);
    backend.set_focused_node_with_modality(&store, None, FocusModality::Programmatic);

    let ((), allocs) = count_allocs(|| {
        for _ in 0..16 {
            backend.set_focused_node_with_modality(&store, Some(btn), FocusModality::Keyboard);
            backend.set_focused_node_with_modality(&store, None, FocusModality::Programmatic);
        }
    });
    assert_eq!(allocs, 0, "steady-state focus-visible outline toggle must allocate 0 bytes");
}

#[test]
fn outline_extending_into_clip_rect_is_not_prematurely_culled() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (vw, vh) = (80.0, 80.0);

    // Parent clip box is 40x40 at (0, 0). Child sits at x=42 (2px past the clip right edge),
    // but its outline(4.0, white) + outline_offset(2.0) extends 6px left to x=36 (inside clip!).
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vw))
            .height(Length::points(vh));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);
        let clip_box = tx.create();
        tx.edit::<Layout>(clip_box)
            .width(Length::points(40.0))
            .height(Length::points(40.0))
            .padding_left(Length::points(42.0));
        tx.edit::<Visual>(clip_box)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(20.0))
            .height(Length::points(20.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(child)
            .background(Rgba::rgb(0, 0, 255))
            .outline_width(4.0)
            .outline_color(Rgba::WHITE)
            .outline_offset(2.0);
        tx.set_children(clip_box, &[child]);
        tx.set_children(NodeId::ROOT, &[clip_box]);
        tx.commit_into(&mut changes);
    }

    let mut backend = make_backend(vw, vh);
    backend.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(vw as u32, vh as u32);
    backend.rasterize(&mut buf, ColorRgba::BLACK);
    assert_eq!(
        buf.get_rgb(38, 10),
        Some((255, 255, 255)),
        "outline protruding into clip rect must paint instead of being culled by border box"
    );
    assert_eq!(buf.get_rgb(41, 10), Some((0, 0, 0)), "pixels outside parent clip stay clipped");
}

#[test]
fn inset_outline_on_parent_row_paints_above_opaque_child_cells() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (vw, vh) = (80.0, 40.0);

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vw))
            .height(Length::points(vh));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);

        let row = tx.create();
        tx.edit::<Layout>(row)
            .width(Length::points(60.0))
            .height(Length::points(24.0));
        tx.edit::<Visual>(row)
            .outline_width(2.0)
            .outline_color(Rgba::WHITE)
            .outline_offset(-2.0);

        let cell = tx.create();
        tx.edit::<Layout>(cell)
            .width(Length::points(60.0))
            .height(Length::points(24.0));
        tx.edit::<Visual>(cell).background(Rgba::rgb(0, 0, 200));

        tx.set_children(row, &[cell]);
        tx.set_children(NodeId::ROOT, &[row]);
        tx.commit_into(&mut changes);
    }

    let mut backend = make_backend(vw, vh);
    backend.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(vw as u32, vh as u32);
    backend.rasterize(&mut buf, ColorRgba::BLACK);

    // Inset outline occupies outer 2px of `row` ([0..2) and [58..60)) ABOVE the opaque blue child cell!
    assert_eq!(
        buf.get_rgb(0, 12),
        Some((255, 255, 255)),
        "inset row outline must paint above opaque child cell at left edge"
    );
    assert_eq!(
        buf.get_rgb(1, 12),
        Some((255, 255, 255)),
        "inset row outline must paint above opaque child cell at x=1"
    );
    assert_eq!(
        buf.get_rgb(12, 12),
        Some((0, 0, 200)),
        "opaque child cell interior remains blue"
    );
    assert_eq!(
        buf.get_rgb(59, 12),
        Some((255, 255, 255)),
        "inset row outline must paint above opaque child cell at right edge"
    );
}
