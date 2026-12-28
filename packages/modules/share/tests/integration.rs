//! Integration tests covering `ShareRules`, `MemoryShare`, `ShareService`, `DirectShareClient`,
//! `SharePayload` builders, `ShareError` conversions, and `NativeShare` headless safety.

use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_host_services::{ServiceSlotsBuilder, SLOT_SHARE};
use nativeview_share::{
    box_share_host_ops, validate_share_payload, validate_share_url, DirectShareClient, MemoryShare,
    NativeShare, ShareAsyncBackend, ShareBackend, ShareError, ShareOutcome, SharePayload,
    ShareResult, ShareService, MAX_SHARE_FILE_PATHS, MAX_SHARE_TEXT_BYTES, MAX_SHARE_TITLE_BYTES,
    MAX_SHARE_URL_BYTES, NV_MOD_SHARE_SERVICE_ID,
};

#[test]
fn service_id_and_slot_constants() {
    assert_eq!(
        NV_MOD_SHARE_SERVICE_ID.raw(),
        nativeview_abi::hybrid_module_interface_id("Share").raw()
    );
    assert!(NV_MOD_SHARE_SERVICE_ID.raw() >= nativeview_abi::NV_HYBRID_INTERFACE_ID_BASE);
    assert_eq!(SLOT_SHARE.raw(), 13);
}

#[test]
fn payload_validation_enforces_content_scheme_and_bounds() {
    // Empty or title/subject-only payloads are rejected.
    assert_eq!(
        validate_share_payload(&SharePayload::empty()),
        Err(NvModStatus::InvalidArg)
    );
    // Empty-authority URLs are rejected across all leaves.
    for bad in ["https:///", "http://?q=1", "https://#x", "https://example.com\u{00A0}x"] {
        assert_eq!(validate_share_url(bad), Err(NvModStatus::InvalidArg));
    }
    assert_eq!(
        validate_share_payload(&SharePayload::empty().with_title("Only title")),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        validate_share_payload(&SharePayload::text("   \t\n  ")),
        Err(NvModStatus::InvalidArg)
    );

    // Allowed URL schemes.
    assert!(validate_share_url("https://nativeview.org/docs").is_ok());
    assert!(validate_share_url("HTTP://example.com").is_ok());
    assert!(validate_share_url("mailto:team@nativeview.org").is_ok());

    // Blocked URL schemes and malformed inputs.
    for bad in [
        "",
        "https://",
        "http://",
        "mailto:",
        "javascript:alert(1)",
        "data:text/html,<h1>x</h1>",
        "file:///etc/passwd",
        "ftp://example.com/file",
        "https://example.com/has space",
        "https://example.com/\0nul",
        "https://example.com/\nnewline",
        "https://example.com/\u{202E}bidi",
    ] {
        assert_eq!(
            validate_share_url(bad),
            Err(NvModStatus::InvalidArg),
            "expected rejection for URL `{bad:?}`"
        );
    }

    // Oversized fields rejected.
    let huge_url = format!("https://example.com/{}", "a".repeat(MAX_SHARE_URL_BYTES));
    assert_eq!(validate_share_url(&huge_url), Err(NvModStatus::InvalidArg));

    let huge_title = "t".repeat(MAX_SHARE_TITLE_BYTES + 1);
    assert_eq!(
        SharePayload::text("ok").with_title(huge_title).validate(),
        Err(ShareError::Validation)
    );

    let huge_text = "x".repeat(MAX_SHARE_TEXT_BYTES + 1);
    assert_eq!(
        SharePayload::text(huge_text).validate(),
        Err(ShareError::Validation)
    );

    // Embedded NUL and control characters rejected.
    assert_eq!(
        SharePayload::text("hello\0world").validate(),
        Err(ShareError::Validation)
    );
    assert_eq!(
        SharePayload::text("ok").with_title("bad\ntitle").validate(),
        Err(ShareError::Validation)
    );

    // File path bounds & controls.
    let too_many_files: Vec<String> = (0..=MAX_SHARE_FILE_PATHS)
        .map(|i| format!("/tmp/file-{i}.txt"))
        .collect();
    assert_eq!(
        SharePayload::files(too_many_files).validate(),
        Err(ShareError::Validation)
    );
    assert_eq!(
        SharePayload::files(["/tmp/bad\0.txt"]).validate(),
        Err(ShareError::Validation)
    );
    assert_eq!(
        SharePayload::files([""]).validate(),
        Err(ShareError::Validation)
    );

    // Valid combined payload.
    let valid = SharePayload::text("Release 1.0\nChangelog included")
        .with_title("Share Release")
        .with_subject("NativeView 1.0")
        .with_url("https://nativeview.org/releases/1.0")
        .with_file_path("/tmp/release-notes.pdf");
    assert!(valid.validate().is_ok());
}

#[test]
fn memory_share_and_direct_client_roundtrip() {
    let mem = Arc::new(MemoryShare::new());
    let slots = ServiceSlotsBuilder::new()
        .set::<ShareService>(Arc::new(ShareService::new(Arc::clone(&mem))))
        .build();
    let svc = slots.get::<ShareService>().expect("SLOT_SHARE registered");
    assert_eq!(svc.can_share(), Ok(true));

    let owned = box_share_host_ops(Arc::clone(&mem));
    let client =
        DirectShareClient::from_owned_ops(&owned, SurfaceToken::NULL).expect("valid share ops");
    assert_eq!(client.can_share(), Ok(true));

    // Contract rejects invalid payload before hitting MemoryShare.
    let invalid_result = Arc::new(Mutex::new(None));
    let invalid_slot = Arc::clone(&invalid_result);
    let _ = client.share(SharePayload::empty(), Box::new(move |res| {
        *invalid_slot.lock().unwrap() = Some(res);
    }));
    assert_eq!(
        *invalid_result.lock().unwrap(),
        Some(Err(NvModStatus::InvalidArg))
    );
    assert!(mem.shared_payloads().is_empty());

    // Valid payload completes cleanly through Direct-FFI.
    let payload = SharePayload::url("https://nativeview.org")
        .with_title("NativeView")
        .with_text("Cross-platform Rust UI engine");
    let ok_result = Arc::new(Mutex::new(None));
    let ok_slot = Arc::clone(&ok_result);
    let _ = client.share(payload.clone(), Box::new(move |res| {
        *ok_slot.lock().unwrap() = Some(res);
    }));
    assert_eq!(
        *ok_result.lock().unwrap(),
        Some(Ok(ShareResult {
            outcome: ShareOutcome::Completed,
            activity_type: Some("memory.share".to_owned()),
        }))
    );
    assert_eq!(mem.shared_payloads(), vec![payload]);

    // Dismissed outcome round-trip.
    mem.set_next_result(Ok(ShareResult {
        outcome: ShareOutcome::Dismissed,
        activity_type: None,
    }));
    let dismissed_result = Arc::new(Mutex::new(None));
    let dismissed_slot = Arc::clone(&dismissed_result);
    let _ = client.share(SharePayload::text("Dismiss test"), Box::new(move |res| {
        *dismissed_slot.lock().unwrap() = Some(res);
    }));
    assert_eq!(
        *dismissed_result.lock().unwrap(),
        Some(Ok(ShareResult {
            outcome: ShareOutcome::Dismissed,
            activity_type: None,
        }))
    );
}

#[test]
fn native_share_is_headless_safe() {
    let native = NativeShare::new();
    let can = native.can_share().expect("can_share must not fail");
    let _ = can;

    // Invalid payload is always rejected with InvalidArg before OS dispatch.
    let err_slot = Arc::new(Mutex::new(None));
    let err_slot_cb = Arc::clone(&err_slot);
    let _ = native.share(
        SharePayload::url("javascript:alert(1)"),
        Box::new(move |res| {
            *err_slot_cb.lock().unwrap() = Some(res);
        }),
    );
    assert_eq!(
        *err_slot.lock().unwrap(),
        Some(Err(NvModStatus::InvalidArg))
    );

    // Valid payload in headless test process completes cleanly without crashing.
    if !native.can_share().unwrap_or(false) {
        let res_slot = Arc::new(Mutex::new(None));
        let res_slot_cb = Arc::clone(&res_slot);
        let _ = native.share(
            SharePayload::url("https://nativeview.org").with_text("Headless test"),
            Box::new(move |res| {
                *res_slot_cb.lock().unwrap() = Some(res);
            }),
        );
        assert_eq!(
            *res_slot.lock().unwrap(),
            Some(Err(NvModStatus::Unsupported))
        );
    }
}

#[test]
fn share_error_roundtrips_with_mod_status() {
    for (err, st) in [
        (ShareError::Validation, NvModStatus::InvalidArg),
        (ShareError::Unsupported, NvModStatus::Unsupported),
        (ShareError::PermissionDenied, NvModStatus::PermissionDenied),
        (ShareError::Cancelled, NvModStatus::Cancelled),
        (ShareError::Io, NvModStatus::IoError),
        (ShareError::Internal, NvModStatus::InternalError),
    ] {
        assert_eq!(ShareError::from(st), err);
        assert_eq!(NvModStatus::from(err), st);
        assert!(!err.to_string().is_empty());
    }
}

#[test]
fn memory_attachment_moves_bytes_and_rejects_ambiguous_names_and_types() {
    let bytes = vec![0, 0xff, 42];
    let ptr = bytes.as_ptr();
    let payload = nativeview_share::SharePayload::bytes(bytes, "résumé.pdf", "application/pdf");
    assert_eq!(payload.attachment.as_ref().unwrap().data.as_ptr(), ptr);
    assert!(payload.validate().is_ok());
    assert!(
        nativeview_share::SharePayload::bytes(vec![], "empty.txt", "text/plain")
            .validate()
            .is_ok()
    );
    for name in [
        "",
        ".",
        "..",
        "../a",
        "C:\\bad",
        "/etc",
        "a\0b",
        "x\u{202e}jpg",
        "CON", "CON .txt", "COM0", "LPT0.txt", "COM¹.pdf", "LPT² .bin", "COM³",
        "a.",
    ] {
        assert!(
            nativeview_share::SharePayload::bytes(vec![], name, "text/plain")
                .validate()
                .is_err(),
            "{name}"
        );
    }
    for mime in ["", "text", "text/", "/pdf", "x/y/z", "text/plain\n", "*/*"] {
        assert!(
            nativeview_share::SharePayload::bytes(vec![], "a", mime)
                .validate()
                .is_err(),
            "{mime}"
        );
    }
}

#[test]
fn memory_attachment_direct_client_and_combined_limit_enforcement() {
    let mem = Arc::new(MemoryShare::new());
    let owned = box_share_host_ops(Arc::clone(&mem));
    let client =
        DirectShareClient::from_owned_ops(&owned, SurfaceToken::NULL).expect("valid share ops");

    // 15 file_paths + 1 attachment == MAX_SHARE_FILE_PATHS (16) is accepted.
    let fifteen: Vec<String> = (0..(MAX_SHARE_FILE_PATHS - 1))
        .map(|i| format!("/tmp/part-{i}.bin"))
        .collect();
    let combined = SharePayload::bytes(vec![0, 0xfe, 0xff], "report.pdf", "application/pdf")
        .with_title("Quarterly Report")
        .with_file_paths(fifteen);
    let settled = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&settled);
    let _ = client.share(combined.clone(), Box::new(move |res| {
        *slot.lock().unwrap() = Some(res);
    }));
    assert_eq!(
        *settled.lock().unwrap(),
        Some(Ok(ShareResult {
            outcome: ShareOutcome::Completed,
            activity_type: Some("memory.share".to_owned()),
        }))
    );
    let recorded = mem.shared_payloads();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0], combined);

    // 16 file_paths + 1 attachment == 17 is rejected by ShareRules before reaching MemoryShare.
    let sixteen: Vec<String> = (0..MAX_SHARE_FILE_PATHS)
        .map(|i| format!("/tmp/part-{i}.bin"))
        .collect();
    let overflow = SharePayload::bytes(vec![1], "extra.bin", "application/octet-stream")
        .with_file_paths(sixteen);
    let err_out = Arc::new(Mutex::new(None));
    let err_slot = Arc::clone(&err_out);
    let _ = client.share(overflow, Box::new(move |res| {
        *err_slot.lock().unwrap() = Some(res);
    }));
    assert_eq!(*err_out.lock().unwrap(), Some(Err(NvModStatus::InvalidArg)));
    assert_eq!(mem.shared_payloads().len(), 1);
}
