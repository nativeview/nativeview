#import <AppKit/AppKit.h>
#import <FlutterMacOS/FlutterMacOS.h>
#import <Foundation/Foundation.h>

#import "../Classes/Plugin.h"
#import <nv/notifications/apple/core.h>
#import <nv/notifications/nv_notifications_policy.generated.h>

static int gFailures = 0;

static void expectCond(BOOL cond, NSString *msg, int line) {
    if (!cond) {
        fprintf(stderr, "FAIL [Runtime.m:%d] %s\n", line, msg.UTF8String);
        gFailures += 1;
    }
}
#define EXPECT(cond, msg) expectCond((cond), (msg), __LINE__)

static id invokeSync(NvNotificationsFlutterPlugin *plugin, NSString *method, id args) {
    __block id output = nil;
    __block BOOL done = NO;
    FlutterMethodCall *call = [FlutterMethodCall methodCallWithMethodName:method arguments:args];
    [plugin handleMethodCall:call result:^(id res) {
        output = res;
        done = YES;
    }];
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:2.0];
    while (!done && [deadline timeIntervalSinceNow] > 0.0) {
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
    }
    EXPECT(done, ([NSString stringWithFormat:@"method %@ completed", method]));
    return output;
}

int main(int argc, const char *argv[]) {
    (void)argc;
    (void)argv;
    @autoreleasepool {
        (void)[NSApplication sharedApplication];

        EXPECT([[NvNotificationsFlutterPlugin channelName]
                   isEqualToString:@"io.github.nativeview.notifications/host"],
               @"channelName matches contract");
        EXPECT(![NvNotificationsFlutterPlugin isBundled],
               @"CLI runtime test binary is safely detected as unbundled");

        NvNotificationsFlutterPlugin *plugin = [[NvNotificationsFlutterPlugin alloc] initWithChannel:nil];

        // 1. Unbundled checkPermission succeeds with NOT_DETERMINED (0) without aborting.
        id checkRes = invokeSync(plugin, @"checkPermission", nil);
        EXPECT([checkRes isKindOfClass:[NSNumber class]] &&
                   [(NSNumber *)checkRes unsignedCharValue] == NV_NOTIFICATIONS_PERM_NOT_DETERMINED,
               @"unbundled checkPermission returns NOT_DETERMINED");

        // 2. Unbundled requestPermission returns NV_-2 (UNSUPPORTED).
        id reqPermRes = invokeSync(plugin, @"requestPermission", nil);
        EXPECT([reqPermRes isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)reqPermRes).code isEqualToString:@"NV_-2"],
               @"unbundled requestPermission returns NV_-2");

        // 3. Validation errors return NV_-4 before touching OS center.
        NSMutableString *oversizedId = [NSMutableString string];
        for (size_t i = 0; i < NV_MAX_NOTIFICATION_ID_BYTES + 1u; ++i) {
            [oversizedId appendString:@"a"];
        }
        id badIdRes = invokeSync(plugin, @"scheduleOrShow", @{
            @"id": oversizedId,
            @"title": @"Hello",
            @"body": @"World",
        });
        EXPECT([badIdRes isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)badIdRes).code isEqualToString:@"NV_-4"],
               @"oversized id rejected with NV_-4");

        NSMutableArray<NSDictionary *> *tooManyActions = [NSMutableArray array];
        for (size_t i = 0; i < NV_MAX_NOTIFICATION_ACTIONS + 1u; ++i) {
            [tooManyActions addObject:@{
                @"id": [NSString stringWithFormat:@"act-%zu", i],
                @"label": [NSString stringWithFormat:@"Act%zu", i],
            }];
        }
        id badActionsRes = invokeSync(plugin, @"scheduleOrShow", @{
            @"id": @"valid-id",
            @"title": @"Hello",
            @"body": @"World",
            @"actions": tooManyActions,
        });
        EXPECT([badActionsRes isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)badActionsRes).code isEqualToString:@"NV_-4"],
               @"actions > policy cap rejected with NV_-4");

        NSMutableString *oversizedActionId = [NSMutableString string];
        for (size_t i = 0; i < NV_MAX_NOTIFICATION_ACTION_ID_BYTES + 1u; ++i) [oversizedActionId appendString:@"i"];
        NSArray<NSArray *> *invalidActionLists = @[
            @[ @"Open" ],                                                    // legacy string entry
            @[ @{@"label": @"Open"} ],                                      // missing id
            @[ @{@"id": @"", @"label": @"Open"} ],                          // empty id
            @[ @{@"id": @"has space", @"label": @"Open"} ],                 // whitespace id
            @[ @{@"id": oversizedActionId, @"label": @"Open"} ],            // oversized id
            @[ @{@"id": @"dup", @"label": @"One"}, @{@"id": @"dup", @"label": @"Two"} ],
            @[ @{@"id": @"blank", @"label": @" \u200B "} ],                 // invisible label
            @[ @{@"id": @"k", @"label": @"Open", @"kind": @2} ],            // unknown kind
            @[ @{@"id": @"k", @"label": @"Open", @"kind": @YES} ],          // boolean kind
            @[ @{@"id": @"f", @"label": @"Open", @"foreground": @1} ],      // non-boolean flag
            @[ @{@"id": @"b", @"label": @"Open", @"kind": @0, @"inputPlaceholder": @"x"} ],
            @[ @{@"id": @"t", @"label": @"Reply", @"kind": @1, @"submitLabel": @3} ],
        ];
        for (NSArray *actions in invalidActionLists) {
            id res = invokeSync(plugin, @"scheduleOrShow", @{
                @"id": @"valid-id", @"title": @"Hello", @"actions": actions,
            });
            EXPECT([res isKindOfClass:[FlutterError class]] &&
                       [((FlutterError *)res).code isEqualToString:@"NV_-4"],
                   @"invalid action entry rejected with NV_-4");
        }
        id badActionsType = invokeSync(plugin, @"scheduleOrShow", @{
            @"id": @"valid-id", @"title": @"Hello", @"actions": @{@"id": @"a"},
        });
        EXPECT([badActionsType isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)badActionsType).code isEqualToString:@"NV_-4"],
               @"non-list actions rejected with NV_-4");

        id badUrgencyBool = invokeSync(plugin, @"scheduleOrShow", @{
            @"id": @"valid-id",
            @"title": @"Hello",
            @"urgency": @YES,
        });
        EXPECT([badUrgencyBool isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)badUrgencyBool).code isEqualToString:@"NV_-4"],
               @"boolean urgency rejected with NV_-4");

        // Policy byte caps for title, body, subtitle, tag, and action labels.
        NSMutableString *oversizedTitle = [NSMutableString string];
        for (size_t i = 0; i < NV_MAX_NOTIFICATION_TITLE_BYTES + 1u; ++i) [oversizedTitle appendString:@"t"];
        id badTitleRes = invokeSync(plugin, @"scheduleOrShow", @{@"id": @"ok", @"title": oversizedTitle});
        EXPECT([badTitleRes isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)badTitleRes).code isEqualToString:@"NV_-4"],
               @"oversized title rejected with NV_-4");

        NSMutableString *oversizedBody = [NSMutableString string];
        for (size_t i = 0; i < NV_MAX_NOTIFICATION_BODY_BYTES + 1u; ++i) [oversizedBody appendString:@"b"];
        id badBodyRes = invokeSync(plugin, @"scheduleOrShow", @{@"id": @"ok", @"title": @"Hi", @"body": oversizedBody});
        EXPECT([badBodyRes isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)badBodyRes).code isEqualToString:@"NV_-4"],
               @"oversized body rejected with NV_-4");

        NSMutableString *oversizedLabel = [NSMutableString string];
        for (size_t i = 0; i < NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES + 1u; ++i) [oversizedLabel appendString:@"a"];
        id badLabelRes = invokeSync(plugin, @"scheduleOrShow", @{
            @"id": @"ok", @"title": @"Hi", @"actions": @[ @{@"id": @"long", @"label": oversizedLabel} ]
        });
        EXPECT([badLabelRes isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)badLabelRes).code isEqualToString:@"NV_-4"],
               @"oversized action label rejected with NV_-4");

        // Invalid OS event IDs are filtered on ingress before entering event ring.
        [plugin recordEventKind:NV_NOTIFICATIONS_EVENT_CLICKED id:@"bad id with space" actionIndex:0u];
        [plugin recordEventKind:NV_NOTIFICATIONS_EVENT_CLICKED id:@"bidi\u202Eid" actionIndex:0u];
        EXPECT(((NSArray *)invokeSync(plugin, @"pollEvents", nil)).count == 0u,
               @"invalid event IDs filtered on ingress");

        // 4. Valid scheduleOrShow, cancelNotification, cancelAll in unbundled binary return NV_-2.
        id showRes = invokeSync(plugin, @"scheduleOrShow", @{
            @"id": @"deploy-1",
            @"title": @"Deploy Complete",
            @"body": @"All green",
            @"subtitle": @"Prod",
            @"tag": @"deploys",
            @"urgency": @(NV_NOTIFICATIONS_URGENCY_CRITICAL),
            @"silent": @NO,
            @"actions": @[
                @{@"id": @"open", @"label": @"Open", @"kind": @0, @"destructive": @NO, @"foreground": @YES,
                  @"inputPlaceholder": [NSNull null], @"submitLabel": [NSNull null]},
                @{@"id": @"reply", @"label": @"Reply", @"kind": @1, @"destructive": @NO, @"foreground": @NO,
                  @"inputPlaceholder": @"Message", @"submitLabel": @"Send"},
            ],
        });
        EXPECT([showRes isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)showRes).code isEqualToString:@"NV_-2"],
               @"unbundled scheduleOrShow returns NV_-2");

        id cancelBadRes = invokeSync(plugin, @"cancelNotification", @{@"id": @"has space"});
        EXPECT([cancelBadRes isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)cancelBadRes).code isEqualToString:@"NV_-4"],
               @"whitespace cancelNotification id rejected with NV_-4");

        id cancelRes = invokeSync(plugin, @"cancelNotification", @{@"id": @"deploy-1"});
        EXPECT([cancelRes isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)cancelRes).code isEqualToString:@"NV_-2"],
               @"unbundled cancelNotification returns NV_-2");

        id cancelAllRes = invokeSync(plugin, @"cancelAll", nil);
        EXPECT([cancelAllRes isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)cancelAllRes).code isEqualToString:@"NV_-2"],
               @"unbundled cancelAll returns NV_-2");

        // 5. Event ring FIFO drain & bounded overflow eviction at NV_MAX_NOTIFICATION_PENDING_EVENTS.
        NSArray *initialEvents = invokeSync(plugin, @"pollEvents", nil);
        EXPECT([initialEvents isKindOfClass:[NSArray class]] && initialEvents.count == 0u,
               @"initial pollEvents is empty");

        [plugin recordEventKind:NV_NOTIFICATIONS_EVENT_CLICKED id:@"n-1" actionIndex:NV_NOTIFICATIONS_NO_ACTION_INDEX];
        [plugin recordEventKind:NV_NOTIFICATIONS_EVENT_CLICKED id:@"n-2" actionIndex:1u];
        [plugin recordEventKind:NV_NOTIFICATIONS_EVENT_DISMISSED id:@"n-3" actionIndex:NV_NOTIFICATIONS_NO_ACTION_INDEX];
        NSArray *drained = invokeSync(plugin, @"pollEvents", nil);
        EXPECT(drained.count == 3u, @"pollEvents returns 3 queued events");
        EXPECT([drained[0][@"id"] isEqualToString:@"n-1"] && drained[0][@"actionIndex"] == [NSNull null],
               @"body click has null actionIndex");
        EXPECT([drained[1][@"id"] isEqualToString:@"n-2"] && [drained[1][@"actionIndex"] isEqual:@1],
               @"action click preserves actionIndex=1");
        EXPECT([drained[2][@"id"] isEqualToString:@"n-3"] &&
                   [drained[2][@"kind"] isEqual:@(NV_NOTIFICATIONS_EVENT_DISMISSED)],
               @"dismiss event preserved");
        NSArray *afterDrain = invokeSync(plugin, @"pollEvents", nil);
        EXPECT(afterDrain.count == 0u, @"pollEvents drains atomically");

        for (size_t i = 0; i < NV_MAX_NOTIFICATION_PENDING_EVENTS + 5u; ++i) {
            [plugin recordEventKind:NV_NOTIFICATIONS_EVENT_DISMISSED
                                 id:[NSString stringWithFormat:@"ev-%zu", i]
                        actionIndex:NV_NOTIFICATIONS_NO_ACTION_INDEX];
        }
        NSArray *capped = invokeSync(plugin, @"pollEvents", nil);
        EXPECT(capped.count == (NSUInteger)NV_MAX_NOTIFICATION_PENDING_EVENTS,
               @"event ring capped at NV_MAX_NOTIFICATION_PENDING_EVENTS");
        EXPECT([capped.firstObject[@"id"] isEqualToString:@"ev-5"],
               @"oldest 5 events evicted on overflow");

        // 6. Unknown method returns FlutterMethodNotImplemented.
        id unimpl = invokeSync(plugin, @"nonExistentMethod", nil);
        EXPECT(unimpl == FlutterMethodNotImplemented,
               @"unknown method returns FlutterMethodNotImplemented");

        // 7. Pending requestPermission FlutterResult fails with NV_-10 on detach (P1-6),
        // and concurrent handleMethodCall vs detach completes safely (P0-2).
        __block id pendingPermResult = nil;
        __block int pendingPermCount = 0;
        [plugin registerPendingPermissionForTesting:^(id res) {
            pendingPermResult = res;
            pendingPermCount += 1;
        }];

        // Concurrent checkPermission calls while detaching must never UAF `_core`.
        dispatch_group_t grp = dispatch_group_create();
        for (int i = 0; i < 8; ++i) {
            dispatch_group_async(grp, dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
                FlutterMethodCall *c = [FlutterMethodCall methodCallWithMethodName:@"checkPermission" arguments:nil];
                [plugin handleMethodCall:c result:^(id res) { (void)res; }];
            });
        }

        [plugin detach];
        [plugin detach]; // idempotent
        dispatch_group_wait(grp, DISPATCH_TIME_FOREVER);

        NSDate *permDeadline = [NSDate dateWithTimeIntervalSinceNow:2.0];
        while (pendingPermCount == 0 && [permDeadline timeIntervalSinceNow] > 0.0) {
            [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
        }
        EXPECT(pendingPermCount == 1 && [pendingPermResult isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)pendingPermResult).code isEqualToString:@"NV_-10"],
               @"detach fails pending requestPermission result once with NV_-10");

        id detachedRes = invokeSync(plugin, @"checkPermission", nil);
        EXPECT([detachedRes isKindOfClass:[FlutterError class]] &&
                   [((FlutterError *)detachedRes).code isEqualToString:@"NV_-10"],
               @"detached plugin returns NV_-10");

        if (gFailures > 0) {
            fprintf(stderr, "NotificationsDarwinRuntimeTests: %d failure(s)\n", gFailures);
            return 1;
        }
        printf("NotificationsDarwinRuntimeTests: ALL PASSED\n");
        return 0;
    }
}
