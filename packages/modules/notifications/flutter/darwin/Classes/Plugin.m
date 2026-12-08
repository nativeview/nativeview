#import "Plugin.h"

#import <nv/notifications/apple/core.h>
#import <nv/notifications/nv_notifications_policy.generated.h>
#import <nv/notifications/validation.h>

#import <os/lock.h>
#import <pthread.h>
#import <stdlib.h>
#import <string.h>

#if !__has_feature(objc_arc)
#error "Plugin.m requires ARC (-fobjc-arc)"
#endif

static NSString *const kNvNotificationsChannelName = @"io.github.nativeview.notifications/host";
static const int32_t kNvStatusInvalidArg = NV_NOTIFICATIONS_APPLE_INVALID_ARG;
static const int32_t kNvStatusNullHandle = -10;

static BOOL nvIsBooleanNumber(id value) {
    return [value isKindOfClass:[NSNumber class]] &&
           CFGetTypeID((__bridge CFTypeRef)value) == CFBooleanGetTypeID();
}

static NSData *nvUtf8DataStrict(NSString *str) {
    if (str == nil) return nil;
    return [str dataUsingEncoding:NSUTF8StringEncoding allowLossyConversion:NO];
}

static BOOL nvIsValidIdentifier(NSString *value, size_t maxBytes) {
    NSData *utf8 = nvUtf8DataStrict(value);
    if (utf8 == nil) return NO;
    return nv_notif_validate_identifier((const uint8_t *)utf8.bytes, (size_t)utf8.length, maxBytes) != 0;
}

static NSData *nvValidateAndSanitizeText(
    NSString *value,
    size_t maxBytes,
    BOOL requireVisible,
    BOOL allowBodyBreaks) {
    NSData *utf8 = nvUtf8DataStrict(value);
    if (utf8 == nil) return nil;
    const uint8_t *src = utf8.length > 0u ? (const uint8_t *)utf8.bytes : NULL;
    size_t srcLen = (size_t)utf8.length;
    if (!nv_notif_validate_text(src, srcLen, maxBytes, requireVisible ? 1 : 0)) {
        return nil;
    }
    if (srcLen == 0u) return [NSData data];
    NSMutableData *out = [NSMutableData dataWithLength:srcLen];
    size_t outLen = 0u;
    int ok = allowBodyBreaks
                 ? nv_notif_sanitize_body(src, srcLen, (uint8_t *)out.mutableBytes, srcLen, &outLen)
                 : nv_notif_sanitize_single_line(src, srcLen, (uint8_t *)out.mutableBytes, srcLen, &outLen);
    if (!ok) return nil;
    out.length = (NSUInteger)outLen;
    return out;
}

static FlutterError *nvMakeError(int32_t status, NSString *message) {
    return [FlutterError errorWithCode:[NSString stringWithFormat:@"NV_%d", status]
                               message:message
                               details:nil];
}

static void nvRunOnMain(void (^work)(void)) {
    if ([NSThread isMainThread]) {
        work();
    } else {
        dispatch_async(dispatch_get_main_queue(), work);
    }
}

@interface NvNotificationsEventBox : NSObject {
    os_unfair_lock _lock;
    NSMutableArray<NSDictionary<NSString *, id> *> *_events;
}
- (void)pushKind:(uint8_t)kind id:(NSString *)notificationId actionIndex:(uint32_t)actionIndex;
- (NSArray<NSDictionary<NSString *, id> *> *)drain;
@end

@implementation NvNotificationsEventBox

- (instancetype)init {
    self = [super init];
    if (self != nil) {
        _lock = OS_UNFAIR_LOCK_INIT;
        _events = [NSMutableArray array];
    }
    return self;
}

- (void)pushKind:(uint8_t)kind id:(NSString *)notificationId actionIndex:(uint32_t)actionIndex {
    if (!nvIsValidIdentifier(notificationId, (size_t)NV_MAX_NOTIFICATION_ID_BYTES)) return;
    if (kind != NV_NOTIFICATIONS_EVENT_CLICKED && kind != NV_NOTIFICATIONS_EVENT_DISMISSED) return;
    id actionVal = (kind == NV_NOTIFICATIONS_EVENT_CLICKED &&
                    actionIndex != NV_NOTIFICATIONS_NO_ACTION_INDEX &&
                    actionIndex < (uint32_t)NV_MAX_NOTIFICATION_ACTION_LABELS)
                       ? @(actionIndex)
                       : [NSNull null];
    NSDictionary<NSString *, id> *record = @{
        @"kind": @(kind),
        @"id": [notificationId copy],
        @"actionIndex": actionVal,
    };
    os_unfair_lock_lock(&_lock);
    NSUInteger cap = (NSUInteger)NV_MAX_NOTIFICATION_PENDING_EVENTS;
    if (cap > 0u && _events.count >= cap) {
        NSUInteger overflow = _events.count - cap + 1u;
        [_events removeObjectsInRange:NSMakeRange(0u, overflow)];
    }
    [_events addObject:record];
    os_unfair_lock_unlock(&_lock);
}

- (NSArray<NSDictionary<NSString *, id> *> *)drain {
    os_unfair_lock_lock(&_lock);
    NSArray<NSDictionary<NSString *, id> *> *out = [_events copy];
    [_events removeAllObjects];
    os_unfair_lock_unlock(&_lock);
    return out;
}

@end

@class NvNotificationsFlutterPlugin;

@interface NvNotificationsPermBox : NSObject
@property(nonatomic, weak) NvNotificationsFlutterPlugin *plugin;
@property(nonatomic, copy) FlutterResult result;
@property(nonatomic, assign) BOOL replied;
- (instancetype)initWithPlugin:(NvNotificationsFlutterPlugin *)plugin result:(FlutterResult)result;
@end

@implementation NvNotificationsPermBox
- (instancetype)initWithPlugin:(NvNotificationsFlutterPlugin *)plugin result:(FlutterResult)result {
    self = [super init];
    if (self != nil) {
        _plugin = plugin;
        _result = [result copy];
        _replied = NO;
    }
    return self;
}
@end

@interface NvNotificationsFlutterPlugin () {
    pthread_mutex_t _stateLock;
    pthread_cond_t _stateCond;
    NvNotificationsAppleHost *_core;
    NSUInteger _inFlightCalls;
    BOOL _detached;
    NSMutableSet<NvNotificationsPermBox *> *_pendingPerms;
}
@property(nonatomic, weak) FlutterMethodChannel *channel;
@property(nonatomic, strong) NvNotificationsEventBox *eventBox;
- (void)completePendingPermBox:(NvNotificationsPermBox *)box
                        status:(int32_t)status
                    permission:(uint8_t)permission;
@end

static void nvFlutterNotificationsOnEvent(
    void *ctx,
    uint8_t kind,
    const uint8_t *idPtr,
    size_t idLen,
    uint32_t actionIndex) {
    if (ctx == NULL || !nv_notif_validate_id(idPtr, idLen)) return;
    @autoreleasepool {
        NvNotificationsEventBox *box = (__bridge NvNotificationsEventBox *)ctx;
        NSString *notifId = [[NSString alloc] initWithBytes:idPtr
                                                     length:idLen
                                                   encoding:NSUTF8StringEncoding];
        if (notifId != nil && notifId.length > 0u) {
            [box pushKind:kind id:notifId actionIndex:actionIndex];
        }
    }
}

static void nvFlutterNotificationsPermDone(void *ctx, int32_t status, uint8_t permission) {
    if (ctx == NULL) return;
    @autoreleasepool {
        NvNotificationsPermBox *box = (NvNotificationsPermBox *)CFBridgingRelease(ctx);
        NvNotificationsFlutterPlugin *plugin = box.plugin;
        if (plugin != nil) {
            [plugin completePendingPermBox:box status:status permission:permission];
        }
    }
}

@implementation NvNotificationsFlutterPlugin

+ (NSString *)channelName {
    return kNvNotificationsChannelName;
}

+ (BOOL)isBundled {
    return nv_notifications_apple_is_bundled() != 0u;
}

+ (void)registerWithRegistrar:(NSObject<FlutterPluginRegistrar> *)registrar {
#if TARGET_OS_IPHONE
    id<FlutterBinaryMessenger> messenger = [registrar messenger];
#else
    id<FlutterBinaryMessenger> messenger = registrar.messenger;
#endif
    FlutterMethodChannel *channel =
        [FlutterMethodChannel methodChannelWithName:kNvNotificationsChannelName
                                    binaryMessenger:messenger];
    NvNotificationsFlutterPlugin *instance =
        [[NvNotificationsFlutterPlugin alloc] initWithChannel:channel];
    [registrar addMethodCallDelegate:instance channel:channel];
}

- (instancetype)init {
    return [self initWithChannel:nil];
}

- (instancetype)initWithChannel:(FlutterMethodChannel * _Nullable)channel {
    self = [super init];
    if (self != nil) {
        pthread_mutex_init(&_stateLock, NULL);
        pthread_cond_init(&_stateCond, NULL);
        _channel = channel;
        _eventBox = [[NvNotificationsEventBox alloc] init];
        _pendingPerms = [NSMutableSet set];
        _inFlightCalls = 0u;
        _detached = NO;
        _core = nv_notifications_apple_create(nvFlutterNotificationsOnEvent,
                                              (__bridge void *)_eventBox);
    }
    return self;
}

- (void)dealloc {
    [self teardownCore];
    pthread_cond_destroy(&_stateCond);
    pthread_mutex_destroy(&_stateLock);
    FlutterMethodChannel *ch = _channel;
    if (ch != nil) {
        nvRunOnMain(^{
            [ch setMethodCallHandler:nil];
        });
    }
}

- (void)detachFromEngineForRegistrar:(NSObject<FlutterPluginRegistrar> *)registrar {
    (void)registrar;
    [self detach];
}

- (void)detach {
    [self teardownCore];
    FlutterMethodChannel *ch = _channel;
    _channel = nil;
    if (ch != nil) {
        nvRunOnMain(^{
            [ch setMethodCallHandler:nil];
        });
    }
}

- (void)teardownCore {
    NvNotificationsAppleHost *coreToDestroy = NULL;
    NSMutableArray<FlutterResult> *cancelledResults = [NSMutableArray array];

    pthread_mutex_lock(&_stateLock);
    _detached = YES;
    coreToDestroy = _core;
    _core = NULL;
    while (_inFlightCalls > 0u) {
        pthread_cond_wait(&_stateCond, &_stateLock);
    }
    for (NvNotificationsPermBox *box in _pendingPerms) {
        if (!box.replied) {
            box.replied = YES;
            if (box.result != nil) {
                [cancelledResults addObject:box.result];
                box.result = nil;
            }
        }
    }
    [_pendingPerms removeAllObjects];
    pthread_mutex_unlock(&_stateLock);

    if (coreToDestroy != NULL) {
        nv_notifications_apple_destroy(coreToDestroy);
    }
    if (cancelledResults.count > 0u) {
        nvRunOnMain(^{
            for (FlutterResult res in cancelledResults) {
                res(nvMakeError(kNvStatusNullHandle, @"Notifications plugin detached"));
            }
        });
    }
}

- (void)completePendingPermBox:(NvNotificationsPermBox *)box
                        status:(int32_t)status
                    permission:(uint8_t)permission {
    FlutterResult result = nil;
    pthread_mutex_lock(&_stateLock);
    [_pendingPerms removeObject:box];
    if (!box.replied) {
        box.replied = YES;
        result = box.result;
        box.result = nil;
    }
    pthread_mutex_unlock(&_stateLock);

    if (result == nil) return;
    nvRunOnMain(^{
        if (status == NV_NOTIFICATIONS_APPLE_OK) {
            result(@(permission));
        } else {
            result(nvMakeError(status, @"Apple notifications requestPermission failed"));
        }
    });
}

- (void)recordEventKind:(uint8_t)kind
                     id:(NSString *)notificationId
            actionIndex:(uint32_t)actionIndex {
    [_eventBox pushKind:kind id:notificationId actionIndex:actionIndex];
}

- (void)registerPendingPermissionForTesting:(FlutterResult)result {
    NvNotificationsPermBox *box = [[NvNotificationsPermBox alloc] initWithPlugin:self result:result];
    pthread_mutex_lock(&_stateLock);
    BOOL isDetached = _detached;
    if (!isDetached) {
        [_pendingPerms addObject:box];
    }
    pthread_mutex_unlock(&_stateLock);
    if (isDetached && result != nil) {
        nvRunOnMain(^{
            result(nvMakeError(kNvStatusNullHandle, @"Notifications plugin detached"));
        });
    }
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
        result(nvMakeError(kNvStatusNullHandle, @"Notifications plugin detached"));
        return;
    }

    @try {
        [self dispatchMethodCall:call core:core result:result];
    } @finally {
        pthread_mutex_lock(&_stateLock);
        _inFlightCalls -= 1u;
        pthread_cond_broadcast(&_stateCond);
        pthread_mutex_unlock(&_stateLock);
    }
}

- (void)dispatchMethodCall:(FlutterMethodCall *)call
                      core:(NvNotificationsAppleHost *)core
                    result:(FlutterResult)result {
    NSString *method = call.method;
    NSDictionary *args = [call.arguments isKindOfClass:[NSDictionary class]]
                             ? (NSDictionary *)call.arguments
                             : @{};

    if ([method isEqualToString:@"checkPermission"]) {
        uint8_t perm = NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
        int32_t rc = nv_notifications_apple_check_permission(core, &perm);
        if (rc != NV_NOTIFICATIONS_APPLE_OK) {
            result(nvMakeError(rc, @"Apple notifications checkPermission failed"));
        } else {
            result(@(perm));
        }
        return;
    }

    if ([method isEqualToString:@"requestPermission"]) {
        NvNotificationsPermBox *box = [[NvNotificationsPermBox alloc] initWithPlugin:self result:result];
        pthread_mutex_lock(&_stateLock);
        BOOL isDetached = _detached;
        if (!isDetached) {
            [_pendingPerms addObject:box];
        }
        pthread_mutex_unlock(&_stateLock);
        if (isDetached) {
            result(nvMakeError(kNvStatusNullHandle, @"Notifications plugin detached"));
            return;
        }
        void *ctx = (void *)CFBridgingRetain(box);
        nv_notifications_apple_request_permission(core, nvFlutterNotificationsPermDone, ctx);
        return;
    }

    if ([method isEqualToString:@"scheduleOrShow"]) {
        [self handleScheduleOrShow:args core:core result:result];
        return;
    }

    if ([method isEqualToString:@"cancelNotification"]) {
        [self handleCancelNotification:args core:core result:result];
        return;
    }

    if ([method isEqualToString:@"cancelAll"]) {
        int32_t rc = nv_notifications_apple_cancel_all(core);
        if (rc != NV_NOTIFICATIONS_APPLE_OK) {
            result(nvMakeError(rc, @"Apple notifications cancelAll failed"));
        } else {
            result(nil);
        }
        return;
    }

    if ([method isEqualToString:@"pollEvents"]) {
        result([_eventBox drain]);
        return;
    }

    result(FlutterMethodNotImplemented);
}

- (void)handleScheduleOrShow:(NSDictionary *)args
                        core:(NvNotificationsAppleHost *)core
                      result:(FlutterResult)result {
    id rawId = args[@"id"];
    id rawTitle = args[@"title"];
    id rawBody = args[@"body"];
    id rawSubtitle = args[@"subtitle"];
    id rawTag = args[@"tag"];
    id rawUrgency = args[@"urgency"];
    id rawSilent = args[@"silent"];
    id rawActions = args[@"actionLabels"];

    if (![rawId isKindOfClass:[NSString class]] ||
        !nvIsValidIdentifier((NSString *)rawId, (size_t)NV_MAX_NOTIFICATION_ID_BYTES)) {
        result(nvMakeError(kNvStatusInvalidArg, @"invalid notification id"));
        return;
    }
    NSData *idData = nvUtf8DataStrict((NSString *)rawId);
    NSData *titleData = [rawTitle isKindOfClass:[NSString class]]
                            ? nvValidateAndSanitizeText(
                                  (NSString *)rawTitle,
                                  (size_t)NV_MAX_NOTIFICATION_TITLE_BYTES,
                                  YES,
                                  NO)
                            : nil;
    if (titleData == nil) {
        result(nvMakeError(kNvStatusInvalidArg, @"invalid notification title"));
        return;
    }

    NSData *bodyData = [NSData data];
    if (rawBody != nil && ![rawBody isKindOfClass:[NSNull class]]) {
        bodyData = [rawBody isKindOfClass:[NSString class]]
                       ? nvValidateAndSanitizeText(
                             (NSString *)rawBody,
                             (size_t)NV_MAX_NOTIFICATION_BODY_BYTES,
                             NO,
                             YES)
                       : nil;
        if (bodyData == nil) {
            result(nvMakeError(kNvStatusInvalidArg, @"invalid notification body"));
            return;
        }
    }

    NSData *subtitleData = nil;
    if (rawSubtitle != nil && ![rawSubtitle isKindOfClass:[NSNull class]]) {
        NSData *cleanSub = [rawSubtitle isKindOfClass:[NSString class]]
                               ? nvValidateAndSanitizeText(
                                     (NSString *)rawSubtitle,
                                     (size_t)NV_MAX_NOTIFICATION_SUBTITLE_BYTES,
                                     NO,
                                     NO)
                               : nil;
        if (cleanSub == nil) {
            result(nvMakeError(kNvStatusInvalidArg, @"invalid notification subtitle"));
            return;
        }
        if (nv_notif_has_visible_content((const uint8_t *)cleanSub.bytes, (size_t)cleanSub.length)) {
            subtitleData = cleanSub;
        }
    }

    NSData *tagData = nil;
    if (rawTag != nil && ![rawTag isKindOfClass:[NSNull class]]) {
        if (![rawTag isKindOfClass:[NSString class]] ||
            !nvIsValidIdentifier((NSString *)rawTag, (size_t)NV_MAX_NOTIFICATION_TAG_BYTES)) {
            result(nvMakeError(kNvStatusInvalidArg, @"invalid notification tag"));
            return;
        }
        tagData = nvUtf8DataStrict((NSString *)rawTag);
    }

    uint8_t urgency = NV_NOTIFICATIONS_URGENCY_NORMAL;
    if (rawUrgency != nil && ![rawUrgency isKindOfClass:[NSNull class]]) {
        if (![rawUrgency isKindOfClass:[NSNumber class]] || nvIsBooleanNumber(rawUrgency)) {
            result(nvMakeError(kNvStatusInvalidArg, @"notification urgency must be an integer"));
            return;
        }
        NSInteger u = [(NSNumber *)rawUrgency integerValue];
        if (u < (NSInteger)NV_NOTIFICATIONS_URGENCY_LOW ||
            u > (NSInteger)NV_NOTIFICATIONS_URGENCY_CRITICAL) {
            result(nvMakeError(kNvStatusInvalidArg, @"notification urgency out of range"));
            return;
        }
        urgency = (uint8_t)u;
    }

    uint8_t silent = 0u;
    if (rawSilent != nil && ![rawSilent isKindOfClass:[NSNull class]]) {
        if (!nvIsBooleanNumber(rawSilent)) {
            result(nvMakeError(kNvStatusInvalidArg, @"notification silent must be a boolean"));
            return;
        }
        silent = [(NSNumber *)rawSilent boolValue] ? 1u : 0u;
    }

    NSMutableArray<NSData *> *actionUtf8 = [NSMutableArray array];
    if (rawActions != nil && ![rawActions isKindOfClass:[NSNull class]]) {
        if (![rawActions isKindOfClass:[NSArray class]]) {
            result(nvMakeError(kNvStatusInvalidArg, @"notification actionLabels must be a list"));
            return;
        }
        NSArray *list = (NSArray *)rawActions;
        if (list.count > (NSUInteger)NV_MAX_NOTIFICATION_ACTION_LABELS) {
            result(nvMakeError(kNvStatusInvalidArg, @"notification actionLabels exceeded policy cap"));
            return;
        }
        for (id entry in list) {
            NSData *labelData = [entry isKindOfClass:[NSString class]]
                                    ? nvValidateAndSanitizeText(
                                          (NSString *)entry,
                                          (size_t)NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES,
                                          YES,
                                          NO)
                                    : nil;
            if (labelData == nil) {
                result(nvMakeError(kNvStatusInvalidArg, @"invalid notification action label"));
                return;
            }
            [actionUtf8 addObject:labelData];
        }
    }

    const uint8_t *actionPtrs[NV_MAX_NOTIFICATION_ACTION_LABELS];
    size_t actionLens[NV_MAX_NOTIFICATION_ACTION_LABELS];
    size_t actionCount = (size_t)actionUtf8.count;
    for (size_t i = 0u; i < actionCount; ++i) {
        NSData *d = actionUtf8[i];
        actionPtrs[i] = (const uint8_t *)d.bytes;
        actionLens[i] = (size_t)d.length;
    }

    NvNotificationsAppleShowRequest req;
    memset(&req, 0, sizeof(req));
    req.id = (const uint8_t *)idData.bytes;
    req.id_len = (size_t)idData.length;
    req.title = (const uint8_t *)titleData.bytes;
    req.title_len = (size_t)titleData.length;
    req.body = bodyData.length > 0u ? (const uint8_t *)bodyData.bytes : NULL;
    req.body_len = (size_t)bodyData.length;
    req.subtitle = (subtitleData != nil && subtitleData.length > 0u)
                       ? (const uint8_t *)subtitleData.bytes
                       : NULL;
    req.subtitle_len = subtitleData != nil ? (size_t)subtitleData.length : 0u;
    req.tag = (tagData != nil && tagData.length > 0u) ? (const uint8_t *)tagData.bytes : NULL;
    req.tag_len = tagData != nil ? (size_t)tagData.length : 0u;
    req.urgency = urgency;
    req.silent = silent;
    req.action_ptrs = actionCount > 0u ? actionPtrs : NULL;
    req.action_lens = actionCount > 0u ? actionLens : NULL;
    req.action_count = actionCount;

    int32_t rc = nv_notifications_apple_show(core, &req);
    if (rc != NV_NOTIFICATIONS_APPLE_OK) {
        result(nvMakeError(rc, @"Apple notifications scheduleOrShow failed"));
    } else {
        result(nil);
    }
}

- (void)handleCancelNotification:(NSDictionary *)args
                            core:(NvNotificationsAppleHost *)core
                          result:(FlutterResult)result {
    id rawId = args[@"id"];
    if (![rawId isKindOfClass:[NSString class]] ||
        !nvIsValidIdentifier((NSString *)rawId, (size_t)NV_MAX_NOTIFICATION_ID_BYTES)) {
        result(nvMakeError(kNvStatusInvalidArg, @"invalid notification id"));
        return;
    }
    NSData *idData = nvUtf8DataStrict((NSString *)rawId);
    int32_t rc = nv_notifications_apple_cancel(core,
                                               (const uint8_t *)idData.bytes,
                                               (size_t)idData.length);
    if (rc != NV_NOTIFICATIONS_APPLE_OK) {
        result(nvMakeError(rc, @"Apple notifications cancelNotification failed"));
    } else {
        result(nil);
    }
}

@end
