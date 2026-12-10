//! URI, attachment, Service Worker path, trigger, and push message policy edge cases shared with the
//! C11 (`validation.h`) and Dart (`validation.dart`) leaves.

use nativeview_abi::NvModStatus;
use nativeview_notifications::{
    MAX_NOTIFICATION_BODY_BYTES, MAX_NOTIFICATION_MIME_TYPE_BYTES, MAX_NOTIFICATION_TITLE_BYTES,
    MAX_NOTIFICATION_URL_BYTES, NotificationAttachment, NotificationAttachmentKind,
    NotificationRequest, NotificationTrigger, PushMessageRecord, PushRegisterConfig, data_entry,
    sanitize_notification_request, validate_notification_attachment, validate_notification_trigger,
    validate_notification_url, validate_push_message, validate_push_register_config,
};

const HIDDEN_SCHEMES: &[&str] = &[
    " javascript:alert(1)",
    "\tjavascript:alert(1)",
    " data:text/html,<script>alert(1)</script>",
    "\u{00A0}vbscript:foo",
    "\u{3000}javascript:alert(1)",
    "\u{2003}data:text/html,x",
    "JavaScript:alert(1)",
    "VBSCRIPT:foo",
    "/path ",
    "/path\u{00A0}",
    "/path\n",
    "   ",
    "\u{00A0}",
];

fn sw_config(path: &str) -> PushRegisterConfig {
    PushRegisterConfig {
        vapid_public_key: None,
        service_worker_path: Some(path.to_owned()),
        request_provisional: false,
    }
}

#[test]
fn urls_and_service_worker_paths_reject_schemes_hidden_behind_edge_whitespace() {
    for bad in HIDDEN_SCHEMES {
        assert_eq!(
            validate_notification_url(bad),
            Err(NvModStatus::InvalidArg),
            "url {bad:?}"
        );
        assert_eq!(
            validate_push_register_config(&sw_config(bad)),
            Err(NvModStatus::InvalidArg),
            "service_worker_path {bad:?}"
        );
        let req = NotificationRequest::new("n-1", "Title").url(*bad);
        assert_eq!(
            sanitize_notification_request(req).err(),
            Some(NvModStatus::InvalidArg)
        );
    }
    for ok in [
        "/inbox/42",
        "myapp://builds/42?tab=logs",
        "https://example.com/a b",
    ] {
        assert_eq!(validate_notification_url(ok), Ok(ok));
    }
    assert!(validate_push_register_config(&sw_config("/nv-notifications-sw.js")).is_ok());
    let max = format!("/{}", "u".repeat(MAX_NOTIFICATION_URL_BYTES - 1));
    assert!(validate_notification_url(&max).is_ok());
    assert!(validate_notification_url(&format!("{max}u")).is_err());
}

#[test]
fn attachments_require_allowed_scheme_with_non_empty_host_or_path() {
    for ok in [
        "file:///tmp/a.png",
        "file://relative/a.png",
        "asset://images/a.png",
        "https://cdn.example.com",
        "https://cdn.example.com/a.png?x=1",
    ] {
        assert_eq!(
            validate_notification_attachment(&NotificationAttachment::image(ok)),
            Ok(()),
            "{ok}"
        );
    }
    for bad in [
        "https://",
        "https:///a.png",
        "https://?x=1",
        "https://#frag",
        "https:// /a.png",
        "file://",
        "file:///",
        "file:////",
        "asset://",
        "asset:// ",
        "http://insecure.example/a.png",
        "HTTPS://cdn.example.com/a.png",
        " https://cdn.example.com/a.png",
        "https://cdn.example.com/a.png ",
        "data:image/png;base64,AAAA",
    ] {
        assert_eq!(
            validate_notification_attachment(&NotificationAttachment::image(bad)),
            Err(NvModStatus::InvalidArg),
            "{bad:?}"
        );
    }

    let with_mime =
        |mime: &str| NotificationAttachment::audio("asset://a.m4a").with_mime_type(mime);
    assert!(validate_notification_attachment(&with_mime("audio/mp4")).is_ok());
    assert!(validate_notification_attachment(&with_mime("")).is_err());
    assert!(validate_notification_attachment(&with_mime("   ")).is_err());
    assert!(
        validate_notification_attachment(&with_mime(
            &"m".repeat(MAX_NOTIFICATION_MIME_TYPE_BYTES + 1)
        ))
        .is_err()
    );
    assert!(
        validate_notification_attachment(&with_mime(&"m".repeat(MAX_NOTIFICATION_MIME_TYPE_BYTES)))
            .is_ok()
    );
    assert_eq!(
        NotificationAttachment::video("asset://v.mp4").kind,
        NotificationAttachmentKind::Video
    );
}

#[test]
fn triggers_enforce_ranges_and_repeat_minimums() {
    let ok = [
        NotificationTrigger::immediate(),
        NotificationTrigger::delay_secs(1),
        NotificationTrigger::repeating_secs(60),
        NotificationTrigger::at_unix_ms(1),
        NotificationTrigger::daily(23, 59, true),
        NotificationTrigger::weekly(7, 0, 0, true),
    ];
    for t in &ok {
        assert_eq!(validate_notification_trigger(t), Ok(()), "{t:?}");
    }
    let bad = [
        NotificationTrigger::delay_secs(0),
        NotificationTrigger::delay_secs(-1),
        NotificationTrigger::repeating_secs(59),
        NotificationTrigger::at_unix_ms(0),
        NotificationTrigger {
            repeats: true,
            ..NotificationTrigger::at_unix_ms(1)
        },
        NotificationTrigger::daily(24, 0, true),
        NotificationTrigger::daily(0, 60, true),
        NotificationTrigger::weekly(0, 9, 0, true),
        NotificationTrigger::weekly(8, 9, 0, true),
    ];
    for t in &bad {
        assert_eq!(
            validate_notification_trigger(t),
            Err(NvModStatus::InvalidArg),
            "{t:?}"
        );
    }
}

#[test]
fn push_messages_validate_title_body_url_and_data() {
    let base = PushMessageRecord {
        id: "push-1".to_owned(),
        title: Some("Hi".to_owned()),
        body: Some("There".to_owned()),
        url: Some("/dm/1".to_owned()),
        silent: false,
        data: vec![data_entry("room", "general")],
        received_unix_ms: 1,
    };
    assert_eq!(validate_push_message(&base), Ok(()));
    let cases = [
        PushMessageRecord {
            title: Some("t".repeat(MAX_NOTIFICATION_TITLE_BYTES + 1)),
            ..base.clone()
        },
        PushMessageRecord {
            title: Some("a\0b".to_owned()),
            ..base.clone()
        },
        PushMessageRecord {
            body: Some("b".repeat(MAX_NOTIFICATION_BODY_BYTES + 1)),
            ..base.clone()
        },
        PushMessageRecord {
            body: Some("a\0b".to_owned()),
            ..base.clone()
        },
        PushMessageRecord {
            url: Some(" javascript:alert(1)".to_owned()),
            ..base.clone()
        },
        PushMessageRecord {
            data: vec![data_entry("bad key", "v")],
            ..base.clone()
        },
        PushMessageRecord {
            id: "bad id".to_owned(),
            ..base.clone()
        },
    ];
    for msg in &cases {
        assert_eq!(
            validate_push_message(msg),
            Err(NvModStatus::InvalidArg),
            "{msg:?}"
        );
    }
    let max = PushMessageRecord {
        title: Some("t".repeat(MAX_NOTIFICATION_TITLE_BYTES)),
        body: Some("b".repeat(MAX_NOTIFICATION_BODY_BYTES)),
        ..base
    };
    assert_eq!(validate_push_message(&max), Ok(()));
}
