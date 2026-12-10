#import "Plugin.h"
#import "Args.h"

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
- (void)pushKind:(uint8_t)kind
              id:(NSString *)notificationId
     actionIndex:(uint32_t)actionIndex
        actionId:(nullable NSString *)actionId;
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

- (void)pushKind:(uint8_t)kind
              id:(NSString *)notificationId
     actionIndex:(uint32_t)actionIndex
        actionId:(nullable NSString *)actionId {
    if (!nvIsValidIdentifier(notificationId, (size_t)NV_MAX_NOTIFICATION_ID_BYTES)) return;
    /* Inline replies surface as clicks on their action until the Flutter leaf models replies. */
    if (kind == NV_NOTIFICATIONS_EVENT_REPLIED) kind = NV_NOTIFICATIONS_EVENT_CLICKED;
    if (kind != NV_NOTIFICATIONS_EVENT_CLICKED && kind != NV_NOTIFICATIONS_EVENT_DISMISSED) return;
    id actionIdVal = (kind == NV_NOTIFICATIONS_EVENT_CLICKED && actionId != nil) ? [actionId copy] : [NSNull null];
    id actionVal = (kind == NV_NOTIFICATIONS_EVENT_CLICKED &&
                    actionIndex != NV_NOTIFICATIONS_NO_ACTION_INDEX &&
                    actionIndex < (uint32_t)NV_MAX_NOTIFICATION_ACTIONS)
                       ? @(actionIndex)
                       : [NSNull null];
    NSDictionary<NSString *, id> *record = @{
        @"kind": @(kind),
        @"id": [notificationId copy],
        @"actionIndex": actionVal,
        @"actionId": actionIdVal,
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

static NSString *nvFlutterString(NvNotificationsAppleStr s) {
    if (s.ptr == NULL || s.len == 0u) return nil;
    return [[NSString alloc] initWithBytes:s.ptr length:s.len encoding:NSUTF8StringEncoding];
}

static void nvFlutterNotificationsOnEvent(void *ctx, const NvNotificationsAppleEvent *ev) {
    if (ctx == NULL || ev == NULL || !nv_notif_validate_id(ev->id.ptr, ev->id.len)) return;
    @autoreleasepool {
        NvNotificationsEventBox *box = (__bridge NvNotificationsEventBox *)ctx;
        NSString *notifId = nvFlutterString(ev->id);
        NSString *actionId = nvFlutterString(ev->action_id);
        if (actionId != nil &&
            !nvIsValidIdentifier(actionId, (size_t)NV_MAX_NOTIFICATION_ACTION_ID_BYTES)) {
            actionId = nil;
        }
        if (notifId != nil && notifId.length > 0u) {
            [box pushKind:ev->kind id:notifId actionIndex:ev->action_index actionId:actionId];
        }
    }
}

static NvNotificationsAppleStr nvFlutterSlice(id value) {
    NvNotificationsAppleStr out = {NULL, 0u};
    if (![value isKindOfClass:[NSString class]]) return out;
    out.ptr = (const uint8_t *)[(NSString *)value UTF8String];
    out.len = (size_t)[(NSString *)value lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
    return out;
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
        NvNotificationsAppleCallbacks callbacks = {
            (__bridge void *)_eventBox, nvFlutterNotificationsOnEvent, NULL, NULL};
        _core = nv_notifications_apple_create(&callbacks);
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
    id rawActions = args[@"actions"];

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

    NSMutableArray<NSDictionary *> *actionDicts = [NSMutableArray array];
    if (rawActions != nil && ![rawActions isKindOfClass:[NSNull class]]) {
        if (![rawActions isKindOfClass:[NSArray class]]) {
            result(nvMakeError(kNvStatusInvalidArg, @"notification actions must be a list"));
            return;
        }
        NSArray *list = (NSArray *)rawActions;
        if (list.count > (NSUInteger)NV_MAX_NOTIFICATION_ACTIONS) {
            result(nvMakeError(kNvStatusInvalidArg, @"notification actions exceeded policy cap"));
            return;
        }
        NSMutableSet<NSString *> *seenIds = [NSMutableSet setWithCapacity:list.count];
        for (id entry in list) {
            if (nvParseActionLabel(entry, seenIds) == nil) {
                result(nvMakeError(kNvStatusInvalidArg, @"invalid notification action"));
                return;
            }
            [actionDicts addObject:(NSDictionary *)entry];
        }
    }

    /* The shared core re-validates and sanitizes every field. */
    NvNotificationsAppleAction actions[NV_MAX_NOTIFICATION_ACTIONS];
    memset(actions, 0, sizeof(actions));
    size_t actionCount = (size_t)actionDicts.count;
    for (size_t i = 0u; i < actionCount; ++i) {
        NSDictionary *a = actionDicts[i];
        actions[i].id = nvFlutterSlice(a[@"id"]);
        actions[i].label = nvFlutterSlice(a[@"label"]);
        actions[i].input_placeholder = nvFlutterSlice(a[@"inputPlaceholder"]);
        actions[i].submit_label = nvFlutterSlice(a[@"submitLabel"]);
        id kind = a[@"kind"];
        actions[i].kind = [kind isKindOfClass:[NSNumber class]] ? (uint8_t)[kind integerValue] : 0u;
        actions[i].destructive = [a[@"destructive"] isKindOfClass:[NSNumber class]] && [a[@"destructive"] boolValue];
        actions[i].foreground = [a[@"foreground"] isKindOfClass:[NSNumber class]] && [a[@"foreground"] boolValue];
    }

    NvNotificationsAppleShowRequest req;
    memset(&req, 0, sizeof(req));
    req.id = (NvNotificationsAppleStr){(const uint8_t *)idData.bytes, (size_t)idData.length};
    req.title = (NvNotificationsAppleStr){(const uint8_t *)titleData.bytes, (size_t)titleData.length};
    req.body = (NvNotificationsAppleStr){(const uint8_t *)bodyData.bytes, (size_t)bodyData.length};
    if (subtitleData != nil && subtitleData.length > 0u) {
        req.subtitle = (NvNotificationsAppleStr){(const uint8_t *)subtitleData.bytes, (size_t)subtitleData.length};
    }
    if (tagData != nil && tagData.length > 0u) {
        req.tag = (NvNotificationsAppleStr){(const uint8_t *)tagData.bytes, (size_t)tagData.length};
    }
    req.urgency = urgency;
    req.silent = silent;
    req.actions = actionCount > 0u ? actions : NULL;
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
