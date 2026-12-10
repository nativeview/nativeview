//! Event normalization parity (`poll_events` vs push sink), one-shot contract validation scope,
//! `TryFrom<NotificationEvent>`, pending fire-time estimates, and v2 builder setters.

use std::sync::Mutex;

use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_notifications::{
    EVENT_CLICKED, EVENT_DISMISSED, MemoryNotifications, NotificationAction,
    NotificationActionKind, NotificationChannelSpec, NotificationEvent, NotificationEventKind,
    NotificationEventRecord, NotificationPermission, NotificationRequest, NotificationTrigger,
    NotificationUrgency, NotificationsBackend, NotificationsContract, NotificationsRules,
    PushMessageRecord, decode_notifications_clicked,
};

struct Captured {
    events: Mutex<Vec<(u32, Vec<u8>)>>,
}

unsafe extern "C" fn capture(
    ctx: *mut std::ffi::c_void,
    _target: SurfaceToken,
    _svc: HostServiceId,
    ev_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    // SAFETY: `ctx` outlives the backend's sink binding.
    let state = unsafe { &*(ctx as *const Captured) };
    // SAFETY: `ptr..ptr+len` is a valid byte slice for the duration of this callback.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
    state
        .events
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push((ev_id, bytes));
    NvModStatus::Ok.as_i32()
}

fn bind(mem: &MemoryNotifications, captured: &Captured) {
    mem.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: std::ptr::from_ref(captured) as *mut std::ffi::c_void,
        emit_fn: Some(capture),
    }));
}

#[test]
fn memory_sink_receives_the_same_normalized_record_as_poll_events() {
    let mem = MemoryNotifications::with_permission(NotificationPermission::Granted);
    let captured = Captured {
        events: Mutex::new(Vec::new()),
    };
    bind(&mem, &captured);
    let req = NotificationRequest::new("chat-1", "New message")
        .url("myapp://chat/1")
        .action(NotificationAction::button("open", "Open"))
        .action(NotificationAction::text_input("reply", "Reply", "Message"))
        .data_entry("room", "general");
    mem.schedule_or_show(req.clone()).unwrap();
    mem.simulate_reply("chat-1", 1, "on\u{202E} my\u{7} way")
        .unwrap();
    mem.schedule_or_show(req).unwrap();
    mem.simulate_click("chat-1", Some(99)).unwrap();
    mem.simulate_dismiss("chat-1").unwrap();
    mem.set_event_sink(None);

    let polled = mem.poll_events().unwrap();
    assert_eq!(polled.len(), 3);
    assert_eq!(polled[0].reply_text.as_deref(), Some("on my way"));
    assert_eq!(polled[0].action_id.as_deref(), Some("reply"));
    assert_eq!(polled[0].data.len(), 1);
    assert_eq!(
        polled[1].action_index, None,
        "out-of-range action index is clamped"
    );
    assert_eq!(polled[1].url.as_deref(), Some("myapp://chat/1"));
    assert_eq!(polled[2].kind, NotificationEventKind::Dismissed);
    assert!(mem.active_notifications().is_empty());

    let sent = captured.events.lock().unwrap();
    assert_eq!(sent.len(), 3);
    for ((ev_id, bytes), record) in sent.iter().zip(&polled).take(2) {
        assert_eq!(*ev_id, EVENT_CLICKED);
        assert_eq!(&decode_notifications_clicked(bytes).unwrap().event, record);
    }
    assert_eq!(sent[2].0, EVENT_DISMISSED);
}

#[test]
fn memory_push_sink_and_queue_observe_the_same_message() {
    let mem = MemoryNotifications::new();
    let captured = Captured {
        events: Mutex::new(Vec::new()),
    };
    bind(&mem, &captured);
    let msg = PushMessageRecord {
        id: "push-1".to_owned(),
        title: Some("Hi".to_owned()),
        body: None,
        url: None,
        silent: true,
        data: Vec::new(),
        received_unix_ms: 1,
    };
    let bad = PushMessageRecord {
        title: Some("a\0b".to_owned()),
        ..msg.clone()
    };
    assert_eq!(
        mem.simulate_push_received(bad),
        Err(NvModStatus::InvalidArg)
    );
    mem.simulate_push_received(msg.clone()).unwrap();
    mem.set_event_sink(None);
    assert_eq!(mem.poll_push_messages().unwrap(), vec![msg.clone()]);
    let sent = captured.events.lock().unwrap();
    assert_eq!(
        sent.len(),
        1,
        "rejected message is neither queued nor emitted"
    );
    let decoded = NotificationEvent::read_direct(sent[0].0, &sent[0].1).unwrap();
    assert_eq!(decoded, NotificationEvent::PushReceived(msg));
}

#[test]
fn contract_validation_bypass_is_one_shot_and_per_method() {
    let good = NotificationRequest::new("ok-1", "Title");
    let bad = NotificationRequest::new("bad id", "Title");
    let host_a = MemoryNotifications::with_permission(NotificationPermission::Granted);
    let host_b = MemoryNotifications::with_permission(NotificationPermission::Granted);

    // The first backend consumes the marker; a nested call on another host validates again.
    let res = NotificationsRules::schedule_or_show(good.clone(), |clean| {
        host_a.schedule_or_show(clean)?;
        host_b.schedule_or_show(bad.clone())
    });
    assert_eq!(res, Err(NvModStatus::InvalidArg));
    assert_eq!(host_a.list_delivered().unwrap(), vec!["ok-1"]);
    assert!(host_b.list_delivered().unwrap().is_empty());

    // A marker for one method never suppresses validation of another method.
    let res = NotificationsRules::cancel_notification("ok-1", |id| {
        host_a.delete_channel("bad channel")?;
        host_a.cancel_notification(id)
    });
    assert_eq!(res, Err(NvModStatus::InvalidArg));
    let res = NotificationsRules::upsert_channel(NotificationChannelSpec::new("c", "C"), |ch| {
        host_a.upsert_channel(ch)?;
        host_a.upsert_channel(NotificationChannelSpec::new("c2", " "))
    });
    assert_eq!(res, Err(NvModStatus::InvalidArg));
    assert_eq!(host_a.channels().len(), 1);

    // Outside any contract scope backends always validate.
    assert_eq!(host_a.schedule_or_show(bad), Err(NvModStatus::InvalidArg));
    assert_eq!(
        host_a.cancel_notification("bad id"),
        Err(NvModStatus::InvalidArg)
    );
}

#[test]
fn event_round_trips_through_try_from_and_rejects_push_variants() {
    let record = NotificationEventRecord {
        kind: NotificationEventKind::Replied,
        id: "n-1".to_owned(),
        action_id: Some("reply".to_owned()),
        action_index: Some(1),
        reply_text: Some("ok".to_owned()),
        url: Some("/n/1".to_owned()),
        data: Vec::new(),
        is_remote: true,
    };
    let event = NotificationEvent::from(record.clone());
    assert_eq!(NotificationEventRecord::try_from(event), Ok(record));
    let dismissed = NotificationEvent::Dismissed {
        id: "n-2".to_owned(),
    };
    assert_eq!(
        NotificationEventRecord::try_from(dismissed).map(|r| r.kind),
        Ok(NotificationEventKind::Dismissed)
    );
    let push = NotificationEvent::PushTokenChanged(Default::default());
    assert_eq!(NotificationEventRecord::try_from(push.clone()), Err(push));
}

#[test]
fn pending_fire_time_is_only_reported_for_absolute_timestamps() {
    let mem = MemoryNotifications::with_permission(NotificationPermission::Granted);
    for (id, trigger) in [
        ("delay", NotificationTrigger::delay_secs(i64::MAX)),
        ("at", NotificationTrigger::at_unix_ms(1_800_000_000_000)),
        ("daily", NotificationTrigger::daily(9, 0, true)),
    ] {
        mem.schedule_or_show(NotificationRequest::new(id, "T").trigger(trigger))
            .unwrap();
    }
    let fire: Vec<_> = mem
        .list_pending()
        .unwrap()
        .into_iter()
        .map(|p| (p.id, p.next_fire_unix_ms))
        .collect();
    assert_eq!(
        fire,
        vec![
            ("delay".to_owned(), None),
            ("at".to_owned(), Some(1_800_000_000_000)),
            ("daily".to_owned(), None),
        ]
    );
}

#[test]
fn channel_and_action_builders_set_every_field() {
    let ch = NotificationChannelSpec::new("alerts", "Alerts")
        .description("Build alerts")
        .urgency(NotificationUrgency::Critical)
        .silent(true)
        .vibration(false)
        .show_badge(false)
        .group_id("ci");
    assert_eq!(ch.description.as_deref(), Some("Build alerts"));
    assert_eq!(ch.urgency, NotificationUrgency::Critical);
    assert!(ch.silent && !ch.vibration && !ch.show_badge);
    assert_eq!(ch.group_id.as_deref(), Some("ci"));

    let action = NotificationAction::text_input("reply", "Reply", "Message")
        .input_placeholder("Type here")
        .destructive(true)
        .foreground(true);
    assert_eq!(action.kind, NotificationActionKind::TextInput);
    assert_eq!(action.input_placeholder.as_deref(), Some("Type here"));
    assert!(action.destructive && action.foreground);
}
