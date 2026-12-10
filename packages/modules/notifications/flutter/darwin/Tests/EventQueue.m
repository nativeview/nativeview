#import "Support.h"

static NvNotificationsAppleStr cstr(const char *s) {
    NvNotificationsAppleStr out = {(const uint8_t *)s, strlen(s)};
    return out;
}

static NvHybridNotificationEventRecordDecodeView decodeEvent(FlutterStandardTypedData *raw) {
    NvHybridNotificationEventRecordDecodeView view;
    memset(&view, 0, sizeof(view));
    EXPECT([raw isKindOfClass:[FlutterStandardTypedData class]] &&
               nv_hybrid_notifications_decode_notification_event_record_exact(raw.data.bytes, raw.data.length, &view),
           @"event decodes as wire NotificationEventRecord");
    return view;
}

static BOOL strEq(NvC11StrView v, const char *expected) {
    return v.len == strlen(expected) && memcmp(v.ptr, expected, v.len) == 0;
}

static void testEventNormalization(NvNotificationsEventBox *box, NvNotificationsFlutterPlugin *plugin) {
    NvNotificationsAppleDataEntry data[3] = {
        {cstr("thread"), cstr("42")},
        {cstr("bad key"), cstr("dropped")},
        {cstr("note"), cstr("line1\nline2")},
    };
    NvNotificationsAppleEvent click = {
        .id = cstr("chat-1"), .action_id = cstr("like"), .url = cstr("myapp://chat/1"),
        .data = data, .data_count = 3u, .action_index = 0u, .kind = NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED,
        .foreground = 1u,
    };
    NvNotificationsAppleEvent reply = {
        .id = cstr("chat-2"), .action_id = cstr("reply"), .reply_text = cstr("On my way"),
        .url = cstr("javascript:alert(1)"), .action_index = 1u, .kind = NV_HYBRID_NOTIFICATION_EVENT_KIND_REPLIED,
        .is_remote = 1u,
    };
    NvNotificationsAppleEvent dismiss = {
        .id = cstr("chat-3"), .action_id = cstr("like"), .url = cstr("myapp://x"), .data = data, .data_count = 1u,
        .action_index = 0u, .kind = NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED, .foreground = 1u,
    };
    NvNotificationsAppleEvent invalid = {.id = cstr("bad id"), .kind = NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED};
    NvNotificationsAppleEvent unknownKind = {.id = cstr("ok"), .kind = 9u};
    NvNotificationsAppleEvent bodyTap = {
        .id = cstr("chat-4"), .action_id = cstr("bad action"), .action_index = NV_NOTIFICATIONS_NO_ACTION_INDEX,
        .kind = NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED,
    };
    const NvNotificationsAppleEvent *all[] = {&click, &reply, &dismiss, &invalid, &unknownKind, &bodyTap};
    for (size_t i = 0; i < sizeof(all) / sizeof(all[0]); ++i) [box ingestEvent:all[i]];

    NSArray *events = invokeSync(plugin, @"pollEvents", nil);
    EXPECT(events.count == 4u, @"invalid id and unknown kind are dropped");
    if (events.count != 4u) return;

    NvHybridNotificationEventRecordDecodeView e0 = decodeEvent(events[0]);
    EXPECT(e0.kind == NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED && strEq(e0.id, "chat-1"), @"click id/kind");
    EXPECT(e0.has_action_id && strEq(e0.action_id, "like") && e0.has_action_index && e0.action_index == 0u,
           @"click carries action id + index");
    EXPECT(e0.has_url && strEq(e0.url, "myapp://chat/1") && !e0.has_reply_text && !e0.is_remote, @"click url, no reply");
    EXPECT(e0.data.count == 2u, @"invalid data key dropped, newline value kept");
    EXPECT(e0.foreground, @"foreground action keeps foreground");

    NvHybridNotificationEventRecordDecodeView e1 = decodeEvent(events[1]);
    EXPECT(e1.kind == NV_HYBRID_NOTIFICATION_EVENT_KIND_REPLIED && e1.has_reply_text &&
               strEq(e1.reply_text, "On my way") && e1.is_remote,
           @"reply carries text and remote flag");
    EXPECT(!e1.has_url, @"script URL dropped");
    EXPECT(!e1.foreground, @"background inline reply stays background");

    NvHybridNotificationEventRecordDecodeView e2 = decodeEvent(events[2]);
    EXPECT(e2.kind == NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED && strEq(e2.id, "chat-3") && !e2.has_action_id &&
               !e2.has_action_index && !e2.has_url && e2.data.count == 0u,
           @"dismiss carries the id only");
    EXPECT(!e2.foreground, @"dismissal is never foreground");

    NvHybridNotificationEventRecordDecodeView e3 = decodeEvent(events[3]);
    EXPECT(!e3.has_action_id && !e3.has_action_index, @"body tap drops invalid action id and sentinel index");
    EXPECT(e3.foreground, @"body tap is always foreground");
    EXPECT([invokeSync(plugin, @"pollEvents", nil) count] == 0u, @"events drain exactly once");

    for (unsigned i = 0u; i < NV_MAX_NOTIFICATION_PENDING_EVENTS + 5u; ++i) {
        char idBuf[32];
        snprintf(idBuf, sizeof(idBuf), "ev-%u", i);
        NvNotificationsAppleEvent ev = {.id = cstr(idBuf), .kind = NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED};
        [box ingestEvent:&ev];
    }
    NSArray *bounded = invokeSync(plugin, @"pollEvents", nil);
    EXPECT(bounded.count == (NSUInteger)NV_MAX_NOTIFICATION_PENDING_EVENTS, @"queue is bounded");
    if (bounded.count > 0u) EXPECT(strEq(decodeEvent(bounded[0]).id, "ev-5"), @"oldest events dropped first");
}

static void testPushAndStream(NvNotificationsEventBox *box, NvNotificationsFlutterPlugin *plugin) {
    NSMutableArray *streamed = [NSMutableArray array];
    FlutterEventSink sink = ^(id event) { [streamed addObject:event]; };
    EXPECT([box onListenWithArguments:nil eventSink:sink] == nil, @"listen succeeds");
    EXPECT(streamed.count == 0u, @"no registration replayed before registering");

    [box ingestTokenHex:cstr("abc123") sandbox:1u];
    char nul[] = {'T', '\0', 'x'};
    NvNotificationsApplePushMessage msg = {
        .id = cstr("push-1"), .title = {(const uint8_t *)nul, 3u}, .body = cstr("Body"), .url = cstr("myapp://inbox"),
        .received_unix_ms = 1234, .silent = 1u,
    };
    [box ingestPushMessage:&msg];
    NvNotificationsAppleEvent dismiss = {.id = cstr("chat-9"), .kind = NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED};
    [box ingestEvent:&dismiss];
    spinMainUntil(^BOOL { return streamed.count >= 3u; });
    EXPECT(streamed.count == 3u, @"token, push, dismiss streamed");
    if (streamed.count == 3u) {
        EXPECT([streamed[0][0] isEqual:@"pushTokenChanged"], @"token event name");
        NvHybridPushRegistrationView reg;
        FlutterStandardTypedData *rawReg = streamed[0][1];
        EXPECT(nv_hybrid_notifications_decode_push_registration_exact(rawReg.data.bytes, rawReg.data.length, &reg) &&
                   reg.transport == NV_HYBRID_PUSH_TRANSPORT_KIND_APNS && strEq(reg.token, "abc123") && reg.sandbox,
               @"registration wire");
        EXPECT([streamed[1][0] isEqual:@"pushReceived"], @"push event name");
        NvHybridPushMessageRecordDecodeView push;
        FlutterStandardTypedData *rawPush = streamed[1][1];
        EXPECT(nv_hybrid_notifications_decode_push_message_record_exact(rawPush.data.bytes, rawPush.data.length, &push) &&
                   strEq(push.id, "push-1") && !push.has_title && push.has_body && push.silent &&
                   push.received_unix_ms == 1234,
               @"push wire drops a NUL title");
        EXPECT([streamed[2] isEqual:(@[ @"dismissed", @"chat-9" ])], @"dismiss streams the plain id");
    }
    EXPECT([invokeSync(plugin, @"pollPushMessages", nil) count] == 1u, @"push also queued for polling");
    EXPECT([invokeSync(plugin, @"pollPushMessages", nil) count] == 0u, @"push drains once");
    EXPECT([invokeSync(plugin, @"currentPushRegistration", nil) isEqual:streamed.firstObject[1]],
           @"current registration matches the streamed one");

    [box onCancelWithArguments:nil];
    [streamed removeAllObjects];
    [box ingestEvent:&dismiss];
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
    EXPECT(streamed.count == 0u, @"no delivery after cancel");
    EXPECT([invokeSync(plugin, @"pollEvents", nil) count] == 2u, @"both dismissals still queued for polling");

    EXPECT([box onListenWithArguments:nil eventSink:sink] == nil, @"re-listen");
    EXPECT(streamed.count == 1u && [streamed[0][0] isEqual:@"pushTokenChanged"], @"listen replays retained registration");
    [box clearRegistration];
    EXPECT(invokeSync(plugin, @"currentPushRegistration", nil) == nil, @"registration cleared");
    [box onCancelWithArguments:nil];
}

/* `close` races emissions and listen / cancel from other threads; afterwards nothing is delivered
 * and a new `listen` is ignored (no sink stored, no retained-token replay). */
static void testCloseIsFinalAndThreadSafe(void) {
    NvNotificationsEventBox *box = [[NvNotificationsEventBox alloc] init];
    [box ingestTokenHex:cstr("abc123") sandbox:0u];
    __block _Atomic int delivered = 0;
    FlutterEventSink sink = ^(id event) {
        (void)event;
        delivered += 1;
    };
    dispatch_group_t group = dispatch_group_create();
    dispatch_queue_t q = dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0);
    for (int t = 0; t < 4; ++t) {
        dispatch_group_async(group, q, ^{
            for (int i = 0; i < 500; ++i) {
                NvNotificationsAppleEvent ev = {.id = cstr("race"), .kind = NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED};
                [box ingestEvent:&ev];
                if (i % 50 == 0) {
                    [box onListenWithArguments:nil eventSink:sink];
                    [box onCancelWithArguments:nil];
                }
            }
        });
    }
    dispatch_group_async(group, q, ^{ [box close]; });
    while (dispatch_group_wait(group, DISPATCH_TIME_NOW) != 0) {
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
    }
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.1]];
    EXPECT([box isClosed], @"close latched");

    int before = delivered;
    EXPECT([box onListenWithArguments:nil eventSink:sink] == nil, @"listen after close is a no-op");
    NvNotificationsAppleEvent ev = {.id = cstr("late"), .kind = NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED};
    [box ingestEvent:&ev];
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
    EXPECT(delivered == before, @"no replay or live delivery after close");
}

void runEventTests(NvNotificationsEventBox *box, NvNotificationsFlutterPlugin *plugin) {
    testEventNormalization(box, plugin);
    testPushAndStream(box, plugin);
    testCloseIsFinalAndThreadSafe();
}
