#import "Plugin.h"

#import "Events.h"
#import "Request.h"
#import "Wire.h"

#import <pthread.h>

#if !__has_feature(objc_arc)
#error "Plugin.m requires ARC (-fobjc-arc)"
#endif

static NSString *const kNvNotificationsChannelName = @"io.github.nativeview.notifications/host";

static void nvRunOnMain(dispatch_block_t work) {
    if ([NSThread isMainThread]) {
        work();
    } else {
        dispatch_async(dispatch_get_main_queue(), work);
    }
}

@class NvNotificationsFlutterPlugin;

/** One in-flight async core call (`requestPermission` / `registerPush`) awaiting its callback. */
@interface NvNotificationsPendingReply : NSObject
@property(nonatomic, weak) NvNotificationsFlutterPlugin *plugin;
@property(nonatomic, copy, nullable) FlutterResult result;
@end

@implementation NvNotificationsPendingReply
@end

@interface NvNotificationsFlutterPlugin () {
    pthread_mutex_t _stateLock;
    pthread_cond_t _stateCond;
    NvNotificationsAppleHost *_core;
    NSUInteger _inFlightCalls;
    BOOL _detached;
    NSMutableSet<NvNotificationsPendingReply *> *_pending;
    /* Serial queue for core calls: they block until `UNUserNotificationCenter` completes (so errors
     * and ordering are real) and must never run on the Flutter platform (main) thread. */
    dispatch_queue_t _workQueue;
}
@property(nonatomic, strong, nullable) FlutterMethodChannel *channel;
@property(nonatomic, strong, nullable) FlutterEventChannel *eventChannel;
@property(nonatomic, strong) NvNotificationsEventBox *eventBox;
- (nullable FlutterResult)takeReply:(NvNotificationsPendingReply *)reply;
@end

static void nvFinishReply(NvNotificationsPendingReply *reply, id value) {
    NvNotificationsFlutterPlugin *plugin = reply.plugin;
    FlutterResult result = plugin != nil ? [plugin takeReply:reply] : nil;
    if (result != nil) nvRunOnMain(^{ result(value); });
}

static void nvPermissionDone(void *ctx, int32_t status, uint8_t permission) {
    if (ctx == NULL) return;
    @autoreleasepool {
        NvNotificationsPendingReply *reply = (NvNotificationsPendingReply *)CFBridgingRelease(ctx);
        nvFinishReply(reply, status == NV_NOTIFICATIONS_APPLE_OK
                                 ? (id)@(permission)
                                 : nvFlutterError(status, @"Apple notifications requestPermission failed"));
    }
}

static void nvRegisterDone(void *ctx, int32_t status, NvNotificationsAppleStr tokenHex, uint8_t sandbox) {
    if (ctx == NULL) return;
    @autoreleasepool {
        NvNotificationsPendingReply *reply = (NvNotificationsPendingReply *)CFBridgingRelease(ctx);
        FlutterStandardTypedData *registration =
            status == NV_NOTIFICATIONS_APPLE_OK ? nvEncodeApnsRegistration(tokenHex, sandbox) : nil;
        if (registration != nil) {
            [reply.plugin.eventBox storeRegistration:registration];
            nvFinishReply(reply, registration);
        } else {
            int32_t failure = status == NV_NOTIFICATIONS_APPLE_OK ? NV_NOTIFICATIONS_APPLE_IO_ERROR : status;
            nvFinishReply(reply, nvFlutterError(failure, @"Apple notifications registerPush failed"));
        }
    }
}

static void nvCollectPending(void *ctx, const NvNotificationsApplePending *pending) {
    if (ctx == NULL || pending == NULL || !nv_notif_validate_id(pending->id.ptr, pending->id.len)) return;
    NvHybridPendingNotificationInfoView view;
    memset(&view, 0, sizeof(view));
    view.id = nvWireStr(pending->id);
    view.title = nvWireStr(pending->title);
    view.has_channel_id = nvKeepIf(pending->channel_id, nv_notif_validate_channel_id, &view.channel_id);
    view.has_next_fire_unix_ms = pending->next_fire_unix_ms >= 0;
    view.next_fire_unix_ms = view.has_next_fire_unix_ms ? pending->next_fire_unix_ms : 0;
    view.repeats = pending->repeats != 0u;
    NvC11WireWriter writer;
    nv_c11_writer_init(&writer);
    FlutterStandardTypedData *item =
        nvFinishWire(&writer, nv_hybrid_notifications_encode_pending_notification_info(&writer, &view));
    if (item != nil) [(__bridge NSMutableArray *)ctx addObject:item];
}

static void nvCollectDelivered(void *ctx, NvNotificationsAppleStr notificationId) {
    if (ctx == NULL || !nv_notif_validate_id(notificationId.ptr, notificationId.len)) return;
    NSString *value = [[NSString alloc] initWithBytes:notificationId.ptr
                                               length:notificationId.len
                                             encoding:NSUTF8StringEncoding];
    if (value != nil) [(__bridge NSMutableArray *)ctx addObject:value];
}

static FlutterStandardTypedData *nvEncodeCapabilities(void) {
    NvNotificationsAppleCapabilities caps;
    nv_notifications_apple_capabilities(&caps);
    NvHybridNotificationsCapabilitiesView view;
    memset(&view, 0, sizeof(view));
    view.supports_scheduling = caps.supports_scheduling != 0u;
    view.supports_repeating_schedule = caps.supports_repeating_schedule != 0u;
    view.supports_action_buttons = caps.supports_action_buttons != 0u;
    view.supports_inline_reply = caps.supports_inline_reply != 0u;
    view.supports_attachments = caps.supports_attachments != 0u;
    view.supports_app_badge = caps.supports_app_badge != 0u;
    view.supports_remote_push = caps.supports_remote_push != 0u;
    view.supports_silent_push = caps.supports_silent_push != 0u;
    view.supports_foreground_policy = caps.supports_foreground_policy != 0u;
    view.max_actions = caps.max_actions;
    view.max_attachments = caps.max_attachments;
    view.push_transport = caps.push_transport;
    NvC11WireWriter writer;
    nv_c11_writer_init(&writer);
    return nvFinishWire(&writer, nv_hybrid_notifications_encode_notifications_capabilities(&writer, &view));
}

/** Replies with `nil` on `OK`, `NV_<status>` otherwise. */
static void nvReplyStatus(FlutterResult result, int32_t status, NSString *method) {
    result(status == NV_NOTIFICATIONS_APPLE_OK
               ? nil
               : nvFlutterError(status, [NSString stringWithFormat:@"Apple notifications %@ failed", method]));
}

@implementation NvNotificationsFlutterPlugin

+ (NSString *)channelName {
    return kNvNotificationsChannelName;
}

+ (NSString *)eventsChannelName {
    return kNvNotificationsEventsChannelName;
}

+ (BOOL)isBundled {
    return nv_notifications_apple_is_bundled() != 0u;
}

+ (void)didRegisterForRemoteNotificationsWithDeviceToken:(NSData *)deviceToken {
    /* Anything but bytes (a bridged Swift value of the wrong type) fails pending registrations. */
    if (![deviceToken isKindOfClass:[NSData class]]) {
        nv_notifications_apple_push_did_register(NULL, 0u);
        return;
    }
    nv_notifications_apple_push_did_register((const uint8_t *)deviceToken.bytes, (size_t)deviceToken.length);
}

+ (void)didFailToRegisterForRemoteNotificationsWithError:(NSError *)error {
    nv_notifications_apple_push_did_fail([error isKindOfClass:[NSError class]] ? (int32_t)error.code : 0);
}

+ (BOOL)didReceiveRemoteNotification:(NSDictionary *)userInfo {
    return nv_notifications_apple_push_did_receive(userInfo) != 0u;
}

+ (void)registerWithRegistrar:(NSObject<FlutterPluginRegistrar> *)registrar {
#if TARGET_OS_IPHONE
    id<FlutterBinaryMessenger> messenger = [registrar messenger];
#else
    id<FlutterBinaryMessenger> messenger = registrar.messenger;
#endif
    FlutterMethodChannel *channel = [FlutterMethodChannel methodChannelWithName:kNvNotificationsChannelName
                                                                binaryMessenger:messenger];
    FlutterEventChannel *events = [FlutterEventChannel eventChannelWithName:kNvNotificationsEventsChannelName
                                                            binaryMessenger:messenger];
    NvNotificationsFlutterPlugin *instance = [[NvNotificationsFlutterPlugin alloc] initWithChannel:channel
                                                                                       eventChannel:events];
    [registrar addMethodCallDelegate:instance channel:channel];
#if TARGET_OS_IPHONE
    /* APNs token / remote push callbacks reach the core through the Flutter app delegate. */
    [registrar addApplicationDelegate:instance];
#endif
}

- (BOOL)isDetached {
    pthread_mutex_lock(&_stateLock);
    BOOL detached = _detached;
    pthread_mutex_unlock(&_stateLock);
    return detached;
}

#if TARGET_OS_IPHONE
/* A detached instance (engine gone) stays registered as an app delegate: it must neither forward
 * callbacks to the shared core nor claim remote pushes another engine's plugin should handle. */
- (void)application:(UIApplication *)application
    didRegisterForRemoteNotificationsWithDeviceToken:(NSData *)deviceToken {
    (void)application;
    if ([self isDetached]) return;
    [NvNotificationsFlutterPlugin didRegisterForRemoteNotificationsWithDeviceToken:deviceToken];
}

- (void)application:(UIApplication *)application
    didFailToRegisterForRemoteNotificationsWithError:(NSError *)error {
    (void)application;
    if ([self isDetached]) return;
    [NvNotificationsFlutterPlugin didFailToRegisterForRemoteNotificationsWithError:error];
}

- (BOOL)application:(UIApplication *)application
    didReceiveRemoteNotification:(NSDictionary *)userInfo
          fetchCompletionHandler:(void (^)(UIBackgroundFetchResult result))completionHandler {
    (void)application;
    /* Claim (and complete) only payloads the core turned into a `pushReceived` event. */
    if ([self isDetached] || ![NvNotificationsFlutterPlugin didReceiveRemoteNotification:userInfo]) return NO;
    completionHandler(UIBackgroundFetchResultNewData);
    return YES;
}
#endif

- (instancetype)init {
    return [self initWithChannel:nil eventChannel:nil];
}

- (instancetype)initWithChannel:(FlutterMethodChannel *)channel eventChannel:(FlutterEventChannel *)eventChannel {
    self = [super init];
    if (self != nil) {
        pthread_mutex_init(&_stateLock, NULL);
        pthread_cond_init(&_stateCond, NULL);
        _pending = [NSMutableSet set];
        _workQueue = dispatch_queue_create("io.github.nativeview.notifications.flutter", DISPATCH_QUEUE_SERIAL);
        _eventBox = [[NvNotificationsEventBox alloc] init];
        _channel = channel;
        _eventChannel = eventChannel;
        NvNotificationsAppleCallbacks callbacks = [_eventBox coreCallbacks];
        _core = nv_notifications_apple_create(&callbacks);
        [eventChannel setStreamHandler:_eventBox];
    }
    return self;
}

- (void)dealloc {
    [self detach];
    pthread_cond_destroy(&_stateCond);
    pthread_mutex_destroy(&_stateLock);
}

- (void)detachFromEngineForRegistrar:(NSObject<FlutterPluginRegistrar> *)registrar {
    (void)registrar;
    [self detach];
}

- (void)detach {
    NvNotificationsAppleHost *core = NULL;
    NSMutableArray<FlutterResult> *orphaned = [NSMutableArray array];
    pthread_mutex_lock(&_stateLock);
    _detached = YES;
    core = _core;
    _core = NULL;
    while (_inFlightCalls > 0u) pthread_cond_wait(&_stateCond, &_stateLock);
    for (NvNotificationsPendingReply *reply in _pending) {
        if (reply.result != nil) [orphaned addObject:reply.result];
        reply.result = nil;
    }
    [_pending removeAllObjects];
    FlutterMethodChannel *channel = _channel;
    FlutterEventChannel *eventChannel = _eventChannel;
    _channel = nil;
    _eventChannel = nil;
    pthread_mutex_unlock(&_stateLock);

    [_eventBox close];
    /* Blocks until in-flight core callbacks return; pending `register_push` complete first. */
    if (core != NULL) nv_notifications_apple_destroy(core);
    if (channel != nil || eventChannel != nil || orphaned.count > 0u) {
        nvRunOnMain(^{
            [channel setMethodCallHandler:nil];
            [eventChannel setStreamHandler:nil];
            for (FlutterResult result in orphaned) {
                result(nvFlutterError(NV_MOD_NULL_HANDLE, @"Notifications plugin detached"));
            }
        });
    }
}

- (nullable FlutterResult)takeReply:(NvNotificationsPendingReply *)reply {
    pthread_mutex_lock(&_stateLock);
    FlutterResult result = reply.result;
    reply.result = nil;
    [_pending removeObject:reply];
    pthread_mutex_unlock(&_stateLock);
    return result;
}

/** Tracks `result` for an async core call; nil (after replying `NV_-10`) once detached. */
- (nullable NvNotificationsPendingReply *)trackReply:(FlutterResult)result {
    NvNotificationsPendingReply *reply = [[NvNotificationsPendingReply alloc] init];
    reply.plugin = self;
    reply.result = result;
    pthread_mutex_lock(&_stateLock);
    BOOL detached = _detached;
    if (!detached) [_pending addObject:reply];
    pthread_mutex_unlock(&_stateLock);
    if (!detached) return reply;
    result(nvFlutterError(NV_MOD_NULL_HANDLE, @"Notifications plugin detached"));
    return nil;
}

- (void)handleMethodCall:(FlutterMethodCall *)call result:(FlutterResult)result {
    NvNotificationsAppleHost *core = NULL;
    pthread_mutex_lock(&_stateLock);
    if (!_detached && _core != NULL) {
        core = _core;
        _inFlightCalls += 1u;
    }
    pthread_mutex_unlock(&_stateLock);
    if (core == NULL) {
        result(nvFlutterError(NV_MOD_NULL_HANDLE, @"Notifications plugin detached"));
        return;
    }
    FlutterResult replyOnMain = ^(id value) {
        nvRunOnMain(^{ result(value); });
    };
    NSString *method = call.method;
    id args = call.arguments;
    dispatch_async(_workQueue, ^{
        @try {
            [self dispatch:method arguments:args core:core result:replyOnMain];
        } @finally {
            pthread_mutex_lock(&self->_stateLock);
            self->_inFlightCalls -= 1u;
            pthread_cond_broadcast(&self->_stateCond);
            pthread_mutex_unlock(&self->_stateLock);
        }
    });
}

- (void)dispatch:(NSString *)method
       arguments:(id)args
            core:(NvNotificationsAppleHost *)core
          result:(FlutterResult)result {
    if ([method isEqualToString:@"capabilities"]) {
        result(nvEncodeCapabilities());
    } else if ([method isEqualToString:@"checkPermission"]) {
        uint8_t permission = NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
        int32_t rc = nv_notifications_apple_check_permission(core, &permission);
        result(rc == NV_NOTIFICATIONS_APPLE_OK ? (id)@(permission)
                                               : nvFlutterError(rc, @"Apple notifications checkPermission failed"));
    } else if ([method isEqualToString:@"requestPermission"]) {
        NvNotificationsPendingReply *reply = [self trackReply:result];
        if (reply != nil) {
            nv_notifications_apple_request_permission(core, nvPermissionDone, (void *)CFBridgingRetain(reply));
        }
    } else if ([method isEqualToString:@"scheduleOrShow"]) {
        nvReplyStatus(result, nvShowWireRequest(core, args), method);
    } else if ([method isEqualToString:@"cancelNotification"]) {
        NSData *notificationId = [args isKindOfClass:[NSString class]]
                                     ? [(NSString *)args dataUsingEncoding:NSUTF8StringEncoding]
                                     : nil;
        int32_t rc = notificationId == nil
                         ? NV_NOTIFICATIONS_APPLE_INVALID_ARG
                         : nv_notifications_apple_cancel(core, notificationId.bytes, notificationId.length);
        nvReplyStatus(result, rc, method);
    } else if ([method isEqualToString:@"cancelAll"] || [method isEqualToString:@"cancelAllPackage"]) {
        nvReplyStatus(result, nv_notifications_apple_cancel_all(core), method);
    } else if ([method isEqualToString:@"listPending"]) {
        NSMutableArray<FlutterStandardTypedData *> *items = [NSMutableArray array];
        int32_t rc = nv_notifications_apple_list_pending(core, nvCollectPending, (__bridge void *)items);
        result(rc == NV_NOTIFICATIONS_APPLE_OK ? (id)items : nvFlutterError(rc, @"Apple notifications listPending failed"));
    } else if ([method isEqualToString:@"listDelivered"]) {
        NSMutableArray<NSString *> *ids = [NSMutableArray array];
        int32_t rc = nv_notifications_apple_list_delivered(core, nvCollectDelivered, (__bridge void *)ids);
        result(rc == NV_NOTIFICATIONS_APPLE_OK ? (id)ids : nvFlutterError(rc, @"Apple notifications listDelivered failed"));
    } else if ([method isEqualToString:@"upsertChannel"] || [method isEqualToString:@"deleteChannel"]) {
        int32_t rc = [method isEqualToString:@"upsertChannel"] ? nvCheckWireChannel(args) : nvCheckChannelId(args);
        result(nvFlutterError(rc, rc == NV_NOTIFICATIONS_APPLE_UNSUPPORTED
                                      ? @"Apple platforms have no notification channels"
                                      : @"invalid notification channel"));
    } else if ([method isEqualToString:@"setBadgeCount"]) {
        bool present = false;
        uint32_t count = 0u;
        /* Counts above `INT32_MAX` saturate (the largest badge `NSInteger`-backed APIs accept). */
        int32_t rc = nvParseOptionalU32(args, &present, &count)
                         ? nv_notifications_apple_set_badge_count(core, present ? 1u : 0u, MIN(count, (uint32_t)INT32_MAX))
                         : NV_NOTIFICATIONS_APPLE_INVALID_ARG;
        nvReplyStatus(result, rc, method);
    } else if ([method isEqualToString:@"setForegroundPresentation"]) {
        nvReplyStatus(result, nvSetWirePresentation(core, args), method);
    } else if ([method isEqualToString:@"registerPush"]) {
        uint8_t provisional = 0u;
        int32_t rc = nvParseWirePushConfig(args, &provisional);
        if (rc != NV_NOTIFICATIONS_APPLE_OK) {
            nvReplyStatus(result, rc, method);
            return;
        }
        NvNotificationsPendingReply *reply = [self trackReply:result];
        if (reply != nil) {
            nv_notifications_apple_register_push(core, provisional, nvRegisterDone, (void *)CFBridgingRetain(reply));
        }
    } else if ([method isEqualToString:@"unregisterPush"]) {
        int32_t rc = nv_notifications_apple_unregister_push(core);
        if (rc == NV_NOTIFICATIONS_APPLE_OK) [_eventBox clearRegistration];
        nvReplyStatus(result, rc, method);
    } else if ([method isEqualToString:@"currentPushRegistration"]) {
        result([_eventBox currentRegistration]);
    } else if ([method isEqualToString:@"pollEvents"]) {
        result([_eventBox drainEvents]);
    } else if ([method isEqualToString:@"pollPushMessages"]) {
        result([_eventBox drainPushMessages]);
    } else {
        result(FlutterMethodNotImplemented);
    }
}

@end
