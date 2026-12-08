#import "Plugin.h"

#import <nv/share/apple/core.h>
#import <nv/share/nv_share_policy.generated.h>
#import <nv/share/validation.h>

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
@end

@implementation NvSharePendingReply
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
            activity = [[NSString alloc] initWithBytes:activityType
                                                length:activityTypeLen
                                              encoding:NSUTF8StringEncoding];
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
    NvShareAppleHost *_core;
}
@property(nonatomic, weak) FlutterMethodChannel *channel;
@end

@implementation NvShareFlutterPlugin

+ (NSString *)channelName {
    return kNvShareChannelName;
}

+ (void)registerWithRegistrar:(NSObject<FlutterPluginRegistrar> *)registrar {
#if TARGET_OS_IPHONE
    id<FlutterBinaryMessenger> messenger = [registrar messenger];
#else
    id<FlutterBinaryMessenger> messenger = registrar.messenger;
#endif
    FlutterMethodChannel *channel =
        [FlutterMethodChannel methodChannelWithName:kNvShareChannelName binaryMessenger:messenger];
    NvShareFlutterPlugin *instance = [[NvShareFlutterPlugin alloc] initWithChannel:channel];
    [registrar addMethodCallDelegate:instance channel:channel];
}

- (instancetype)initWithChannel:(FlutterMethodChannel * _Nullable)channel {
    self = [super init];
    if (self != nil) {
        pthread_mutex_init(&_lock, NULL);
        _channel = channel;
        _core = nv_share_apple_create();
    }
    return self;
}

- (void)dealloc {
    [self detach];
    pthread_mutex_destroy(&_lock);
}

- (void)detach {
    NvShareAppleHost *toFree = NULL;
    pthread_mutex_lock(&_lock);
    toFree = _core;
    _core = NULL;
    pthread_mutex_unlock(&_lock);
    if (toFree != NULL) {
        nv_share_apple_destroy(toFree);
    }
}

- (void)handleMethodCall:(FlutterMethodCall *)call result:(FlutterResult)result {
    pthread_mutex_lock(&_lock);
    NvShareAppleHost *core = _core;
    pthread_mutex_unlock(&_lock);
    if (core == NULL) {
        result(nvShareMakeError(-10, @"Share plugin detached"));
        return;
    }

    if ([call.method isEqualToString:@"canShare"]) {
        uint8_t can = 0u;
        int32_t rc = nv_share_apple_can_share(core, &can);
        if (rc != NV_SHARE_APPLE_OK) {
            result(nvShareMakeError(rc, @"Apple canShare failed"));
        } else {
            result(@(can != 0u));
        }
        return;
    }

    if ([call.method isEqualToString:@"share"]) {
        NSDictionary *args = [call.arguments isKindOfClass:[NSDictionary class]]
                                 ? (NSDictionary *)call.arguments
                                 : @{};
        NSData *titleData = [args[@"title"] isKindOfClass:[NSString class]]
                                ? [(NSString *)args[@"title"] dataUsingEncoding:NSUTF8StringEncoding]
                                : nil;
        NSData *textData = [args[@"text"] isKindOfClass:[NSString class]]
                               ? [(NSString *)args[@"text"] dataUsingEncoding:NSUTF8StringEncoding]
                               : nil;
        NSData *urlData = [args[@"url"] isKindOfClass:[NSString class]]
                              ? [(NSString *)args[@"url"] dataUsingEncoding:NSUTF8StringEncoding]
                              : nil;
        NSData *subjectData = [args[@"subject"] isKindOfClass:[NSString class]]
                                  ? [(NSString *)args[@"subject"] dataUsingEncoding:NSUTF8StringEncoding]
                                  : nil;
        NSArray *rawFiles = [args[@"filePaths"] isKindOfClass:[NSArray class]]
                                ? (NSArray *)args[@"filePaths"]
                                : @[];
        if (rawFiles.count > (NSUInteger)NV_MAX_SHARE_FILE_PATHS) {
            result(nvShareMakeError(NV_SHARE_APPLE_INVALID_ARG, @"too many filePaths"));
            return;
        }
        NSMutableArray<NSData *> *fileDatas = [NSMutableArray arrayWithCapacity:rawFiles.count];
        for (id entry in rawFiles) {
            if (![entry isKindOfClass:[NSString class]]) {
                result(nvShareMakeError(NV_SHARE_APPLE_INVALID_ARG, @"invalid filePath entry"));
                return;
            }
            NSData *d = [(NSString *)entry dataUsingEncoding:NSUTF8StringEncoding];
            if (d == nil) {
                result(nvShareMakeError(NV_SHARE_APPLE_INVALID_ARG, @"invalid UTF-8 filePath"));
                return;
            }
            [fileDatas addObject:d];
        }
        const uint8_t *filePtrs[NV_MAX_SHARE_FILE_PATHS];
        size_t fileLens[NV_MAX_SHARE_FILE_PATHS];
        for (size_t i = 0u; i < (size_t)fileDatas.count; ++i) {
            filePtrs[i] = (const uint8_t *)fileDatas[i].bytes;
            fileLens[i] = (size_t)fileDatas[i].length;
        }

        NvShareApplePayload payload;
        memset(&payload, 0, sizeof(payload));
        payload.title = titleData != nil ? (const uint8_t *)titleData.bytes : NULL;
        payload.title_len = titleData != nil ? (size_t)titleData.length : 0u;
        payload.text = textData != nil ? (const uint8_t *)textData.bytes : NULL;
        payload.text_len = textData != nil ? (size_t)textData.length : 0u;
        payload.url = urlData != nil ? (const uint8_t *)urlData.bytes : NULL;
        payload.url_len = urlData != nil ? (size_t)urlData.length : 0u;
        payload.subject = subjectData != nil ? (const uint8_t *)subjectData.bytes : NULL;
        payload.subject_len = subjectData != nil ? (size_t)subjectData.length : 0u;
        payload.file_ptrs = fileDatas.count > 0u ? filePtrs : NULL;
        payload.file_lens = fileDatas.count > 0u ? fileLens : NULL;
        payload.file_count = (size_t)fileDatas.count;

        NvSharePendingReply *reply = [[NvSharePendingReply alloc] init];
        reply.result = result;
        void *ctx = (void *)CFBridgingRetain(reply);
        nv_share_apple_share(core, &payload, nvFlutterShareDone, ctx);
        return;
    }

    result(FlutterMethodNotImplemented);
}

@end
