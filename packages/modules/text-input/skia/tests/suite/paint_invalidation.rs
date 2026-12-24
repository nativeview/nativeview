//! Skia `TextInputSkiaSystem` inherited-typography alignment, password+multiline rules,
//! `TextInputPictureCache` invalidation/pruning, and zero-plugin `SkiaBackend` tests.

use nativeview_abi::{ColorRgba, EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_skia::{
    A11yEditOp, CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, RetainedEditHost, SkiaBackend,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, TextContent, Typography, Visual};
use nativeview_text_input::{effective_multiline, InputKind, TextInput};
use nativeview_text_input_skia::geometry::resolved_typography;
use nativeview_text_input_skia::TextInputSkiaSystem;

#[test]
fn password_with_multiline_is_single_line_for_geometry_and_a11y() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (sec_multi, kind_multi) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.edit::<TextInput>(a).secure(true).multiline(true).value("a");
        tx.edit::<TextInput>(b)
            .input_kind(InputKind::Password)
            .multiline(true)
            .value("b");
        tx.commit_into(&mut changes);
        (a, b)
    };
    let ti = TextInputSkiaSystem::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ti.clone());
    backend.commit(&store, &changes).unwrap();

    for node in [sec_multi, kind_multi] {
        assert!(!effective_multiline(store.try_row::<TextInput>(node).unwrap()));
        assert!(ti.is_secure(&store, node));
        assert!(!ti.is_multiline(&store, node));
        backend.set_focused_node(&store, Some(node));
        let mut events = EventBatchBuf::new();
        let out = backend
            .handle_a11y_edit(
                &store,
                SurfaceId::ROOT,
                TimestampUs(1),
                node,
                A11yEditOp::SetValue("p1\np2\tp3"),
                &mut events,
            )
            .unwrap();
        assert!(out.handled);
        assert_eq!(
            backend.editable_node_value(&store, node).as_deref(),
            Some("p1 p2 p3"),
            "password input must never accept newlines/tabs even when multiline=true"
        );
    }
}

#[test]
fn inherited_ancestor_typography_aligns_hit_test_ime_and_paint() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (_parent, input) = {
        let mut tx = store.tx();
        let p = tx.create();
        let i = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[i]);
        tx.edit::<Layout>(p)
            .width(Length::points(320.0))
            .height(Length::points(60.0));
        tx.edit::<Typography>(p)
            .font_size(24.0)
            .font_weight(700)
            .color(Rgba::WHITE);
        tx.edit::<Layout>(i)
            .width(Length::points(300.0))
            .height(Length::points(48.0));
        tx.edit::<TextInput>(i).value("WWWWWW");
        tx.commit_into(&mut changes);
        (p, i)
    };

    let ti = TextInputSkiaSystem::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ti.clone());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 60.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).unwrap();
    backend.set_focused_node(&store, Some(input));

    assert_eq!(resolved_typography(&store, input), (24.0, 700));
    let vrect = backend.visual_rect_of(&store, input).unwrap();
    let shaped = backend.text_engine().shape_single_line("WWWWWW", 24.0, 700);
    let expected_end_x = shaped.caret_x_at("WWWWWW", 6);
    let ime_rect = backend.ime_cursor_rect(&store).unwrap();
    assert!(
        (ime_rect.x - (vrect.x + expected_end_x)).abs() <= 1.5,
        "IME caret x {} must match inherited 24px/700 glyph advance {}",
        ime_rect.x,
        vrect.x + expected_end_x
    );
    let hit_mid = ti
        .controller()
        .with_field_text(&store, backend.text_engine(), input, vrect, |field| {
            field.hit(vrect.x + expected_end_x * 0.5, vrect.y)
        })
        .unwrap();
    assert_eq!(hit_mid, 3);

    // DisplayList and retained CompositorScene paint must match pixel-for-pixel with inherited Typography.
    let mut cpu_scene = CpuSkiaSurface::new_with_scale(320, 60, 1.0).unwrap();
    let (scene, registry) = backend.scene_paint_parts();
    cpu_scene
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
        .unwrap();
    let mut px_scene = PixelBuffer::new(320, 60);
    cpu_scene.copy_to_pixel_buffer(&mut px_scene).unwrap();

    let dl = backend.materialize_display_list().clone();
    let mut cpu_dl = CpuSkiaSurface::new_with_scale(320, 60, 1.0).unwrap();
    cpu_dl
        .render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, Some((&store, backend.table_registry())))
        .unwrap();
    let mut px_dl = PixelBuffer::new(320, 60);
    cpu_dl.copy_to_pixel_buffer(&mut px_dl).unwrap();
    assert_eq!(px_scene.pixels(), px_dl.pixels());
}

#[test]
fn text_input_picture_cache_invalidates_pixels_on_every_visual_input() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (parent, input) = {
        let mut tx = store.tx();
        let p = tx.create();
        let i = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[i]);
        tx.edit::<Layout>(p)
            .width(Length::points(260.0))
            .height(Length::points(64.0));
        tx.edit::<Typography>(p).font_size(14.0).color(Rgba::WHITE);
        tx.edit::<Layout>(i)
            .width(Length::points(240.0))
            .height(Length::points(44.0))
            .padding_left(Length::points(4.0));
        tx.edit::<TextInput>(i).value("Alpha");
        tx.commit_into(&mut changes);
        (p, i)
    };

    let ti = TextInputSkiaSystem::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ti.clone());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 260.0, height: 64.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).unwrap();

    // Persistent CpuSkiaSurface keeps the same TextInputPictureCache across every mutation!
    let mut cpu = CpuSkiaSurface::new_with_scale(520, 128, 1.0).unwrap();
    let mut snapshot = |backend: &SkiaBackend, store: &NodeStore, scale: f32| -> Vec<u32> {
        let (scene, registry) = backend.scene_paint_parts();
        cpu.render_scene_cached_with_plugins(scene, scale, ColorRgba::BLACK, Some((store, registry)))
            .unwrap();
        let mut pb = PixelBuffer::new(520, 128);
        cpu.copy_to_pixel_buffer(&mut pb).unwrap();
        pb.pixels().to_vec()
    };

    let p0 = snapshot(&backend, &store, 1.0);
    // 1. value mutation
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(input).value("OmegaText");
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).unwrap();
    let p1 = snapshot(&backend, &store, 1.0);
    assert_ne!(p0, p1, "value mutation must invalidate TextInputPictureCache");

    // 2. inherited Typography mutation
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(parent).font_size(20.0).color(Rgba::rgb(250, 204, 21));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).unwrap();
    let p2 = snapshot(&backend, &store, 1.0);
    assert_ne!(p1, p2, "inherited Typography mutation must invalidate TextInputPictureCache");

    // 3. focus mutation
    backend.set_focused_node(&store, Some(input));
    let p3 = snapshot(&backend, &store, 1.0);
    assert_ne!(p2, p3, "focus mutation must invalidate TextInputPictureCache");

    // 4. caret mutation
    ti.set_caret_and_selection(&store, 2, 2);
    backend.invalidate_node_paint(&store, input);
    let p4 = snapshot(&backend, &store, 1.0);
    assert_ne!(p3, p4, "caret mutation must invalidate TextInputPictureCache");

    // 5. selection mutation
    ti.set_caret_and_selection(&store, 7, 1);
    backend.invalidate_node_paint(&store, input);
    let p5 = snapshot(&backend, &store, 1.0);
    assert_ne!(p4, p5, "selection mutation must invalidate TextInputPictureCache");

    // 6. IME preedit mutation
    ti.set_ime_preedit(Some("かな".into()), Some((0, 6)));
    backend.invalidate_node_paint(&store, input);
    let p6 = snapshot(&backend, &store, 1.0);
    assert_ne!(p5, p6, "IME preedit mutation must invalidate TextInputPictureCache");
    ti.set_ime_preedit(None, None);
    backend.invalidate_node_paint(&store, input);

    // 7. Layout padding mutation
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(input).padding_left(Length::points(36.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).unwrap();
    let p7 = snapshot(&backend, &store, 1.0);
    assert_ne!(p6, p7, "Layout padding mutation must invalidate TextInputPictureCache");

    // 8. DPR mutation on the same persistent cache
    let p8 = snapshot(&backend, &store, 2.0);
    assert_ne!(p7, p8, "DPR mutation must invalidate TextInputPictureCache");

    // 9. Removing the node prunes its cache entry cleanly on next frame.
    {
        let mut tx = store.tx();
        tx.set_children(parent, &[]);
        tx.remove(input);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).unwrap();
    let p9 = snapshot(&backend, &store, 1.0);
    assert_ne!(p7, p9);
}

#[test]
fn zero_plugin_skia_backend_renders_plain_scene_without_text_input_system() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (inp, lbl) = {
        let mut tx = store.tx();
        let i = tx.create();
        let l = tx.create();
        tx.set_children(NodeId::ROOT, &[i, l]);
        tx.edit::<Layout>(i)
            .width(Length::points(160.0))
            .height(Length::points(32.0));
        tx.edit::<Visual>(i).background(Rgba::rgb(30, 41, 59));
        tx.edit::<TextInput>(i).value("unplugged");
        tx.edit::<Layout>(l)
            .width(Length::points(160.0))
            .height(Length::points(32.0));
        tx.edit::<Typography>(l).font_size(14.0).color(Rgba::WHITE);
        tx.edit::<TextContent>(l).text("Visible label");
        tx.commit_into(&mut changes);
        (i, l)
    };
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 200.0, height: 100.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).unwrap();
    assert!(!backend.is_editable_node(&store, inp));
    assert_eq!(backend.editable_node_value(&store, inp), None);
    backend.set_focused_node(&store, Some(inp));
    assert_eq!(backend.ime_cursor_rect(&store), None);

    let mut pb = PixelBuffer::new(200, 100);
    backend.rasterize_with_store(&store, &mut pb, ColorRgba::BLACK);
    let r = backend.layout_of(lbl).unwrap();
    let mut lit = 0usize;
    for y in (r.y as u32)..((r.y + r.height) as u32).min(100) {
        for x in (r.x as u32)..((r.x + r.width) as u32).min(200) {
            let (cr, cg, cb) = pb.get_rgb(x, y).unwrap_or((0, 0, 0));
            if cr > 40 || cg > 40 || cb > 40 {
                lit += 1;
            }
        }
    }
    assert!(lit > 10, "plain TextContent sibling must render with zero plugins registered");
}
