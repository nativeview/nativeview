#import "NveCameraFlutterPlugin.h"

#import <os/lock.h>
#include <nve_camera_apple_core.h>

/**
 * Zero-copy `FlutterTexture` backed by a retained `CVPixelBufferRef` supplied from
 * `NveCameraAppleCore`'s `NveCameraAppleFrameFn` callback.
 */
@interface NveCameraFlutterTexture : NSObject <FlutterTexture> {
    os_unfair_lock _lock;
    CVPixelBufferRef _latestBuffer;
}
@property(nonatomic, assign) int64_t textureId;
@property(nonatomic, assign) uint32_t sessionId;
- (void)updatePixelBuffer:(CVPixelBufferRef)pixelBuffer;
- (void)clearBuffer;
@end

@implementation NveCameraFlutterTexture

- (instancetype)initWithSessionId:(uint32_t)sessionId {
    self = [super init];
    if (self) {
        _lock = OS_UNFAIR_LOCK_INIT;
        _latestBuffer = NULL;
        _sessionId = sessionId;
        _textureId = -1;
    }
    return self;
}

- (void)updatePixelBuffer:(CVPixelBufferRef)pixelBuffer {
    if (!pixelBuffer) return;
    CVPixelBufferRetain(pixelBuffer);
    os_unfair_lock_lock(&_lock);
    CVPixelBufferRef old = _latestBuffer;
    _latestBuffer = pixelBuffer;
    os_unfair_lock_unlock(&_lock);
    if (old) CVPixelBufferRelease(old);
}

- (void)clearBuffer {
    os_unfair_lock_lock(&_lock);
    CVPixelBufferRef old = _latestBuffer;
    _latestBuffer = NULL;
    os_unfair_lock_unlock(&_lock);
    if (old) CVPixelBufferRelease(old);
}

- (CVPixelBufferRef _Nullable)copyPixelBuffer {
    os_unfair_lock_lock(&_lock);
    CVPixelBufferRef buf = _latestBuffer ? CVPixelBufferRetain(_latestBuffer) : NULL;
    os_unfair_lock_unlock(&_lock);
    return buf;
}

- (void)dealloc {
    [self clearBuffer];
}

@end

@interface NveCameraFlutterPlugin () {
    NveCameraAppleCore* _core;
    os_unfair_lock _texLock;
}
@property(nonatomic, strong) id<FlutterTextureRegistry> textureRegistry;
@property(nonatomic, strong) FlutterMethodChannel* channel;
@property(nonatomic, strong) NSMutableDictionary<NSNumber*, NveCameraFlutterTexture*>* textures;
@end

static void nve_flutter_on_apple_frame(void* ctx, uint32_t session_id, const NveVideoFrame* frame) {
    if (!frame) return;
    NveCameraFlutterPlugin* plugin = (__bridge NveCameraFlutterPlugin*)ctx;
    if (plugin && frame->backing_kind == NVE_FRAME_BACKING_APPLE_CVPIXELBUFFER && frame->native_handle0 != 0) {
        CVPixelBufferRef pb = (CVPixelBufferRef)(uintptr_t)frame->native_handle0;
        [plugin handleFrameForSession:session_id pixelBuffer:pb width:frame->width height:frame->height];
    }
    if (frame->release_fn) {
        frame->release_fn(frame->lease_ctx);
    }
}

static void nve_flutter_on_apple_session_closed(void* ctx, uint32_t session_id) {
    NveCameraFlutterPlugin* plugin = (__bridge NveCameraFlutterPlugin*)ctx;
    [plugin releaseTextureForSession:session_id];
}

@implementation NveCameraFlutterPlugin

+ (void)registerWithRegistrar:(NSObject<FlutterPluginRegistrar>*)registrar {
    FlutterMethodChannel* channel =
        [FlutterMethodChannel methodChannelWithName:@"dev.nve.camera/flutter"
                                    binaryMessenger:[registrar messenger]];
    NveCameraFlutterPlugin* instance = [[NveCameraFlutterPlugin alloc] initWithTextureRegistry:[registrar textures]
                                                                                       channel:channel];
    [registrar addMethodCallDelegate:instance channel:channel];
}

- (instancetype)initWithTextureRegistry:(id<FlutterTextureRegistry>)registry
                                channel:(FlutterMethodChannel*)channel {
    self = [super init];
    if (self) {
        _texLock = OS_UNFAIR_LOCK_INIT;
        _textureRegistry = registry;
        _channel = channel;
        _textures = [NSMutableDictionary dictionary];
        _core = nve_camera_apple_core_create();
        nve_camera_apple_core_set_frame_callback(_core, nve_flutter_on_apple_frame, (__bridge void*)self);
        nve_camera_apple_core_set_session_closed_callback(
            _core, nve_flutter_on_apple_session_closed, (__bridge void*)self);
    }
    return self;
}

- (void)handleFrameForSession:(uint32_t)sessionId
                  pixelBuffer:(CVPixelBufferRef)pixelBuffer
                        width:(uint32_t)width
                       height:(uint32_t)height {
    os_unfair_lock_lock(&_texLock);
    NveCameraFlutterTexture* tex = self.textures[@(sessionId)];
    os_unfair_lock_unlock(&_texLock);
    if (!tex) return;
    [tex updatePixelBuffer:pixelBuffer];
    int64_t tid = tex.textureId;
    id<FlutterTextureRegistry> reg = self.textureRegistry;
    dispatch_async(dispatch_get_main_queue(), ^{
        [reg textureFrameAvailable:tid];
    });
    (void)width;
    (void)height;
}

- (int64_t)acquireTextureForSession:(uint32_t)sessionId {
    os_unfair_lock_lock(&_texLock);
    NveCameraFlutterTexture* existing = self.textures[@(sessionId)];
    if (existing) {
        int64_t tid = existing.textureId;
        os_unfair_lock_unlock(&_texLock);
        return tid;
    }
    NveCameraFlutterTexture* tex = [[NveCameraFlutterTexture alloc] initWithSessionId:sessionId];
    int64_t tid = [self.textureRegistry registerTexture:tex];
    tex.textureId = tid;
    self.textures[@(sessionId)] = tex;
    os_unfair_lock_unlock(&_texLock);
    return tid;
}

- (void)releaseTextureForSession:(uint32_t)sessionId {
    os_unfair_lock_lock(&_texLock);
    NveCameraFlutterTexture* removed = self.textures[@(sessionId)];
    [self.textures removeObjectForKey:@(sessionId)];
    os_unfair_lock_unlock(&_texLock);
    if (!removed) return;
    [removed clearBuffer];
    int64_t tid = removed.textureId;
    id<FlutterTextureRegistry> reg = self.textureRegistry;
    dispatch_async(dispatch_get_main_queue(), ^{
        [reg unregisterTexture:tid];
    });
}

- (void)handleMethodCall:(FlutterMethodCall*)call result:(FlutterResult)result {
    NSDictionary* args = [call.arguments isKindOfClass:[NSDictionary class]] ? call.arguments : @{};
    const NveModCameraHostOps* ops = _core ? nve_camera_apple_core_host_ops(_core) : NULL;
    if (!ops) {
        result([FlutterError errorWithCode:@"UNAVAILABLE" message:@"NveCameraAppleCore not initialized" details:nil]);
        return;
    }
    if ([call.method isEqualToString:@"acquireTexture"]) {
        uint32_t sid = [args[@"sessionId"] unsignedIntValue];
        int64_t tid = [self acquireTextureForSession:sid];
        result(@{@"textureId": @(tid)});
    } else if ([call.method isEqualToString:@"releaseTexture"]) {
        [self releaseTextureForSession:[args[@"sessionId"] unsignedIntValue]];
        result(nil);
    } else if ([call.method isEqualToString:@"setZoom"]) {
        NveSurfaceToken tok = {0, 0};
        ops->set_zoom(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"zoom"] floatValue]);
        result(nil);
    } else if ([call.method isEqualToString:@"rampZoom"]) {
        NveSurfaceToken tok = {0, 0};
        ops->ramp_zoom(
            ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"zoom"] floatValue],
            [args[@"rate"] floatValue]);
        result(nil);
    } else if ([call.method isEqualToString:@"cancelZoomRamp"]) {
        NveSurfaceToken tok = {0, 0};
        ops->cancel_zoom_ramp(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue]);
        result(nil);
    } else if ([call.method isEqualToString:@"setTorch"]) {
        NveSurfaceToken tok = {0, 0};
        ops->set_torch(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"mode"] unsignedCharValue]);
        result(nil);
    } else if ([call.method isEqualToString:@"focusPoint"]) {
        NveSurfaceToken tok = {0, 0};
        ops->focus_point(
            ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"x"] floatValue], [args[@"y"] floatValue]);
        result(nil);
    } else if ([call.method isEqualToString:@"setExposureBias"]) {
        NveSurfaceToken tok = {0, 0};
        ops->set_exposure_bias(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"ev"] floatValue]);
        result(nil);
    } else if ([call.method isEqualToString:@"setManualExposure"]) {
        NveSurfaceToken tok = {0, 0};
        ops->set_manual_exposure(
            ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"iso"] floatValue],
            [args[@"durationNs"] unsignedLongLongValue]);
        result(nil);
    } else if ([call.method isEqualToString:@"setWhiteBalance"]) {
        NveSurfaceToken tok = {0, 0};
        ops->set_white_balance(
            ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"mode"] unsignedCharValue],
            [args[@"temperatureK"] floatValue], [args[@"tint"] floatValue]);
        result(nil);
    } else if ([call.method isEqualToString:@"set3aLock"]) {
        NveSurfaceToken tok = {0, 0};
        ops->set_3a_lock(
            ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"lockAf"] boolValue] ? 1 : 0,
            [args[@"lockAe"] boolValue] ? 1 : 0, [args[@"lockAwb"] boolValue] ? 1 : 0);
        result(nil);
    } else if ([call.method isEqualToString:@"setActive"]) {
        NveSurfaceToken tok = {0, 0};
        ops->set_active(
            ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"active"] boolValue] ? 1 : 0);
        result(nil);
    } else if ([call.method isEqualToString:@"closeSession"]) {
        uint32_t sid = [args[@"sessionId"] unsignedIntValue];
        [self releaseTextureForSession:sid];
        NveSurfaceToken tok = {0, 0};
        ops->close_session(ops->host_ctx, tok, sid);
        result(nil);
    } else if ([call.method isEqualToString:@"pauseRecording"]) {
        NveSurfaceToken tok = {0, 0};
        ops->pause_recording(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue]);
        result(nil);
    } else if ([call.method isEqualToString:@"resumeRecording"]) {
        NveSurfaceToken tok = {0, 0};
        ops->resume_recording(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue]);
        result(nil);
    } else if ([call.method isEqualToString:@"onSurfaceTeardown"]) {
        NveSurfaceToken tok = {[args[@"surfaceId"] unsignedIntValue], 0};
        if (ops->on_surface_teardown) ops->on_surface_teardown(ops->host_ctx, tok);
        result(nil);
    } else {
        result(FlutterMethodNotImplemented);
    }
}

- (void)dealloc {
    if (_core) {
        nve_camera_apple_core_set_frame_callback(_core, NULL, NULL);
        nve_camera_apple_core_set_session_closed_callback(_core, NULL, NULL);
        nve_camera_apple_core_destroy(_core);
        _core = NULL;
    }
}

@end
