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
#include <nv/camera/nv_camera_policy.generated.h>
#else
#pragma clang module import CameraPolicyAbi
#endif
#else
#include <nv/camera/CameraHybridWire.generated.h>
#include <nv/camera/nv_camera_policy.generated.h>
#endif
#undef NV_CAM_APPLE_WIRE_USE_MODULES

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

#ifdef NV_CAMERA_APPLE_RUST_BUILD
/* Keep both ObjC class names and internal C helper symbols distinct in Cargo builds. */
#define NvCameraAppleCoreObj NvCameraAppleRustCoreObj
#define NvCameraAppleEffectsObserver NvCameraAppleRustEffectsObserver
#define NvCameraAppleSessionObj NvCameraAppleRustSessionObj
#define NvCameraApplePhotoOp NvCameraAppleRustPhotoOp
#define NvCameraAppleRecorderObj NvCameraAppleRustRecorderObj
#define NvCameraApplePreviewBinding NvCameraAppleRustPreviewBinding
#define nv_cam_apple_all_devices nv_cam_apple_rs_all_devices
#define nv_cam_apple_device_position nv_cam_apple_rs_device_position
#define nv_cam_apple_device_lens_kind nv_cam_apple_rs_device_lens_kind
#define nv_cam_apple_pixel_format_from_fourcc nv_cam_apple_rs_pixel_format_from_fourcc
#define nv_cam_apple_nsstring_from_view nv_cam_apple_rs_nsstring_from_view
#define nv_cam_apple_thermal_state_now nv_cam_apple_rs_thermal_state_now
#define nv_cam_apple_core_obj nv_cam_apple_rs_core_obj
#define nv_cam_apple_core_is_destroyed nv_cam_apple_rs_core_is_destroyed
#define nv_cam_apple_begin_sink_cb nv_cam_apple_rs_begin_sink_cb
#define nv_cam_apple_end_sink_cb nv_cam_apple_rs_end_sink_cb
#define nv_cam_apple_sink_init nv_cam_apple_rs_sink_init
#define nv_cam_apple_sink_deinit nv_cam_apple_rs_sink_deinit
#define nv_cam_apple_sink_begin nv_cam_apple_rs_sink_begin
#define nv_cam_apple_sink_end nv_cam_apple_rs_sink_end
#define nv_cam_apple_sink_swap nv_cam_apple_rs_sink_swap
#define nv_cam_apple_sink_clear_if_ctx nv_cam_apple_rs_sink_clear_if_ctx
#define nv_cam_apple_sink_destroy_and_drain nv_cam_apple_rs_sink_destroy_and_drain
#define nv_cam_apple_sink_is_draining nv_cam_apple_rs_sink_is_draining
#define nv_cam_apple_sink_waiter_count nv_cam_apple_rs_sink_waiter_count
#define nv_cam_apple_get_frame_cb nv_cam_apple_rs_get_frame_cb
#define nv_cam_apple_notify_session_closed nv_cam_apple_rs_notify_session_closed
#define nv_cam_apple_emit_pb_internal nv_cam_apple_rs_emit_pb_internal
#define nv_cam_apple_next_frame_seq nv_cam_apple_rs_next_frame_seq
#define nv_cam_apple_cancel_is_recorded nv_cam_apple_rs_cancel_is_recorded
#define nv_cam_apple_cancel_record nv_cam_apple_rs_cancel_record
#define nv_cam_apple_core_dispatch_pending_open nv_cam_apple_rs_core_dispatch_pending_open
#define nv_cam_apple_core_finish_pending_open nv_cam_apple_rs_core_finish_pending_open
#define nv_cam_apple_core_register_session nv_cam_apple_rs_core_register_session
#define nv_cam_apple_core_remove_session nv_cam_apple_rs_core_remove_session
#define nv_cam_apple_core_remove_session_for_surface nv_cam_apple_rs_core_remove_session_for_surface
#define nv_cam_apple_core_all_sessions nv_cam_apple_rs_core_all_sessions
#define nv_cam_apple_session_lookup nv_cam_apple_rs_session_lookup
#define nv_cam_apple_session_lookup_for_surface nv_cam_apple_rs_session_lookup_for_surface
#define nv_cam_apple_capabilities_impl nv_cam_apple_rs_capabilities_impl
#define nv_cam_apple_check_permission_impl nv_cam_apple_rs_check_permission_impl
#define nv_cam_apple_request_permission_impl nv_cam_apple_rs_request_permission_impl
#define nv_cam_apple_list_devices_impl nv_cam_apple_rs_list_devices_impl
#define nv_cam_apple_list_formats_impl nv_cam_apple_rs_list_formats_impl
#define nv_cam_apple_open_session_impl nv_cam_apple_rs_open_session_impl
#define nv_cam_apple_configure_session_impl nv_cam_apple_rs_configure_session_impl
#define nv_cam_apple_set_active_impl nv_cam_apple_rs_set_active_impl
#define nv_cam_apple_close_session_impl nv_cam_apple_rs_close_session_impl
#define nv_cam_apple_set_zoom_impl nv_cam_apple_rs_set_zoom_impl
#define nv_cam_apple_set_torch_impl nv_cam_apple_rs_set_torch_impl
#define nv_cam_apple_focus_point_impl nv_cam_apple_rs_focus_point_impl
#define nv_cam_apple_set_exposure_bias_impl nv_cam_apple_rs_set_exposure_bias_impl
#define nv_cam_apple_ramp_zoom_impl nv_cam_apple_rs_ramp_zoom_impl
#define nv_cam_apple_cancel_zoom_ramp_impl nv_cam_apple_rs_cancel_zoom_ramp_impl
#define nv_cam_apple_set_manual_exposure_impl nv_cam_apple_rs_set_manual_exposure_impl
#define nv_cam_apple_set_white_balance_impl nv_cam_apple_rs_set_white_balance_impl
#define nv_cam_apple_set_3a_lock_impl nv_cam_apple_rs_set_3a_lock_impl
#define nv_cam_apple_take_photo_impl nv_cam_apple_rs_take_photo_impl
#define nv_cam_apple_take_snapshot_impl nv_cam_apple_rs_take_snapshot_impl
#define nv_session_update_latest_pb nv_cam_apple_rs_session_update_latest_pb
#define nv_session_clear_latest_pb nv_cam_apple_rs_session_clear_latest_pb
#define nv_cam_apple_connection_rotation_deg nv_cam_apple_rs_connection_rotation_deg
#define nv_cam_apple_start_recording_impl nv_cam_apple_rs_start_recording_impl
#define nv_cam_apple_pause_recording_impl nv_cam_apple_rs_pause_recording_impl
#define nv_cam_apple_resume_recording_impl nv_cam_apple_rs_resume_recording_impl
#define nv_cam_apple_stop_recording_impl nv_cam_apple_rs_stop_recording_impl
#define nv_cam_apple_cancel_session_ops nv_cam_apple_rs_cancel_session_ops
#define nv_cam_apple_session_close_sync nv_cam_apple_rs_session_close_sync
#define nv_cam_apple_session_cancel_all_photos nv_cam_apple_rs_session_cancel_all_photos
#define nv_cam_apple_session_cancel_photo_req nv_cam_apple_rs_session_cancel_photo_req
#define nv_cam_apple_session_cancel_rec_sync nv_cam_apple_rs_session_cancel_rec_sync
#define nv_cam_apple_recorder_obj_start nv_cam_apple_rs_recorder_obj_start
#define nv_cam_apple_recorder_obj_start_ex nv_cam_apple_rs_recorder_obj_start_ex
#define nv_cam_apple_recorder_obj_set_min_disk_bytes nv_cam_apple_rs_recorder_obj_set_min_disk_bytes
#define nv_cam_apple_recorder_obj_append_video_sb nv_cam_apple_rs_recorder_obj_append_video_sb
#define nv_cam_apple_recorder_obj_append_audio_sb nv_cam_apple_rs_recorder_obj_append_audio_sb
#define nv_cam_apple_recorder_obj_append_video_dispatch nv_cam_apple_rs_recorder_obj_append_video_dispatch
#define nv_cam_apple_recorder_obj_set_limits nv_cam_apple_rs_recorder_obj_set_limits
#define nv_cam_apple_recorder_obj_set_progress_sink nv_cam_apple_rs_recorder_obj_set_progress_sink
#define nv_cam_apple_recorder_obj_pause nv_cam_apple_rs_recorder_obj_pause
#define nv_cam_apple_recorder_obj_resume nv_cam_apple_rs_recorder_obj_resume
#define nv_cam_apple_recorder_obj_stop_async nv_cam_apple_rs_recorder_obj_stop_async
#define nv_cam_apple_recorder_obj_cancel nv_cam_apple_rs_recorder_obj_cancel
#define nv_cam_apple_recorder_obj_destroy_sync nv_cam_apple_rs_recorder_obj_destroy_sync
#define nv_cam_apple_recorder_file_type_for_path nv_cam_apple_rs_recorder_file_type_for_path
#define nv_cam_apple_recorder_file_size_at_path nv_cam_apple_rs_recorder_file_size_at_path
#define nv_cam_apple_recorder_copy_sample_with_offset nv_cam_apple_rs_recorder_copy_sample_with_offset
#define nv_cam_apple_volume_available_ns nv_cam_apple_rs_volume_available_ns
#define nv_cam_apple_volume_available_statvfs_ns nv_cam_apple_rs_volume_available_statvfs_ns
#define nv_cam_apple_select_device nv_cam_apple_rs_select_device
#define nv_cam_apple_collect_supported_photo_dims nv_cam_apple_rs_collect_supported_photo_dims
#define nv_cam_apple_apply_device_format_and_controls nv_cam_apple_rs_apply_device_format_and_controls
#define nv_cam_apple_commit_config_preserving_format nv_cam_apple_rs_commit_config_preserving_format
#define nv_cam_apple_commit_and_reconcile_config nv_cam_apple_rs_commit_and_reconcile_config
#define nv_cam_apple_reconcile_photo_output_dims nv_cam_apple_rs_reconcile_photo_output_dims
#define nv_cam_apple_start_running_preserving_format nv_cam_apple_rs_start_running_preserving_format
#define nv_cam_apple_configure_photo_output nv_cam_apple_rs_configure_photo_output
#define nv_cam_apple_apply_preview_props nv_cam_apple_rs_apply_preview_props
#define nv_cam_apple_photo_begin nv_cam_apple_rs_photo_begin
#define nv_cam_apple_photo_cancel_op nv_cam_apple_rs_photo_cancel_op
#define nv_cam_apple_photo_op_req_id nv_cam_apple_rs_photo_op_req_id
#define nv_cam_apple_extract_photo_exif_ns nv_cam_apple_rs_extract_photo_exif_ns
#define nv_cam_apple_sanitize_photo_data_ns nv_cam_apple_rs_sanitize_photo_data_ns
#define nv_cam_apple_resolve_photo_paths_ns nv_cam_apple_rs_resolve_photo_paths_ns
#define nv_cam_apple_continuity_lens_suffix nv_cam_apple_rs_continuity_lens_suffix
#define nv_cam_apple_device_supports_continuity_lens_switch nv_cam_apple_rs_device_supports_continuity_lens_switch
#define nv_cam_apple_continuity_set_lens_ns nv_cam_apple_rs_continuity_set_lens_ns
#define nv_cam_apple_continuity_get_lens_ns nv_cam_apple_rs_continuity_get_lens_ns
#define nv_cam_apple_record_session_topology_locked nv_cam_apple_rs_record_session_topology_locked
#define nv_cam_apple_try_fast_continuity_lens_switch nv_cam_apple_rs_try_fast_continuity_lens_switch
#define nv_cam_apple_init_default_video_effects nv_cam_apple_rs_init_default_video_effects
#define nv_cam_apple_install_effects_observer nv_cam_apple_rs_install_effects_observer
#define nv_cam_apple_uninstall_effects_observer nv_cam_apple_rs_uninstall_effects_observer
#define nv_cam_apple_get_video_effects_impl nv_cam_apple_rs_get_video_effects_impl
#define nv_cam_apple_set_video_effect_enabled_impl nv_cam_apple_rs_set_video_effect_enabled_impl
#define nv_cam_apple_set_video_effect_intensity_impl nv_cam_apple_rs_set_video_effect_intensity_impl
#define nv_cam_apple_set_background_replacement_url_impl nv_cam_apple_rs_set_background_replacement_url_impl
#define nv_cam_apple_perform_reaction_impl nv_cam_apple_rs_perform_reaction_impl
#define nv_cam_apple_show_system_video_effects_ui_impl nv_cam_apple_rs_show_system_video_effects_ui_impl
#endif

@class NvCameraAppleCoreObj;
@class NvCameraApplePhotoOp;
@class NvCameraAppleRecorderObj;

struct NativeViewCameraAppleCore {
  NvModCameraHostOps ops;
  void* retained_obj;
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

@interface NvCameraApplePreviewBinding : NSObject
@property(nonatomic, weak) CALayer* hostLayer;
@property(nonatomic, strong) AVCaptureVideoPreviewLayer* previewLayer;
@property(nonatomic, assign) uint8_t resizeMode;
@property(nonatomic, assign) uint8_t mirrorMode;
@property(nonatomic, assign) uint8_t orientationLock;
@end

@interface NvCameraAppleSessionObj
    : NSObject <AVCaptureVideoDataOutputSampleBufferDelegate, AVCaptureAudioDataOutputSampleBufferDelegate> {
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
@property(nonatomic, strong) AVCaptureSession* captureSession;
@property(nonatomic, strong) AVCaptureDevice* videoDevice;
@property(nonatomic, strong) AVCaptureDeviceInput* videoInput;
@property(nonatomic, strong) AVCaptureDeviceInput* audioInput;
@property(nonatomic, strong) AVCaptureVideoDataOutput* videoOutput;
@property(nonatomic, strong) AVCaptureAudioDataOutput* audioOutput;
@property(nonatomic, strong) AVCapturePhotoOutput* photoOutput;
@property(nonatomic, strong) NvCameraAppleRecorderObj* recorder;
@property(nonatomic, strong) NSMutableArray<NvCameraApplePhotoOp*>* pendingPhotos;
@property(nonatomic, strong) NSMutableArray<NvCameraApplePreviewBinding*>* previews;
@property(nonatomic, strong) NSMutableArray<id<NSObject>>* observers;
@property(nonatomic, assign) uint32_t activeWidth;
@property(nonatomic, assign) uint32_t activeHeight;
@property(nonatomic, assign) OSType activePixelFormat;
@property(nonatomic, strong) AVCaptureDeviceFormat* desiredFormat;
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

- (instancetype)initWithCoreObj:(NvCameraAppleCoreObj*)coreObj surface:(NvSurfaceToken)surface;
- (void)emitSessionState:(NvHybridCameraSessionState)state;
- (void)installSessionObservers;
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

static inline AVCaptureSession* nv_session_capture_session(NvCameraAppleSessionObj* session) {
  if (session == nil) return nil;
  os_unfair_lock_lock(&session->_stateLock);
  AVCaptureSession* cs = session.captureSession;
  os_unfair_lock_unlock(&session->_stateLock);
  return cs;
}

static inline AVCaptureDevice* nv_session_video_device(NvCameraAppleSessionObj* session) {
  if (session == nil) return nil;
  os_unfair_lock_lock(&session->_stateLock);
  AVCaptureDevice* dev = session.videoDevice;
  os_unfair_lock_unlock(&session->_stateLock);
  return dev;
}

static inline AVCapturePhotoOutput* nv_session_photo_output(NvCameraAppleSessionObj* session) {
  if (session == nil) return nil;
  os_unfair_lock_lock(&session->_stateLock);
  AVCapturePhotoOutput* out = session.photoOutput;
  os_unfair_lock_unlock(&session->_stateLock);
  return out;
}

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
NSArray<AVCaptureDevice*>* nv_cam_apple_all_devices(void);
NvHybridCameraPosition nv_cam_apple_device_position(AVCaptureDevice* dev);
NvHybridCameraLensKind nv_cam_apple_device_lens_kind(AVCaptureDevice* dev);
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
uint16_t nv_cam_apple_connection_rotation_deg(AVCaptureConnection* connection);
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

NvCameraApplePhotoOp* nv_cam_apple_photo_begin(
    AVCapturePhotoOutput* photoOutput, AVCaptureDevice* videoDevice, uint64_t request_id,
    const NvHybridPhotoCaptureOptionsView* opts,
    NvHybridCameraPhotoQualityPrioritization prioritization,
    uint32_t max_photo_width, uint32_t max_photo_height,
    bool is_mirrored, uint16_t orientation_deg,
    NvAsyncBytesDone on_done, void* done_ctx,
    bool (^register_op)(NvCameraApplePhotoOp* op),
    void (^on_release)(NvCameraApplePhotoOp* op));
void nv_cam_apple_photo_cancel_op(NvCameraApplePhotoOp* op, int32_t err_code);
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
uint64_t nv_cam_apple_recorder_file_size_at_path(NSString* path);
CMSampleBufferRef nv_cam_apple_recorder_copy_sample_with_offset(
    CMSampleBufferRef sb, int64_t offset_ns);
bool nv_cam_apple_volume_available_ns(NSString* path, uint64_t* out_bytes);
bool nv_cam_apple_volume_available_statvfs_ns(NSString* path, uint64_t* out_bytes);
AVCaptureDevice* nv_cam_apple_select_device(
    const NvHybridCameraSessionConfigDecodeView* cfg,
    NvCameraAppleContinuityLens* out_continuity_lens);
const char* nv_cam_apple_continuity_lens_suffix(NvCameraAppleContinuityLens lens);
bool nv_cam_apple_device_supports_continuity_lens_switch(AVCaptureDevice* dev);
bool nv_cam_apple_continuity_set_lens_ns(NSString* unique_id, NvCameraAppleContinuityLens lens);
NvCameraAppleContinuityLens nv_cam_apple_continuity_get_lens_ns(NSString* unique_id);
void nv_cam_apple_record_session_topology_locked(
    NvCameraAppleSessionObj* session,
    const NvHybridCameraSessionConfigDecodeView* cfg);
bool nv_cam_apple_try_fast_continuity_lens_switch(
    NvCameraAppleSessionObj* session,
    AVCaptureDevice* dev,
    const NvHybridCameraSessionConfigDecodeView* cfg,
    NvCameraAppleContinuityLens target_lens,
    bool start_if_active);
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
size_t nv_cam_apple_collect_supported_photo_dims(
    AVCaptureDeviceFormat* fmt, NvHybridCameraDimensions* out_dims, size_t cap,
    uint32_t* out_max_w, uint32_t* out_max_h);
int32_t nv_cam_apple_apply_device_format_and_controls(
    AVCaptureDevice* dev, const NvHybridCameraSessionConfigDecodeView* cfg,
    uint32_t* out_w, uint32_t* out_h, bool* out_hdr_active,
    AVCaptureDeviceFormat* __strong* out_desired_format,
    bool* out_has_frame_dur, CMTime* out_frame_dur);
void nv_cam_apple_commit_config_preserving_format(
    AVCaptureSession* cs, AVCaptureDevice* dev,
    AVCaptureDeviceFormat* desired_format, bool has_frame_dur, CMTime frame_dur);
void nv_cam_apple_commit_and_reconcile_config(
    AVCaptureSession* cs, AVCaptureDevice* dev,
    AVCaptureDeviceFormat* desired_format, bool has_frame_dur, CMTime frame_dur,
    AVCapturePhotoOutput* photoOutput, uint32_t desired_max_w, uint32_t desired_max_h,
    uint32_t* out_w, uint32_t* out_h);
void nv_cam_apple_reconcile_photo_output_dims(
    AVCaptureSession* cs, AVCaptureDevice* dev, AVCapturePhotoOutput* photoOutput,
    uint32_t desired_max_w, uint32_t desired_max_h);
void nv_cam_apple_start_running_preserving_format(NvCameraAppleSessionObj* session);
void nv_cam_apple_configure_photo_output(
    AVCapturePhotoOutput* photoOutput,
    AVCaptureDevice* dev,
    const NvHybridCameraSessionConfigDecodeView* cfg,
    NvHybridCameraPhotoQualityPrioritization* out_prio,
    uint32_t* out_max_pw,
    uint32_t* out_max_ph);
void nv_cam_apple_apply_preview_props(
    AVCaptureVideoPreviewLayer* layer, uint8_t resize_mode, uint8_t mirror_mode,
    uint8_t orientation_lock, bool is_front_camera);

#endif /* NV_CAMERA_APPLE_INTERNAL_H */
