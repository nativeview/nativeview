#import "Support.h"

int gFailures = 0;

void expectCond(BOOL cond, NSString *msg, const char *file, int line) {
    if (!cond) {
        fprintf(stderr, "FAIL [%s:%d] %s\n", file, line, msg.UTF8String);
        gFailures += 1;
    }
}

void spinMainUntil(BOOL (^done)(void)) {
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:2.0];
    while (!done() && [deadline timeIntervalSinceNow] > 0.0) {
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
    }
}

id invokeSync(NvNotificationsFlutterPlugin *plugin, NSString *method, id args) {
    __block id output = nil;
    __block int replies = 0;
    [plugin handleMethodCall:[FlutterMethodCall methodCallWithMethodName:method arguments:args]
                      result:^(id res) {
                          output = res;
                          replies += 1;
                      }];
    spinMainUntil(^BOOL { return replies > 0; });
    EXPECT(replies == 1, ([NSString stringWithFormat:@"%@ replied exactly once (%d)", method, replies]));
    return output;
}

void expectStatus(id reply, int32_t status, NSString *what) {
    NSString *expected = [NSString stringWithFormat:@"NV_%d", status];
    NSString *got = [reply isKindOfClass:[FlutterError class]] ? ((FlutterError *)reply).code : [reply description];
    EXPECT([got isEqualToString:expected], ([NSString stringWithFormat:@"%@: expected %@, got %@", what, expected, got]));
}

FlutterStandardTypedData *typed(NSData *data) {
    return [FlutterStandardTypedData typedDataWithBytes:data];
}

static NvC11StrView str(NSString *s) {
    NvC11StrView v = {(const uint8_t *)s.UTF8String, [s lengthOfBytesUsingEncoding:NSUTF8StringEncoding]};
    return v;
}

static FlutterStandardTypedData *finish(NvC11WireWriter *w, bool ok) {
    EXPECT(ok && nv_c11_writer_ok(w), @"test payload encodes");
    NSData *data = [NSData dataWithBytes:w->buf length:w->len];
    nv_c11_writer_free(w);
    return typed(data);
}

FlutterStandardTypedData *encodeRequest(NSString *nid, NSString *title, NSUInteger actionCount, BOOL badTrigger) {
    NSMutableArray<NSString *> *ids = [NSMutableArray array];
    NvHybridNotificationActionView actions[8];
    memset(actions, 0, sizeof(actions));
    for (NSUInteger i = 0; i < actionCount && i < 8u; ++i) {
        [ids addObject:[NSString stringWithFormat:@"act-%lu", (unsigned long)i]];
        actions[i].id = str(ids[i]);
        actions[i].label = str(ids[i]);
        actions[i].kind = NV_HYBRID_NOTIFICATION_ACTION_KIND_BUTTON;
    }
    NvHybridNotificationDataEntryView data[1] = {{str(@"order"), str(@"42")}};
    NvHybridNotificationRequestEncodeView req;
    memset(&req, 0, sizeof(req));
    req.id = str(nid);
    req.title = str(title);
    req.body = str(@"Body");
    req.urgency = NV_HYBRID_NOTIFICATION_URGENCY_NORMAL;
    req.has_url = true;
    req.url = str(@"myapp://orders/42");
    req.actions_ptr = actions;
    req.actions_len = (uint32_t)MIN(actionCount, 8u);
    req.data_ptr = data;
    req.data_len = 1u;
    if (badTrigger) {
        req.has_trigger = true;
        req.trigger.kind = NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_DAILY;
        req.trigger.hour = 24u;
    }
    NvC11WireWriter w;
    nv_c11_writer_init(&w);
    return finish(&w, nv_hybrid_notifications_encode_notification_request(&w, &req));
}

FlutterStandardTypedData *encodePushConfig(NSString *vapid, NSString *serviceWorker, BOOL provisional) {
    NvHybridPushRegisterConfigView cfg;
    memset(&cfg, 0, sizeof(cfg));
    cfg.has_vapid_public_key = vapid != nil;
    if (vapid != nil) cfg.vapid_public_key = str(vapid);
    cfg.has_service_worker_path = serviceWorker != nil;
    if (serviceWorker != nil) cfg.service_worker_path = str(serviceWorker);
    cfg.request_provisional = provisional;
    NvC11WireWriter w;
    nv_c11_writer_init(&w);
    return finish(&w, nv_hybrid_notifications_encode_push_register_config(&w, &cfg));
}

FlutterStandardTypedData *encodeChannel(NSString *cid, NSString *name, NSString *group) {
    NvHybridNotificationChannelSpecView ch;
    memset(&ch, 0, sizeof(ch));
    ch.id = str(cid);
    ch.name = str(name);
    ch.urgency = NV_HYBRID_NOTIFICATION_URGENCY_NORMAL;
    ch.has_group_id = group != nil;
    if (group != nil) ch.group_id = str(group);
    NvC11WireWriter w;
    nv_c11_writer_init(&w);
    return finish(&w, nv_hybrid_notifications_encode_notification_channel_spec(&w, &ch));
}
