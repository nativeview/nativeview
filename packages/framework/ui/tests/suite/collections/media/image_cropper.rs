use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_image::ImageSrc;
use nativeview_tables::TestIdExt;
use nativeview_ui::{
    apply_crop_key, clamp_crop_region, default_crop_for_aspect, format_crop_valuetext,
    move_crop_region, resize_crop_region, zoom_crop_region, CropAspect, CropConstraints,
    CropHandle, CropRegion, ImageCropper, Theme, ThemeProvider,
};
use nativeview_view::{view, ReactiveSurface};

#[test]
fn crop_geometry_clamping_degenerate_aspects_and_zero_pixel_bounds() {
    assert_eq!(CropRegion::default().to_pixel_rect(0, 100), None);
    assert_eq!(CropRegion::default().to_pixel_rect(100, 0), None);
    assert_eq!(CropRegion { x: 0.0, y: 0.0, width: 0.0, height: 0.5 }.to_pixel_rect(100, 100), None);
    assert_eq!(CropRegion { x: f32::NAN, y: 0.0, width: 0.5, height: 0.5 }.to_pixel_rect(100, 100), None);
    assert_eq!(CropRegion::FULL.to_pixel_rect(400, 200), Some((0, 0, 400, 200)));
    // Disjoint regions are rejected instead of clamping to a phantom 1px edge crop.
    assert_eq!(CropRegion { x: 1.0, y: 0.0, width: 0.2, height: 0.2 }.to_pixel_rect(100, 100), None);
    assert_eq!(CropRegion { x: -0.4, y: 0.0, width: 0.4, height: 0.2 }.to_pixel_rect(100, 100), None);
    assert_eq!(CropRegion { x: 0.0, y: 1.5, width: 0.2, height: 0.2 }.to_pixel_rect(100, 100), None);
    assert_eq!(CropRegion { x: -0.1, y: 0.9, width: 0.3, height: 0.3 }.to_pixel_rect(100, 100), Some((0, 90, 20, 10)));

    for bad in [
        CropAspect::Locked(0.0),
        CropAspect::Locked(-2.0),
        CropAspect::Locked(f32::NAN),
        CropAspect::Locked(f32::INFINITY),
    ] {
        assert_eq!(bad.ratio(), None);
        let c = CropConstraints {
            aspect: bad,
            ..CropConstraints::default()
        };
        let r = clamp_crop_region(
            CropRegion {
                x: f32::NAN,
                y: -5.0,
                width: 9.0,
                height: -1.0,
            },
            f32::NAN,
            c,
        );
        assert!(r.x >= 0.0 && r.y >= 0.0 && r.right() <= 1.0001 && r.bottom() <= 1.0001);
    }
}

#[test]
fn crop_aspect_locked_shrink_zoom_bounds_and_circular_resize() {
    let image_aspect = 16.0 / 9.0;
    let c = CropConstraints {
        aspect: CropAspect::Circle,
        min_size: 0.1,
        min_zoom: 1.25,
        max_zoom: 4.0,
    };
    let start = default_crop_for_aspect(image_aspect, c);
    let px_ratio = (start.width * image_aspect) / start.height;
    assert!((px_ratio - 1.0).abs() < 1e-3, "circle ratio {px_ratio}");
    // min_zoom = 1.25 => max normalized height <= 0.8.
    assert!(start.height <= 0.801);

    // Resizing from SouthEast pins NorthWest corner (x, y) and preserves 1:1 pixel ratio.
    let resized = resize_crop_region(start, CropHandle::SouthEast, 0.25, 0.25, image_aspect, c);
    assert!((resized.x - start.x).abs() < 1e-4);
    assert!((resized.y - start.y).abs() < 1e-4);
    assert!(resized.right() <= 1.0001 && resized.bottom() <= 1.0001);
    assert!(resized.height <= 0.801, "resize must enforce min_zoom");
    let r2 = (resized.width * image_aspect) / resized.height;
    assert!((r2 - 1.0).abs() < 1e-3, "resized circle ratio {r2}");

    // Single-axis shrink via Alt+ArrowLeft / Alt+ArrowUp MUST shrink a locked/square crop!
    let sq_c = CropConstraints {
        aspect: CropAspect::Locked(1.0),
        min_size: 0.1,
        min_zoom: 1.0,
        max_zoom: 4.0,
    };
    let sq = CropRegion { x: 0.1, y: 0.1, width: 0.6, height: 0.6 };
    let shrunk_left = apply_crop_key(sq, "ArrowLeft", false, true, 1.0, sq_c);
    assert!(shrunk_left.changed && shrunk_left.region.width < sq.width);
    let shrunk_up = apply_crop_key(sq, "ArrowUp", false, true, 1.0, sq_c);
    assert!(shrunk_up.changed && shrunk_up.region.height < sq.height);

    // max_zoom = 4.0 => min normalized width >= 0.25 during both zoom and resize.
    let min_resized = resize_crop_region(sq, CropHandle::SouthEast, -0.9, -0.9, 1.0, sq_c);
    assert!(min_resized.width >= 0.249 && min_resized.height >= 0.249);

    let moved = move_crop_region(start, 5.0, -5.0, image_aspect, c);
    assert!((moved.right() - 1.0).abs() < 1e-4);
    assert_eq!(moved.y, 0.0);
    assert!((moved.width - start.width).abs() < 1e-4);
}

#[test]
fn crop_zoom_keyboard_physical_nudge_and_valuetext() {
    let c = CropConstraints::default();
    let start = CropRegion { x: 0.2, y: 0.2, width: 0.5, height: 0.5 };

    let zoomed_in = zoom_crop_region(start, 2.0, 0.5, 0.5, 1.0, c);
    assert!(zoomed_in.width < start.width && zoomed_in.height < start.height);
    assert!((zoomed_in.center().0 - start.center().0).abs() < 1e-3);

    // Horizontal nudges are physical: the photographic stage never mirrors in RTL.
    let right = apply_crop_key(start, "ArrowRight", false, false, 1.0, c);
    assert!(right.handled && right.changed && right.region.x > start.x);
    let left = apply_crop_key(start, "ArrowLeft", false, false, 1.0, c);
    assert!(left.handled && left.changed && left.region.x < start.x);
    let alt_resize = apply_crop_key(start, "ArrowRight", false, true, 1.0, c);
    assert!(alt_resize.handled && alt_resize.region.width > start.width);
    let alt_shrink = apply_crop_key(start, "ArrowLeft", false, true, 1.0, c);
    assert!(alt_shrink.handled && alt_shrink.region.width < start.width && (alt_shrink.region.x - start.x).abs() < 1e-5);
    let reset = apply_crop_key(zoomed_in, "0", false, false, 1.0, c);
    assert!(reset.handled && reset.region.width > zoomed_in.width);

    assert!(format_crop_valuetext(start, CropAspect::Circle).contains("Circular crop"));
    assert!(format_crop_valuetext(start, CropAspect::Locked(1.5)).contains("1.50"));
}

#[test]
fn zoom_uses_one_uniform_scale_preserving_aspect_and_focal_point_when_an_axis_saturates() {
    let c = CropConstraints::default(); // min_dim = 1 / max_zoom = 0.125, max_dim = 1.0
    let wide = CropRegion { x: 0.05, y: 0.35, width: 0.9, height: 0.3 };

    // Zoom out: width saturates at 1.0 first, so height must stop at 1/3 (aspect 3:1 kept).
    let out = zoom_crop_region(wide, 0.5, 0.5, 0.5, 1.0, c);
    assert!((out.width - 1.0).abs() < 1e-4, "width {}", out.width);
    assert!((out.width / out.height - 3.0).abs() < 1e-3, "aspect {} must stay 3:1", out.width / out.height);

    // Zoom in: height saturates at min 0.125 first, so width stops at 0.375 and the focal point
    // under the cursor (25%, 50%) stays fixed in image space.
    let (fx, fy) = (0.25, 0.5);
    let anchor = (wide.x + wide.width * fx, wide.y + wide.height * fy);
    let zin = zoom_crop_region(wide, 4.0, fx, fy, 1.0, c);
    assert!((zin.height - 0.125).abs() < 1e-4 && (zin.width - 0.375).abs() < 1e-4, "{zin:?}");
    assert!((zin.x + zin.width * fx - anchor.0).abs() < 1e-4 && (zin.y + zin.height * fy - anchor.1).abs() < 1e-4);

    // Locked aspect respects its own per-axis bounds with the same uniform factor.
    let lc = CropConstraints { aspect: CropAspect::Locked(2.0), ..CropConstraints::default() };
    let locked = clamp_crop_region(CropRegion { x: 0.1, y: 0.3, width: 0.6, height: 0.3 }, 1.0, lc);
    for delta in [0.1f32, 0.5, 2.0, 50.0] {
        let z = zoom_crop_region(locked, delta, 0.3, 0.7, 1.0, lc);
        assert!((z.width / z.height - 2.0).abs() < 1e-3, "delta {delta}: {z:?}");
        assert!(z.width <= 1.0001 && z.height >= 0.0624 && z.right() <= 1.0001 && z.bottom() <= 1.0001);
    }
}

#[test]
fn rtl_cropper_keyboard_moves_physically_and_ignores_modifier_chords() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::EventFlags;
    use nativeview_tables::LayoutDirection;

    use crate::common::UiHarness;

    let last = Rc::new(Cell::new(None::<CropRegion>));
    let sink = Rc::clone(&last);
    let mut h = UiHarness::new(move || {
        let sink = Rc::clone(&sink);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                ImageCropper(
                    src: ImageSrc::from("asset://photos/avatar.png"),
                    direction: LayoutDirection::Rtl,
                    on_change: move |r| sink.set(Some(r)),
                    test_id: "rtl-cropper",
                )
            }
        }
    });

    h.keydown("image-cropper-stage", "ArrowRight", false);
    let moved = last.take().expect("ArrowRight must nudge the crop");
    assert!(moved.x > CropRegion::default().x, "RTL ArrowRight must move right on screen: {moved:?}");
    h.keydown("image-cropper-handle-e", "ArrowLeft", false);
    let shrunk = last.take().expect("east handle ArrowLeft must resize");
    assert!(shrunk.width < moved.width && (shrunk.x - moved.x).abs() < 1e-5, "east edge moves left: {shrunk:?}");

    let meta = EventFlags::from_modifiers(true, false, false, false, false);
    let ctrl = EventFlags::from_modifiers(false, true, false, false, false);
    for flags in [meta, ctrl, EventFlags::COMPOSING] {
        for tid in ["image-cropper-stage", "image-cropper-handle-e"] {
            h.keydown_with(tid, "ArrowRight", flags);
            assert_eq!(last.take(), None, "{tid} must ignore {flags:?} chords");
        }
    }
}

#[test]
fn image_cropper_mounts_with_circle_and_live_preview_in_light_and_dark() {
    for theme in [Theme::LIGHT, Theme::DARK] {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            view! {
                ThemeProvider(theme: theme) {
                    ImageCropper(
                        src: ImageSrc::from("asset://photos/avatar.png"),
                        aspect: CropAspect::Circle,
                        image_aspect: 4.0 / 3.0,
                        show_preview: true,
                        test_id: "avatar-cropper",
                    )
                }
            }
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).expect("mount image cropper");
        assert!(surface.store().live_nodes().count() > 12);
    }
}

#[test]
fn image_cropper_mounted_drag_reconciliation_allocates_nothing() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{EventBatchBuf, InteractionEvent, PointerEventInput, TimestampUs};
    use nativeview_test_support::count_allocs;

    let (_, probe) = count_allocs(|| {
        let v = std::hint::black_box(vec![1u8; 64]);
        std::hint::black_box(v.len())
    });
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    for (aspect, target_tid) in [
        (CropAspect::Locked(1.0), "image-cropper-selection"),
        (CropAspect::Freeform, "image-cropper-handle-se"),
        (CropAspect::Circle, "image-cropper-selection"),
    ] {
        let last_reg = Rc::new(Cell::new(CropRegion::default()));
        let reg_cb = Rc::clone(&last_reg);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let cb_cell = Rc::clone(&reg_cb);
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    ImageCropper(
                        src: ImageSrc::from("asset://photos/avatar.png"),
                        aspect: aspect,
                        image_aspect: 4.0 / 3.0,
                        on_change: move |r| cb_cell.set(r),
                        test_id: "alloc-cropper",
                    )
                }
            }
        });
        let mut headless = HeadlessBackend::new();
        let mut fid = FrameId(1);
        surface.commit_to(fid, &mut headless).expect("initial mount");

        let target = surface.store().find_by_test_id(target_tid).expect("mounted crop target");

        let mut down = EventBatchBuf::new();
        down.push_pointer(PointerEventInput {
            pointer_id: 1,
            buttons: 1,
            ..PointerEventInput::at(SurfaceId::ROOT, target, TimestampUs(10_000), InteractionEvent::PointerDown, 120.0, 120.0)
        });
        assert!(surface.dispatch_events(down.as_validated()));
        fid = fid.next();
        surface.commit_to(fid, &mut headless).expect("down commit");

        let mut warm = EventBatchBuf::new();
        warm.push_pointer(PointerEventInput {
            pointer_id: 1,
            buttons: 1,
            ..PointerEventInput::at(SurfaceId::ROOT, target, TimestampUs(20_000), InteractionEvent::PointerMove, 130.0, 125.0)
        });
        assert!(surface.dispatch_events(warm.as_validated()));
        fid = fid.next();
        surface.commit_to(fid, &mut headless).expect("warm move commit");
        let reg_after_warm = last_reg.get();

        let batches: Vec<EventBatchBuf> = (0..8u64)
            .map(|i| {
                let offset = if i % 2 == 0 { 16.0 } else { -8.0 };
                let mut b = EventBatchBuf::new();
                b.push_pointer(PointerEventInput {
                    pointer_id: 1,
                    buttons: 1,
                    ..PointerEventInput::at(
                        SurfaceId::ROOT,
                        target,
                        TimestampUs(30_000 + i * 16_000),
                        InteractionEvent::PointerMove,
                        130.0 + offset,
                        125.0 + offset * 0.5,
                    )
                });
                b
            })
            .collect();

        // Measure mounted pointer event dispatch + reactive surface reconciliation (same scope as
        // `packages/core/view/tests/suite/zero_alloc.rs`, excluding Taffy's layout scratch).
        let ((ok, distinct_changes), allocs) = count_allocs(|| {
            let mut handled = true;
            let mut changes = 0u32;
            let mut prev = reg_after_warm;
            for batch in &batches {
                handled &= surface.dispatch_events(batch.as_validated());
                fid = fid.next();
                let _ = surface.reconcile(fid);
                let cur = last_reg.get();
                if cur != prev {
                    changes += 1;
                    prev = cur;
                }
            }
            (handled, changes)
        });
        assert!(ok, "mounted {target_tid} ({aspect:?}) moves must succeed");
        assert!(distinct_changes >= 4, "drag on {target_tid} ({aspect:?}) must genuinely mutate region (got {distinct_changes})");
        assert_eq!(allocs, 0, "mounted ImageCropper {target_tid} ({aspect:?}) drag allocated {allocs} times");
        fid = fid.next();
        surface.commit_to(fid, &mut headless).expect("post-drag backend commit");
    }
}
