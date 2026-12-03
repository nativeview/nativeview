#import "NveCameraFlutterPlugin.h"
#import "NveCameraFlutterTexture.h"

#import <os/lock.h>
#include <atomic>
#include <cstring>
#include <vector>

#include <nve/camera/CameraHybridWire.generated.h>
#include <nve_camera_apple_core.h>

namespace {
struct NveFlutterCallbackBox;
}

@interface NveCameraFlutterPlugin () {
    NveCameraAppleCore* _core;
    NveFlutterCallbackBox* _cbBox;
    os_unfair_lock _texLock;
    std::atomic<uint64_t> _nextReqId;
}
@property(nonatomic, strong) id<FlutterTextureRegistry> textureRegistry;
@property(nonatomic, strong) FlutterMethodChannel* channel;
@property(nonatomic, strong) NSMutableDictionary<NSNumber*, NveCameraFlutterTexture*>* textures;
- (void)handleFrameForSession:(uint32_t)sessionId
                  pixelBuffer:(CVPixelBufferRef)pixelBuffer
                        width:(uint32_t)width
                       height:(uint32_t)height
                  rotationDeg:(uint16_t)rotationDeg
                     mirrored:(BOOL)mirrored;
- (int64_t)acquireTextureForSession:(uint32_t)sessionId;
- (void)releaseTextureForSession:(uint32_t)sessionId;
- (void)forwardEventId:(uint32_t)eventId target:(NveSurfaceToken)target bytes:(const uint8_t*)ptr len:(size_t)len;
@end

namespace {

enum class AsyncReplyKind : uint8_t { Void, Permission, OpenSession, RawBytes };

struct AsyncFlutterCtx {
    FlutterResult result;
    __weak NveCameraFlutterPlugin* plugin;
    AsyncReplyKind kind;
};

struct NveFlutterCallbackBox {
    os_unfair_lock lock = OS_UNFAIR_LOCK_INIT;
    bool detached = false;
    __weak NveCameraFlutterPlugin* plugin = nil;
};

struct BytesCollector {
    std::vector<uint8_t> bytes;
};

static NveCameraFlutterPlugin* _Nullable lockCallbackPlugin(void* ctx) {
    auto* box = static_cast<NveFlutterCallbackBox*>(ctx);
    if (!box) return nil;
    os_unfair_lock_lock(&box->lock);
    NveCameraFlutterPlugin* strong = box->detached ? nil : box->plugin;
    os_unfair_lock_unlock(&box->lock);
    return strong;
}

static NveSurfaceToken surfaceTokenFromArgs(NSDictionary* args) {
    NveSurfaceToken tok{};
    tok.surface_id = [args[@"surfaceId"] unsignedIntValue];
    tok.reload_gen = [args[@"reloadGen"] unsignedIntValue];
    return tok;
}

static uint64_t resolveRequestId(NSDictionary* args, std::atomic<uint64_t>& fallback) {
    uint64_t req = [args[@"requestId"] unsignedLongLongValue];
    return req != 0 ? req : fallback.fetch_add(1, std::memory_order_relaxed);
}

static FlutterError* errorForStatus(int32_t status) {
    return [FlutterError errorWithCode:[NSString stringWithFormat:@"NVE_%d", status]
                               message:[NSString stringWithFormat:@"camera host error (status=%d)", status]
                               details:nil];
}

static void replyStatus(FlutterResult result, int32_t status, id _Nullable okValue) {
    if (status < 0) {
        result(errorForStatus(status));
    } else {
        result(okValue);
    }
}

static void onBytesSink(void* ctx, const uint8_t* ptr, size_t len) {
    if (!ctx || !ptr || len == 0) return;
    auto* out = static_cast<BytesCollector*>(ctx);
    out->bytes.assign(ptr, ptr + len);
}

static void onAsyncDone(void* ctx, uint64_t /*request_id*/, int32_t status, const uint8_t* ptr, size_t len) {
    auto* box = static_cast<AsyncFlutterCtx*>(ctx);
    if (!box) return;
    FlutterResult result = box->result;
    NveCameraFlutterPlugin* plugin = box->plugin;
    AsyncReplyKind kind = box->kind;
    NSData* payload = (ptr && len > 0) ? [NSData dataWithBytes:ptr length:len] : nil;
    delete box;

    dispatch_async(dispatch_get_main_queue(), ^{
        if (status < 0) {
            result(errorForStatus(status));
            return;
        }
        switch (kind) {
            case AsyncReplyKind::Void:
                result(nil);
                break;
            case AsyncReplyKind::Permission: {
                NveC11WireReader r{};
                NveHybridCameraPermissionState perm = NVE_HYBRID_CAMERA_PERMISSION_STATE_DENIED;
                if (payload && nve_c11_reader_init(&r, static_cast<const uint8_t*>(payload.bytes), payload.length) &&
                    nve_hybrid_camera_decode_camera_permission_state(&r, &perm) && nve_c11_reader_finish(&r)) {
                    result(@(perm));
                } else {
                    result(errorForStatus(NVE_MOD_CODEC));
                }
                break;
            }
            case AsyncReplyKind::OpenSession: {
                NveC11WireReader r{};
                uint32_t sid = 0;
                if (payload && nve_c11_reader_init(&r, static_cast<const uint8_t*>(payload.bytes), payload.length) &&
                    nve_c11_reader_read_u32(&r, &sid) && nve_c11_reader_finish(&r) && sid > 0) {
                    int64_t tid = plugin ? [plugin acquireTextureForSession:sid] : -1;
                    if (tid >= 0) {
                        result(@{@"status": @(NVE_MOD_OK), @"sessionId": @(sid), @"textureId": @(tid)});
                    } else {
                        result(@{@"status": @(NVE_MOD_OK), @"sessionId": @(sid)});
                    }
                } else {
                    result(errorForStatus(NVE_MOD_CODEC));
                }
                break;
            }
            case AsyncReplyKind::RawBytes:
                result([FlutterStandardTypedData typedDataWithBytes:(payload ?: [NSData data])]);
                break;
        }
    });
}

static void onAppleFrame(void* ctx, uint32_t session_id, const NveVideoFrame* frame) {
    if (!frame) return;
    NveCameraFlutterPlugin* plugin = lockCallbackPlugin(ctx);
    if (plugin && frame->backing_kind == NVE_FRAME_BACKING_CV_PIXEL_BUFFER && frame->raw_handle != 0) {
        CVPixelBufferRef pb = (CVPixelBufferRef)(uintptr_t)frame->raw_handle;
        BOOL mirrored = (frame->flags & NVE_FRAME_FLAG_MIRRORED) != 0;
        [plugin handleFrameForSession:session_id
                          pixelBuffer:pb
                                width:frame->width
                               height:frame->height
                          rotationDeg:frame->rotation_deg
                             mirrored:mirrored];
    }
    if (frame->release_fn) {
        frame->release_fn(frame->lease_ctx);
    }
}

static void onAppleSessionClosed(void* ctx, uint32_t session_id) {
    NveCameraFlutterPlugin* plugin = lockCallbackPlugin(ctx);
    [plugin releaseTextureForSession:session_id];
}

static int32_t onAppleEventEmit(
    void* sink_ctx,
    NveSurfaceToken target,
    NveHostServiceId service_id,
    uint32_t event_id,
    uint32_t /*flags*/,
    const uint8_t* ptr,
    size_t len) {
    if (service_id != NVE_MOD_CAMERA_SERVICE_ID) return NVE_MOD_OK;
    NveCameraFlutterPlugin* plugin = lockCallbackPlugin(sink_ctx);
    if (!plugin) return NVE_MOD_OK;
    [plugin forwardEventId:event_id target:target bytes:ptr len:len];
    return NVE_MOD_OK;
}

static NSData* _Nullable typedDataBytes(id _Nullable value) {
    if ([value isKindOfClass:[FlutterStandardTypedData class]]) {
        return [(FlutterStandardTypedData*)value data];
    }
    if ([value isKindOfClass:[NSData class]]) {
        return (NSData*)value;
    }
    return nil;
}

}  // namespace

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
        _nextReqId.store(1, std::memory_order_relaxed);
        _textureRegistry = registry;
        _channel = channel;
        _textures = [NSMutableDictionary dictionary];
        _cbBox = new NveFlutterCallbackBox();
        _cbBox->plugin = self;
        _core = nve_camera_apple_core_create();
        NveDirectEventSink sink{};
        sink.emit_fn = &onAppleEventEmit;
        sink.sink_ctx = _cbBox;
        nve_camera_apple_core_set_event_sink(_core, sink);
        nve_camera_apple_core_set_frame_callback(_core, &onAppleFrame, _cbBox);
        nve_camera_apple_core_set_session_closed_callback(_core, &onAppleSessionClosed, _cbBox);
    }
    return self;
}

- (void)handleFrameForSession:(uint32_t)sessionId
                  pixelBuffer:(CVPixelBufferRef)pixelBuffer
                        width:(uint32_t)width
                       height:(uint32_t)height
                  rotationDeg:(uint16_t)rotationDeg
                     mirrored:(BOOL)mirrored {
    BOOL geometryChanged = NO;
    os_unfair_lock_lock(&_texLock);
    NveCameraFlutterTexture* tex = self.textures[@(sessionId)];
    if (!tex || tex.unregistered) {
        os_unfair_lock_unlock(&_texLock);
        return;
    }
    int64_t tid = tex.textureId;
    if (tex.lastWidth != width || tex.lastHeight != height ||
        tex.lastRotationDeg != rotationDeg || tex.lastMirrored != mirrored) {
        tex.lastWidth = width;
        tex.lastHeight = height;
        tex.lastRotationDeg = rotationDeg;
        tex.lastMirrored = mirrored;
        geometryChanged = YES;
    }
    os_unfair_lock_unlock(&_texLock);

    [tex updatePixelBuffer:pixelBuffer];

    __weak NveCameraFlutterPlugin* weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{
        NveCameraFlutterPlugin* strong = weakSelf;
        if (!strong) return;
        BOOL stillLive = NO;
        os_unfair_lock_lock(&strong->_texLock);
        NveCameraFlutterTexture* current = strong.textures[@(sessionId)];
        stillLive = (current == tex && !tex.unregistered);
        os_unfair_lock_unlock(&strong->_texLock);
        if (!stillLive) return;
        if (geometryChanged) {
            [strong.channel invokeMethod:@"onTextureGeometryChanged"
                               arguments:@{
                                   @"sessionId": @(sessionId),
                                   @"width": @(width),
                                   @"height": @(height),
                                   @"orientationDeg": @(rotationDeg),
                                   @"isMirrored": @(mirrored),
                               }];
        }
        [strong.textureRegistry textureFrameAvailable:tid];
    });
}

- (int64_t)acquireTextureForSession:(uint32_t)sessionId {
    os_unfair_lock_lock(&_texLock);
    NveCameraFlutterTexture* existing = self.textures[@(sessionId)];
    if (existing && !existing.unregistered) {
        int64_t tid = existing.textureId;
        os_unfair_lock_unlock(&_texLock);
        return tid;
    }
    os_unfair_lock_unlock(&_texLock);

    // Register with FlutterTextureRegistry strictly outside `_texLock` to prevent lock inversion.
    NveCameraFlutterTexture* fresh = [[NveCameraFlutterTexture alloc] initWithSessionId:sessionId];
    int64_t freshTid = [self.textureRegistry registerTexture:fresh];
    fresh.textureId = freshTid;

    int64_t duplicateTid = -1;
    int64_t resultTid = freshTid;
    os_unfair_lock_lock(&_texLock);
    NveCameraFlutterTexture* raced = self.textures[@(sessionId)];
    if (raced && !raced.unregistered) {
        resultTid = raced.textureId;
        duplicateTid = freshTid;
        fresh.unregistered = YES;
    } else {
        self.textures[@(sessionId)] = fresh;
    }
    os_unfair_lock_unlock(&_texLock);

    if (duplicateTid >= 0) {
        [self.textureRegistry unregisterTexture:duplicateTid];
    }
    return resultTid;
}

- (void)releaseTextureForSession:(uint32_t)sessionId {
    os_unfair_lock_lock(&_texLock);
    NveCameraFlutterTexture* removed = self.textures[@(sessionId)];
    if (removed) {
        removed.unregistered = YES;
        [self.textures removeObjectForKey:@(sessionId)];
    }
    os_unfair_lock_unlock(&_texLock);
    if (!removed) return;
    [removed clearBuffer];
    int64_t tid = removed.textureId;
    id<FlutterTextureRegistry> reg = self.textureRegistry;
    if ([NSThread isMainThread]) {
        [reg unregisterTexture:tid];
    } else {
        dispatch_async(dispatch_get_main_queue(), ^{
            [reg unregisterTexture:tid];
        });
    }
}

- (void)forwardEventId:(uint32_t)eventId target:(NveSurfaceToken)target bytes:(const uint8_t*)ptr len:(size_t)len {
    NSString* method = nil;
    NSDictionary* args = nil;
    NveC11WireReader r{};
    BOOL hasReader = (len > 0 && ptr != NULL) && nve_c11_reader_init(&r, ptr, len);

    switch (eventId) {
        case NVE_MOD_CAMERA_EVENT_DEVICE_LIST_CHANGED:
            method = @"onDeviceListChanged";
            args = @{@"surfaceId": @(target.surface_id), @"reloadGen": @(target.reload_gen)};
            break;
        case NVE_MOD_CAMERA_EVENT_SESSION_STATE_CHANGED: {
            uint32_t sid = 0;
            NveHybridCameraSessionState st = NVE_HYBRID_CAMERA_SESSION_STATE_IDLE;
            if (hasReader && nve_c11_reader_read_u32(&r, &sid) &&
                nve_hybrid_camera_decode_camera_session_state(&r, &st)) {
                if (st == NVE_HYBRID_CAMERA_SESSION_STATE_CLOSED) [self releaseTextureForSession:sid];
                method = @"onSessionStateChanged";
                args = @{@"surfaceId": @(target.surface_id), @"reloadGen": @(target.reload_gen), @"sessionId": @(sid), @"state": @(st)};
            }
            break;
        }
        case NVE_MOD_CAMERA_EVENT_INTERRUPTED: {
            uint32_t sid = 0;
            NveHybridCameraInterruptionReason reason = NVE_HYBRID_CAMERA_INTERRUPTION_REASON_UNKNOWN;
            if (hasReader && nve_c11_reader_read_u32(&r, &sid) &&
                nve_hybrid_camera_decode_camera_interruption_reason(&r, &reason)) {
                method = @"onInterrupted";
                args = @{@"surfaceId": @(target.surface_id), @"reloadGen": @(target.reload_gen), @"sessionId": @(sid), @"reason": @(reason)};
            }
            break;
        }
        case NVE_MOD_CAMERA_EVENT_THERMAL_STATE_CHANGED: {
            NveHybridCameraThermalState st = NVE_HYBRID_CAMERA_THERMAL_STATE_NOMINAL;
            if (hasReader && nve_hybrid_camera_decode_camera_thermal_state(&r, &st)) {
                method = @"onThermalStateChanged";
                args = @{@"state": @(st)};
            }
            break;
        }
        case NVE_MOD_CAMERA_EVENT_RECORDING_PROGRESS: {
            uint32_t sid = 0;
            uint64_t durationMs = 0, bytesWritten = 0;
            if (hasReader && nve_c11_reader_read_u32(&r, &sid) &&
                nve_c11_reader_read_u64(&r, &durationMs) && nve_c11_reader_read_u64(&r, &bytesWritten)) {
                method = @"onRecordingProgress";
                args = @{@"surfaceId": @(target.surface_id), @"reloadGen": @(target.reload_gen),
                         @"sessionId": @(sid), @"durationMs": @(durationMs), @"bytesWritten": @(bytesWritten)};
            }
            break;
        }
        case NVE_MOD_CAMERA_EVENT_ERROR: {
            uint32_t sid = 0, code = 0;
            NveC11StrView msg{};
            if (hasReader && nve_c11_reader_read_u32(&r, &sid) &&
                nve_c11_reader_read_u32(&r, &code) && nve_c11_reader_read_str(&r, &msg)) {
                NSString* text = (msg.ptr && msg.len > 0)
                    ? [[NSString alloc] initWithBytes:msg.ptr length:msg.len encoding:NSUTF8StringEncoding] : @"";
                method = @"onError";
                args = @{@"surfaceId": @(target.surface_id), @"reloadGen": @(target.reload_gen),
                         @"sessionId": @(sid), @"code": @(code), @"message": text ?: @""};
            }
            break;
        }
        default:
            break;
    }

    if (!method) return;
    __weak NveCameraFlutterPlugin* weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{
        [weakSelf.channel invokeMethod:method arguments:args];
    });
}

- (void)handleRefreshState:(const NveModCameraHostOps*)ops
                     token:(NveSurfaceToken)tok
                    result:(FlutterResult)result {
    NveHybridCameraCapabilities caps{};
    int32_t capRc = ops->capabilities(ops->host_ctx, tok, &caps);
    if (capRc < 0) {
        result(errorForStatus(capRc));
        return;
    }
    NveHybridCameraCapabilitiesView capView{
        caps.has_camera, caps.supports_photo, caps.supports_video_recording, caps.supports_torch,
        caps.supports_multi_cam, caps.supports_hdr, caps.supports_raw, caps.max_concurrent_sessions,
    };

    NveC11WireWriter capWriter{};
    nve_c11_writer_init(&capWriter);
    nve_hybrid_camera_encode_camera_capabilities(&capWriter, &capView);
    NSData* capData = [NSData dataWithBytes:nve_c11_writer_data(&capWriter) length:nve_c11_writer_len(&capWriter)];
    nve_c11_writer_free(&capWriter);

    NveHybridCameraPermissionState camPerm = NVE_HYBRID_CAMERA_PERMISSION_STATE_NOT_DETERMINED;
    NveHybridCameraPermissionState audioPerm = NVE_HYBRID_CAMERA_PERMISSION_STATE_NOT_DETERMINED;
    (void)ops->check_permission(ops->host_ctx, tok, 0, &camPerm);
    (void)ops->check_permission(ops->host_ctx, tok, 1, &audioPerm);

    BytesCollector devCollector;
    int32_t devRc = ops->list_devices(ops->host_ctx, tok, &onBytesSink, &devCollector);
    if (devRc < 0) {
        result(errorForStatus(devRc));
        return;
    }
    NSData* devData = [NSData dataWithBytes:devCollector.bytes.data() length:devCollector.bytes.size()];

    NSMutableDictionary<NSString*, FlutterStandardTypedData*>* formatsMap = [NSMutableDictionary dictionary];
    NveC11WireReader devReader{};
    uint32_t devCount = 0;
    if (!devCollector.bytes.empty() &&
        nve_c11_reader_init(&devReader, devCollector.bytes.data(), devCollector.bytes.size()) &&
        nve_c11_reader_read_u32(&devReader, &devCount)) {
        for (uint32_t i = 0; i < devCount; ++i) {
            NveHybridCameraDeviceInfoDecodeView devView{};
            if (!nve_hybrid_camera_decode_camera_device_info(&devReader, &devView)) break;
            if (!devView.id.ptr || devView.id.len == 0) continue;
            BytesCollector fmtCollector;
            if (ops->list_formats(ops->host_ctx, tok, devView.id.ptr, devView.id.len, &onBytesSink, &fmtCollector) >= 0) {
                NSString* devId = [[NSString alloc] initWithBytes:devView.id.ptr
                                                           length:devView.id.len
                                                         encoding:NSUTF8StringEncoding];
                if (devId) {
                    NSData* fData = [NSData dataWithBytes:fmtCollector.bytes.data() length:fmtCollector.bytes.size()];
                    formatsMap[devId] = [FlutterStandardTypedData typedDataWithBytes:fData];
                }
            }
        }
    }

    result(@{
        @"capabilities": [FlutterStandardTypedData typedDataWithBytes:capData],
        @"cameraPermission": @(camPerm),
        @"audioPermission": @(audioPerm),
        @"devices": [FlutterStandardTypedData typedDataWithBytes:devData],
        @"formats": formatsMap,
    });
}

- (void)handleMethodCall:(FlutterMethodCall*)call result:(FlutterResult)result {
    NSDictionary* args = [call.arguments isKindOfClass:[NSDictionary class]] ? call.arguments : @{};
    const NveModCameraHostOps* ops = _core ? nve_camera_apple_core_host_ops(_core) : NULL;
    if (!ops) {
        result(errorForStatus(NVE_MOD_NULL_HANDLE));
        return;
    }
    const NveSurfaceToken tok = surfaceTokenFromArgs(args);
    NSString* m = call.method;

    if ([m isEqualToString:@"refreshState"]) {
        [self handleRefreshState:ops token:tok result:result];
    } else if ([m isEqualToString:@"acquireTexture"]) {
        uint32_t sid = [args[@"sessionId"] unsignedIntValue];
        int64_t tid = [self acquireTextureForSession:sid];
        result(@{@"textureId": @(tid)});
    } else if ([m isEqualToString:@"releaseTexture"]) {
        [self releaseTextureForSession:[args[@"sessionId"] unsignedIntValue]];
        result(nil);
    } else if ([m isEqualToString:@"requestPermission"]) {
        uint64_t reqId = resolveRequestId(args, _nextReqId);
        auto* ctx = new AsyncFlutterCtx{result, self, AsyncReplyKind::Permission};
        int32_t rc = ops->request_permission(
            ops->host_ctx, tok, reqId, [args[@"includeAudio"] boolValue] ? 1 : 0, &onAsyncDone, ctx);
        if (rc < 0) { delete ctx; result(errorForStatus(rc)); }
    } else if ([m isEqualToString:@"openSession"]) {
        NSData* cfg = typedDataBytes(args[@"configWire"]);
        uint64_t reqId = resolveRequestId(args, _nextReqId);
        auto* ctx = new AsyncFlutterCtx{result, self, AsyncReplyKind::OpenSession};
        int32_t rc = ops->open_session(
            ops->host_ctx, tok, reqId, static_cast<const uint8_t*>(cfg.bytes), cfg.length, &onAsyncDone, ctx);
        if (rc < 0) { delete ctx; result(errorForStatus(rc)); }
    } else if ([m isEqualToString:@"configureSession"]) {
        NSData* cfg = typedDataBytes(args[@"configWire"]);
        uint64_t reqId = resolveRequestId(args, _nextReqId);
        auto* ctx = new AsyncFlutterCtx{result, self, AsyncReplyKind::Void};
        int32_t rc = ops->configure_session(
            ops->host_ctx, tok, reqId, [args[@"sessionId"] unsignedIntValue],
            static_cast<const uint8_t*>(cfg.bytes), cfg.length, &onAsyncDone, ctx);
        if (rc < 0) { delete ctx; result(errorForStatus(rc)); }
    } else if ([m isEqualToString:@"takePhoto"]) {
        NSData* opts = typedDataBytes(args[@"optsWire"]);
        uint64_t reqId = resolveRequestId(args, _nextReqId);
        auto* ctx = new AsyncFlutterCtx{result, self, AsyncReplyKind::RawBytes};
        int32_t rc = ops->take_photo(
            ops->host_ctx, tok, reqId, [args[@"sessionId"] unsignedIntValue],
            static_cast<const uint8_t*>(opts.bytes), opts.length, &onAsyncDone, ctx);
        if (rc < 0) { delete ctx; result(errorForStatus(rc)); }
    } else if ([m isEqualToString:@"takeSnapshot"]) {
        NSData* opts = typedDataBytes(args[@"optsWire"]);
        uint64_t reqId = resolveRequestId(args, _nextReqId);
        auto* ctx = new AsyncFlutterCtx{result, self, AsyncReplyKind::RawBytes};
        int32_t rc = ops->take_snapshot(
            ops->host_ctx, tok, reqId, [args[@"sessionId"] unsignedIntValue],
            static_cast<const uint8_t*>(opts.bytes), opts.length, &onAsyncDone, ctx);
        if (rc < 0) { delete ctx; result(errorForStatus(rc)); }
    } else if ([m isEqualToString:@"startRecording"]) {
        NSData* opts = typedDataBytes(args[@"optsWire"]);
        uint64_t reqId = resolveRequestId(args, _nextReqId);
        auto* ctx = new AsyncFlutterCtx{result, self, AsyncReplyKind::Void};
        int32_t rc = ops->start_recording(
            ops->host_ctx, tok, reqId, [args[@"sessionId"] unsignedIntValue],
            static_cast<const uint8_t*>(opts.bytes), opts.length, &onAsyncDone, ctx);
        if (rc < 0) { delete ctx; result(errorForStatus(rc)); }
    } else if ([m isEqualToString:@"stopRecording"]) {
        uint64_t reqId = resolveRequestId(args, _nextReqId);
        auto* ctx = new AsyncFlutterCtx{result, self, AsyncReplyKind::RawBytes};
        int32_t rc = ops->stop_recording(
            ops->host_ctx, tok, reqId, [args[@"sessionId"] unsignedIntValue], &onAsyncDone, ctx);
        if (rc < 0) { delete ctx; result(errorForStatus(rc)); }
    } else if ([m isEqualToString:@"setZoom"]) {
        replyStatus(result, ops->set_zoom(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"zoom"] floatValue]), nil);
    } else if ([m isEqualToString:@"rampZoom"]) {
        replyStatus(result, ops->ramp_zoom(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"zoom"] floatValue], [args[@"rate"] floatValue]), nil);
    } else if ([m isEqualToString:@"cancelZoomRamp"]) {
        replyStatus(result, ops->cancel_zoom_ramp(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue]), nil);
    } else if ([m isEqualToString:@"setTorch"]) {
        replyStatus(result, ops->set_torch(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"mode"] unsignedCharValue]), nil);
    } else if ([m isEqualToString:@"focusPoint"]) {
        replyStatus(result, ops->focus_point(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"x"] floatValue], [args[@"y"] floatValue]), nil);
    } else if ([m isEqualToString:@"setExposureBias"]) {
        replyStatus(result, ops->set_exposure_bias(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"ev"] floatValue]), nil);
    } else if ([m isEqualToString:@"setManualExposure"]) {
        replyStatus(result, ops->set_manual_exposure(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"iso"] floatValue], [args[@"durationNs"] unsignedLongLongValue]), nil);
    } else if ([m isEqualToString:@"setWhiteBalance"]) {
        replyStatus(result, ops->set_white_balance(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"mode"] unsignedCharValue], [args[@"temperatureK"] floatValue], [args[@"tint"] floatValue]), nil);
    } else if ([m isEqualToString:@"set3aLock"]) {
        replyStatus(result, ops->set_3a_lock(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"lockAf"] boolValue] ? 1 : 0, [args[@"lockAe"] boolValue] ? 1 : 0, [args[@"lockAwb"] boolValue] ? 1 : 0), nil);
    } else if ([m isEqualToString:@"setActive"]) {
        replyStatus(result, ops->set_active(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue], [args[@"active"] boolValue] ? 1 : 0), nil);
    } else if ([m isEqualToString:@"closeSession"]) {
        uint32_t sid = [args[@"sessionId"] unsignedIntValue];
        int32_t rc = ops->close_session(ops->host_ctx, tok, sid);
        if (rc >= 0) [self releaseTextureForSession:sid];
        replyStatus(result, rc, nil);
    } else if ([m isEqualToString:@"pauseRecording"]) {
        replyStatus(result, ops->pause_recording(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue]), nil);
    } else if ([m isEqualToString:@"resumeRecording"]) {
        replyStatus(result, ops->resume_recording(ops->host_ctx, tok, [args[@"sessionId"] unsignedIntValue]), nil);
    } else if ([m isEqualToString:@"onSurfaceTeardown"]) {
        if (ops->on_surface_teardown) {
            ops->on_surface_teardown(ops->host_ctx, tok);
        }
        result(nil);
    } else if ([m isEqualToString:@"cancel"]) {
        if (ops->cancel) {
            ops->cancel(ops->host_ctx, tok, [args[@"requestId"] unsignedLongLongValue]);
        }
        result(nil);
    } else {
        result(FlutterMethodNotImplemented);
    }
}

- (void)detachFromEngineForRegistrar:(NSObject<FlutterPluginRegistrar>*)registrar {
    (void)registrar;
    [self teardownCore];
}

- (void)teardownCore {
    if (!_core && !_cbBox) return;
    if (_cbBox) {
        os_unfair_lock_lock(&_cbBox->lock);
        _cbBox->detached = true;
        _cbBox->plugin = nil;
        os_unfair_lock_unlock(&_cbBox->lock);
    }
    if (_core) {
        NveDirectEventSink emptySink{};
        nve_camera_apple_core_set_event_sink(_core, emptySink);
        nve_camera_apple_core_set_frame_callback(_core, NULL, NULL);
        nve_camera_apple_core_set_session_closed_callback(_core, NULL, NULL);
    }
    os_unfair_lock_lock(&_texLock);
    NSArray<NveCameraFlutterTexture*>* liveTextures = [_textures allValues];
    for (NveCameraFlutterTexture* tex in liveTextures) {
        tex.unregistered = YES;
    }
    [_textures removeAllObjects];
    os_unfair_lock_unlock(&_texLock);

    id<FlutterTextureRegistry> reg = _textureRegistry;
    for (NveCameraFlutterTexture* tex in liveTextures) {
        [tex clearBuffer];
        int64_t tid = tex.textureId;
        if (reg && tid >= 0) {
            if ([NSThread isMainThread]) [reg unregisterTexture:tid];
            else dispatch_async(dispatch_get_main_queue(), ^{ [reg unregisterTexture:tid]; });
        }
    }
    if (_core) {
        nve_camera_apple_core_destroy(_core);
        _core = NULL;
    }
    if (_cbBox) {
        delete _cbBox;
        _cbBox = nullptr;
    }
}

- (void)dealloc {
    [self teardownCore];
}

@end
