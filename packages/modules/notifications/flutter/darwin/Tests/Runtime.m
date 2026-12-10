#import <AppKit/AppKit.h>
#import <FlutterMacOS/FlutterMacOS.h>
#import <Foundation/Foundation.h>

#import "../Classes/Events.h"
#import "../Classes/Plugin.h"
#import "Support.h"

/* Private plugin state exercised by the tests. */
@interface NvNotificationsFlutterPlugin ()
@property(nonatomic, strong) NvNotificationsEventBox *eventBox;
- (nullable id)trackReply:(FlutterResult)result;
@end

static void testCapabilitiesAndPermission(NvNotificationsFlutterPlugin *plugin) {
    NvHybridNotificationsCapabilitiesView caps;
    FlutterStandardTypedData *raw = invokeSync(plugin, @"capabilities", nil);
    EXPECT([raw isKindOfClass:[FlutterStandardTypedData class]] &&
               nv_hybrid_notifications_decode_notifications_capabilities_exact(raw.data.bytes, raw.data.length, &caps),
           @"capabilities returns wire NotificationsCapabilities");
    EXPECT(caps.supports_scheduling && caps.supports_action_buttons && caps.supports_inline_reply &&
               caps.supports_attachments && caps.supports_app_badge && caps.supports_foreground_policy,
           @"macOS core renders schedules, actions, replies, attachments, badges, foreground policy");
    /* Remote push is advertised only when a bundled app delegate can receive the APNs token; this
     * runtime test binary is unbundled. */
    EXPECT(!caps.supports_remote_push && !caps.supports_silent_push &&
               caps.push_transport == NV_HYBRID_PUSH_TRANSPORT_KIND_NONE,
           @"unbundled macOS reports no remote push");
    EXPECT(!caps.supports_channels && !caps.supports_sandboxed_portal, @"no channels or portal on Apple");
    EXPECT(caps.max_actions == NV_MAX_NOTIFICATION_ACTIONS && caps.max_attachments == NV_MAX_NOTIFICATION_ATTACHMENTS,
           @"caps mirror policy limits");

    id perm = invokeSync(plugin, @"checkPermission", nil);
    EXPECT([perm isEqual:@(NV_NOTIFICATIONS_PERM_NOT_DETERMINED)], @"unbundled checkPermission is NOT_DETERMINED");
    expectStatus(invokeSync(plugin, @"requestPermission", nil), NV_MOD_UNSUPPORTED, @"unbundled requestPermission");
}

static void testRequestDecoding(NvNotificationsFlutterPlugin *plugin) {
    FlutterStandardTypedData *valid = encodeRequest(@"order-1", @"Order shipped", 2, NO);
    NSData *bytes = valid.data;
    expectStatus(invokeSync(plugin, @"scheduleOrShow", valid), NV_MOD_UNSUPPORTED,
                 @"valid request reaches the core (unbundled center)");
    expectStatus(invokeSync(plugin, @"scheduleOrShow", @{@"id" : @"x", @"title" : @"T"}), NV_MOD_CODEC,
                 @"legacy map payload is a codec error");
    expectStatus(invokeSync(plugin, @"scheduleOrShow", nil), NV_MOD_CODEC, @"missing payload");
    expectStatus(invokeSync(plugin, @"scheduleOrShow", typed([bytes subdataWithRange:NSMakeRange(0, bytes.length - 1)])),
                 NV_MOD_CODEC, @"truncated payload");
    NSMutableData *trailing = [bytes mutableCopy];
    [trailing appendBytes:"\0" length:1];
    expectStatus(invokeSync(plugin, @"scheduleOrShow", typed(trailing)), NV_MOD_CODEC, @"trailing bytes");

    NSString *longId = [@"" stringByPaddingToLength:NV_MAX_NOTIFICATION_ID_BYTES + 1 withString:@"a" startingAtIndex:0];
    expectStatus(invokeSync(plugin, @"scheduleOrShow", encodeRequest(longId, @"T", 0, NO)), NV_MOD_INVALID_ARG,
                 @"oversized id");
    expectStatus(invokeSync(plugin, @"scheduleOrShow", encodeRequest(@"has space", @"T", 0, NO)), NV_MOD_INVALID_ARG,
                 @"whitespace id");
    expectStatus(invokeSync(plugin, @"scheduleOrShow", encodeRequest(@"ok", @" \u200B ", 0, NO)), NV_MOD_INVALID_ARG,
                 @"invisible title");
    expectStatus(invokeSync(plugin, @"scheduleOrShow", encodeRequest(@"ok", @"T", NV_MAX_NOTIFICATION_ACTIONS + 1, NO)),
                 NV_MOD_INVALID_ARG, @"too many actions");
    expectStatus(invokeSync(plugin, @"scheduleOrShow", encodeRequest(@"ok", @"T", 0, YES)), NV_MOD_INVALID_ARG,
                 @"out-of-range calendar trigger");

    expectStatus(invokeSync(plugin, @"cancelNotification", @42), NV_MOD_INVALID_ARG, @"non-string cancel id");
    expectStatus(invokeSync(plugin, @"cancelNotification", @""), NV_MOD_INVALID_ARG, @"empty cancel id");
    expectStatus(invokeSync(plugin, @"cancelNotification", @"order-1"), NV_MOD_UNSUPPORTED, @"valid cancel id");
    expectStatus(invokeSync(plugin, @"upsertChannel", typed([NSData data])), NV_MOD_CODEC, @"empty channel payload");
    expectStatus(invokeSync(plugin, @"upsertChannel", @{@"id" : @"orders"}), NV_MOD_CODEC, @"map channel payload");
    expectStatus(invokeSync(plugin, @"upsertChannel", encodeChannel(@"bad id", @"Orders", nil)), NV_MOD_INVALID_ARG,
                 @"channel id with whitespace");
    expectStatus(invokeSync(plugin, @"upsertChannel", encodeChannel(@"orders", @" \u200B ", nil)), NV_MOD_INVALID_ARG,
                 @"invisible channel name");
    expectStatus(invokeSync(plugin, @"upsertChannel", encodeChannel(@"orders", @"Orders", @"bad group")),
                 NV_MOD_INVALID_ARG, @"group id with whitespace");
    expectStatus(invokeSync(plugin, @"upsertChannel", encodeChannel(@"orders", @"Orders", @"shop")), NV_MOD_UNSUPPORTED,
                 @"valid channel: no Apple channels");
    expectStatus(invokeSync(plugin, @"deleteChannel", @"bad id"), NV_MOD_INVALID_ARG, @"delete invalid channel id");
    expectStatus(invokeSync(plugin, @"deleteChannel", @7), NV_MOD_INVALID_ARG, @"delete non-string channel id");
    expectStatus(invokeSync(plugin, @"deleteChannel", @"orders"), NV_MOD_UNSUPPORTED, @"no Apple channels");
    EXPECT(invokeSync(plugin, @"bogus", nil) == FlutterMethodNotImplemented, @"unknown method");
}

static void testStrictScalarsAndConfigs(NvNotificationsFlutterPlugin *plugin) {
    NSArray *badBadges = @[ @2.5, @2.0, @(-1.0f), @YES, @NO, @(-1), @((long long)UINT32_MAX + 1), @(ULLONG_MAX), @"3", @[] ];
    for (id badge in badBadges) {
        expectStatus(invokeSync(plugin, @"setBadgeCount", badge), NV_MOD_INVALID_ARG,
                     [NSString stringWithFormat:@"badge %@ (%s) rejected", badge,
                                                [badge respondsToSelector:@selector(objCType)] ? [badge objCType] : "?"]);
    }
    for (id badge in @[ @0, @7, @((long long)UINT32_MAX), [NSNull null] ]) {
        expectStatus(invokeSync(plugin, @"setBadgeCount", badge), NV_MOD_UNSUPPORTED,
                     [NSString stringWithFormat:@"badge %@ parsed and forwarded", badge]);
    }
    expectStatus(invokeSync(plugin, @"setBadgeCount", nil), NV_MOD_UNSUPPORTED, @"nil badge clears");

    const uint8_t presentation[4] = {1u, 0u, 1u, 1u};
    expectStatus(invokeSync(plugin, @"setForegroundPresentation", typed([NSData dataWithBytes:presentation length:4])),
                 NV_MOD_UNSUPPORTED, @"valid presentation reaches the core");
    const uint8_t badBool[4] = {2u, 0u, 0u, 0u};
    expectStatus(invokeSync(plugin, @"setForegroundPresentation", typed([NSData dataWithBytes:badBool length:4])),
                 NV_MOD_CODEC, @"non-0/1 bool byte");
    expectStatus(invokeSync(plugin, @"setForegroundPresentation", typed([NSData dataWithBytes:presentation length:3])),
                 NV_MOD_CODEC, @"short presentation");

    expectStatus(invokeSync(plugin, @"registerPush", encodePushConfig(nil, nil, YES)), NV_MOD_UNSUPPORTED,
                 @"unbundled registerPush completes UNSUPPORTED");
    expectStatus(invokeSync(plugin, @"registerPush", encodePushConfig(@" \u200B", nil, NO)), NV_MOD_INVALID_ARG,
                 @"invisible VAPID key");
    expectStatus(invokeSync(plugin, @"registerPush", encodePushConfig(nil, @" javascript:x", NO)), NV_MOD_INVALID_ARG,
                 @"script service worker path");
    expectStatus(invokeSync(plugin, @"registerPush", @"config"), NV_MOD_CODEC, @"non-bytes push config");
    expectStatus(invokeSync(plugin, @"unregisterPush", nil), NV_MOD_UNSUPPORTED, @"unbundled unregisterPush");
    EXPECT(invokeSync(plugin, @"currentPushRegistration", nil) == nil, @"no registration yet");
    expectStatus(invokeSync(plugin, @"listPending", nil), NV_MOD_UNSUPPORTED, @"unbundled listPending");
    expectStatus(invokeSync(plugin, @"listDelivered", nil), NV_MOD_UNSUPPORTED, @"unbundled listDelivered");
}

static void testDetachFailsPendingReplies(void) {
    NvNotificationsFlutterPlugin *plugin = [[NvNotificationsFlutterPlugin alloc] initWithChannel:nil eventChannel:nil];
    __block id pendingReply = nil;
    __block int replies = 0;
    EXPECT([plugin trackReply:^(id value) {
               pendingReply = value;
               replies += 1;
           }] != nil,
           @"pending reply tracked");
    [plugin detach];
    spinMainUntil(^BOOL { return replies > 0; });
    EXPECT(replies == 1, @"pending reply answered exactly once on detach");
    expectStatus(pendingReply, NV_MOD_NULL_HANDLE, @"pending reply fails with NV_-10");
    expectStatus(invokeSync(plugin, @"checkPermission", nil), NV_MOD_NULL_HANDLE, @"calls after detach");
    __block int lateReplies = 0;
    EXPECT([plugin trackReply:^(id value) {
               (void)value;
               lateReplies += 1;
           }] == nil && lateReplies == 1,
           @"tracking after detach replies NV_-10 immediately");
}

/* `NvNotificationsFlutterPlugin` APNs class methods (what a macOS `FlutterAppDelegate` calls) reach
 * every live plugin host through the shared core; the token is process-global, so this runs last. */
static void testApnsForwarding(void) {
    NvNotificationsFlutterPlugin *plugin = [[NvNotificationsFlutterPlugin alloc] initWithChannel:nil eventChannel:nil];
    NSMutableArray *streamed = [NSMutableArray array];
    EXPECT([plugin.eventBox onListenWithArguments:nil
                                        eventSink:^(id event) {
                                            [streamed addObject:event];
                                        }] == nil,
           @"listen for APNs events");

    /* Absent, empty, oversized, and failed registrations are tolerated and emit nothing. */
    [NvNotificationsFlutterPlugin didRegisterForRemoteNotificationsWithDeviceToken:nil];
    [NvNotificationsFlutterPlugin didRegisterForRemoteNotificationsWithDeviceToken:[NSData data]];
    NSMutableData *oversized = [NSMutableData dataWithLength:NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES / 2u + 1u];
    [NvNotificationsFlutterPlugin didRegisterForRemoteNotificationsWithDeviceToken:oversized];
    /* Wrong-typed objects (e.g. bridged from Swift `Any`) are rejected, not messaged. */
    [NvNotificationsFlutterPlugin didRegisterForRemoteNotificationsWithDeviceToken:(NSData *)@"0abc00ff"];
    [NvNotificationsFlutterPlugin didFailToRegisterForRemoteNotificationsWithError:(NSError *)@[ @1 ]];
    [NvNotificationsFlutterPlugin didFailToRegisterForRemoteNotificationsWithError:nil];
    [NvNotificationsFlutterPlugin
        didFailToRegisterForRemoteNotificationsWithError:[NSError errorWithDomain:NSCocoaErrorDomain code:3000 userInfo:nil]];
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
    EXPECT(streamed.count == 0u, @"invalid tokens and failures stream nothing");
    EXPECT(invokeSync(plugin, @"currentPushRegistration", nil) == nil, @"invalid tokens are not retained");

    const uint8_t raw[4] = {0x0Au, 0xBCu, 0x00u, 0xFFu};
    NSData *token = [NSData dataWithBytes:raw length:sizeof(raw)];
    [NvNotificationsFlutterPlugin didRegisterForRemoteNotificationsWithDeviceToken:token];
    spinMainUntil(^BOOL { return streamed.count >= 1u; });
    EXPECT(streamed.count == 1u && [streamed[0][0] isEqual:@"pushTokenChanged"], @"token streams pushTokenChanged");
    if (streamed.count == 1u) {
        NvHybridPushRegistrationView reg;
        FlutterStandardTypedData *wire = streamed[0][1];
        EXPECT(nv_hybrid_notifications_decode_push_registration_exact(wire.data.bytes, wire.data.length, &reg) &&
                   reg.transport == NV_HYBRID_PUSH_TRANSPORT_KIND_APNS && reg.token.len == 8u &&
                   memcmp(reg.token.ptr, "0abc00ff", 8u) == 0,
               @"token is lowercase hex APNs registration");
    }
    [NvNotificationsFlutterPlugin didRegisterForRemoteNotificationsWithDeviceToken:token];
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
    EXPECT(streamed.count == 1u, @"same token does not stream again");

    EXPECT(![NvNotificationsFlutterPlugin didReceiveRemoteNotification:nil], @"nil payload is not claimed");
    EXPECT(![NvNotificationsFlutterPlugin didReceiveRemoteNotification:@{@"aps" : @{@"alert" : @"Hi"}}],
           @"alert-only payload is left to the notification center delegate");
    EXPECT(![NvNotificationsFlutterPlugin didReceiveRemoteNotification:@{@"aps" : @"content-available"}],
           @"malformed aps is not claimed");
    EXPECT(![NvNotificationsFlutterPlugin didReceiveRemoteNotification:(NSDictionary *)@"not a dictionary"],
           @"non-dictionary payload is not claimed");
    NSDictionary *silent = @{@"aps" : @{@"content-available" : @1}, @"nv_id" : @"apns-1", @"k" : @"v"};
    EXPECT([NvNotificationsFlutterPlugin didReceiveRemoteNotification:silent], @"content-available payload is claimed");
    spinMainUntil(^BOOL { return streamed.count >= 2u; });
    EXPECT(streamed.count == 2u && [streamed[1][0] isEqual:@"pushReceived"], @"silent push streams pushReceived");
    if (streamed.count == 2u) {
        NvHybridPushMessageRecordDecodeView push;
        FlutterStandardTypedData *wire = streamed[1][1];
        EXPECT(nv_hybrid_notifications_decode_push_message_record_exact(wire.data.bytes, wire.data.length, &push) &&
                   push.id.len == 6u && memcmp(push.id.ptr, "apns-1", 6u) == 0 && push.silent,
               @"silent push wire carries the payload id");
    }
    EXPECT([invokeSync(plugin, @"pollPushMessages", nil) count] == 1u, @"forwarded push is also queued for polling");

    [plugin detach];
    NSDictionary *late = @{@"aps" : @{@"content-available" : @1}, @"nv_id" : @"late"};
    [NvNotificationsFlutterPlugin didReceiveRemoteNotification:late];
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
    EXPECT(streamed.count == 2u, @"a detached plugin streams nothing");
}

int main(int argc, const char *argv[]) {
    (void)argc;
    (void)argv;
    @autoreleasepool {
        (void)[NSApplication sharedApplication];
        EXPECT([[NvNotificationsFlutterPlugin channelName] isEqualToString:@"io.github.nativeview.notifications/host"],
               @"method channel name");
        EXPECT([[NvNotificationsFlutterPlugin eventsChannelName] isEqualToString:@"io.github.nativeview.notifications/events"],
               @"event channel name");
        EXPECT(![NvNotificationsFlutterPlugin isBundled], @"CLI test binary is detected as unbundled");

        NvNotificationsFlutterPlugin *plugin = [[NvNotificationsFlutterPlugin alloc] initWithChannel:nil eventChannel:nil];
        testCapabilitiesAndPermission(plugin);
        testRequestDecoding(plugin);
        testStrictScalarsAndConfigs(plugin);
        runEventTests(plugin.eventBox, plugin);
        [plugin detach];
        testDetachFailsPendingReplies();
        testApnsForwarding();
    }
    if (gFailures > 0) {
        fprintf(stderr, "notifications Darwin runtime tests: %d failure(s)\n", gFailures);
        return 1;
    }
    printf("notifications Darwin runtime tests passed\n");
    return 0;
}
