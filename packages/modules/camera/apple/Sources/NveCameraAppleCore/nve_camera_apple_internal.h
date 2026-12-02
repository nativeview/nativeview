/* Private internal declarations shared across NveCameraAppleCore source files. */
#ifndef NVE_CAMERA_APPLE_INTERNAL_H
#define NVE_CAMERA_APPLE_INTERNAL_H

#import "nve_camera_apple_core.h"

#if !__has_feature(objc_arc)
#error "NveCameraAppleCore requires Objective-C ARC (-fobjc-arc)"
#endif

#define NVE_CAM_APPLE_WIRE_USE_MODULES 0
#if defined(__clang__) && defined(__has_feature) && defined(__has_include)
#if __has_feature(modules) && !__has_include(<nve/camera/CameraHybridWire.generated.h>)
#undef NVE_CAM_APPLE_WIRE_USE_MODULES
#define NVE_CAM_APPLE_WIRE_USE_MODULES 1
#endif
#endif
#if NVE_CAM_APPLE_WIRE_USE_MODULES
#pragma clang module import CNveAbi
#pragma clang module import CameraHybridAbi
#else
#include <nve/camera/CameraHybridWire.generated.h>
#endif
#undef NVE_CAM_APPLE_WIRE_USE_MODULES

#import <AVFoundation/AVFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#import <QuartzCore/QuartzCore.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <os/lock.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
#import <UIKit/UIKit.h>
#endif

#ifdef NVE_CAMERA_APPLE_RUST_BUILD
/* Keep both ObjC class names and internal C helper symbols distinct in Cargo builds. */
#define NveCameraAppleCoreObj NveCameraAppleRustCoreObj
#define NveCameraAppleSessionObj NveCameraAppleRustSessionObj
#define NveCameraApplePhotoOp NveCameraAppleRustPhotoOp
#define NveCameraAppleRecorderObj NveCameraAppleRustRecorderObj
#define NveCameraApplePreviewBinding NveCameraAppleRustPreviewBinding
#define nve_cam_apple_all_devices nve_cam_apple_rs_all_devices
#define nve_cam_apple_device_position nve_cam_apple_rs_device_position
#define nve_cam_apple_device_lens_kind nve_cam_apple_rs_device_lens_kind
#define nve_cam_apple_pixel_format_from_fourcc nve_cam_apple_rs_pixel_format_from_fourcc
#define nve_cam_apple_nsstring_from_view nve_cam_apple_rs_nsstring_from_view
#define nve_cam_apple_thermal_state_now nve_cam_apple_rs_thermal_state_now
#define nve_cam_apple_get_sink nve_cam_apple_rs_get_sink
#define nve_cam_apple_get_frame_cb nve_cam_apple_rs_get_frame_cb
#define nve_cam_apple_emit_pb_internal nve_cam_apple_rs_emit_pb_internal
#define nve_cam_apple_next_frame_seq nve_cam_apple_rs_next_frame_seq
#define nve_cam_apple_cancel_is_recorded nve_cam_apple_rs_cancel_is_recorded
#define nve_cam_apple_cancel_record nve_cam_apple_rs_cancel_record
#define nve_cam_apple_core_track_pending_open nve_cam_apple_rs_core_track_pending_open
#define nve_cam_apple_core_finish_pending_open nve_cam_apple_rs_core_finish_pending_open
#define nve_cam_apple_core_register_session nve_cam_apple_rs_core_register_session
#define nve_cam_apple_core_remove_session nve_cam_apple_rs_core_remove_session
#define nve_cam_apple_core_remove_session_for_surface nve_cam_apple_rs_core_remove_session_for_surface
#define nve_cam_apple_core_all_sessions nve_cam_apple_rs_core_all_sessions
#define nve_cam_apple_session_lookup nve_cam_apple_rs_session_lookup
#define nve_cam_apple_session_lookup_for_surface nve_cam_apple_rs_session_lookup_for_surface
#define nve_cam_apple_capabilities_impl nve_cam_apple_rs_capabilities_impl
#define nve_cam_apple_check_permission_impl nve_cam_apple_rs_check_permission_impl
#define nve_cam_apple_request_permission_impl nve_cam_apple_rs_request_permission_impl
#define nve_cam_apple_list_devices_impl nve_cam_apple_rs_list_devices_impl
#define nve_cam_apple_list_formats_impl nve_cam_apple_rs_list_formats_impl
#define nve_cam_apple_open_session_impl nve_cam_apple_rs_open_session_impl
#define nve_cam_apple_configure_session_impl nve_cam_apple_rs_configure_session_impl
#define nve_cam_apple_set_active_impl nve_cam_apple_rs_set_active_impl
#define nve_cam_apple_close_session_impl nve_cam_apple_rs_close_session_impl
#define nve_cam_apple_set_zoom_impl nve_cam_apple_rs_set_zoom_impl
#define nve_cam_apple_set_torch_impl nve_cam_apple_rs_set_torch_impl
#define nve_cam_apple_focus_point_impl nve_cam_apple_rs_focus_point_impl
#define nve_cam_apple_set_exposure_bias_impl nve_cam_apple_rs_set_exposure_bias_impl
#define nve_cam_apple_take_photo_impl nve_cam_apple_rs_take_photo_impl
#define nve_cam_apple_start_recording_impl nve_cam_apple_rs_start_recording_impl
#define nve_cam_apple_pause_recording_impl nve_cam_apple_rs_pause_recording_impl
#define nve_cam_apple_resume_recording_impl nve_cam_apple_rs_resume_recording_impl
#define nve_cam_apple_stop_recording_impl nve_cam_apple_rs_stop_recording_impl
#define nve_cam_apple_cancel_session_ops nve_cam_apple_rs_cancel_session_ops
#define nve_cam_apple_session_close_sync nve_cam_apple_rs_session_close_sync
#define nve_cam_apple_session_cancel_all_photos nve_cam_apple_rs_session_cancel_all_photos
#define nve_cam_apple_session_cancel_photo_req nve_cam_apple_rs_session_cancel_photo_req
#define nve_cam_apple_session_cancel_rec_sync nve_cam_apple_rs_session_cancel_rec_sync
#define nve_cam_apple_session_cancel_rec_req nve_cam_apple_rs_session_cancel_rec_req
#define nve_cam_apple_recorder_append_video_sb nve_cam_apple_rs_recorder_append_video_sb
#define nve_cam_apple_recorder_append_audio_sb nve_cam_apple_rs_recorder_append_audio_sb
#define nve_cam_apple_recorder_set_limits nve_cam_apple_rs_recorder_set_limits
#define nve_cam_apple_recorder_set_progress_sink nve_cam_apple_rs_recorder_set_progress_sink
#define nve_cam_apple_recorder_stop_async nve_cam_apple_rs_recorder_stop_async
#define nve_cam_apple_recorder_has_audio nve_cam_apple_rs_recorder_has_audio
#define nve_cam_apple_recorder_output_path nve_cam_apple_rs_recorder_output_path
#define nve_cam_apple_recorder_request_id nve_cam_apple_rs_recorder_request_id
#define nve_cam_apple_recorder_set_request_id nve_cam_apple_rs_recorder_set_request_id
#define nve_cam_apple_apply_preview_props nve_cam_apple_rs_apply_preview_props
#define nve_cam_apple_photo_begin nve_cam_apple_rs_photo_begin
#define nve_cam_apple_photo_cancel_op nve_cam_apple_rs_photo_cancel_op
#define nve_cam_apple_photo_op_req_id nve_cam_apple_rs_photo_op_req_id
#endif

@class NveCameraAppleCoreObj;
@class NveCameraApplePhotoOp;
@class NveCameraAppleRecorderObj;

struct NveCameraAppleCore {
  NveModCameraHostOps ops;
  void* retained_obj;
};

struct NveCameraAppleRecorder {
  void* retained_obj;
};

@interface NveCameraApplePreviewBinding : NSObject
@property(nonatomic, weak) CALayer* hostLayer;
@property(nonatomic, strong) AVCaptureVideoPreviewLayer* previewLayer;
@property(nonatomic, assign) uint8_t resizeMode;
@property(nonatomic, assign) uint8_t mirrorMode;
@property(nonatomic, assign) uint8_t orientationLock;
@end

@interface NveCameraAppleSessionObj
    : NSObject <AVCaptureVideoDataOutputSampleBufferDelegate, AVCaptureAudioDataOutputSampleBufferDelegate> {
 @public
  os_unfair_lock _stateLock;
  NveCameraAppleRecorder* _recorder;
}
@property(nonatomic, assign) NveCameraAppleCore* core;
@property(nonatomic, assign) uint32_t sessionId;
@property(nonatomic, assign) NveSurfaceToken surface;
@property(nonatomic, strong) dispatch_queue_t sessionQueue;
@property(nonatomic, strong) dispatch_queue_t videoQueue;
@property(nonatomic, strong) AVCaptureSession* captureSession;
@property(nonatomic, strong) AVCaptureDevice* videoDevice;
@property(nonatomic, strong) AVCaptureDeviceInput* videoInput;
@property(nonatomic, strong) AVCaptureDeviceInput* audioInput;
@property(nonatomic, strong) AVCaptureVideoDataOutput* videoOutput;
@property(nonatomic, strong) AVCaptureAudioDataOutput* audioOutput;
@property(nonatomic, strong) AVCapturePhotoOutput* photoOutput;
@property(nonatomic, strong) NSMutableArray<NveCameraApplePhotoOp*>* pendingPhotos;
@property(nonatomic, strong) NSMutableArray<NveCameraApplePreviewBinding*>* previews;
@property(nonatomic, strong) NSMutableArray<id<NSObject>>* observers;
@property(nonatomic, assign) uint32_t activeWidth;
@property(nonatomic, assign) uint32_t activeHeight;
@property(nonatomic, assign) bool isFrontCamera;
@property(nonatomic, assign) bool closed;

- (instancetype)initWithCore:(NveCameraAppleCore*)core surface:(NveSurfaceToken)surface;
- (void)emitSessionState:(NveHybridCameraSessionState)state;
- (void)installSessionObservers;
@end

/* Discovery & core helpers. */
NSArray<AVCaptureDevice*>* nve_cam_apple_all_devices(void);
NveHybridCameraPosition nve_cam_apple_device_position(AVCaptureDevice* dev);
NveHybridCameraLensKind nve_cam_apple_device_lens_kind(AVCaptureDevice* dev);
NveHybridCameraPixelFormatKind nve_cam_apple_pixel_format_from_fourcc(FourCharCode fourcc);
NSString* nve_cam_apple_nsstring_from_view(NveC11StrView view);
NveHybridCameraThermalState nve_cam_apple_thermal_state_now(void);

NveDirectEventSink nve_cam_apple_get_sink(NveCameraAppleCore* core);
void nve_cam_apple_get_frame_cb(NveCameraAppleCore* core, NveCameraAppleFrameFn* out_cb, void** out_ctx);
uint64_t nve_cam_apple_next_frame_seq(NveCameraAppleCore* core);
bool nve_cam_apple_cancel_is_recorded(NveCameraAppleCore* core, uint64_t request_id);
void nve_cam_apple_cancel_record(NveCameraAppleCore* core, uint64_t request_id);

static inline void nve_cam_apple_remove_observers(NSMutableArray<id<NSObject>>* observers) {
  if (observers == nil || observers.count == 0u) return;
  NSNotificationCenter* nc = [NSNotificationCenter defaultCenter];
  for (id<NSObject> tok in observers) {
    [nc removeObserver:tok];
  }
  [observers removeAllObjects];
}

static inline NveSurfaceToken nve_cam_canonicalize_surface(NveSurfaceToken surface) {
  if (surface.surface_id == 0u) {
    surface.reload_gen = 0u;
  }
  return surface;
}

static inline bool nve_cam_surface_is_null(NveSurfaceToken surface) {
  return surface.surface_id == 0u;
}

static inline bool nve_cam_surface_eq(NveSurfaceToken a, NveSurfaceToken b) {
  a = nve_cam_canonicalize_surface(a);
  b = nve_cam_canonicalize_surface(b);
  return a.surface_id == b.surface_id && a.reload_gen == b.reload_gen;
}

static inline bool nve_cam_surface_allows_session(NveSurfaceToken caller, NveSurfaceToken owner) {
  caller = nve_cam_canonicalize_surface(caller);
  owner = nve_cam_canonicalize_surface(owner);
  if (caller.surface_id == 0u || owner.surface_id == 0u) {
    return true;
  }
  return caller.surface_id == owner.surface_id && caller.reload_gen == owner.reload_gen;
}

bool nve_cam_apple_core_track_pending_open(NveCameraAppleCore* core, NveCameraAppleSessionObj* session);
void nve_cam_apple_core_finish_pending_open(NveCameraAppleCore* core, NveCameraAppleSessionObj* session);
uint32_t nve_cam_apple_core_register_session(NveCameraAppleCore* core, NveCameraAppleSessionObj* session);
NveCameraAppleSessionObj* nve_cam_apple_session_lookup(NveCameraAppleCore* core, uint32_t session_id);
NveCameraAppleSessionObj* nve_cam_apple_session_lookup_for_surface(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint32_t session_id);
NveCameraAppleSessionObj* nve_cam_apple_core_remove_session(NveCameraAppleCore* core, uint32_t session_id);
NveCameraAppleSessionObj* nve_cam_apple_core_remove_session_for_surface(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint32_t session_id);
NSArray<NveCameraAppleSessionObj*>* nve_cam_apple_core_all_sessions(NveCameraAppleCore* core);

int32_t nve_cam_apple_emit_pb_internal(
    NveCameraAppleCore* core, uint32_t session_id, CVPixelBufferRef pb,
    uint64_t timestamp_ns, uint16_t rotation_deg, bool mirrored);

/* Discovery & permission ops. */
int32_t nve_cam_apple_capabilities_impl(void* host_ctx, NveSurfaceToken surface, NveHybridCameraCapabilities* out_ok);
int32_t nve_cam_apple_check_permission_impl(
    void* host_ctx, NveSurfaceToken surface, uint8_t include_audio, NveHybridCameraPermissionState* out_ok);
int32_t nve_cam_apple_request_permission_impl(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint8_t include_audio,
    NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_apple_list_devices_impl(
    void* host_ctx, NveSurfaceToken surface, NveBytesSink on_ok, void* ok_ctx);
int32_t nve_cam_apple_list_formats_impl(
    void* host_ctx, NveSurfaceToken surface, const uint8_t* device_id_ptr, size_t device_id_len,
    NveBytesSink on_ok, void* ok_ctx);

/* Session, controls, capture & recorder ops. */
int32_t nve_cam_apple_open_session_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_apple_configure_session_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_apple_set_active_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint32_t session_id, uint8_t active);
int32_t nve_cam_apple_close_session_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint32_t session_id);
void nve_cam_apple_session_close_sync(NveCameraAppleSessionObj* session, NveCameraAppleCore* core);

int32_t nve_cam_apple_set_zoom_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint32_t session_id, float zoom);
int32_t nve_cam_apple_set_torch_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint32_t session_id, NveHybridCameraTorchMode mode);
int32_t nve_cam_apple_focus_point_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint32_t session_id, float x, float y);
int32_t nve_cam_apple_set_exposure_bias_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint32_t session_id, float ev);
int32_t nve_cam_apple_take_photo_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_apple_start_recording_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_apple_pause_recording_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint32_t session_id);
int32_t nve_cam_apple_resume_recording_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint32_t session_id);
int32_t nve_cam_apple_stop_recording_impl(
    NveCameraAppleCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NveAsyncBytesDone on_done, void* done_ctx);
void nve_cam_apple_cancel_session_ops(NveCameraAppleCore* core, uint64_t request_id);
void nve_cam_apple_session_cancel_all_photos(NveCameraAppleSessionObj* session);
void nve_cam_apple_session_cancel_photo_req(NveCameraAppleSessionObj* session, uint64_t request_id);
void nve_cam_apple_session_cancel_rec_sync(NveCameraAppleSessionObj* session);
void nve_cam_apple_session_cancel_rec_req(NveCameraAppleSessionObj* session, uint64_t request_id);

/* Photo & recorder internals. */
NveCameraApplePhotoOp* nve_cam_apple_photo_begin(
    AVCapturePhotoOutput* photoOutput, uint64_t request_id,
    const NveHybridPhotoCaptureOptionsView* opts, bool is_mirrored, uint16_t orientation_deg,
    NveAsyncBytesDone on_done, void* done_ctx, void (^on_release)(NveCameraApplePhotoOp* op));
void nve_cam_apple_photo_cancel_op(NveCameraApplePhotoOp* op, int32_t err_code);
uint64_t nve_cam_apple_photo_op_req_id(NveCameraApplePhotoOp* op);

int32_t nve_cam_apple_recorder_append_video_sb(NveCameraAppleRecorder* rec, CMSampleBufferRef sb);
int32_t nve_cam_apple_recorder_append_audio_sb(NveCameraAppleRecorder* rec, CMSampleBufferRef sb);
void nve_cam_apple_recorder_set_limits(NveCameraAppleRecorder* rec, uint64_t max_dur_ms, uint64_t max_bytes);
void nve_cam_apple_recorder_set_progress_sink(
    NveCameraAppleRecorder* rec, NveCameraAppleCore* core, NveSurfaceToken surface, uint32_t session_id);
void nve_cam_apple_recorder_stop_async(
    NveCameraAppleRecorder* rec,
    void (^completion)(int32_t, uint64_t, uint64_t, uint32_t, uint32_t, bool, NSString*));
bool nve_cam_apple_recorder_has_audio(NveCameraAppleRecorder* rec);
NSString* nve_cam_apple_recorder_output_path(NveCameraAppleRecorder* rec);
uint64_t nve_cam_apple_recorder_request_id(NveCameraAppleRecorder* rec);
void nve_cam_apple_recorder_set_request_id(NveCameraAppleRecorder* rec, uint64_t request_id);
void nve_cam_apple_apply_preview_props(
    AVCaptureVideoPreviewLayer* layer, uint8_t resize_mode, uint8_t mirror_mode,
    uint8_t orientation_lock, bool is_front_camera);

#endif /* NVE_CAMERA_APPLE_INTERNAL_H */
