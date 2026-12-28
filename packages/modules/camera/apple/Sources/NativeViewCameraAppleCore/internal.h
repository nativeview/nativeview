/* Private internal declarations shared across NativeViewCameraAppleCore source files. */
#ifndef NV_CAMERA_APPLE_INTERNAL_H
#define NV_CAMERA_APPLE_INTERNAL_H

#import "nv/camera/apple/core.h"

#if !__has_feature(objc_arc)
#error "NativeViewCameraAppleCore requires Objective-C ARC (-fobjc-arc)"
#endif

#include <pthread.h>
#include <stdatomic.h>

#define NV_CAM_APPLE_WIRE_USE_MODULES 0
#if defined(__clang__) && defined(__has_feature) && defined(__has_include)
#if __has_feature(modules) && !__has_include(<nv/camera/CameraHybridWire.generated.h>)
#undef NV_CAM_APPLE_WIRE_USE_MODULES
#define NV_CAM_APPLE_WIRE_USE_MODULES 1
#endif
#endif
#if NV_CAM_APPLE_WIRE_USE_MODULES
#pragma clang module import CNvAbi
#pragma clang module import CameraHybridAbi
#if defined(__has_include) && __has_include(<nv/camera/nv_camera_policy.generated.h>)
#include <nv/camera/nv_camera_barcode_policy.generated.h>
#include <nv/camera/nv_camera_policy.generated.h>
#else
#pragma clang module import CameraPolicyAbi
#endif
#else
#include <nv/host/private_api.h>
#include <nv/camera/CameraHybridWire.generated.h>
#include <nv/camera/nv_camera_barcode_policy.generated.h>
#include <nv/camera/nv_camera_policy.generated.h>
#endif
#undef NV_CAM_APPLE_WIRE_USE_MODULES

#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <os/lock.h>

#if !defined(TARGET_OS_VISION)
#define TARGET_OS_VISION 0
#endif

/* Neither watchOS nor standard visionOS exposes full `AVCapture*` / `VideoToolbox`. */
#define NV_CAMERA_APPLE_HAS_AVCAPTURE \
  ((TARGET_OS_OSX || TARGET_OS_IOS || TARGET_OS_TV) && !TARGET_OS_VISION && !TARGET_OS_WATCH)
#define NV_CAMERA_APPLE_AVCAPTURE_API API_AVAILABLE(macos(13.0), ios(16.0), tvos(17.0))

#if NV_CAMERA_APPLE_HAS_AVCAPTURE
#import <AVFoundation/AVFoundation.h>
#import <QuartzCore/QuartzCore.h>
#endif

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif TARGET_OS_IOS || TARGET_OS_TV || TARGET_OS_VISION
#import <UIKit/UIKit.h>
#endif

#include "internal_rust_syms.h"

@class NvCameraAppleCoreObj;
@class NvCameraApplePhotoOp;
@class NvCameraAppleRecorderObj;
@class NvCameraAppleBarcodeDelegate;

struct NativeViewCameraAppleCore {
  NvModCameraHostOps ops;
  pthread_mutex_t init_lock;
  void* retained_obj;
  bool destroyed;
  bool has_pending_sink;
  NvDirectEventSink pending_sink;
  NvCameraAppleFrameFn pending_frame_cb;
  void* pending_frame_ctx;
  NvCameraAppleSessionClosedFn pending_session_closed_cb;
  void* pending_session_closed_ctx;
};

struct NvCameraAppleRecorder {
  void* retained_obj;
};

typedef struct NvCamAppleSinkState {
  pthread_mutex_t lock;
  pthread_cond_t cv;
  uint64_t sink_gen;
  uint32_t active_inflight;
  uint32_t retired_inflight;
  uint32_t waiters;
  uint32_t inflight_waiter_depth;
  uint32_t retired_waiter_depth;
  bool draining;
  bool destroyed;
  NvDirectEventSink sink;
  NvDirectEventSink pendingSink;
} NvCamAppleSinkState;

#if NV_CAMERA_APPLE_HAS_AVCAPTURE
NV_CAMERA_APPLE_AVCAPTURE_API
@interface NvCameraAppleBarcodeDelegate : NSObject <AVCaptureMetadataOutputObjectsDelegate> {
 @public
  atomic_bool _invalidated;
}
@property(nonatomic, strong) AVCaptureMetadataOutput* metadataOutput;
@property(nonatomic, strong) dispatch_queue_t metadataQueue;
@end

NV_CAMERA_APPLE_AVCAPTURE_API
@interface NvCameraApplePreviewBinding : NSObject
@property(nonatomic, weak) CALayer* hostLayer;
@property(nonatomic, strong) AVCaptureVideoPreviewLayer* previewLayer;
@property(nonatomic, assign) uint8_t resizeMode;
@property(nonatomic, assign) uint8_t mirrorMode;
@property(nonatomic, assign) uint8_t orientationLock;
@property(nonatomic, assign) NvCameraApplePreviewFraming framing;
@end

@interface NvCameraAppleSessionObj : NSObject {
 @public
  os_unfair_lock _stateLock;
  atomic_bool _closed;
  bool _active;
  CVPixelBufferRef _latestPixelBuffer;
  uint64_t _latestFrameTimestampNs;
  uint16_t _latestFrameRotationDeg;
  bool _latestFrameMirrored;
}
@property(nonatomic, weak) NvCameraAppleCoreObj* coreObj;
@property(nonatomic, assign) uint32_t sessionId;
@property(nonatomic, assign) NvSurfaceToken surface;
@property(nonatomic, strong) dispatch_queue_t sessionQueue;
@property(nonatomic, strong) dispatch_queue_t videoQueue;
@property(nonatomic, strong) dispatch_queue_t snapshotQueue;
@property(nonatomic, strong) AVCaptureSession* captureSession NV_CAMERA_APPLE_AVCAPTURE_API;
@property(nonatomic, strong) AVCaptureDevice* videoDevice NV_CAMERA_APPLE_AVCAPTURE_API;
@property(nonatomic, strong) AVCaptureDeviceInput* videoInput NV_CAMERA_APPLE_AVCAPTURE_API;
@property(nonatomic, strong) AVCaptureDeviceInput* audioInput NV_CAMERA_APPLE_AVCAPTURE_API;
@property(nonatomic, strong) AVCaptureVideoDataOutput* videoOutput NV_CAMERA_APPLE_AVCAPTURE_API;
@property(nonatomic, strong) AVCaptureAudioDataOutput* audioOutput NV_CAMERA_APPLE_AVCAPTURE_API;
@property(nonatomic, strong) AVCapturePhotoOutput* photoOutput NV_CAMERA_APPLE_AVCAPTURE_API;
@property(nonatomic, strong) NvCameraAppleBarcodeDelegate* barcodeDelegate NV_CAMERA_APPLE_AVCAPTURE_API;
@property(nonatomic, strong) NSMutableArray<NvCameraAppleBarcodeDelegate*>* retiringBarcodeDelegates NV_CAMERA_APPLE_AVCAPTURE_API;
@property(nonatomic, strong) NvCameraAppleRecorderObj* recorder;
@property(nonatomic, strong) NSMutableArray<NvCameraApplePhotoOp*>* pendingPhotos NV_CAMERA_APPLE_AVCAPTURE_API;
@property(nonatomic, strong) NSMutableArray<NvCameraApplePreviewBinding*>* previews NV_CAMERA_APPLE_AVCAPTURE_API;
@property(nonatomic, strong) NSMutableArray<id<NSObject>>* observers;
@property(nonatomic, assign) uint32_t activeWidth;
@property(nonatomic, assign) uint32_t activeHeight;
@property(nonatomic, assign) OSType activePixelFormat;
@property(nonatomic, strong) AVCaptureDeviceFormat* desiredFormat NV_CAMERA_APPLE_AVCAPTURE_API;
@property(nonatomic, assign) bool hasDesiredFrameDuration;
@property(nonatomic, assign) CMTime desiredFrameDuration;
@property(nonatomic, assign) NvHybridCameraPhotoQualityPrioritization photoQualityPrioritization;
@property(nonatomic, assign) uint32_t maxPhotoWidth;
@property(nonatomic, assign) uint32_t maxPhotoHeight;
@property(nonatomic, assign) bool isFrontCamera;
@property(nonatomic, assign) bool hdrEnabled;
@property(nonatomic, assign) bool multiCamEnabled;
@property(nonatomic, assign) bool observersInstalled;
@property(nonatomic, assign) bool configuredEnablePhoto;
@property(nonatomic, assign) bool configuredEnableVideo;
@property(nonatomic, assign) bool configuredEnableAudio;
@property(nonatomic, assign) bool configuredEnableFrameProcessor;
@property(nonatomic, assign) bool configuredEnableHdr;
@property(nonatomic, assign) bool configuredHasFormatId;
@property(nonatomic, assign) uint32_t configuredFormatId;
@property(nonatomic, assign) uint32_t configuredConstraintCount;
@property(nonatomic, assign) bool configuredHasMaxPhotoDims;
@property(nonatomic, assign) uint32_t configuredMaxPhotoW;
@property(nonatomic, assign) uint32_t configuredMaxPhotoH;
@property(nonatomic, assign) NvHybridCameraPhotoQualityPrioritization configuredPhotoQualityPrioritization;
@property(nonatomic, assign) float configuredTargetFps;
@property(nonatomic, assign) bool configuredBarcodeEnabled;
@property(nonatomic, assign) uint32_t configuredBarcodeFormatsMask;
@property(nonatomic, assign) uint32_t configuredBarcodeThrottleMs;

- (instancetype)initWithCoreObj:(NvCameraAppleCoreObj*)coreObj surface:(NvSurfaceToken)surface;
- (void)installSessionObservers NV_CAMERA_APPLE_AVCAPTURE_API;
@end

NV_CAMERA_APPLE_AVCAPTURE_API
@interface NvCameraAppleSessionObj (NvSampleBufferDelegates)
    <AVCaptureVideoDataOutputSampleBufferDelegate, AVCaptureAudioDataOutputSampleBufferDelegate>
@end
#else
@interface NvCameraAppleSessionObj : NSObject {
 @public
  os_unfair_lock _stateLock;
  atomic_bool _closed;
  bool _active;
  CVPixelBufferRef _latestPixelBuffer;
  uint64_t _latestFrameTimestampNs;
  uint16_t _latestFrameRotationDeg;
  bool _latestFrameMirrored;
}
@property(nonatomic, weak) NvCameraAppleCoreObj* coreObj;
@property(nonatomic, assign) uint32_t sessionId;
@property(nonatomic, assign) NvSurfaceToken surface;
@property(nonatomic, strong) dispatch_queue_t sessionQueue;
@property(nonatomic, strong) dispatch_queue_t videoQueue;
@property(nonatomic, strong) dispatch_queue_t snapshotQueue;
@property(nonatomic, strong) NSMutableArray<id<NSObject>>* observers;

- (instancetype)initWithCoreObj:(NvCameraAppleCoreObj*)coreObj surface:(NvSurfaceToken)surface;
@end
#endif

/* Session state events (`session_events.m`), shared by both session implementations. */
@interface NvCameraAppleSessionObj (NvSessionEvents)
- (void)emitSessionState:(NvHybridCameraSessionState)state;
@end

#if TARGET_OS_IOS
/* Clamps requested zoom strictly inside `[minAvailableVideoZoomFactor, maxAvailableVideoZoomFactor]`
 * so virtual/multi-cam/ProRAW/stabilized sessions never throw `NSInvalidArgumentException`. */
static inline CGFloat nv_cam_apple_clamp_zoom_for_device(AVCaptureDevice* dev, float zoom) {
  CGFloat minZ = dev.minAvailableVideoZoomFactor;
  CGFloat maxZ = dev.maxAvailableVideoZoomFactor;
  if (!(minZ > 0.0)) minZ = 1.0;
  if (!(maxZ >= minZ)) maxZ = minZ;
  CGFloat z = (CGFloat)zoom;
  if (z < minZ) z = minZ;
  if (z > maxZ) z = maxZ;
  return z;
}
#endif

/* Inline helpers shared across core files. */
static inline bool nv_session_is_closed(NvCameraAppleSessionObj* session) {
  return session == nil || atomic_load_explicit(&session->_closed, memory_order_acquire);
}

#if NV_CAMERA_APPLE_HAS_AVCAPTURE
NV_CAMERA_APPLE_AVCAPTURE_API
static inline AVCaptureSession* nv_session_capture_session(NvCameraAppleSessionObj* session) {
  if (session == nil) return nil;
  os_unfair_lock_lock(&session->_stateLock);
  AVCaptureSession* cs = session.captureSession;
  os_unfair_lock_unlock(&session->_stateLock);
  return cs;
}

NV_CAMERA_APPLE_AVCAPTURE_API
static inline AVCaptureDevice* nv_session_video_device(NvCameraAppleSessionObj* session) {
  if (session == nil) return nil;
  os_unfair_lock_lock(&session->_stateLock);
  AVCaptureDevice* dev = session.videoDevice;
  os_unfair_lock_unlock(&session->_stateLock);
  return dev;
}

NV_CAMERA_APPLE_AVCAPTURE_API
static inline AVCapturePhotoOutput* nv_session_photo_output(NvCameraAppleSessionObj* session) {
  if (session == nil) return nil;
  os_unfair_lock_lock(&session->_stateLock);
  AVCapturePhotoOutput* out = session.photoOutput;
  os_unfair_lock_unlock(&session->_stateLock);
  return out;
}
#endif

static inline int64_t nv_cam_cmtime_to_ns_signed(CMTime t) {
  if (!CMTIME_IS_NUMERIC(t) || t.timescale == 0) return 0;
  const CMTime converted = CMTimeConvertScale(t, 1000000000, kCMTimeRoundingMethod_RoundHalfAwayFromZero);
  return CMTIME_IS_NUMERIC(converted) ? converted.value : 0;
}

static inline uint64_t nv_cam_cmtime_to_ns_u64(CMTime t) {
  const int64_t ns = nv_cam_cmtime_to_ns_signed(t);
  return ns > 0 ? (uint64_t)ns : 0u;
}

static inline void nv_cam_apple_remove_observers(NSMutableArray<id<NSObject>>* observers) {
  if (observers == nil || observers.count == 0u) return;
  NSNotificationCenter* nc = [NSNotificationCenter defaultCenter];
  for (id<NSObject> tok in observers) {
    [nc removeObserver:tok];
  }
  [observers removeAllObjects];
}

static inline NvSurfaceToken nv_cam_canonicalize_surface(NvSurfaceToken surface) {
  if (surface.surface_id == 0u) {
    surface.reload_gen = 0u;
  }
  return surface;
}

static inline bool nv_cam_surface_is_null(NvSurfaceToken surface) {
  return surface.surface_id == 0u;
}

static inline bool nv_cam_surface_eq(NvSurfaceToken a, NvSurfaceToken b) {
  a = nv_cam_canonicalize_surface(a);
  b = nv_cam_canonicalize_surface(b);
  return a.surface_id == b.surface_id && a.reload_gen == b.reload_gen;
}

static inline bool nv_cam_surface_allows_session(NvSurfaceToken caller, NvSurfaceToken owner) {
  caller = nv_cam_canonicalize_surface(caller);
  owner = nv_cam_canonicalize_surface(owner);
  if (caller.surface_id == 0u || owner.surface_id == 0u) {
    return true;
  }
  return caller.surface_id == owner.surface_id && caller.reload_gen == owner.reload_gen;
}

static inline size_t nv_cam_apple_decode_constraints(
    const NvHybridCameraSessionConfigDecodeView* cfg,
    NvHybridCameraConstraint* out_buf,
    size_t cap) {
  size_t len = 0u;
  NvC11WireReader r;
  uint32_t total = 0u;
  if (nv_hybrid_camera_camera_session_config_constraints_iter_init(cfg, &r, &total)) {
    for (uint32_t i = 0u; i < total && len < cap; ++i) {
      NvHybridCameraConstraintView c;
      if (nv_hybrid_camera_camera_session_config_constraints_iter_next(&r, &c)) {
        out_buf[len++] = c;
      }
    }
  }
  return len;
}

/* Discovery & core helpers (all operate on ARC-managed `NvCameraAppleCoreObj*`). */
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
NV_CAMERA_APPLE_AVCAPTURE_API
NSArray<AVCaptureDevice*>* nv_cam_apple_all_devices(void);
NV_CAMERA_APPLE_AVCAPTURE_API
NvHybridCameraPosition nv_cam_apple_device_position(AVCaptureDevice* dev);
NV_CAMERA_APPLE_AVCAPTURE_API
NvHybridCameraLensKind nv_cam_apple_device_lens_kind(AVCaptureDevice* dev);
#endif
NvHybridCameraPixelFormatKind nv_cam_apple_pixel_format_from_fourcc(FourCharCode fourcc);
NSString* nv_cam_apple_nsstring_from_view(NvC11StrView view);
NvHybridCameraThermalState nv_cam_apple_thermal_state_now(void);

NvCameraAppleCoreObj* nv_cam_apple_core_obj(const NativeViewCameraAppleCore* core);
bool nv_cam_apple_core_is_destroyed(NvCameraAppleCoreObj* coreObj);
bool nv_cam_apple_begin_sink_cb(NvCameraAppleCoreObj* coreObj, NvDirectEventSink* out_sink);
void nv_cam_apple_end_sink_cb(NvCameraAppleCoreObj* coreObj);
void nv_cam_apple_sink_init(NvCamAppleSinkState* state);
void nv_cam_apple_sink_deinit(NvCamAppleSinkState* state);
bool nv_cam_apple_sink_begin(
    NvCamAppleSinkState* state, const void* owner_key, NvDirectEventSink* out_sink);
void nv_cam_apple_sink_end(NvCamAppleSinkState* state, const void* owner_key);
void nv_cam_apple_sink_swap(
    NvCamAppleSinkState* state, const void* owner_key, NvDirectEventSink new_sink);
bool nv_cam_apple_sink_clear_if_ctx(
    NvCamAppleSinkState* state, const void* owner_key, const void* expected_ctx);
void nv_cam_apple_sink_destroy_and_drain(NvCamAppleSinkState* state, const void* owner_key);
bool nv_cam_apple_sink_is_draining(NvCamAppleSinkState* state);
uint32_t nv_cam_apple_sink_waiter_count(NvCamAppleSinkState* state);
void nv_cam_apple_get_frame_cb(
    NvCameraAppleCoreObj* coreObj, NvCameraAppleFrameFn* out_cb, void** out_ctx);
void nv_cam_apple_notify_session_closed(NvCameraAppleCoreObj* coreObj, uint32_t session_id);
uint64_t nv_cam_apple_next_frame_seq(NvCameraAppleCoreObj* coreObj);
bool nv_cam_apple_cancel_is_recorded(NvCameraAppleCoreObj* coreObj, uint64_t request_id);
void nv_cam_apple_cancel_record(NvCameraAppleCoreObj* coreObj, uint64_t request_id);

bool nv_cam_apple_core_dispatch_pending_open(
    NvCameraAppleCoreObj* coreObj, NvCameraAppleSessionObj* session, dispatch_block_t block);
void nv_cam_apple_core_finish_pending_open(
    NvCameraAppleCoreObj* coreObj, NvCameraAppleSessionObj* session);
uint32_t nv_cam_apple_core_register_session(
    NvCameraAppleCoreObj* coreObj, NvCameraAppleSessionObj* session);
NvCameraAppleSessionObj* nv_cam_apple_session_lookup(
    NvCameraAppleCoreObj* coreObj, uint32_t session_id);
NvCameraAppleSessionObj* nv_cam_apple_session_lookup_for_surface(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id);
NvCameraAppleSessionObj* nv_cam_apple_core_remove_session(
    NvCameraAppleCoreObj* coreObj, uint32_t session_id);
NvCameraAppleSessionObj* nv_cam_apple_core_remove_session_for_surface(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id);
NSArray<NvCameraAppleSessionObj*>* nv_cam_apple_core_all_sessions(NvCameraAppleCoreObj* coreObj);

int32_t nv_cam_apple_emit_pb_internal(
    NvCameraAppleCoreObj* coreObj, uint32_t session_id, CVPixelBufferRef pb,
    uint64_t timestamp_ns, uint16_t rotation_deg, bool mirrored);

/* Discovery & permission ops. */
int32_t nv_cam_apple_capabilities_impl(void* host_ctx, NvSurfaceToken surface, NvHybridCameraCapabilities* out_ok);
int32_t nv_cam_apple_check_permission_impl(
    void* host_ctx, NvSurfaceToken surface, uint8_t include_audio, NvHybridCameraPermissionState* out_ok);
int32_t nv_cam_apple_request_permission_impl(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint8_t include_audio,
    NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_cam_apple_list_devices_impl(
    void* host_ctx, NvSurfaceToken surface, NvBytesSink on_ok, void* ok_ctx);
int32_t nv_cam_apple_list_formats_impl(
    void* host_ctx, NvSurfaceToken surface, const uint8_t* device_id_ptr, size_t device_id_len,
    NvBytesSink on_ok, void* ok_ctx);

/* Session, controls, capture & recorder ops. */
int32_t nv_cam_apple_open_session_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_cam_apple_configure_session_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_cam_apple_set_active_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, uint8_t active);
int32_t nv_cam_apple_close_session_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id);
void nv_cam_apple_session_close_sync(NvCameraAppleSessionObj* session, NvCameraAppleCoreObj* coreObj);

int32_t nv_cam_apple_set_zoom_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, float zoom);
int32_t nv_cam_apple_set_torch_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, NvHybridCameraTorchMode mode);
int32_t nv_cam_apple_focus_point_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, float x, float y);
int32_t nv_cam_apple_set_exposure_bias_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, float ev);
int32_t nv_cam_apple_ramp_zoom_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    float zoom, float rate);
int32_t nv_cam_apple_cancel_zoom_ramp_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id);
int32_t nv_cam_apple_set_manual_exposure_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    float iso, uint64_t duration_ns);
int32_t nv_cam_apple_set_white_balance_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraWhiteBalanceMode mode, float temperature_k, float tint);
int32_t nv_cam_apple_set_3a_lock_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb);
int32_t nv_cam_apple_take_photo_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_cam_apple_take_snapshot_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx);
void nv_session_update_latest_pb(
    NvCameraAppleSessionObj* session, CVPixelBufferRef pb,
    uint64_t ts_ns, uint16_t rotation_deg, bool mirrored);
void nv_session_clear_latest_pb(NvCameraAppleSessionObj* session);
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
NV_CAMERA_APPLE_AVCAPTURE_API
uint16_t nv_cam_apple_connection_rotation_deg(AVCaptureConnection* connection);
#endif
int32_t nv_cam_apple_start_recording_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx);
int32_t nv_cam_apple_pause_recording_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id);
int32_t nv_cam_apple_resume_recording_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id);
int32_t nv_cam_apple_stop_recording_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NvAsyncBytesDone on_done, void* done_ctx);
void nv_cam_apple_cancel_session_ops(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id);
void nv_cam_apple_session_cancel_all_photos(NvCameraAppleSessionObj* session);
void nv_cam_apple_session_cancel_photo_req(NvCameraAppleSessionObj* session, uint64_t request_id);
void nv_cam_apple_session_cancel_rec_sync(NvCameraAppleSessionObj* session);

/* Photo & ARC-managed recorder internals. */
void nv_cam_apple_extract_photo_exif_ns(NSData* data, NvCameraApplePhotoExif* out);
NSData* nv_cam_apple_sanitize_photo_data_ns(
    NSData* data, bool preserve_exif, bool strip_hdr_gain_map, uint8_t quality);
void nv_cam_apple_resolve_photo_paths_ns(
    NSString* requestedPath,
    NvHybridPhotoCaptureFormat format,
    bool actualIsHeif,
    NSString** outMainPath,
    NSString** outRawPath);

#if NV_CAMERA_APPLE_HAS_AVCAPTURE
NV_CAMERA_APPLE_AVCAPTURE_API
NvCameraApplePhotoOp* nv_cam_apple_photo_begin(
    AVCapturePhotoOutput* photoOutput, AVCaptureDevice* videoDevice, uint64_t request_id,
    const NvHybridPhotoCaptureOptionsView* opts,
    NvHybridCameraPhotoQualityPrioritization prioritization,
    uint32_t max_photo_width, uint32_t max_photo_height,
    bool is_mirrored, uint16_t orientation_deg,
    NvAsyncBytesDone on_done, void* done_ctx,
    bool (^register_op)(NvCameraApplePhotoOp* op),
    void (^on_release)(NvCameraApplePhotoOp* op));
NV_CAMERA_APPLE_AVCAPTURE_API
void nv_cam_apple_photo_cancel_op(NvCameraApplePhotoOp* op, int32_t err_code);
NV_CAMERA_APPLE_AVCAPTURE_API
uint64_t nv_cam_apple_photo_op_req_id(NvCameraApplePhotoOp* op);

NvCameraAppleRecorderObj* nv_cam_apple_recorder_obj_start(
    const char* output_path_utf8, uint32_t width, uint32_t height,
    uint32_t bitrate_bps, bool enable_audio, int32_t* out_status);
NvCameraAppleRecorderObj* nv_cam_apple_recorder_obj_start_ex(
    const char* output_path_utf8, uint32_t width, uint32_t height,
    uint32_t bitrate_bps, bool enable_audio, bool enable_hdr,
    OSType pixel_format, int32_t* out_status, bool* out_disk_full);
void nv_cam_apple_recorder_obj_set_min_disk_bytes(
    NvCameraAppleRecorderObj* obj, uint64_t min_stop_bytes);
int32_t nv_cam_apple_recorder_obj_append_video_dispatch(
    NvCameraAppleRecorderObj* obj, CVPixelBufferRef pb, int64_t pts_ns, bool wait_if_busy);
int32_t nv_cam_apple_recorder_obj_append_video_sb(
    NvCameraAppleRecorderObj* obj, CMSampleBufferRef sb);
int32_t nv_cam_apple_recorder_obj_append_audio_sb(
    NvCameraAppleRecorderObj* obj, CMSampleBufferRef sb);
void nv_cam_apple_recorder_obj_set_limits(
    NvCameraAppleRecorderObj* obj, uint64_t max_dur_ms, uint64_t max_bytes);
void nv_cam_apple_recorder_obj_set_progress_sink(
    NvCameraAppleRecorderObj* obj, NvCameraAppleCoreObj* coreObj,
    NvSurfaceToken surface, uint32_t session_id);
int32_t nv_cam_apple_recorder_obj_pause(NvCameraAppleRecorderObj* obj);
int32_t nv_cam_apple_recorder_obj_resume(NvCameraAppleRecorderObj* obj);
void nv_cam_apple_recorder_obj_stop_async(
    NvCameraAppleRecorderObj* obj,
    void (^completion)(int32_t, uint64_t, uint64_t, uint32_t, uint32_t, bool, NSString*));
int32_t nv_cam_apple_recorder_obj_cancel(NvCameraAppleRecorderObj* obj);
void nv_cam_apple_recorder_obj_destroy_sync(NvCameraAppleRecorderObj* obj);
AVFileType nv_cam_apple_recorder_file_type_for_path(NSString* path);
#endif
uint64_t nv_cam_apple_recorder_file_size_at_path(NSString* path);
CMSampleBufferRef nv_cam_apple_recorder_copy_sample_with_offset(
    CMSampleBufferRef sb, int64_t offset_ns);
bool nv_cam_apple_volume_available_ns(NSString* path, uint64_t* out_bytes);
bool nv_cam_apple_volume_available_statvfs_ns(NSString* path, uint64_t* out_bytes);
const char* nv_cam_apple_continuity_lens_suffix(NvCameraAppleContinuityLens lens);
bool nv_cam_apple_continuity_set_lens_ns(NSString* unique_id, NvCameraAppleContinuityLens lens);
NvCameraAppleContinuityLens nv_cam_apple_continuity_get_lens_ns(NSString* unique_id);
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
NV_CAMERA_APPLE_AVCAPTURE_API
AVCaptureDevice* nv_cam_apple_select_device(
    const NvHybridCameraSessionConfigDecodeView* cfg,
    NvCameraAppleContinuityLens* out_continuity_lens);
NV_CAMERA_APPLE_AVCAPTURE_API
bool nv_cam_apple_device_supports_continuity_lens_switch(AVCaptureDevice* dev);
void nv_cam_apple_record_session_topology_locked(
    NvCameraAppleSessionObj* session,
    const NvHybridCameraSessionConfigDecodeView* cfg);
NV_CAMERA_APPLE_AVCAPTURE_API
bool nv_cam_apple_try_fast_continuity_lens_switch(
    NvCameraAppleSessionObj* session,
    AVCaptureDevice* dev,
    const NvHybridCameraSessionConfigDecodeView* cfg,
    NvCameraAppleContinuityLens target_lens,
    bool start_if_active);
#endif
void nv_cam_apple_init_default_video_effects(void);
id nv_cam_apple_install_effects_observer(NvCameraAppleCoreObj* obj);
void nv_cam_apple_uninstall_effects_observer(id observer);
int32_t nv_cam_apple_get_video_effects_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, NvBytesSink on_ok, void* ok_ctx);
int32_t nv_cam_apple_set_video_effect_enabled_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraVideoEffectKind effect, uint8_t enabled);
int32_t nv_cam_apple_set_video_effect_intensity_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraVideoEffectKind effect, float value);
int32_t nv_cam_apple_set_background_replacement_url_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    const uint8_t* url_ptr, size_t url_len);
int32_t nv_cam_apple_perform_reaction_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraReactionKind reaction);
int32_t nv_cam_apple_show_system_video_effects_ui_impl(
    void* host_ctx, NvSurfaceToken surface);
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
NV_CAMERA_APPLE_AVCAPTURE_API
size_t nv_cam_apple_collect_supported_photo_dims(
    AVCaptureDeviceFormat* fmt, NvHybridCameraDimensions* out_dims, size_t cap,
    uint32_t* out_max_w, uint32_t* out_max_h);
NV_CAMERA_APPLE_AVCAPTURE_API
int32_t nv_cam_apple_apply_device_format_and_controls(
    AVCaptureDevice* dev, const NvHybridCameraSessionConfigDecodeView* cfg,
    uint32_t* out_w, uint32_t* out_h, bool* out_hdr_active,
    AVCaptureDeviceFormat* __strong* out_desired_format,
    bool* out_has_frame_dur, CMTime* out_frame_dur);
NV_CAMERA_APPLE_AVCAPTURE_API
void nv_cam_apple_commit_config_preserving_format(
    AVCaptureSession* cs, AVCaptureDevice* dev,
    AVCaptureDeviceFormat* desired_format, bool has_frame_dur, CMTime frame_dur);
NV_CAMERA_APPLE_AVCAPTURE_API
void nv_cam_apple_commit_and_reconcile_config(
    AVCaptureSession* cs, AVCaptureDevice* dev,
    AVCaptureDeviceFormat* desired_format, bool has_frame_dur, CMTime frame_dur,
    AVCapturePhotoOutput* photoOutput, uint32_t desired_max_w, uint32_t desired_max_h,
    uint32_t* out_w, uint32_t* out_h);
NV_CAMERA_APPLE_AVCAPTURE_API
void nv_cam_apple_reconcile_photo_output_dims(
    AVCaptureSession* cs, AVCaptureDevice* dev, AVCapturePhotoOutput* photoOutput,
    uint32_t desired_max_w, uint32_t desired_max_h);
NV_CAMERA_APPLE_AVCAPTURE_API
void nv_cam_apple_start_running_preserving_format(NvCameraAppleSessionObj* session);
NV_CAMERA_APPLE_AVCAPTURE_API
void nv_cam_apple_configure_photo_output(
    AVCapturePhotoOutput* photoOutput,
    AVCaptureDevice* dev,
    const NvHybridCameraSessionConfigDecodeView* cfg,
    NvHybridCameraPhotoQualityPrioritization* out_prio,
    uint32_t* out_max_pw,
    uint32_t* out_max_ph);
NV_CAMERA_APPLE_AVCAPTURE_API
void nv_cam_apple_apply_preview_props(
    AVCaptureVideoPreviewLayer* layer, uint8_t resize_mode, uint8_t mirror_mode,
    uint8_t orientation_lock, bool is_front_camera);
uint32_t nv_cam_apple_barcode_formats_mask(const NvHybridBarcodeScanConfigDecodeView* scan);
NV_CAMERA_APPLE_AVCAPTURE_API
NvCameraAppleBarcodeDelegate* nv_cam_apple_barcode_detach_output(
    NvCameraAppleSessionObj* session, AVCaptureSession* cs);
NV_CAMERA_APPLE_AVCAPTURE_API
void nv_cam_apple_barcode_attach_output(
    NvCameraAppleSessionObj* session,
    AVCaptureSession* cs,
    const NvHybridCameraSessionConfigDecodeView* cfg);
NV_CAMERA_APPLE_AVCAPTURE_API
void nv_cam_apple_barcode_apply_types(NvCameraAppleSessionObj* session, AVCaptureSession* cs);
NV_CAMERA_APPLE_AVCAPTURE_API
void nv_cam_apple_barcode_complete_after_drain(
    NvCameraAppleSessionObj* session,
    NvCameraAppleBarcodeDelegate* detached,
    dispatch_block_t completion);
#endif
void nv_cam_apple_barcode_drain(NvCameraAppleSessionObj* session);

#endif /* NV_CAMERA_APPLE_INTERNAL_H */
