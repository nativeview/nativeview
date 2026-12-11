//! Pixel-exact RGBA parity tests comparing full-viewport Skia redraw vs damage-clipped
//! incremental redraw across every compositor sync tier, visual outset, transform, overlay,
//! multi-buffer `buffer_age`, and 10k-node benchmark.

use std::time::Instant;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{
    BoxShadow, CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend, SkiaTableRegistry,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    BoxShadows, FlexDirection, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, Position,
    Scroll, ScrollAxes, Transform, Visual,
};

const CLEAR: ColorRgba = ColorRgba::rgb(12, 18, 30);

fn assert_damage_parity(
    inc_surface: &mut CpuSkiaSurface,
    backend: &SkiaBackend,
    width: u32,
    height: u32,
    scale: f32,
    expect_partial: bool,
    label: &str,
) {
    inc_surface
        .render_scene_cached_with_plugins(backend.scene(), scale, CLEAR, None)
        .expect("incremental render");
    let used_damage = inc_surface.last_render_damage();
    if expect_partial {
        assert!(
            !used_damage.is_full() && !used_damage.is_empty(),
            "[{label}] expected partial damage, got {used_damage:?}"
        );
    }

    let mut inc_px = PixelBuffer::new(width, height);
    inc_surface
        .copy_to_pixel_buffer(&mut inc_px)
        .expect("inc readback");

    let mut full_surface =
        CpuSkiaSurface::new_with_scale(width, height, scale).expect("fresh full surface");
    full_surface
        .render_scene_cached_with_plugins(backend.scene(), scale, CLEAR, None)
        .expect("full render");
    assert!(
        full_surface.last_render_damage().is_full(),
        "[{label}] fresh surface must use full damage"
    );
    let mut full_px = PixelBuffer::new(width, height);
    full_surface
        .copy_to_pixel_buffer(&mut full_px)
        .expect("full readback");

    if inc_px.pixels() != full_px.pixels() {
        for y in 0..height {
            for x in 0..width {
                let a = inc_px.get_rgb(x, y);
                let b = full_px.get_rgb(x, y);
                if a != b {
                    panic!(
                        "[{label}] pixel mismatch at ({x}, {y}): incremental={a:?} vs full={b:?} (damage={used_damage:?})"
                    );
                }
            }
        }
    }
}

fn setup_backend(w: f32, h: f32, scale: f32) -> (SkiaBackend, CpuSkiaSurface) {
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: w,
            height: h,
            scale_factor: scale,
        },
    );
    let surface = CpuSkiaSurface::new_with_scale(
        (w * scale).round() as u32,
        (h * scale).round() as u32,
        scale,
    )
    .expect("cpu surface");
    (backend, surface)
}

#[test]
fn damage_parity_cursor_move_remove_shadow_outline_opacity_transform_overlay() {
    let (w, h, scale) = (320u32, 240u32, 1.0f32);
    let (mut backend, mut surface) = setup_backend(w as f32, h as f32, scale);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (cursor, mover, rem_box, removable, shadowed, outlined, opaque, rotated) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(240.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(20, 28, 44));

        let cursor = tx.create();
        tx.edit::<Layout>(cursor)
            .position(Position::Absolute)
            .inset_left(Length::points(16.0))
            .inset_top(Length::points(16.0))
            .width(Length::points(4.0))
            .height(Length::points(22.0));
        tx.edit::<Visual>(cursor).background(Rgba::rgb(255, 255, 255));

        let mover = tx.create();
        tx.edit::<Layout>(mover)
            .position(Position::Absolute)
            .inset_left(Length::points(40.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(40.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(mover)
            .background(Rgba::rgb(56, 189, 248))
            .border_radius(6.0);

        let rem_box = tx.create();
        tx.edit::<Layout>(rem_box)
            .position(Position::Absolute)
            .inset_left(Length::points(115.0))
            .inset_top(Length::points(15.0))
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        let removable = tx.create();
        tx.edit::<Layout>(removable)
            .width(Length::points(40.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(removable).background(Rgba::rgb(244, 63, 94));
        tx.set_children(rem_box, &[removable]);

        let shadowed = tx.create();
        tx.edit::<Layout>(shadowed)
            .position(Position::Absolute)
            .inset_left(Length::points(30.0))
            .inset_top(Length::points(95.0))
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(shadowed)
            .background(Rgba::rgb(99, 102, 241))
            .border_radius(8.0)
            .box_shadows(Some(&BoxShadows::new([BoxShadow {
                offset_x: 6.0,
                offset_y: 8.0,
                blur_radius: 12.0,
                spread_radius: 3.0,
                color: Rgba::new(0, 0, 0, 180),
                inset: false,
            }])));

        let outlined = tx.create();
        tx.edit::<Layout>(outlined)
            .position(Position::Absolute)
            .inset_left(Length::points(130.0))
            .inset_top(Length::points(90.0))
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(outlined)
            .background(Rgba::rgb(16, 185, 129))
            .outline_width(4.0)
            .outline_offset(5.0)
            .outline_color(Rgba::rgb(250, 204, 21));

        let opaque = tx.create();
        tx.edit::<Layout>(opaque)
            .position(Position::Absolute)
            .inset_left(Length::points(220.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(opaque)
            .background(Rgba::rgb(234, 179, 8))
            .opacity(1.0);

        let rotated = tx.create();
        tx.edit::<Layout>(rotated)
            .position(Position::Absolute)
            .inset_left(Length::points(220.0))
            .inset_top(Length::points(110.0))
            .width(Length::points(50.0))
            .height(Length::points(36.0));
        tx.edit::<Visual>(rotated).background(Rgba::rgb(168, 85, 247));
        tx.edit::<Transform>(rotated).rotate_deg(25.0);

        tx.set_children(
            NodeId::ROOT,
            &[cursor, mover, rem_box, shadowed, outlined, opaque, rotated],
        );
        tx.commit_into(&mut changes);
        (cursor, mover, rem_box, removable, shadowed, outlined, opaque, rotated)
    };

    backend.commit(&store, &changes).expect("initial commit");
    assert_damage_parity(&mut surface, &backend, w, h, scale, false, "initial");

    // 1. Single-node color change (blinking cursor)
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(cursor).background(Rgba::rgb(20, 28, 44));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("cursor blink");
    assert_damage_parity(&mut surface, &backend, w, h, scale, true, "blinking_cursor");

    // 2. Node move (old + new bounds)
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(mover)
            .inset_left(Length::points(70.0))
            .inset_top(Length::points(45.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("node move");
    assert_damage_parity(&mut surface, &backend, w, h, scale, true, "node_move");

    // 3. Outer box-shadow change (shrink/remove shadow -> old blur tail must clear!)
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(shadowed).box_shadows(None);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("shadow clear");
    assert_damage_parity(&mut surface, &backend, w, h, scale, true, "outer_box_shadow_clear");

    // 4. Outline outset change (remove outline -> old outset ring must clear!)
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(outlined)
            .outline_width(0.0)
            .outline_color(Rgba::TRANSPARENT);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("outline clear");
    assert_damage_parity(&mut surface, &backend, w, h, scale, true, "outline_outset_clear");

    // 5. Opacity change (COMPOSITE tier)
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(opaque).opacity(0.35);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("opacity change");
    assert_damage_parity(&mut surface, &backend, w, h, scale, true, "opacity_change");

    // 6. Rotated/transformed node angle change (COMPOSITE tier)
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(rotated).rotate_deg(65.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("rotate change");
    assert_damage_parity(&mut surface, &backend, w, h, scale, true, "rotated_node");

    // 7. Node removal (from a container -> partial damage, not full viewport)
    {
        let mut tx = store.tx();
        tx.set_children(rem_box, &[]);
        tx.remove(removable);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("node removal");
    assert_damage_parity(&mut surface, &backend, w, h, scale, true, "node_removal");

    // 8. Top-layer overlay open & close (with modal scrim)
    let modal = {
        let mut tx = store.tx();
        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(modal).background(Rgba::rgb(241, 245, 249));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        tx.set_children(
            NodeId::ROOT,
            &[cursor, mover, rem_box, shadowed, outlined, opaque, rotated, modal],
        );
        tx.commit_into(&mut changes);
        modal
    };
    backend.commit(&store, &changes).expect("overlay open");
    assert_damage_parity(&mut surface, &backend, w, h, scale, false, "overlay_open");

    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal).options(OverlayFlags::empty());
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("overlay close");
    assert_damage_parity(&mut surface, &backend, w, h, scale, false, "overlay_close");
}

#[test]
fn damage_parity_scroll_inside_clipped_container() {
    let (w, h, scale) = (240u32, 200u32, 1.0f32);
    let (mut backend, mut surface) = setup_backend(w as f32, h as f32, scale);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let scroll_box = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(200.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));

        let scroll_box = tx.create();
        tx.edit::<Layout>(scroll_box)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(160.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(scroll_box)
            .overflow_y(Overflow::Scroll)
            .background(Rgba::rgb(30, 41, 59));
        tx.edit::<Scroll>(scroll_box).axes(ScrollAxes::Vertical);

        let mut items = Vec::new();
        for i in 0..10u8 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(140.0))
                .height(Length::points(36.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(item)
                .background(Rgba::rgb(40 + i * 20, 100, 220 - i * 15));
            items.push(item);
        }
        tx.set_children(scroll_box, &items);
        tx.set_children(NodeId::ROOT, &[scroll_box]);
        tx.commit_into(&mut changes);
        scroll_box
    };

    backend.commit(&store, &changes).expect("scroll initial");
    assert_damage_parity(&mut surface, &backend, w, h, scale, false, "scroll_initial");

    // Scroll inside the clipped container.
    backend.set_scroll_offset(&store, scroll_box, 0.0, 55.0);
    assert_damage_parity(&mut surface, &backend, w, h, scale, true, "scroll_clipped");
}

#[test]
fn damage_parity_multi_buffer_age_2_and_3() {
    let (w, h, scale) = (300u32, 160u32, 2.0f32);
    let phys_w = (w as f32 * scale) as u32;
    let phys_h = (h as f32 * scale) as u32;
    let (mut backend, mut surface) = setup_backend(w as f32, h as f32, scale);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (n1, n2, n3) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(160.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));

        let n1 = tx.create();
        tx.edit::<Layout>(n1)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(n1).background(Rgba::rgb(50, 50, 50));

        let n2 = tx.create();
        tx.edit::<Layout>(n2)
            .position(Position::Absolute)
            .inset_left(Length::points(110.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(n2).background(Rgba::rgb(50, 50, 50));

        let n3 = tx.create();
        tx.edit::<Layout>(n3)
            .position(Position::Absolute)
            .inset_left(Length::points(210.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(n3).background(Rgba::rgb(50, 50, 50));

        tx.set_children(NodeId::ROOT, &[n1, n2, n3]);
        tx.commit_into(&mut changes);
        (n1, n2, n3)
    };

    backend.commit(&store, &changes).expect("init");
    assert_damage_parity(&mut surface, &backend, phys_w, phys_h, scale, false, "age_init");

    // Commit 2 separate single-node edits without rendering in between -> buffer age = 2!
    for (node, col) in [(n1, Rgba::rgb(255, 0, 0)), (n2, Rgba::rgb(0, 255, 0))] {
        let mut tx = store.tx();
        tx.edit::<Visual>(node).background(col);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("age2 commit");
    }
    assert_damage_parity(&mut surface, &backend, phys_w, phys_h, scale, true, "buffer_age_2");
    assert_eq!(surface.last_render_damage().len(), 2);

    // Commit 3 separate single-node edits without rendering in between -> buffer age = 3!
    for (node, col) in [
        (n1, Rgba::rgb(0, 0, 255)),
        (n2, Rgba::rgb(255, 255, 0)),
        (n3, Rgba::rgb(0, 255, 255)),
    ] {
        let mut tx = store.tx();
        tx.edit::<Visual>(node).background(col);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("age3 commit");
    }
    assert_damage_parity(&mut surface, &backend, phys_w, phys_h, scale, true, "buffer_age_3");
    assert_eq!(surface.last_render_damage().len(), 3);
}

#[test]
fn ten_thousand_node_skia_clipped_vs_full_timing_and_parity() {
    let (w, h, scale) = (400u32, 300u32, 1.0f32);
    let (mut backend, mut inc_surface) = setup_backend(w as f32, h as f32, scale);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let target_row = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(w as f32))
            .height(Length::points(h as f32));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));

        let scroll_box = tx.create();
        tx.edit::<Layout>(scroll_box)
            .width(Length::points(w as f32))
            .height(Length::points(h as f32))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(scroll_box)
            .overflow_y(Overflow::Scroll)
            .background(Rgba::rgb(20, 30, 48));
        tx.edit::<Scroll>(scroll_box).axes(ScrollAxes::Vertical);

        let mut rows = Vec::with_capacity(10_000);
        for i in 0..10_000u32 {
            let row = tx.create();
            tx.edit::<Layout>(row)
                .width(Length::points(380.0))
                .height(Length::points(20.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(row)
                .background(Rgba::rgb((i % 200) as u8, 50, 90));
            rows.push(row);
        }
        tx.set_children(scroll_box, &rows);
        tx.set_children(NodeId::ROOT, &[scroll_box]);
        tx.commit_into(&mut changes);
        rows[3]
    };

    backend.commit(&store, &changes).expect("10k init");
    inc_surface
        .render_scene_cached_with_plugins(backend.scene(), scale, CLEAR, None)
        .expect("10k initial render");

    // Mutate a single row and verify pixel-exact parity + measure timing.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(target_row)
            .background(Rgba::rgb(250, 204, 21));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("10k single edit");

    let t_inc = Instant::now();
    inc_surface
        .render_scene_cached_with_plugins(backend.scene(), scale, CLEAR, None)
        .expect("10k inc render");
    let inc_us = t_inc.elapsed().as_micros();
    assert!(!inc_surface.last_render_damage().is_full());

    let mut full_surface = CpuSkiaSurface::new_with_scale(w, h, scale).expect("full surface");
    let t_full = Instant::now();
    full_surface
        .render_scene_cached_with_plugins(backend.scene(), scale, CLEAR, None)
        .expect("10k full render");
    let full_us = t_full.elapsed().as_micros();

    eprintln!("[10k-node Skia CPU raster] full: {full_us} us | clipped: {inc_us} us");

    let mut inc_px = PixelBuffer::new(w, h);
    let mut full_px = PixelBuffer::new(w, h);
    inc_surface.copy_to_pixel_buffer(&mut inc_px).unwrap();
    full_surface.copy_to_pixel_buffer(&mut full_px).unwrap();
    assert_eq!(inc_px.pixels(), full_px.pixels());
}

#[test]
fn damage_parity_parent_paint_and_transform_no_ghosted_child() {
    let (w, h, scale) = (260u32, 200u32, 1.0f32);
    let (mut backend, mut surface) = setup_backend(w as f32, h as f32, scale);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let parent = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(w as f32))
            .height(Length::points(h as f32));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));

        let parent = tx.create();
        tx.edit::<Layout>(parent)
            .position(Position::Absolute)
            .inset_left(Length::points(40.0))
            .inset_top(Length::points(40.0))
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(parent).background(Rgba::rgb(37, 99, 235));
        tx.edit::<Transform>(parent)
            .translate_x(10.0)
            .translate_y(5.0)
            .rotate_deg(15.0);

        let child = tx.create();
        tx.edit::<Layout>(child)
            .position(Position::Absolute)
            .inset_left(Length::points(50.0))
            .inset_top(Length::points(30.0))
            .width(Length::points(55.0))
            .height(Length::points(45.0));
        tx.edit::<Visual>(child).background(Rgba::rgb(244, 63, 94));

        tx.set_children(parent, &[child]);
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.commit_into(&mut changes);
        parent
    };

    backend.commit(&store, &changes).expect("init");
    assert_damage_parity(&mut surface, &backend, w, h, scale, false, "parent_tf_init");

    // Change BOTH paint (`background`) and `Transform` on the parent in one PaintOnly commit.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(parent).background(Rgba::rgb(16, 185, 129));
        tx.edit::<Transform>(parent)
            .translate_x(60.0)
            .translate_y(35.0)
            .rotate_deg(-25.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("parent paint+transform");
    assert_damage_parity(
        &mut surface,
        &backend,
        w,
        h,
        scale,
        true,
        "parent_paint_and_transform",
    );
}

#[test]
fn damage_parity_fractional_hidpi_modal_scrim_and_cursor_blink() {
    let (w, h, scale) = (240.0f32, 180.0f32, 1.5f32);
    let phys_w = (w * scale).round() as u32;
    let phys_h = (h * scale).round() as u32;
    let (mut backend, mut surface) = setup_backend(w, h, scale);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let cursor = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(w))
            .height(Length::points(h));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(30, 41, 59));

        let bg_box = tx.create();
        tx.edit::<Layout>(bg_box)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(220.0))
            .height(Length::points(160.0));
        tx.edit::<Visual>(bg_box).background(Rgba::rgb(51, 65, 85));

        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(modal).background(Rgba::rgb(241, 245, 249));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);

        let cursor = tx.create();
        tx.edit::<Layout>(cursor)
            .position(Position::Absolute)
            .inset_left(Length::points(17.0))
            .inset_top(Length::points(19.0))
            .width(Length::points(3.0))
            .height(Length::points(21.0));
        tx.edit::<Visual>(cursor).background(Rgba::rgb(15, 23, 42));

        tx.set_children(modal, &[cursor]);
        tx.set_children(NodeId::ROOT, &[bg_box, modal]);
        tx.commit_into(&mut changes);
        cursor
    };

    backend.commit(&store, &changes).expect("modal init");
    assert_damage_parity(&mut surface, &backend, phys_w, phys_h, scale, false, "modal_1_5x_init");

    // Blink cursor inside modal at 1.5x fractional HiDPI: backdrop scrim must not leave a seam.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(cursor).background(Rgba::rgb(241, 245, 249));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("cursor blink");
    assert_damage_parity(
        &mut surface,
        &backend,
        phys_w,
        phys_h,
        scale,
        true,
        "modal_1_5x_cursor_blink",
    );
}

#[test]
fn damage_parity_retired_parent_lower_chunk_idx_than_child() {
    let (w, h, scale) = (260u32, 200u32, 1.0f32);
    let (mut backend, mut surface) = setup_backend(w as f32, h as f32, scale);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (container, parent, child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(w as f32))
            .height(Length::points(h as f32));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));

        let container = tx.create();
        tx.edit::<Layout>(container)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(200.0))
            .height(Length::points(160.0));

        let parent = tx.create();
        tx.edit::<Layout>(parent)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(parent).background(Rgba::rgb(59, 130, 246));
        tx.edit::<Transform>(parent)
            .translate_x(70.0)
            .translate_y(50.0)
            .rotate_deg(30.0);

        let child = tx.create();
        tx.edit::<Layout>(child)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(40.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(child).background(Rgba::rgb(250, 204, 21));

        tx.set_children(parent, &[child]);
        tx.set_children(container, &[parent]);
        tx.set_children(NodeId::ROOT, &[container]);
        tx.commit_into(&mut changes);
        (container, parent, child)
    };

    backend.commit(&store, &changes).expect("init");
    assert_damage_parity(&mut surface, &backend, w, h, scale, false, "retire_init");
    let p_idx = backend.scene().live_chunk_idx(parent).expect("parent chunk").index();
    let c_idx = backend.scene().live_chunk_idx(child).expect("child chunk").index();
    assert!(p_idx < c_idx, "expected parent ChunkIdx ({p_idx}) < child ChunkIdx ({c_idx})");

    // Retire the entire transformed parent+child subtree.
    {
        let mut tx = store.tx();
        tx.set_children(container, &[]);
        tx.remove(parent);
        tx.remove(child);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("retire subtree");
    assert_damage_parity(
        &mut surface,
        &backend,
        w,
        h,
        scale,
        true,
        "retired_parent_lower_chunk_idx_than_child",
    );
}

#[test]
fn damage_parity_cpu_surface_direct_canvas_invalidates_retained_state() {
    let (w, h, scale) = (160u32, 120u32, 1.0f32);
    let (mut backend, mut surface) = setup_backend(w as f32, h as f32, scale);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(w as f32))
            .height(Length::points(h as f32));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(20, 30, 48));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("init");
    assert_damage_parity(&mut surface, &backend, w, h, scale, false, "canvas_init");

    // Direct draw onto CpuSkiaSurface::canvas() must invalidate retained_frame.
    surface.canvas().clear(skia_safe::Color::RED);

    // Re-rendering the unchanged scene (delta == 0) must perform a full redraw and match parity.
    assert_damage_parity(&mut surface, &backend, w, h, scale, false, "after_direct_canvas");
    assert!(
        surface.last_render_damage().is_full(),
        "direct canvas() access must force full damage on next scene render"
    );
}

#[test]
fn damage_parity_plugins_present_forces_full_damage_on_delta_1() {
    let (w, h, scale) = (160u32, 120u32, 1.0f32);
    let (mut backend, mut surface) = setup_backend(w as f32, h as f32, scale);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let registry = SkiaTableRegistry::new();

    let box_id = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(w as f32))
            .height(Length::points(h as f32));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));
        let b = tx.create();
        tx.edit::<Layout>(b)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(b).background(Rgba::rgb(56, 189, 248));
        tx.set_children(NodeId::ROOT, &[b]);
        tx.commit_into(&mut changes);
        b
    };

    backend.commit(&store, &changes).expect("init");
    surface
        .render_scene_cached_with_plugins(backend.scene(), scale, CLEAR, Some((&store, &registry)))
        .expect("initial render with plugins");

    // Single-node edit (delta == 1) while plugins are present must resolve to full damage.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(box_id).background(Rgba::rgb(244, 63, 94));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("delta 1");
    surface
        .render_scene_cached_with_plugins(backend.scene(), scale, CLEAR, Some((&store, &registry)))
        .expect("delta 1 render with plugins");
    assert!(
        surface.last_render_damage().is_full(),
        "has_plugins == true with delta == 1 must resolve to full damage, got {:?}",
        surface.last_render_damage()
    );
}
