//! Skia viewport / subtree capture tests: exclusion masks, ancestor clips, top-layer escape, visibility and opacity suppression, and pixel budgets.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_image::{
    decode_png, encode_rgba_jpeg, encode_rgba_webp, ImageEncodeFormat, SubtreeCapture,
    ViewportSnapshot,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    Display, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, Visibility, Visual,
};

use super::*;

#[test]
fn pure_rust_jpeg_and_vp8l_webp_decode_cleanly_in_skia_codec() {
    let mut rgba = Vec::with_capacity(16 * 12 * 4);
    for y in 0..12u8 {
        for x in 0..16u8 {
            rgba.extend_from_slice(&[
                x * 15,
                y * 20,
                128,
                if (x + y) % 2 == 0 { 255 } else { 180 },
            ]);
        }
    }
    let webp = encode_rgba_webp(16, 12, &rgba).expect("vp8l webp");
    let mut codec = skia_safe::Codec::from_data(skia_safe::Data::new_copy(&webp))
        .expect("skia libwebp codec must accept pure-Rust VP8L");
    assert_eq!(codec.dimensions(), skia_safe::ISize::new(16, 12));
    let info = skia_safe::ImageInfo::new(
        (16, 12),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Unpremul,
        None,
    );
    let mut decoded = vec![0u8; 16 * 12 * 4];
    assert_eq!(
        codec.get_pixels_with_options(&info, &mut decoded, 16 * 4, None),
        skia_safe::codec::Result::Success
    );
    assert_eq!(decoded, rgba, "VP8L lossless roundtrip must be pixel-exact");

    let jpg = encode_rgba_jpeg(16, 12, &rgba, 90, [255, 255, 255]).expect("baseline jpeg");
    let jpg_codec = skia_safe::Codec::from_data(skia_safe::Data::new_copy(&jpg))
        .expect("skia libjpeg codec must accept pure-Rust JPEG");
    assert_eq!(jpg_codec.dimensions(), skia_safe::ISize::new(16, 12));
}

#[test]
fn skia_viewport_and_subtree_capture_with_exclusion_clip_and_size_bounds() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (card, secret_badge, clipped_box, detached) = {
        let mut tx = store.tx();
        let card = tx.create();
        let secret = tx.create();
        let clipped_box = tx.create();
        let tall_child = tx.create();
        let detached = tx.create();
        tx.set_children(NodeId::ROOT, &[card, clipped_box]);
        tx.set_children(card, &[secret]);
        tx.set_children(clipped_box, &[tall_child]);
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(240, 240, 240));
        tx.edit::<Layout>(card)
            .width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(card).background(Rgba::rgb(30, 120, 220));
        tx.edit::<Layout>(secret)
            .width(Length::points(30.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(secret).background(Rgba::rgb(230, 30, 30));
        tx.edit::<Layout>(clipped_box)
            .width(Length::points(40.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(clipped_box)
            .background(Rgba::rgb(40, 200, 90))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Layout>(tall_child)
            .width(Length::points(200.0))
            .height(Length::points(300.0));
        tx.edit::<Visual>(tall_child).background(Rgba::rgb(200, 180, 40));
        tx.commit_into(&mut changes);
        (card, secret, clipped_box, detached)
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 120.0, height: 80.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");
    let capture = SkiaCaptureBackend::new(&backend, &store);

    assert_eq!(
        SubtreeCapture::new(detached).capture_with(&capture).unwrap_err(),
        CaptureError::NodeNotFound(detached)
    );

    let full = ViewportSnapshot::new()
        .format(ImageEncodeFormat::Png)
        .background(ColorRgba::WHITE)
        .capture_with(&capture)
        .expect("viewport png");
    let full_img = decode_png(&full.bytes).expect("decode full");
    let off = ((10 * full_img.width() + 10) * 4) as usize;
    assert_eq!(&full_img.rgba()[off..off + 3], &[230, 30, 30]);

    let sub = SubtreeCapture::new(card)
        .format(ImageEncodeFormat::Png)
        .exclude(secret_badge)
        .background(ColorRgba::TRANSPARENT)
        .capture_with(&capture)
        .expect("subtree png");
    assert_eq!((sub.width, sub.height), (80, 40));
    assert_eq!(sub.excluded_count, 1);
    let sub_img = decode_png(&sub.bytes).expect("decode sub");
    let soff = ((10 * sub_img.width() + 10) * 4) as usize;
    assert_eq!(&sub_img.rgba()[soff..soff + 3], &[30, 120, 220]);

    // Overflowing child inside `overflow: hidden` container MUST NOT expand subtree capture!
    let clipped_cap = SubtreeCapture::new(clipped_box)
        .format(ImageEncodeFormat::Png)
        .capture_with(&capture)
        .expect("clipped subtree");
    assert_eq!((clipped_cap.width, clipped_cap.height), (40, 30));

    let webp = ViewportSnapshot::new()
        .format(ImageEncodeFormat::Webp)
        .quality(80)
        .max_bytes(4096)
        .background(ColorRgba::WHITE)
        .capture_with(&capture)
        .expect("viewport webp");
    assert_eq!(webp.mime_type, "image/webp");
    assert!(webp.bytes.len() <= 4096);
    assert_eq!(&webp.bytes[..4], b"RIFF");
}

#[test]
fn pixel_budget_scales_proportionally_within_exact_64mib_cap() {
    let (w, h, scale) = fit_capture_pixels(4000.0, 2000.0, 4.0).expect("fit budget");
    assert!(w <= MAX_CAPTURE_DIM_PX && h <= MAX_CAPTURE_DIM_PX);
    assert!((w as usize) * (h as usize) * 4 <= MAX_DECODED_IMAGE_BYTES);
    let ratio = (w as f32) / (h as f32);
    assert!((ratio - 2.0).abs() < 0.02, "aspect ratio preserved: {ratio}");
    assert!(scale > 0.0 && scale < 4.0);
}

#[test]
fn promoted_top_layer_descendant_escapes_parent_clip_and_honors_logical_exclusion() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (clipped_parent, popover) = {
        let mut tx = store.tx();
        let parent = tx.create();
        let pop = tx.create();
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.set_children(parent, &[pop]);
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Layout>(parent)
            .width(Length::points(40.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(parent)
            .background(Rgba::rgb(30, 60, 120))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Layout>(pop)
            .width(Length::points(120.0))
            .height(Length::points(90.0));
        tx.edit::<Visual>(pop).background(Rgba::rgb(220, 140, 20));
        tx.edit::<Overlay>(pop)
            .options(OverlayFlags::OPEN)
            .layer(OverlayLayer::Modal);
        tx.commit_into(&mut changes);
        (parent, pop)
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 200.0, height: 200.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");
    let capture = SkiaCaptureBackend::new(&backend, &store);

    // Capturing the clipped parent includes its promoted top-layer overlay beyond 40x30.
    let with_pop = SubtreeCapture::new(clipped_parent)
        .format(ImageEncodeFormat::Png)
        .capture_with(&capture)
        .expect("subtree with promoted overlay");
    assert!(with_pop.width >= 120 && with_pop.height >= 90);

    // Excluding the promoted overlay restores exact clipped parent bounds (40x30).
    let without_pop = SubtreeCapture::new(clipped_parent)
        .format(ImageEncodeFormat::Png)
        .exclude(popover)
        .capture_with(&capture)
        .expect("subtree excluding promoted overlay");
    assert_eq!((without_pop.width, without_pop.height), (40, 30));
}

#[test]
fn fully_clipped_target_root_still_captures_visible_promoted_child() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (clip_outer, clipped_target, promoted_child) = {
        let mut tx = store.tx();
        let clip_outer = tx.create();
        let spacer = tx.create();
        let target = tx.create();
        let pop = tx.create();
        tx.set_children(NodeId::ROOT, &[clip_outer]);
        tx.set_children(clip_outer, &[spacer, target]);
        tx.set_children(target, &[pop]);
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(240.0)).height(Length::points(240.0));
        tx.edit::<Layout>(clip_outer).width(Length::points(40.0)).height(Length::points(30.0));
        tx.edit::<Visual>(clip_outer).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
        // `flex_shrink(0.0)` ensures spacer (80px) pushes `target` cleanly outside `clip_outer` (30px).
        tx.edit::<Layout>(spacer).width(Length::points(40.0)).height(Length::points(80.0)).flex_shrink(0.0);
        tx.edit::<Layout>(target).width(Length::points(40.0)).height(Length::points(30.0)).flex_shrink(0.0);
        tx.edit::<Visual>(target).background(Rgba::rgb(60, 80, 140));
        tx.edit::<Layout>(pop).width(Length::points(110.0)).height(Length::points(70.0));
        tx.edit::<Visual>(pop).background(Rgba::rgb(230, 120, 40));
        tx.edit::<Overlay>(pop).options(OverlayFlags::OPEN).layer(OverlayLayer::Modal);
        tx.commit_into(&mut changes);
        (clip_outer, target, pop)
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 240.0, height: 240.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("commit");
    let clip_rect = backend.visual_rect_of(&store, clip_outer).expect("clip_outer rect");
    let target_rect = backend.visual_rect_of(&store, clipped_target).expect("target rect");
    assert!(intersect_layout_rects(clip_rect, target_rect).is_none(), "target must be outside clip");

    let capture = SkiaCaptureBackend::new(&backend, &store);
    let cap = SubtreeCapture::new(clipped_target)
        .format(ImageEncodeFormat::Png)
        .capture_with(&capture)
        .expect("fully clipped target must still capture promoted child");
    assert_eq!((cap.width, cap.height), (110, 70));
    let img = decode_png(&cap.bytes).expect("decode promoted child png");
    let off = ((10 * img.width() + 10) * 4) as usize;
    assert_eq!(&img.rgba()[off..off + 3], &[230, 120, 40]);

    assert_eq!(
        SubtreeCapture::new(clipped_target).exclude(promoted_child).capture_with(&capture).unwrap_err(),
        CaptureError::EmptyBounds
    );
}

#[test]
fn excluded_or_display_none_ancestor_suppresses_subtree_even_across_top_layer_root() {
    let build = |hide_container: bool| {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let ids = {
            let mut tx = store.tx();
            let container = tx.create();
            let promoted = tx.create();
            let plain = tx.create();
            tx.set_children(NodeId::ROOT, &[container]);
            tx.set_children(container, &[promoted, plain]);
            tx.edit::<Layout>(NodeId::ROOT).width(Length::points(240.0)).height(Length::points(240.0));
            tx.edit::<Layout>(container).width(Length::points(60.0)).height(Length::points(60.0));
            if hide_container {
                tx.edit::<Layout>(container).display(Display::None);
            }
            tx.edit::<Layout>(promoted).width(Length::points(120.0)).height(Length::points(90.0));
            tx.edit::<Visual>(promoted).background(Rgba::rgb(220, 140, 20));
            tx.edit::<Overlay>(promoted).options(OverlayFlags::OPEN).layer(OverlayLayer::Modal);
            tx.edit::<Layout>(plain).width(Length::points(30.0)).height(Length::points(20.0));
            tx.edit::<Visual>(plain).background(Rgba::rgb(40, 200, 90));
            tx.commit_into(&mut changes);
            (container, promoted, plain)
        };
        let mut backend = SkiaBackend::new();
        backend.set_viewport(SurfaceId::ROOT, Viewport { width: 240.0, height: 240.0, scale_factor: 1.0 });
        backend.commit(&store, &changes).expect("commit");
        (store, backend, ids)
    };

    let (store, backend, (container, promoted, plain)) = build(false);
    assert!(backend.is_node_top_layer(promoted), "fixture must promote the overlay");
    let capture = SkiaCaptureBackend::new(&backend, &store);
    let visible = SubtreeCapture::new(promoted).format(ImageEncodeFormat::Png).capture_with(&capture).expect("promoted root");
    assert_eq!((visible.width, visible.height), (120, 90));
    for root in [promoted, plain] {
        assert_eq!(
            SubtreeCapture::new(root).exclude(container).capture_with(&capture).unwrap_err(),
            CaptureError::EmptyBounds,
            "excluded ancestor must suppress {root:?}"
        );
    }

    let (store, backend, (_, promoted, plain)) = build(true);
    let capture = SkiaCaptureBackend::new(&backend, &store);
    for root in [promoted, plain] {
        assert_eq!(
            SubtreeCapture::new(root).capture_with(&capture).unwrap_err(),
            CaptureError::EmptyBounds,
            "display:none ancestor must suppress {root:?}"
        );
    }
}

#[test]
fn visibility_visible_child_inside_hidden_parent_captures_while_opacity_zero_suppresses() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (hidden_parent, zero_opacity_parent) = {
        let mut tx = store.tx();
        let hidden_parent = tx.create();
        let visible_child = tx.create();
        let zero_opacity_parent = tx.create();
        let opaque_child = tx.create();
        tx.set_children(NodeId::ROOT, &[hidden_parent, zero_opacity_parent]);
        tx.set_children(hidden_parent, &[visible_child]);
        tx.set_children(zero_opacity_parent, &[opaque_child]);
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(200.0)).height(Length::points(200.0));
        tx.edit::<Layout>(hidden_parent).width(Length::points(100.0)).height(Length::points(80.0));
        tx.edit::<Visual>(hidden_parent).background(Rgba::rgb(220, 40, 40)).visibility(Visibility::Hidden);
        tx.edit::<Layout>(visible_child).width(Length::points(50.0)).height(Length::points(40.0));
        tx.edit::<Visual>(visible_child).background(Rgba::rgb(40, 200, 90)).visibility(Visibility::Visible);
        tx.edit::<Layout>(zero_opacity_parent).width(Length::points(100.0)).height(Length::points(80.0));
        tx.edit::<Visual>(zero_opacity_parent).background(Rgba::rgb(220, 40, 40)).opacity(0.0);
        tx.edit::<Layout>(opaque_child).width(Length::points(50.0)).height(Length::points(40.0));
        tx.edit::<Visual>(opaque_child).background(Rgba::rgb(40, 200, 90)).visibility(Visibility::Visible);
        tx.commit_into(&mut changes);
        (hidden_parent, zero_opacity_parent)
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 200.0, height: 200.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("commit");
    let capture = SkiaCaptureBackend::new(&backend, &store);

    let cap = SubtreeCapture::new(hidden_parent)
        .format(ImageEncodeFormat::Png)
        .capture_with(&capture)
        .expect("Visibility::Visible child inside Visibility::Hidden parent must capture");
    assert_eq!((cap.width, cap.height), (50, 40));
    let img = decode_png(&cap.bytes).expect("decode visible child");
    let off = ((10 * img.width() + 10) * 4) as usize;
    assert_eq!(&img.rgba()[off..off + 3], &[40, 200, 90]);

    assert_eq!(
        SubtreeCapture::new(zero_opacity_parent).capture_with(&capture).unwrap_err(),
        CaptureError::EmptyBounds
    );
}

#[test]
fn jpeg_capture_translucent_background_flattens_once_onto_white() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let root = tx.create();
        tx.set_children(NodeId::ROOT, &[root]);
        tx.edit::<Layout>(root).width(Length::points(32.0)).height(Length::points(32.0));
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 32.0, height: 32.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("commit");
    let capture = SkiaCaptureBackend::new(&backend, &store);

    let cap = ViewportSnapshot::new()
        .format(ImageEncodeFormat::Jpeg)
        .quality(95)
        .background(ColorRgba::rgba(0, 0, 0, 128))
        .capture_with(&capture)
        .expect("jpeg capture");
    let mut codec = skia_safe::Codec::from_data(skia_safe::Data::new_copy(&cap.bytes))
        .expect("jpeg codec");
    let info = skia_safe::ImageInfo::new(
        (32, 32),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Unpremul,
        None,
    );
    let mut px = vec![0u8; 32 * 32 * 4];
    assert_eq!(
        codec.get_pixels_with_options(&info, &mut px, 32 * 4, None),
        skia_safe::codec::Result::Success
    );
    assert!(
        px[..3].iter().all(|&c| (118..=136).contains(&c)),
        "50% black JPEG background must flatten once to ~127 (not double-applied ~63), got {:?}",
        &px[..4]
    );
}
