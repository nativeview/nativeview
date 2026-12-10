//! End-to-end contract, Direct-FFI, Tier 1 modal, Tier 2 embedded lifecycle, and `ServiceSlot`
//! tests for `nativeview-media-picker`.

mod support;

use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_host_services::{ServiceSlotsBuilder, SLOT_MEDIA_PICKER};
use nativeview_media_picker::{
    EmbeddedCloseReason, EmbeddedPickerOptions, MediaCameraFacing, MediaCaptureMode, MediaFilter,
    MediaKind, MediaPicker, MediaPickerBackend as _, MediaPickerCapabilities, MediaPickerOptions,
    MediaPickerService, MemoryMediaPicker, MemoryMediaPickerEvent, PickedMedia,
    SystemCaptureOptions, MEDIA_PICKER_MAX_SELECTION, MEDIA_PICKER_MAX_VIDEO_DURATION_SECS,
};
use nativeview_store::NvTable as _;

fn sample_photo(id: &str) -> PickedMedia {
    PickedMedia {
        asset_id: id.to_owned(),
        uri_or_path: format!("/tmp/{id}.jpg"),
        mime_type: "image/jpeg".to_owned(),
        kind: MediaKind::Image,
        width: 1920,
        height: 1080,
        duration_ms: 0,
        file_size_bytes: 245_760,
        thumbnail_uri: Some(format!("/tmp/{id}_thumb.jpg")),
    }
}

#[test]
fn slot_and_table_contract() {
    assert_eq!(SLOT_MEDIA_PICKER.raw(), 14);
    assert_eq!(
        MediaPicker::DESC.events_word,
        nativeview_abi::table::NO_VAL_WORD
    );

    let host = Arc::new(MemoryMediaPicker::new());
    let slots = ServiceSlotsBuilder::new()
        .set::<MediaPickerService>(Arc::new(MediaPickerService::new(host)))
        .build();
    let svc = slots
        .get::<MediaPickerService>()
        .expect("SLOT_MEDIA_PICKER registered");
    let caps = svc.capabilities(SurfaceToken::NULL).expect("capabilities");
    assert!(caps.supports_photo_picker);
    assert!(caps.supports_embedded_picker);
    assert!(caps.supports_system_camera);
}

#[test]
fn tier1_modal_pick_and_capture_via_direct_ffi() {
    let (host, ops) = support::host_ops();
    let client = support::client(&ops);

    host.enqueue_pick_result(Ok(vec![sample_photo("p1"), sample_photo("p2")]));
    let picked = Arc::new(Mutex::new(None));
    let picked_cb = picked.clone();
    client.pick_media(
        MediaPickerOptions {
            filter: MediaFilter::ImagesAndVideos,
            max_selection: 5,
            ordered_selection: true,
            include_thumbnails: true,
            preselected_asset_ids: vec![],
        },
        Box::new(move |res| {
            *picked_cb.lock().expect("lock") = Some(res);
        }),
    );
    let items = picked
        .lock()
        .expect("lock")
        .take()
        .expect("callback fired")
        .expect("ok");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].asset_id, "p1");
    assert_eq!(items[1].asset_id, "p2");

    host.enqueue_capture_result(Ok(Some(sample_photo("cap1"))));
    let captured = Arc::new(Mutex::new(None));
    let captured_cb = captured.clone();
    client.capture_media(
        SystemCaptureOptions {
            mode: MediaCaptureMode::Photo,
            facing: MediaCameraFacing::Back,
            max_video_duration_secs: 0,
        },
        Box::new(move |res| {
            *captured_cb.lock().expect("lock") = Some(res);
        }),
    );
    let item = captured
        .lock()
        .expect("lock")
        .take()
        .expect("callback fired")
        .expect("ok")
        .expect("captured item");
    assert_eq!(item.asset_id, "cap1");
}

#[test]
fn tier2_embedded_lifecycle_and_continuous_deselect() {
    let (host, ops) = support::host_ops();
    let client = support::client(&ops);

    let opts = EmbeddedPickerOptions {
        filter: MediaFilter::Images,
        max_selection: 4,
        ordered_selection: true,
        continuous_selection: true,
        show_search_bar: false,
        show_albums: true,
        accent_color_rgba: 0x0A84_FFFF,
        preselected_asset_ids: vec![],
    };
    let picker_id = client.open_embedded(opts.clone()).expect("open_embedded");
    assert_ne!(picker_id, 0);

    host.simulate_selection(picker_id, vec![sample_photo("a1"), sample_photo("a2")])
        .expect("simulate selection");
    assert_eq!(host.session_snapshot(picker_id).unwrap().selected.len(), 2);

    client
        .deselect_items(picker_id, vec!["a1".to_owned()])
        .expect("deselect_items");
    let snap = host.session_snapshot(picker_id).unwrap();
    assert_eq!(snap.selected.len(), 1);
    assert_eq!(snap.selected[0].asset_id, "a2");

    let mut updated = opts;
    updated.max_selection = 10;
    client
        .update_embedded(picker_id, updated)
        .expect("update_embedded");
    assert_eq!(
        host.session_snapshot(picker_id).unwrap().options.max_selection,
        10
    );

    client.close_embedded(picker_id).expect("close_embedded");
    assert!(host.session_snapshot(picker_id).is_none());
    assert_eq!(
        client.close_embedded(picker_id),
        Err(NvModStatus::NotFound)
    );

    let events = host.events();
    assert!(matches!(
        events.last(),
        Some(MemoryMediaPickerEvent::EmbeddedClosed {
            picker_id: id,
            reason: EmbeddedCloseReason::Programmatic
        }) if *id == picker_id
    ));
}

#[test]
fn validation_rejects_invalid_options() {
    let (_host, ops) = support::host_ops();
    let client = support::client(&ops);

    // max_selection > policy cap
    let bad_pick = Arc::new(Mutex::new(None));
    let bad_pick_cb = bad_pick.clone();
    client.pick_media(
        MediaPickerOptions {
            filter: MediaFilter::Images,
            max_selection: MEDIA_PICKER_MAX_SELECTION + 1,
            ordered_selection: false,
            include_thumbnails: false,
            preselected_asset_ids: vec![],
        },
        Box::new(move |r| *bad_pick_cb.lock().expect("lock") = Some(r)),
    );
    assert_eq!(
        bad_pick.lock().expect("lock").take().unwrap(),
        Err(NvModStatus::InvalidArg)
    );

    // max_video_duration_secs > policy cap
    let bad_cap = Arc::new(Mutex::new(None));
    let bad_cap_cb = bad_cap.clone();
    client.capture_media(
        SystemCaptureOptions {
            mode: MediaCaptureMode::Video,
            facing: MediaCameraFacing::Front,
            max_video_duration_secs: MEDIA_PICKER_MAX_VIDEO_DURATION_SECS + 1,
        },
        Box::new(move |r| *bad_cap_cb.lock().expect("lock") = Some(r)),
    );
    assert_eq!(
        bad_cap.lock().expect("lock").take().unwrap(),
        Err(NvModStatus::InvalidArg)
    );

    // zero picker_id or empty asset_ids rejected by contract
    assert_eq!(client.close_embedded(0), Err(NvModStatus::InvalidArg));
    assert_eq!(client.deselect_items(1, vec![]), Err(NvModStatus::InvalidArg));

    // Unsupported embedded host returns Unsupported
    let desktop_host = MemoryMediaPicker::with_capabilities(MediaPickerCapabilities {
        supports_photo_picker: true,
        supports_embedded_picker: false,
        supports_system_camera: false,
        supports_video: true,
        supports_multi_select: true,
        supports_ordered_selection: false,
        reserved0: 0,
        reserved1: 0,
    });
    assert_eq!(
        desktop_host.open_embedded(
            SurfaceToken::NULL,
            EmbeddedPickerOptions {
                filter: MediaFilter::Images,
                max_selection: 1,
                ordered_selection: false,
                continuous_selection: false,
                show_search_bar: false,
                show_albums: false,
                accent_color_rgba: 0,
                preselected_asset_ids: vec![],
            },
        ),
        Err(NvModStatus::Unsupported)
    );
}
