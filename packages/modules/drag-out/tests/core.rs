use std::sync::{Arc, Mutex};

use nativeview_abi::{
    DragFileEntry, DragFileHandle, DragOutcomeFlags, DragPayload, NvModStatus, SurfaceToken,
    NV_DROP_EFFECT_COPY, NV_DROP_EFFECT_LINK, NV_DROP_EFFECT_MOVE, NV_DROP_EFFECT_NONE,
};
use nativeview_drag_out::*;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn run_start_drag(host: &MemoryDragOut, req: DragOutRequest) -> Result<DragOutResult, NvModStatus> {
    let slot: Arc<Mutex<Option<Result<DragOutResult, NvModStatus>>>> = Arc::new(Mutex::new(None));
    let capture = slot.clone();
    host.start_drag(
        req,
        Box::new(move |res| {
            *capture.lock().expect("lock") = Some(res);
        }),
    );
    slot.lock()
        .expect("lock")
        .take()
        .expect("memory drag-out must settle immediately")
}

#[test]
fn converts_shared_drag_payload_for_files_uris_text_and_images() {
    let payload = DragPayload {
        mime: "image/png".to_owned(),
        text: Some("hello world".to_owned()),
        uris: vec!["https://nativeview.org/docs".to_owned()],
        custom: vec![0x89, b'P', b'N', b'G'],
        files: vec![DragFileEntry {
            name: "report.pdf".to_owned(),
            mime: "application/pdf".to_owned(),
            size_bytes: 4096,
            path: Some("/tmp/report.pdf".to_owned()),
            handle_id: DragFileHandle::NONE,
        }],
    };
    let req = DragOutRequest::from_drag_payload(&payload, 42.0, 84.0).expect("valid request");
    assert_eq!(req.items.len(), 4);
    assert_eq!(req.items[0].kind, DragItemKind::File);
    assert_eq!(req.items[0].mime_type, "application/pdf");
    assert_eq!(req.items[0].filename.as_deref(), Some("report.pdf"));
    assert_eq!(req.items[1].kind, DragItemKind::Uri);
    assert_eq!(req.items[2].kind, DragItemKind::Text);
    assert_eq!(req.items[3].kind, DragItemKind::Image);

    // Operation / ABI parity.
    assert_eq!(DragOperation::from_abi_drop_effect(NV_DROP_EFFECT_NONE), DragOperation::None);
    assert_eq!(DragOperation::from_abi_drop_effect(NV_DROP_EFFECT_COPY), DragOperation::Copy);
    assert_eq!(DragOperation::from_abi_drop_effect(NV_DROP_EFFECT_MOVE), DragOperation::Move);
    assert_eq!(DragOperation::from_abi_drop_effect(NV_DROP_EFFECT_LINK), DragOperation::Link);
    assert_eq!(DragOperation::Copy.as_abi_drop_effect(), NV_DROP_EFFECT_COPY);
    assert_eq!(DragOperation::Copy.to_outcome_flags(false), DragOutcomeFlags::DROPPED);
    assert_eq!(DragOperation::None.to_outcome_flags(true), DragOutcomeFlags::CANCELLED);
}

#[test]
fn start_drag_settles_with_custom_preview_and_emits_session_lifecycle() {
    let host = Arc::new(MemoryDragOut::new());
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let _sub = host.subscribe_session(move |ev| {
        sink.lock().expect("lock").push((ev.session_id, ev.phase, ev.operation));
    });

    host.queue_outcome(DragOperation::Move, false);
    let preview = DragPreview::rgba(2, 2, vec![255; 16], 2.0, 4.0, 4.0);
    let req = DragOutRequest::new(
        vec![
            DragOutItem::file("/tmp/photo.png"),
            DragOutItem::image("image/png", Some("photo.png".into()), vec![1, 2, 3, 4]),
            DragOutItem::text("Photo caption"),
        ],
        10.0,
        20.0,
    )
    .with_allowed_operations(ALLOW_COPY | ALLOW_MOVE)
    .with_preview(preview);

    let res = run_start_drag(&host, req).expect("drag settled");
    assert_eq!(res.session_id, 1);
    assert_eq!(res.operation, DragOperation::Move);
    assert!(res.accepted);
    assert!(!res.cancelled);

    // Cancelled outcome
    host.queue_outcome(DragOperation::Copy, true);
    let cancel_req = DragOutRequest::new(vec![DragOutItem::text("abort me")], 0.0, 0.0)
        .with_preview(DragPreview::badge("1 item", 1));
    let cancelled = run_start_drag(&host, cancel_req).expect("cancelled drag");
    assert_eq!(cancelled.operation, DragOperation::None);
    assert!(!cancelled.accepted);
    assert!(cancelled.cancelled);

    assert_eq!(
        *events.lock().expect("lock"),
        vec![
            (1, DragOutPhase::Started, DragOperation::None),
            (1, DragOutPhase::Ended, DragOperation::Move),
            (2, DragOutPhase::Started, DragOperation::None),
            (2, DragOutPhase::Cancelled, DragOperation::None),
        ]
    );
}

#[test]
fn contract_rejects_invalid_payloads_uris_filenames_and_previews() {
    // Empty items / zero allowed ops / non-finite origin
    assert_eq!(
        validate_drag_out_request(&DragOutRequest::new(vec![], 0.0, 0.0)),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        validate_drag_out_request(
            &DragOutRequest::new(vec![DragOutItem::text("ok")], 0.0, 0.0)
                .with_allowed_operations(0)
        ),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        validate_drag_out_request(&DragOutRequest::new(
            vec![DragOutItem::text("ok")],
            f32::NAN,
            0.0
        )),
        Err(NvModStatus::InvalidArg)
    );

    // Unsafe / non-allowlisted URI schemes
    assert_eq!(validate_drag_uri("javascript:alert(1)"), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_drag_uri("data:text/html,<h1>x</h1>"), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_drag_uri("file:///etc/passwd"), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_drag_uri("ftp://example.com/a"), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_drag_uri("https://nativeview.org/ok"), Ok(()));
    assert_eq!(validate_drag_uri("mailto:hi@nativeview.org"), Ok(()));

    // Traversal, colon, and path-separator filenames
    assert_eq!(validate_filename("../secret.txt"), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_filename("dir/file.png"), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_filename("bad:name.png"), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_filename("photo.png"), Ok(()));

    // File items require absolute paths without `..` traversal
    assert_eq!(
        validate_drag_item(&DragOutItem::file("relative/file.txt")),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        validate_drag_item(&DragOutItem::file("/tmp/../etc/passwd")),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(validate_drag_item(&DragOutItem::file("/tmp/report.pdf")), Ok(()));
    assert_eq!(validate_drag_item(&DragOutItem::file(r"C:\Files\demo\a.txt")), Ok(()));
    assert_eq!(validate_file_path("file:///tmp/report.pdf"), Ok(()));
    assert_eq!(
        normalize_file_path("file:///tmp/foo%20bar.pdf").as_deref(),
        Ok("/tmp/foo bar.pdf")
    );
    assert_eq!(
        normalize_file_path("file://localhost/tmp/report.pdf").as_deref(),
        Ok("/tmp/report.pdf")
    );
    assert_eq!(
        normalize_file_path("file:///C:/Files/demo/a.txt").as_deref(),
        Ok("C:/Files/demo/a.txt")
    );
    assert_eq!(
        validate_file_path("file:///tmp/../etc/passwd"),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        validate_file_path("file://evil.example/tmp/a"),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(validate_file_path("file:///tmp/a%00b"), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_file_path("file:///tmp/a%2"), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_file_path("file:///tmp/a%ZZb"), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_file_path("file:///tmp/a%0Ab"), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_file_path("file:///tmp/a%FFb"), Err(NvModStatus::InvalidArg));
    assert_eq!(
        normalize_file_path("file:///tmp/a+b%2Bc.pdf").as_deref(),
        Ok("/tmp/a+b+c.pdf")
    );
    let mut file_url_req = DragOutRequest::new(vec![DragOutItem::file("file:///tmp/report.pdf")], 0.0, 0.0);
    assert_eq!(normalize_drag_out_request(&mut file_url_req), Ok(()));
    assert_eq!(file_url_req.items[0].text.as_deref(), Some("/tmp/report.pdf"));

    // RGBA dimension mismatch & oversized dimensions
    assert_eq!(
        validate_drag_preview(&DragPreview::rgba(4, 4, vec![0; 12], 1.0, 0.0, 0.0)),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        validate_drag_preview(&DragPreview::rgba(
            MAX_DRAG_PREVIEW_DIM + 1,
            1,
            vec![0; ((MAX_DRAG_PREVIEW_DIM + 1) * 4) as usize],
            1.0,
            0.0,
            0.0
        )),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        validate_drag_preview(&DragPreview::badge("   ", 1)),
        Err(NvModStatus::InvalidArg)
    );
}

#[test]
fn capabilities_and_cancel_drag_are_allocation_free() {
    let host = Arc::new(MemoryDragOut::new());
    let ops = box_drag_out_host_ops(host);
    let client = DirectDragOutClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("client");

    let valid_req = DragOutRequest::new(vec![DragOutItem::text("hello")], 12.0, 24.0)
        .with_preview(DragPreview::badge("hello", 1));

    // Warm up once outside the counting window (matches `nativeview-share`'s zero_alloc guard).
    assert!(client.capabilities().expect("caps").supports_drag_out);
    assert!(!client.cancel_drag().expect("cancel"));

    let (_, allocs) = count_allocs(|| {
        for _ in 0..128 {
            let caps = std::hint::black_box(client.capabilities()).expect("caps");
            assert!(caps.supports_drag_out);
            assert!(!std::hint::black_box(client.cancel_drag()).expect("cancel"));
            assert!(std::hint::black_box(validate_drag_out_request(&valid_req)).is_ok());
            assert!(std::hint::black_box(validate_drag_uri("https://nativeview.org")).is_ok());
            assert!(std::hint::black_box(validate_file_path("file:///tmp/report.pdf")).is_ok());
            assert!(std::hint::black_box(validate_file_path("file:///tmp/foo%20bar.pdf")).is_ok());
            assert!(std::hint::black_box(validate_filename("photo.png")).is_ok());
            assert!(std::hint::black_box(validate_mime_type("image/png")).is_ok());
        }
    });
    assert_eq!(allocs, 0);
}
