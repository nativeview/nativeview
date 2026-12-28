#import "Plugin.h"

#import <nv/share/apple/core.h>
#import <nv/share/attachment.h>
#import <nv/share/nv_share_policy.generated.h>

#import <pthread.h>
#import <string.h>

#if !__has_feature(objc_arc)
#error "Plugin.m requires ARC (-fobjc-arc)"
#endif

static NSString *const kNvShareChannelName = @"io.github.nativeview.share/host";

static FlutterError *nvShareMakeError(int32_t status, NSString *message) {
    return [FlutterError errorWithCode:[NSString stringWithFormat:@"NV_%d", status]
                               message:message
                               details:nil];
}

static NSData *nvShareUtf8(id value) {
    return [value isKindOfClass:[NSString class]]
               ? [(NSString *)value dataUsingEncoding:NSUTF8StringEncoding]
               : nil;
}

static void nvShareDispatchMain(void (^work)(void)) {
    if ([NSThread isMainThread]) {
        work();
    } else {
        dispatch_async(dispatch_get_main_queue(), work);
    }
}

@interface NvSharePendingReply : NSObject
@property(nonatomic, copy) FlutterResult result;
@property(nonatomic, assign) BOOL replied;
@property(nonatomic, assign) char *staged;
@end

@implementation NvSharePendingReply
- (void)dealloc { nv_share_unstage(_staged); }
@end

static void nvFlutterShareDone(
    void *ctx,
    int32_t status,
    uint8_t outcome,
    const uint8_t *activityType,
    size_t activityTypeLen) {
    if (ctx == NULL) return;
    @autoreleasepool {
        NvSharePendingReply *reply = (NvSharePendingReply *)CFBridgingRelease(ctx);
        if (reply.replied || reply.result == nil) return;
        reply.replied = YES;
        FlutterResult cb = reply.result;
        reply.result = nil;
        NSString *activity = nil;
        if (activityType != NULL && activityTypeLen > 0u) {
            size_t safeLen = nv_share_utf8_truncate_len(
                activityType, activityTypeLen, (size_t)NV_MAX_SHARE_ACTIVITY_TYPE_BYTES);
            if (safeLen > 0u) {
                activity = [[NSString alloc] initWithBytes:activityType
                                                    length:safeLen
                                                  encoding:NSUTF8StringEncoding];
            }
        }
        nvShareDispatchMain(^{
            if (status == NV_SHARE_APPLE_OK) {
                cb(@{
                    @"outcome": @(outcome),
                    @"activityType": activity != nil ? activity : [NSNull null],
                });
            } else {
                cb(nvShareMakeError(status, @"Apple share failed"));
            }
        });
    }
}

@interface NvShareFlutterPlugin () {
    pthread_mutex_t _lock;
    pthread_cond_t _cond;
    NvShareAppleHost *_core;
    NSUInteger _inFlight;
    BOOL _detached;
}
@property(nonatomic, weak) FlutterMethodChannel *channel;
@end

@implementation NvShareFlutterPlugin

+ (NSString *)channelName {
    return kNvShareChannelName;
}

+ (void)registerWithRegistrar:(NSObject<FlutterPluginRegistrar> *)registrar {
    FlutterMethodChannel *channel =
        [FlutterMethodChannel methodChannelWithName:kNvShareChannelName
                                    binaryMessenger:[registrar messenger]];
    NvShareFlutterPlugin *instance = [[NvShareFlutterPlugin alloc] initWithChannel:channel];
    [registrar addMethodCallDelegate:instance channel:channel];
}

- (instancetype)initWithChannel:(FlutterMethodChannel * _Nullable)channel {
    self = [super init];
    if (self != nil) {
        pthread_mutex_init(&_lock, NULL);
        pthread_cond_init(&_cond, NULL);
        _channel = channel;
        _core = nv_share_apple_create();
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
    pthread_mutex_lock(&_lock);
    _detached = YES;
    while (_inFlight > 0u) {
        pthread_cond_wait(&_cond, &_lock);
    }
    NvShareAppleHost *toFree = _core;
    _core = NULL;
    pthread_mutex_unlock(&_lock);
    if (toFree != NULL) {
        nv_share_apple_destroy(toFree);
    }
}

- (NvShareAppleHost *)acquireCore {
    pthread_mutex_lock(&_lock);
    NvShareAppleHost *core = (_detached || _core == NULL) ? NULL : _core;
    if (core != NULL) {
        _inFlight += 1u;
    }
    pthread_mutex_unlock(&_lock);
    return core;
}

- (void)releaseCore {
    pthread_mutex_lock(&_lock);
    if (_inFlight > 0u) {
        _inFlight -= 1u;
    }
    if (_inFlight == 0u && _detached) {
        pthread_cond_broadcast(&_cond);
    }
    pthread_mutex_unlock(&_lock);
}

- (void)handleMethodCall:(FlutterMethodCall *)call result:(FlutterResult)result {
    NvShareAppleHost *core = [self acquireCore];
    if (core == NULL) {
        result(nvShareMakeError(-10, @"Share plugin detached"));
        return;
    }

    if ([call.method isEqualToString:@"canShare"]) {
        uint8_t can = 0u;
        int32_t rc = nv_share_apple_can_share(core, &can);
        [self releaseCore];
        result(rc != NV_SHARE_APPLE_OK ? nvShareMakeError(rc, @"Apple canShare failed") : @(can != 0u));
        return;
    }

    if (![call.method isEqualToString:@"share"]) {
        [self releaseCore];
        result(FlutterMethodNotImplemented);
        return;
    }

    NSDictionary *args = [call.arguments isKindOfClass:[NSDictionary class]] ? (NSDictionary *)call.arguments : @{};
    id rawUrl = args[@"url"];
    int hasUrlField = (rawUrl != nil && rawUrl != [NSNull null]) ? 1 : 0;
    if (hasUrlField && (![rawUrl isKindOfClass:[NSString class]] || [(NSString *)rawUrl length] == 0u)) {
        [self releaseCore];
        result(nvShareMakeError(NV_SHARE_APPLE_INVALID_ARG, @"invalid or empty url"));
        return;
    }
    NSData *titleData = nvShareUtf8(args[@"title"]);
    NSData *textData = nvShareUtf8(args[@"text"]);
    NSData *urlData = nvShareUtf8(rawUrl);
    NSData *subjectData = nvShareUtf8(args[@"subject"]);
    NSArray *rawFiles = [args[@"filePaths"] isKindOfClass:[NSArray class]] ? (NSArray *)args[@"filePaths"] : @[];
    if (rawFiles.count > (NSUInteger)NV_MAX_SHARE_FILE_PATHS) {
        [self releaseCore];
        result(nvShareMakeError(NV_SHARE_APPLE_INVALID_ARG, @"too many filePaths"));
        return;
    }
    NSMutableArray<NSData *> *fileDatas = [NSMutableArray arrayWithCapacity:rawFiles.count + 1u];
    for (id entry in rawFiles) {
        NSData *d = nvShareUtf8(entry);
        if (d == nil) {
            [self releaseCore];
            result(nvShareMakeError(NV_SHARE_APPLE_INVALID_ARG, @"invalid filePath"));
            return;
        }
        [fileDatas addObject:d];
    }

    FlutterStandardTypedData *attFile = nil;
    NSData *attName = nil;
    NSData *attMime = nil;
    if (args[@"bytes"] != nil && args[@"bytes"] != [NSNull null]) {
        attFile = args[@"bytes"];
        attName = nvShareUtf8(args[@"fileName"]);
        attMime = nvShareUtf8(args[@"mimeType"]);
        if (![attFile isKindOfClass:FlutterStandardTypedData.class] ||
            attName == nil || attMime == nil ||
            fileDatas.count >= (NSUInteger)NV_MAX_SHARE_FILE_PATHS ||
            !nv_share_valid_attachment(attName.bytes, attName.length, attMime.bytes, attMime.length)) {
            [self releaseCore];
            result(nvShareMakeError(NV_SHARE_APPLE_INVALID_ARG, @"Invalid attachment"));
            return;
        }
        [fileDatas addObject:attName];
    }

    const uint8_t *filePtrs[NV_MAX_SHARE_FILE_PATHS];
    size_t fileLens[NV_MAX_SHARE_FILE_PATHS];
    for (size_t i = 0u; i < (size_t)fileDatas.count; ++i) {
        filePtrs[i] = (const uint8_t *)fileDatas[i].bytes;
        fileLens[i] = (size_t)fileDatas[i].length;
    }
    if (!nv_share_validate_raw_payload(
            (const uint8_t *)titleData.bytes, (size_t)titleData.length,
            (const uint8_t *)textData.bytes, (size_t)textData.length,
            (const uint8_t *)urlData.bytes, (size_t)urlData.length, hasUrlField,
            (const uint8_t *)subjectData.bytes, (size_t)subjectData.length,
            fileDatas.count > 0u ? filePtrs : NULL,
            fileDatas.count > 0u ? fileLens : NULL,
            (size_t)fileDatas.count)) {
        [self releaseCore];
        result(nvShareMakeError(NV_SHARE_APPLE_INVALID_ARG, @"Invalid share payload"));
        return;
    }

    NvSharePendingReply *reply = [[NvSharePendingReply alloc] init];
    reply.result = result;
    if (attFile != nil) {
        reply.staged = nv_share_stage(
            attName.bytes, attName.length, attMime.bytes, attMime.length,
            attFile.data.bytes, attFile.data.length);
        if (!reply.staged) {
            [self releaseCore];
            result(nvShareMakeError(NV_SHARE_APPLE_IO_ERROR, @"Cannot stage attachment"));
            return;
        }
        size_t idx = (size_t)fileDatas.count - 1u;
        filePtrs[idx] = (const uint8_t *)reply.staged;
        fileLens[idx] = strlen(reply.staged);
    }

    NvShareApplePayload payload = {
        (const uint8_t *)titleData.bytes, (size_t)titleData.length,
        (const uint8_t *)textData.bytes, (size_t)textData.length,
        (const uint8_t *)urlData.bytes, (size_t)urlData.length,
        (const uint8_t *)subjectData.bytes, (size_t)subjectData.length,
        fileDatas.count > 0u ? filePtrs : NULL,
        fileDatas.count > 0u ? fileLens : NULL,
        (size_t)fileDatas.count,
    };
    nv_share_apple_share(core, &payload, nvFlutterShareDone, (void *)CFBridgingRetain(reply));
    [self releaseCore];
}

@end
