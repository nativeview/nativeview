#import "Plugin.h"

#import <nv/notifications/apple/core.h>
#import <nv/notifications/nv_notifications_policy.generated.h>

#import <os/lock.h>
#import <stdlib.h>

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

static BOOL nvIsDisallowedControlOrBidi(uint32_t cp) {
    return (cp >= 0x0080u && cp <= 0x009Fu) ||
           cp == 0x061Cu ||
           (cp >= 0x200Eu && cp <= 0x200Fu) ||
           (cp >= 0x2028u && cp <= 0x202Eu) ||
           (cp >= 0x2066u && cp <= 0x2069u);
}

static BOOL nvIsZeroWidthInvisible(uint32_t cp) {
    return cp == 0x00ADu ||
           cp == 0x034Fu ||
           cp == 0x180Eu ||
           (cp >= 0x200Bu && cp <= 0x200Du) ||
           cp == 0x2060u ||
           cp == 0xFEFFu;
}

static BOOL nvStringContainsNul(NSString *str) {
    NSData *utf8 = [str dataUsingEncoding:NSUTF8StringEncoding];
    if (utf8 == nil) return YES;
    return memchr(utf8.bytes, 0, utf8.length) != NULL;
}

static BOOL nvHasVisibleContent(NSString *str) {
    if (str.length == 0u) return NO;
    NSCharacterSet *ws = [NSCharacterSet whitespaceAndNewlineCharacterSet];
    NSUInteger i = 0u;
    while (i < str.length) {
        unichar ch = [str characterAtIndex:i];
        uint32_t cp = ch;
        if (ch >= 0xD800u && ch <= 0xDBFFu && (i + 1u) < str.length) {
            unichar lo = [str characterAtIndex:i + 1u];
            if (lo >= 0xDC00u && lo <= 0xDFFFu) {
                cp = 0x10000u + (((uint32_t)(ch - 0xD800u) << 10) | (uint32_t)(lo - 0xDC00u));
                i += 2u;
            } else {
                i += 1u;
            }
        } else {
            i += 1u;
        }
        if (cp < 0x20u || cp == 0x20u || cp == 0x7Fu ||
            nvIsDisallowedControlOrBidi(cp) || nvIsZeroWidthInvisible(cp)) {
            continue;
        }
        if (cp <= 0xFFFFu && [ws characterIsMember:(unichar)cp]) {
            continue;
        }
        return YES;
    }
    return NO;
}

static BOOL nvIsValidIdentifier(NSString *value) {
    if (value == nil || value.length == 0u) return NO;
    NSData *utf8 = [value dataUsingEncoding:NSUTF8StringEncoding];
    if (utf8 == nil || utf8.length == 0u || utf8.length > (NSUInteger)NV_MAX_NOTIFICATION_ID_BYTES) {
        return NO;
    }
    NSCharacterSet *ws = [NSCharacterSet whitespaceAndNewlineCharacterSet];
    NSUInteger i = 0u;
    while (i < value.length) {
        unichar ch = [value characterAtIndex:i];
        uint32_t cp = ch;
        if (ch >= 0xD800u && ch <= 0xDBFFu && (i + 1u) < value.length) {
            unichar lo = [value characterAtIndex:i + 1u];
            if (lo >= 0xDC00u && lo <= 0xDFFFu) {
                cp = 0x10000u + (((uint32_t)(ch - 0xD800u) << 10) | (uint32_t)(lo - 0xDC00u));
                i += 2u;
            } else {
                i += 1u;
            }
        } else {
            i += 1u;
        }
        if (cp <= 0x20u || cp == 0x7Fu ||
            nvIsDisallowedControlOrBidi(cp) || nvIsZeroWidthInvisible(cp)) {
            return NO;
        }
        if (cp <= 0xFFFFu && [ws characterIsMember:(unichar)cp]) {
            return NO;
        }
    }
    return YES;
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
    if (notificationId == nil || notificationId.length == 0u) return;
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

@interface NvNotificationsPermBox : NSObject
@property(nonatomic, copy) FlutterResult result;
- (instancetype)initWithResult:(FlutterResult)result;
@end

@implementation NvNotificationsPermBox
- (instancetype)initWithResult:(FlutterResult)result {
    self = [super init];
    if (self != nil) {
        _result = [result copy];
    }
    return self;
}
@end

static void nvFlutterNotificationsOnEvent(
    void *ctx,
    uint8_t kind,
    const uint8_t *idPtr,
    size_t idLen,
    uint32_t actionIndex) {
    if (ctx == NULL || idPtr == NULL || idLen == 0u) return;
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
        FlutterResult result = box.result;
        if (result == nil) return;
        nvRunOnMain(^{
            if (status == NV_NOTIFICATIONS_APPLE_OK) {
                result(@(permission));
            } else {
                result(nvMakeError(status, @"Apple notifications requestPermission failed"));
            }
        });
    }
}

@interface NvNotificationsFlutterPlugin () {
    os_unfair_lock _stateLock;
    NvNotificationsAppleHost *_core;
    BOOL _detached;
}
@property(nonatomic, weak) FlutterMethodChannel *channel;
@property(nonatomic, strong) NvNotificationsEventBox *eventBox;
@end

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
        _stateLock = OS_UNFAIR_LOCK_INIT;
        _channel = channel;
        _eventBox = [[NvNotificationsEventBox alloc] init];
        _detached = NO;
        _core = nv_notifications_apple_create(nvFlutterNotificationsOnEvent,
                                              (__bridge void *)_eventBox);
    }
    return self;
}

- (void)dealloc {
    [self teardownCore];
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
    os_unfair_lock_lock(&_stateLock);
    _detached = YES;
    coreToDestroy = _core;
    _core = NULL;
    os_unfair_lock_unlock(&_stateLock);
    if (coreToDestroy != NULL) {
        nv_notifications_apple_destroy(coreToDestroy);
    }
}

- (void)recordEventKind:(uint8_t)kind
                     id:(NSString *)notificationId
            actionIndex:(uint32_t)actionIndex {
    [_eventBox pushKind:kind id:notificationId actionIndex:actionIndex];
}

- (void)handleMethodCall:(FlutterMethodCall *)call result:(FlutterResult)result {
    NvNotificationsAppleHost *core = NULL;
    BOOL detached = NO;
    os_unfair_lock_lock(&_stateLock);
    detached = _detached;
    core = _core;
    os_unfair_lock_unlock(&_stateLock);

    if (detached || core == NULL) {
        result(nvMakeError(kNvStatusNullHandle, @"Notifications plugin detached"));
        return;
    }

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
        NvNotificationsPermBox *box = [[NvNotificationsPermBox alloc] initWithResult:result];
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

    if (![rawId isKindOfClass:[NSString class]] || !nvIsValidIdentifier((NSString *)rawId)) {
        result(nvMakeError(kNvStatusInvalidArg, @"invalid notification id"));
        return;
    }
    if (![rawTitle isKindOfClass:[NSString class]] ||
        nvStringContainsNul((NSString *)rawTitle) ||
        !nvHasVisibleContent((NSString *)rawTitle)) {
        result(nvMakeError(kNvStatusInvalidArg, @"notification title must be visible without NUL bytes"));
        return;
    }

    NSString *body = @"";
    if (rawBody != nil && ![rawBody isKindOfClass:[NSNull class]]) {
        if (![rawBody isKindOfClass:[NSString class]] || nvStringContainsNul((NSString *)rawBody)) {
            result(nvMakeError(kNvStatusInvalidArg, @"notification body must be a string without NUL bytes"));
            return;
        }
        body = (NSString *)rawBody;
    }

    NSString *subtitle = nil;
    if (rawSubtitle != nil && ![rawSubtitle isKindOfClass:[NSNull class]]) {
        if (![rawSubtitle isKindOfClass:[NSString class]] ||
            nvStringContainsNul((NSString *)rawSubtitle)) {
            result(nvMakeError(kNvStatusInvalidArg, @"notification subtitle must be a string without NUL bytes"));
            return;
        }
        subtitle = (NSString *)rawSubtitle;
    }

    NSString *tag = nil;
    if (rawTag != nil && ![rawTag isKindOfClass:[NSNull class]]) {
        if (![rawTag isKindOfClass:[NSString class]] || !nvIsValidIdentifier((NSString *)rawTag)) {
            result(nvMakeError(kNvStatusInvalidArg, @"invalid notification tag"));
            return;
        }
        tag = (NSString *)rawTag;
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
            if (![entry isKindOfClass:[NSString class]] ||
                nvStringContainsNul((NSString *)entry) ||
                !nvHasVisibleContent((NSString *)entry)) {
                result(nvMakeError(kNvStatusInvalidArg,
                                   @"notification action label must be visible without NUL bytes"));
                return;
            }
            NSData *labelData = [(NSString *)entry dataUsingEncoding:NSUTF8StringEncoding];
            if (labelData == nil || labelData.length == 0u) {
                result(nvMakeError(kNvStatusInvalidArg, @"notification action label invalid UTF-8"));
                return;
            }
            [actionUtf8 addObject:labelData];
        }
    }

    NSData *idData = [(NSString *)rawId dataUsingEncoding:NSUTF8StringEncoding];
    NSData *titleData = [(NSString *)rawTitle dataUsingEncoding:NSUTF8StringEncoding];
    NSData *bodyData = [body dataUsingEncoding:NSUTF8StringEncoding];
    NSData *subtitleData = subtitle != nil ? [subtitle dataUsingEncoding:NSUTF8StringEncoding] : nil;
    NSData *tagData = tag != nil ? [tag dataUsingEncoding:NSUTF8StringEncoding] : nil;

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
    if (![rawId isKindOfClass:[NSString class]] || !nvIsValidIdentifier((NSString *)rawId)) {
        result(nvMakeError(kNvStatusInvalidArg, @"invalid notification id"));
        return;
    }
    NSData *idData = [(NSString *)rawId dataUsingEncoding:NSUTF8StringEncoding];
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
