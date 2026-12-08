#import "Plugin.h"

#import <nv/web_auth/apple/core.h>
#import <nv/web_auth/validation.h>

#import <pthread.h>

#if !__has_feature(objc_arc)
#error "Plugin.m requires ARC (-fobjc-arc)"
#endif

static NSString *const kNvWebAuthChannelName = @"io.github.nativeview.webauth/host";
static const int32_t kNvStatusNullHandle = -10;

static FlutterError *nvWebAuthMakeError(int32_t status, NSString *message) {
    return [FlutterError errorWithCode:[NSString stringWithFormat:@"NV_%d", status]
                               message:message
                               details:nil];
}

static void nvWebAuthRunOnMain(void (^work)(void)) {
    if ([NSThread isMainThread]) {
        work();
    } else {
        dispatch_async(dispatch_get_main_queue(), work);
    }
}

@class NvWebAuthFlutterPlugin;

@interface NvWebAuthResultBox : NSObject
@property(nonatomic, weak) NvWebAuthFlutterPlugin *plugin;
@property(nonatomic, copy) FlutterResult result;
@property(nonatomic, assign) BOOL replied;
- (instancetype)initWithPlugin:(NvWebAuthFlutterPlugin *)plugin result:(FlutterResult)result;
@end

@implementation NvWebAuthResultBox
- (instancetype)initWithPlugin:(NvWebAuthFlutterPlugin *)plugin result:(FlutterResult)result {
    self = [super init];
    if (self != nil) {
        _plugin = plugin;
        _result = [result copy];
        _replied = NO;
    }
    return self;
}
@end

@interface NvWebAuthFlutterPlugin () {
    pthread_mutex_t _lock;
    pthread_cond_t _cond;
    NvWebAuthAppleHost *_core;
    BOOL _detached;
    size_t _activeCalls;
    NvWebAuthResultBox *_pendingBox;
    __weak FlutterMethodChannel *_channel;
}
- (void)completeBox:(NvWebAuthResultBox *)box
             status:(int32_t)status
            outcome:(uint8_t)outcome
        callbackUrl:(NSString * _Nullable)callbackUrl;
@end

static void nvFlutterWebAuthDone(
    void *ctx,
    int32_t status,
    uint8_t outcome,
    const uint8_t *cbUrl,
    size_t cbUrlLen) {
    if (ctx == NULL) return;
    @autoreleasepool {
        NvWebAuthResultBox *box = (NvWebAuthResultBox *)CFBridgingRelease(ctx);
        NSString *urlStr = nil;
        if (cbUrl != NULL && cbUrlLen > 0u) {
            urlStr = [[NSString alloc] initWithBytes:cbUrl
                                              length:cbUrlLen
                                            encoding:NSUTF8StringEncoding];
        }
        NvWebAuthFlutterPlugin *plugin = box.plugin;
        if (plugin != nil) {
            [plugin completeBox:box status:status outcome:outcome callbackUrl:urlStr];
        }
    }
}

@implementation NvWebAuthFlutterPlugin

+ (NSString *)channelName {
    return kNvWebAuthChannelName;
}

+ (void)registerWithRegistrar:(NSObject<FlutterPluginRegistrar> *)registrar {
#if TARGET_OS_IPHONE
    id<FlutterBinaryMessenger> messenger = [registrar messenger];
#else
    id<FlutterBinaryMessenger> messenger = registrar.messenger;
#endif
    FlutterMethodChannel *channel =
        [FlutterMethodChannel methodChannelWithName:kNvWebAuthChannelName
                                    binaryMessenger:messenger];
    NvWebAuthFlutterPlugin *instance =
        [[NvWebAuthFlutterPlugin alloc] initWithChannel:channel];
    [registrar addMethodCallDelegate:instance channel:channel];
}

- (instancetype)init {
    return [self initWithChannel:nil];
}

- (instancetype)initWithChannel:(FlutterMethodChannel * _Nullable)channel {
    self = [super init];
    if (self != nil) {
        pthread_mutex_init(&_lock, NULL);
        pthread_cond_init(&_cond, NULL);
        _channel = channel;
        _detached = NO;
        _activeCalls = 0u;
        _core = nv_web_auth_apple_create();
    }
    return self;
}

- (void)dealloc {
    [self detach];
    pthread_cond_destroy(&_cond);
    pthread_mutex_destroy(&_lock);
}

- (void)detachFromEngineForRegistrar:(NSObject<FlutterPluginRegistrar> *)registrar {
    (void)registrar;
    [self detach];
}

- (void)detach {
    NvWebAuthAppleHost *coreToDestroy = NULL;
    FlutterResult pendingResult = nil;
    FlutterMethodChannel *ch = nil;

    pthread_mutex_lock(&_lock);
    _detached = YES;
    while (_activeCalls > 0u) {
        pthread_cond_wait(&_cond, &_lock);
    }
    coreToDestroy = _core;
    _core = NULL;
    ch = _channel;
    _channel = nil;
    if (_pendingBox != nil && !_pendingBox.replied) {
        _pendingBox.replied = YES;
        pendingResult = _pendingBox.result;
        _pendingBox.result = nil;
    }
    _pendingBox = nil;
    pthread_mutex_unlock(&_lock);

    if (coreToDestroy != NULL) {
        nv_web_auth_apple_destroy(coreToDestroy);
    }
    if (pendingResult != nil) {
        nvWebAuthRunOnMain(^{
            pendingResult(nvWebAuthMakeError(kNvStatusNullHandle, @"WebAuth plugin detached"));
        });
    }
    if (ch != nil) {
        nvWebAuthRunOnMain(^{
            [ch setMethodCallHandler:nil];
        });
    }
}

- (void)completeBox:(NvWebAuthResultBox *)box
             status:(int32_t)status
            outcome:(uint8_t)outcome
        callbackUrl:(NSString * _Nullable)callbackUrl {
    FlutterResult result = nil;
    pthread_mutex_lock(&_lock);
    if (_pendingBox == box) {
        _pendingBox = nil;
    }
    if (!box.replied) {
        box.replied = YES;
        result = box.result;
        box.result = nil;
    }
    pthread_mutex_unlock(&_lock);

    if (result == nil) return;
    nvWebAuthRunOnMain(^{
        if (status == NV_WEB_AUTH_APPLE_OK) {
            result(@{
                @"outcome": @(outcome),
                @"callbackUrl": callbackUrl != nil ? callbackUrl : [NSNull null],
            });
        } else {
            result(nvWebAuthMakeError(status, @"Apple web_auth authenticate failed"));
        }
    });
}

- (void)handleMethodCall:(FlutterMethodCall *)call result:(FlutterResult)result {
    pthread_mutex_lock(&_lock);
    if (_detached || _core == NULL) {
        pthread_mutex_unlock(&_lock);
        result(nvWebAuthMakeError(kNvStatusNullHandle, @"WebAuth plugin detached"));
        return;
    }
    _activeCalls += 1u;
    NvWebAuthAppleHost *core = _core;
    pthread_mutex_unlock(&_lock);

    @try {
        NSString *method = call.method;
        if ([method isEqualToString:@"canAuthenticate"]) {
            result(@(nv_web_auth_apple_can_authenticate(core) != 0u));
            return;
        }
        if ([method isEqualToString:@"cancelSession"]) {
            int32_t rc = nv_web_auth_apple_cancel(core);
            if (rc != NV_WEB_AUTH_APPLE_OK) {
                result(nvWebAuthMakeError(rc, @"Apple web_auth cancelSession failed"));
            } else {
                result(nil);
            }
            return;
        }
        if ([method isEqualToString:@"authenticate"]) {
            NSDictionary *args = [call.arguments isKindOfClass:[NSDictionary class]]
                                     ? (NSDictionary *)call.arguments
                                     : @{};
            id rawUrl = args[@"url"];
            id rawScheme = args[@"callbackScheme"];
            id rawEphemeral = args[@"ephemeralSession"];
            if (![rawUrl isKindOfClass:[NSString class]] ||
                ![rawScheme isKindOfClass:[NSString class]]) {
                result(nvWebAuthMakeError(NV_WEB_AUTH_APPLE_INVALID_ARG, @"invalid web_auth args"));
                return;
            }
            NSData *urlData = [(NSString *)rawUrl dataUsingEncoding:NSUTF8StringEncoding
                                               allowLossyConversion:NO];
            NSData *schemeData = [(NSString *)rawScheme dataUsingEncoding:NSUTF8StringEncoding
                                                     allowLossyConversion:NO];
            if (urlData == nil || schemeData == nil) {
                result(nvWebAuthMakeError(NV_WEB_AUTH_APPLE_INVALID_ARG, @"invalid UTF-8 args"));
                return;
            }
            uint8_t ephemeral = [rawEphemeral isKindOfClass:[NSNumber class]] &&
                                        [(NSNumber *)rawEphemeral boolValue]
                                    ? 1u
                                    : 0u;
            NvWebAuthResultBox *box = [[NvWebAuthResultBox alloc] initWithPlugin:self result:result];
            pthread_mutex_lock(&_lock);
            if (_detached || _pendingBox != nil) {
                pthread_mutex_unlock(&_lock);
                result(nvWebAuthMakeError(NV_WEB_AUTH_APPLE_INVALID_ARG, @"session already active"));
                return;
            }
            _pendingBox = box;
            pthread_mutex_unlock(&_lock);

            void *ctx = (void *)CFBridgingRetain(box);
            int32_t rc = nv_web_auth_apple_authenticate(
                core,
                (const uint8_t *)urlData.bytes,
                (size_t)urlData.length,
                (const uint8_t *)schemeData.bytes,
                (size_t)schemeData.length,
                ephemeral,
                nvFlutterWebAuthDone,
                ctx);
            if (rc != NV_WEB_AUTH_APPLE_OK) {
                NvWebAuthResultBox *released = (NvWebAuthResultBox *)CFBridgingRelease(ctx);
                [self completeBox:released status:rc outcome:0u callbackUrl:nil];
            }
            return;
        }
        result(FlutterMethodNotImplemented);
    } @finally {
        pthread_mutex_lock(&_lock);
        if (_activeCalls > 0u) {
            _activeCalls -= 1u;
        }
        if (_activeCalls == 0u) {
            pthread_cond_broadcast(&_cond);
        }
        pthread_mutex_unlock(&_lock);
    }
}

@end
