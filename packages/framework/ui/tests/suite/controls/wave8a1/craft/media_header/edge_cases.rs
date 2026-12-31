//! Edge-case regressions for `MediaHeader`: corrupt `EncodedBytes` rejection, `artwork_failed`
//! recovery & shared-signal stability, `Dominant` alpha threshold, malformed `Pixels` geometry,
//! and dynamic `wash_source` subscription transitions.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_image::encode_rgba_png;
use nativeview_reactive::LocalSignal;
use nativeview_tables::paint::BackgroundFill;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Prop};

use super::{find_image_leaf, find_slot, read_gradient};
use crate::common::UiHarness;

/// Default `MediaWashSource::Auto` automatically decodes inline `ImageSrc::EncodedBytes`, rejects
/// corrupt/truncated inline bytes before mounting `<img>`, and `Pixels::clone` is zero-copy `Arc`.
#[test]
fn media_header_auto_extracts_from_encoded_bytes_and_rejects_corrupt_bytes() {
    let crimson_rgba = [0xD9u8, 0x38, 0x4E, 0xFF].repeat(64);
    let crimson_png: Arc<[u8]> = Arc::from(encode_rgba_png(8, 8, &crimson_rgba).expect("crimson png"));
    let blue_rgba = [0x1Eu8, 0x64, 0xD8, 0xFF].repeat(64);
    let blue_png: Arc<[u8]> = Arc::from(encode_rgba_png(8, 8, &blue_rgba).expect("blue png"));
    // Valid PNG magic header followed by truncated garbage payload.
    let truncated_png: Arc<[u8]> = Arc::from(&[0x89u8, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0][..]);

    let expected_crimson = extract_cover_wash_palette(&crimson_rgba, 8, 8, 32, PixelFormat::Rgba8);
    let expected_blue = extract_cover_wash_palette(&blue_rgba, 8, 8, 32, PixelFormat::Rgba8);
    let expected_fallback = cover_wash_from_color(DEFAULT_NEUTRAL_DOMINANT, true);

    let art_slot: Rc<Cell<Option<LocalSignal<Option<ImageSrc>>>>> = Rc::new(Cell::new(None));
    let art_slot_init = Rc::clone(&art_slot);
    let initial_crimson = Arc::clone(&crimson_png);
    let mut h = UiHarness::new(move || {
        let art_sig = LocalSignal::new(Some(ImageSrc::EncodedBytes(initial_crimson)));
        art_slot_init.set(Some(art_sig));
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                MediaHeader::builder()
                    .test_id("mh")
                    .title("Auto Cover")
                    .artwork_src(move || art_sig.get())
                    .build(),
            ))
            .build()
    });
    let art_sig = art_slot.get().expect("art signal");
    let root = h.find("mh");
    let artwork = find_slot(&h, root, "media-header-artwork").expect("artwork");

    let stops_of = |h: &UiHarness| -> (ColorRgba, ColorRgba) {
        match read_gradient(h, root).expect("linear gradient") {
            BackgroundFill::Linear(lg) => (lg.stops[0].color, lg.stops[1].color),
            other => panic!("expected LinearGradient, got {other:?}"),
        }
    };

    assert_eq!(stops_of(&h), (expected_crimson.dark.wash_start, expected_crimson.dark.wash_end));
    assert!(find_image_leaf(&h, artwork).is_some(), "valid PNG must mount Image");

    h.surface.in_root_scope(|| art_sig.set(Some(ImageSrc::EncodedBytes(Arc::clone(&blue_png)))));
    h.render();
    assert_eq!(stops_of(&h), (expected_blue.dark.wash_start, expected_blue.dark.wash_end));
    assert!(find_image_leaf(&h, artwork).is_some());

    // Corrupt magic bytes AND truncated PNG with valid magic must NOT mount a broken <img>.
    for (label, corrupt_bytes) in [
        ("garbage", Arc::from(&b"corrupt-png"[..])),
        ("truncated-png", truncated_png),
        ("empty", Arc::from(&[][..])),
    ] {
        h.surface.in_root_scope(|| art_sig.set(Some(ImageSrc::EncodedBytes(corrupt_bytes))));
        h.render();
        assert_eq!(
            stops_of(&h),
            (expected_fallback.dark.wash_start, expected_fallback.dark.wash_end),
            "{label}: corrupt bytes must fall back to neutral wash"
        );
        assert!(
            find_image_leaf(&h, artwork).is_none(),
            "{label}: corrupt EncodedBytes must never mount a broken Image node"
        );
        assert!(
            find_slot(&h, artwork, "media-header-artwork-border").is_some_and(|id| {
                h.surface
                    .store()
                    .try_row::<super::Visual>(id)
                    .is_some_and(|v| v.border_width() >= 1.0)
            }),
            "{label}: corrupt EncodedBytes must activate 1px placeholder border"
        );
    }

    // Remote URL falls back wash to neutral while still mounting the Image element; None hides it.
    h.surface.in_root_scope(|| art_sig.set(Some(ImageSrc::Url("https://cdn.example.invalid/cover.png".into()))));
    h.render();
    assert_eq!(stops_of(&h), (expected_fallback.dark.wash_start, expected_fallback.dark.wash_end));
    assert!(find_image_leaf(&h, artwork).is_some());

    h.surface.in_root_scope(|| art_sig.set(None));
    h.render();
    assert!(find_image_leaf(&h, artwork).is_none());

    let explicit_fb = MediaWashSource::Fallback
        .resolve_palette_with_artwork(Some(&ImageSrc::EncodedBytes(Arc::clone(&crimson_png))));
    assert!(explicit_fb.is_fallback && explicit_fb == expected_fallback);

    let shared: Arc<[u8]> = Arc::from(crimson_rgba);
    let src_a = MediaWashSource::from_pixels(Arc::clone(&shared), 8, 8, 32, PixelFormat::Rgba8);
    let src_b = src_a.clone();
    match (&src_a, &src_b) {
        (MediaWashSource::Pixels { pixels: a, .. }, MediaWashSource::Pixels { pixels: b, .. }) => {
            assert!(Arc::ptr_eq(a, b), "Pixels::clone must share Arc<[u8]> with zero copy");
        }
        _ => unreachable!(),
    }
}

/// `artwork_failed` stays failed when unrelated fields in a shared signal mutate, and recovers
/// cleanly when `artwork_src` actually changes from a broken source to a valid source (`P1-2`).
#[test]
fn media_header_artwork_failed_ignores_unrelated_signal_updates_and_recovers_on_new_src() {
    #[derive(Clone, PartialEq)]
    struct HeaderModel {
        title: &'static str,
        cover: Option<ImageSrc>,
    }

    let state_slot: Rc<Cell<Option<LocalSignal<HeaderModel>>>> = Rc::new(Cell::new(None));
    let state_slot_init = Rc::clone(&state_slot);
    let mut h = UiHarness::new(move || {
        let state = LocalSignal::new(HeaderModel {
            title: "Initial Title",
            cover: Some(ImageSrc::Url("https://broken.invalid/a.png".into())),
        });
        state_slot_init.set(Some(state));
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                MediaHeader::builder()
                    .test_id("mh")
                    .title(move || state.get().title)
                    .artwork_src(move || state.get().cover)
                    .wash_source(MediaWashSource::Dominant(ColorRgba::rgb(0x1E, 0x64, 0xD8)))
                    .build(),
            ))
            .build()
    });
    let state = state_slot.get().expect("state signal");
    let artwork = find_slot(&h, h.find("mh"), "media-header-artwork").expect("artwork");

    let img_leaf = find_image_leaf(&h, artwork).expect("initial image mounted");
    let mut batch = EventBatchBuf::new();
    batch.push_custom(SurfaceId::ROOT, img_leaf, TimestampUs(h.next_ts()), "error", b"");
    let _ = h.dispatch_events(batch.as_validated());
    h.render();
    assert!(find_image_leaf(&h, artwork).is_none(), "error must unmount broken image");

    // Mutate ONLY the unrelated `title` field in the same shared signal: must NOT reset failure!
    h.surface.in_root_scope(|| {
        state.set(HeaderModel {
            title: "Updated Title",
            cover: Some(ImageSrc::Url("https://broken.invalid/a.png".into())),
        });
    });
    h.render();
    assert!(
        find_image_leaf(&h, artwork).is_none(),
        "unrelated shared-signal mutation must NOT spuriously reset artwork_failed"
    );

    // Changing `cover` to a new valid URL must reset `artwork_failed` and re-mount `<Image>`.
    h.surface.in_root_scope(|| {
        state.set(HeaderModel {
            title: "Updated Title",
            cover: Some(ImageSrc::Url("https://cdn.example.invalid/recovered.png".into())),
        });
    });
    h.render();
    assert!(
        find_image_leaf(&h, artwork).is_some(),
        "broken -> valid artwork_src change must recover and re-mount Image"
    );
}

/// `Dominant` alpha threshold (`P2-3`), malformed `Pixels` geometry, and all-transparent PNG (`P3-1`).
#[test]
fn media_header_dominant_alpha_threshold_and_malformed_pixel_geometry_fall_back() {
    let neutral = cover_wash_from_color(DEFAULT_NEUTRAL_DOMINANT, true);

    for alpha in [0u8, 1, 15] {
        let p = MediaWashSource::Dominant(ColorRgba::rgba(255, 0, 0, alpha)).resolve_palette();
        assert!(p.is_fallback, "Dominant with alpha={alpha} (< ALPHA_THRESHOLD) must fall back");
        assert_eq!(p, neutral);
    }
    let opaque_enough = MediaWashSource::Dominant(ColorRgba::rgba(255, 0, 0, 16)).resolve_palette();
    assert!(!opaque_enough.is_fallback, "Dominant with alpha=16 (>= ALPHA_THRESHOLD) must be chromatic");
    assert_ne!(opaque_enough.dominant, DEFAULT_NEUTRAL_DOMINANT);

    let small: Arc<[u8]> = Arc::from(&[255u8, 0, 0, 255][..]);
    let malformed = [
        MediaWashSource::from_pixels(Arc::clone(&small), 0, 0, 0, PixelFormat::Rgba8),
        MediaWashSource::from_pixels(Arc::clone(&small), u32::MAX, u32::MAX, usize::MAX, PixelFormat::Rgba8),
        MediaWashSource::from_pixels(Arc::clone(&small), 4, 4, 8, PixelFormat::Rgba8), // stride < width * 4
        MediaWashSource::from_pixels(Arc::clone(&small), 4, 4, 16, PixelFormat::Rgba8), // truncated buffer
    ];
    for (idx, src) in malformed.iter().enumerate() {
        let p = src.resolve_palette();
        assert!(p.is_fallback && p == neutral, "malformed case {idx} must fall back cleanly");
    }

    let transparent_rgba = [220u8, 40, 40, 0].repeat(16);
    let transparent_png: Arc<[u8]> = Arc::from(encode_rgba_png(4, 4, &transparent_rgba).expect("transparent png"));
    let p_trans = MediaWashSource::Auto
        .resolve_palette_with_artwork(Some(&ImageSrc::EncodedBytes(transparent_png)));
    assert!(p_trans.is_fallback && p_trans == neutral, "all-transparent PNG must fall back to neutral");
}

/// Dynamic `wash_source` switching (`Auto <-> Pixels <-> Dominant <-> Fallback`) unsubscribes
/// `palette_memo` from `artwork_src` after leaving `Auto` (`P3-1`).
#[test]
fn media_header_dynamic_wash_source_unsubscribes_artwork_src_outside_auto() {
    let crimson_png: Arc<[u8]> =
        Arc::from(encode_rgba_png(8, 8, &[0xD9u8, 0x38, 0x4E, 0xFF].repeat(64)).expect("crimson"));
    let blue_png: Arc<[u8]> =
        Arc::from(encode_rgba_png(8, 8, &[0x1Eu8, 0x64, 0xD8, 0xFF].repeat(64)).expect("blue"));
    let green_px: Arc<[u8]> = Arc::from([0x14u8, 0x8F, 0x5A, 0xFF].repeat(16));

    let wash_slot: Rc<Cell<Option<LocalSignal<MediaWashSource>>>> = Rc::new(Cell::new(None));
    let wash_slot_init = Rc::clone(&wash_slot);
    let art_slot: Rc<Cell<Option<LocalSignal<Option<ImageSrc>>>>> = Rc::new(Cell::new(None));
    let art_slot_init = Rc::clone(&art_slot);
    let wash_evals = Rc::new(Cell::new(0u32));
    let wash_evals_cb = Rc::clone(&wash_evals);
    let init_crimson = Arc::clone(&crimson_png);

    let mut h = UiHarness::new(move || {
        let wash_sig = LocalSignal::new(MediaWashSource::Auto);
        let art_sig = LocalSignal::new(Some(ImageSrc::EncodedBytes(init_crimson)));
        wash_slot_init.set(Some(wash_sig));
        art_slot_init.set(Some(art_sig));
        let evals = Rc::clone(&wash_evals_cb);
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                MediaHeader::builder()
                    .test_id("mh-dyn")
                    .title("Dynamic Wash")
                    .artwork_src(move || art_sig.get())
                    .wash_source(Prop::Derived(Box::new(move || {
                        evals.set(evals.get() + 1);
                        wash_sig.get()
                    })))
                    .build(),
            ))
            .build()
    });
    let wash_sig = wash_slot.get().expect("wash signal");
    let art_sig = art_slot.get().expect("art signal");
    let root = h.find("mh-dyn");
    let start_color = |h: &UiHarness| match read_gradient(h, root).expect("grad") {
        BackgroundFill::Linear(lg) => lg.stops[0].color,
        other => panic!("expected linear gradient, got {other:?}"),
    };

    // Start in Auto with crimson PNG.
    let auto_crimson = start_color(&h);

    // Switch to Dominant (gold) -> changing artwork_src must NOT re-evaluate wash_source!
    let gold = ColorRgba::rgb(0xEA, 0x90, 0x16);
    h.surface.in_root_scope(|| wash_sig.set(MediaWashSource::Dominant(gold)));
    h.render();
    let evals_in_dominant = wash_evals.get();
    let dom_color = start_color(&h);
    assert_ne!(dom_color, auto_crimson);

    h.surface.in_root_scope(|| art_sig.set(Some(ImageSrc::EncodedBytes(Arc::clone(&blue_png)))));
    h.render();
    assert_eq!(
        wash_evals.get(),
        evals_in_dominant,
        "leaving Auto must unsubscribe palette_memo from artwork_src changes"
    );
    assert_eq!(start_color(&h), dom_color);

    // Switch to Pixels (green), then Fallback, then back to Auto (now picking up blue_png!).
    h.surface.in_root_scope(|| {
        wash_sig.set(MediaWashSource::from_pixels(Arc::clone(&green_px), 4, 4, 16, PixelFormat::Rgba8));
    });
    h.render();
    let green_color = start_color(&h);
    assert_ne!(green_color, dom_color);

    h.surface.in_root_scope(|| wash_sig.set(MediaWashSource::Fallback));
    h.render();
    assert_eq!(
        start_color(&h),
        cover_wash_from_color(DEFAULT_NEUTRAL_DOMINANT, true).dark.wash_start
    );

    h.surface.in_root_scope(|| wash_sig.set(MediaWashSource::Auto));
    h.render();
    let auto_blue = start_color(&h);
    assert_ne!(auto_blue, auto_crimson);
    assert_ne!(auto_blue, green_color);
}
