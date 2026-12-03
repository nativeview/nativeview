/* Private internal declarations shared across NveCameraAppleCore source files. */
#ifndef NVE_CAMERA_APPLE_INTERNAL_H
#define NVE_CAMERA_APPLE_INTERNAL_H

#import "nve_camera_apple_core.h"

#if !__has_feature(objc_arc)
#error "NveCameraAppleCore requires Objective-C ARC (-fobjc-arc)"
#endif

#include <stdatomic.h>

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

#if defined(__has_include) && __has_include(<nve/camera/nve_camera_policy.generated.h>)
#include <nve/camera/nve_camera_policy.generated.h>
#else
#include "../../../cxx/include/nve/camera/nve_camera_policy.generated.h"
#endif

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
#define NveCameraAppleEffectsObserver NveCameraAppleRustEffectsObserver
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
#define nve_cam_apple_core_obj nve_cam_apple_rs_core_obj
#define nve_cam_apple_core_is_destroyed nve_cam_apple_rs_core_is_destroyed
#define nve_cam_apple_get_sink nve_cam_apple_rs_get_sink
#define nve_cam_apple_begin_sink_cb nve_cam_apple_rs_begin_sink_cb
#define nve_cam_apple_end_sink_cb nve_cam_apple_rs_end_sink_cb
#define nve_cam_apple_get_frame_cb nve_cam_apple_rs_get_frame_cb
#define nve_cam_apple_notify_session_closed nve_cam_apple_rs_notify_session_closed
#define nve_cam_apple_emit_pb_internal nve_cam_apple_rs_emit_pb_internal
#define nve_cam_apple_next_frame_seq nve_cam_apple_rs_next_frame_seq
#define nve_cam_apple_cancel_is_recorded nve_cam_apple_rs_cancel_is_recorded
#define nve_cam_apple_cancel_record nve_cam_apple_rs_cancel_record
#define nve_cam_apple_core_dispatch_pending_open nve_cam_apple_rs_core_dispatch_pending_open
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
#define nve_cam_apple_ramp_zoom_impl nve_cam_apple_rs_ramp_zoom_impl
#define nve_cam_apple_cancel_zoom_ramp_impl nve_cam_apple_rs_cancel_zoom_ramp_impl
#define nve_cam_apple_set_manual_exposure_impl nve_cam_apple_rs_set_manual_exposure_impl
#define nve_cam_apple_set_white_balance_impl nve_cam_apple_rs_set_white_balance_impl
#define nve_cam_apple_set_3a_lock_impl nve_cam_apple_rs_set_3a_lock_impl
#define nve_cam_apple_take_photo_impl nve_cam_apple_rs_take_photo_impl
#define nve_cam_apple_take_snapshot_impl nve_cam_apple_rs_take_snapshot_impl
#define nve_session_update_latest_pb nve_cam_apple_rs_session_update_latest_pb
#define nve_session_clear_latest_pb nve_cam_apple_rs_session_clear_latest_pb
#define nve_cam_apple_connection_rotation_deg nve_cam_apple_rs_connection_rotation_deg
#define nve_cam_apple_start_recording_impl nve_cam_apple_rs_start_recording_impl
#define nve_cam_apple_pause_recording_impl nve_cam_apple_rs_pause_recording_impl
#define nve_cam_apple_resume_recording_impl nve_cam_apple_rs_resume_recording_impl
#define nve_cam_apple_stop_recording_impl nve_cam_apple_rs_stop_recording_impl
#define nve_cam_apple_cancel_session_ops nve_cam_apple_rs_cancel_session_ops
#define nve_cam_apple_session_close_sync nve_cam_apple_rs_session_close_sync
#define nve_cam_apple_session_cancel_all_photos nve_cam_apple_rs_session_cancel_all_photos
#define nve_cam_apple_session_cancel_photo_req nve_cam_apple_rs_session_cancel_photo_req
#define nve_cam_apple_session_cancel_rec_sync nve_cam_apple_rs_session_cancel_rec_sync
#define nve_cam_apple_recorder_obj_start nve_cam_apple_rs_recorder_obj_start
#define nve_cam_apple_recorder_obj_start_ex nve_cam_apple_rs_recorder_obj_start_ex
#define nve_cam_apple_recorder_obj_set_min_disk_bytes nve_cam_apple_rs_recorder_obj_set_min_disk_bytes
#define nve_cam_apple_recorder_obj_append_video_sb nve_cam_apple_rs_recorder_obj_append_video_sb
#define nve_cam_apple_recorder_obj_append_audio_sb nve_cam_apple_rs_recorder_obj_append_audio_sb
#define nve_cam_apple_recorder_obj_append_video_dispatch nve_cam_apple_rs_recorder_obj_append_video_dispatch
#define nve_cam_apple_recorder_obj_set_limits nve_cam_apple_rs_recorder_obj_set_limits
#define nve_cam_apple_recorder_obj_set_progress_sink nve_cam_apple_rs_recorder_obj_set_progress_sink
#define nve_cam_apple_recorder_obj_pause nve_cam_apple_rs_recorder_obj_pause
#define nve_cam_apple_recorder_obj_resume nve_cam_apple_rs_recorder_obj_resume
#define nve_cam_apple_recorder_obj_stop_async nve_cam_apple_rs_recorder_obj_stop_async
#define nve_cam_apple_recorder_obj_cancel nve_cam_apple_rs_recorder_obj_cancel
#define nve_cam_apple_recorder_obj_destroy_sync nve_cam_apple_rs_recorder_obj_destroy_sync
#define nve_cam_apple_recorder_file_type_for_path nve_cam_apple_rs_recorder_file_type_for_path
#define nve_cam_apple_recorder_file_size_at_path nve_cam_apple_rs_recorder_file_size_at_path
#define nve_cam_apple_recorder_copy_sample_with_offset nve_cam_apple_rs_recorder_copy_sample_with_offset
#define nve_cam_apple_volume_available_ns nve_cam_apple_rs_volume_available_ns
#define nve_cam_apple_volume_available_statvfs_ns nve_cam_apple_rs_volume_available_statvfs_ns
#define nve_cam_apple_select_device nve_cam_apple_rs_select_device
#define nve_cam_apple_collect_supported_photo_dims nve_cam_apple_rs_collect_supported_photo_dims
#define nve_cam_apple_apply_device_format_and_controls nve_cam_apple_rs_apply_device_format_and_controls
#define nve_cam_apple_commit_config_preserving_format nve_cam_apple_rs_commit_config_preserving_format
#define nve_cam_apple_commit_and_reconcile_config nve_cam_apple_rs_commit_and_reconcile_config
#define nve_cam_apple_reconcile_photo_output_dims nve_cam_apple_rs_reconcile_photo_output_dims
#define nve_cam_apple_start_running_preserving_format nve_cam_apple_rs_start_running_preserving_format
#define nve_cam_apple_configure_photo_output nve_cam_apple_rs_configure_photo_output
#define nve_cam_apple_apply_preview_props nve_cam_apple_rs_apply_preview_props
#define nve_cam_apple_photo_begin nve_cam_apple_rs_photo_begin
#define nve_cam_apple_photo_cancel_op nve_cam_apple_rs_photo_cancel_op
#define nve_cam_apple_photo_op_req_id nve_cam_apple_rs_photo_op_req_id
#define nve_cam_apple_extract_photo_exif_ns nve_cam_apple_rs_extract_photo_exif_ns
#define nve_cam_apple_sanitize_photo_data_ns nve_cam_apple_rs_sanitize_photo_data_ns
#define nve_cam_apple_resolve_photo_paths_ns nve_cam_apple_rs_resolve_photo_paths_ns
#define nve_cam_apple_continuity_lens_suffix nve_cam_apple_rs_continuity_lens_suffix
#define nve_cam_apple_device_supports_continuity_lens_switch nve_cam_apple_rs_device_supports_continuity_lens_switch
#define nve_cam_apple_continuity_set_lens_ns nve_cam_apple_rs_continuity_set_lens_ns
#define nve_cam_apple_continuity_get_lens_ns nve_cam_apple_rs_continuity_get_lens_ns
#define nve_cam_apple_record_session_topology_locked nve_cam_apple_rs_record_session_topology_locked
#define nve_cam_apple_try_fast_continuity_lens_switch nve_cam_apple_rs_try_fast_continuity_lens_switch
#define nve_cam_apple_init_default_video_effects nve_cam_apple_rs_init_default_video_effects
#define nve_cam_apple_install_effects_observer nve_cam_apple_rs_install_effects_observer
#define nve_cam_apple_uninstall_effects_observer nve_cam_apple_rs_uninstall_effects_observer
#define nve_cam_apple_get_video_effects_impl nve_cam_apple_rs_get_video_effects_impl
#define nve_cam_apple_set_video_effect_enabled_impl nve_cam_apple_rs_set_video_effect_enabled_impl
#define nve_cam_apple_set_video_effect_intensity_impl nve_cam_apple_rs_set_video_effect_intensity_impl
#define nve_cam_apple_set_background_replacement_url_impl nve_cam_apple_rs_set_background_replacement_url_impl
#define nve_cam_apple_perform_reaction_impl nve_cam_apple_rs_perform_reaction_impl
#define nve_cam_apple_show_system_video_effects_ui_impl nve_cam_apple_rs_show_system_video_effects_ui_impl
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
  atomic_bool _closed;
  bool _active;
  CVPixelBufferRef _latestPixelBuffer;
  uint64_t _latestFrameTimestampNs;
  uint16_t _latestFrameRotationDeg;
  bool _latestFrameMirrored;
}
@property(nonatomic, weak) NveCameraAppleCoreObj* coreObj;
@property(nonatomic, assign) uint32_t sessionId;
@property(nonatomic, assign) NveSurfaceToken surface;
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
@property(nonatomic, strong) NveCameraAppleRecorderObj* recorder;
@property(nonatomic, strong) NSMutableArray<NveCameraApplePhotoOp*>* pendingPhotos;
@property(nonatomic, strong) NSMutableArray<NveCameraApplePreviewBinding*>* previews;
@property(nonatomic, strong) NSMutableArray<id<NSObject>>* observers;
@property(nonatomic, assign) uint32_t activeWidth;
@property(nonatomic, assign) uint32_t activeHeight;
@property(nonatomic, assign) OSType activePixelFormat;
@property(nonatomic, strong) AVCaptureDeviceFormat* desiredFormat;
@property(nonatomic, assign) bool hasDesiredFrameDuration;
@property(nonatomic, assign) CMTime desiredFrameDuration;
@property(nonatomic, assign) NveHybridCameraPhotoQualityPrioritization photoQualityPrioritization;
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
@property(nonatomic, assign) NveHybridCameraPhotoQualityPrioritization configuredPhotoQualityPrioritization;
@property(nonatomic, assign) float configuredTargetFps;

- (instancetype)initWithCoreObj:(NveCameraAppleCoreObj*)coreObj surface:(NveSurfaceToken)surface;
- (void)emitSessionState:(NveHybridCameraSessionState)state;
- (void)installSessionObservers;
@end

#if TARGET_OS_IOS
/* Clamps requested zoom strictly inside `[minAvailableVideoZoomFactor, maxAvailableVideoZoomFactor]`
 * so virtual/multi-cam/ProRAW/stabilized sessions never throw `NSInvalidArgumentException`. */
static inline CGFloat nve_cam_apple_clamp_zoom_for_device(AVCaptureDevice* dev, float zoom) {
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
static inline bool nve_session_is_closed(NveCameraAppleSessionObj* session) {
  return session == nil || atomic_load_explicit(&session->_closed, memory_order_acquire);
}

static inline AVCaptureSession* nve_session_capture_session(NveCameraAppleSessionObj* session) {
  if (session == nil) return nil;
  os_unfair_lock_lock(&session->_stateLock);
  AVCaptureSession* cs = session.captureSession;
  os_unfair_lock_unlock(&session->_stateLock);
  return cs;
}

static inline AVCaptureDevice* nve_session_video_device(NveCameraAppleSessionObj* session) {
  if (session == nil) return nil;
  os_unfair_lock_lock(&session->_stateLock);
  AVCaptureDevice* dev = session.videoDevice;
  os_unfair_lock_unlock(&session->_stateLock);
  return dev;
}

static inline AVCapturePhotoOutput* nve_session_photo_output(NveCameraAppleSessionObj* session) {
  if (session == nil) return nil;
  os_unfair_lock_lock(&session->_stateLock);
  AVCapturePhotoOutput* out = session.photoOutput;
  os_unfair_lock_unlock(&session->_stateLock);
  return out;
}

static inline int64_t nve_cam_cmtime_to_ns_signed(CMTime t) {
  if (!CMTIME_IS_NUMERIC(t) || t.timescale == 0) return 0;
  const CMTime converted = CMTimeConvertScale(t, 1000000000, kCMTimeRoundingMethod_RoundHalfAwayFromZero);
  return CMTIME_IS_NUMERIC(converted) ? converted.value : 0;
}

static inline uint64_t nve_cam_cmtime_to_ns_u64(CMTime t) {
  const int64_t ns = nve_cam_cmtime_to_ns_signed(t);
  return ns > 0 ? (uint64_t)ns : 0u;
}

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

static inline size_t nve_cam_apple_decode_constraints(
    const NveHybridCameraSessionConfigDecodeView* cfg,
    NveHybridCameraConstraint* out_buf,
    size_t cap) {
  size_t len = 0u;
  NveC11WireReader r;
  uint32_t total = 0u;
  if (nve_hybrid_camera_camera_session_config_constraints_iter_init(cfg, &r, &total)) {
    for (uint32_t i = 0u; i < total && len < cap; ++i) {
      NveHybridCameraConstraintView c;
      if (nve_hybrid_camera_camera_session_config_constraints_iter_next(&r, &c)) {
        out_buf[len++] = c;
      }
    }
  }
  return len;
}

/* Discovery & core helpers (all operate on ARC-managed `NveCameraAppleCoreObj*`). */
NSArray<AVCaptureDevice*>* nve_cam_apple_all_devices(void);
NveHybridCameraPosition nve_cam_apple_device_position(AVCaptureDevice* dev);
NveHybridCameraLensKind nve_cam_apple_device_lens_kind(AVCaptureDevice* dev);
NveHybridCameraPixelFormatKind nve_cam_apple_pixel_format_from_fourcc(FourCharCode fourcc);
NSString* nve_cam_apple_nsstring_from_view(NveC11StrView view);
NveHybridCameraThermalState nve_cam_apple_thermal_state_now(void);

NveCameraAppleCoreObj* nve_cam_apple_core_obj(const NveCameraAppleCore* core);
bool nve_cam_apple_core_is_destroyed(NveCameraAppleCoreObj* coreObj);
NveDirectEventSink nve_cam_apple_get_sink(NveCameraAppleCoreObj* coreObj);
bool nve_cam_apple_begin_sink_cb(NveCameraAppleCoreObj* coreObj, NveDirectEventSink* out_sink);
void nve_cam_apple_end_sink_cb(NveCameraAppleCoreObj* coreObj);
void nve_cam_apple_get_frame_cb(
    NveCameraAppleCoreObj* coreObj, NveCameraAppleFrameFn* out_cb, void** out_ctx);
void nve_cam_apple_notify_session_closed(NveCameraAppleCoreObj* coreObj, uint32_t session_id);
uint64_t nve_cam_apple_next_frame_seq(NveCameraAppleCoreObj* coreObj);
bool nve_cam_apple_cancel_is_recorded(NveCameraAppleCoreObj* coreObj, uint64_t request_id);
void nve_cam_apple_cancel_record(NveCameraAppleCoreObj* coreObj, uint64_t request_id);

bool nve_cam_apple_core_dispatch_pending_open(
    NveCameraAppleCoreObj* coreObj, NveCameraAppleSessionObj* session, dispatch_block_t block);
void nve_cam_apple_core_finish_pending_open(
    NveCameraAppleCoreObj* coreObj, NveCameraAppleSessionObj* session);
uint32_t nve_cam_apple_core_register_session(
    NveCameraAppleCoreObj* coreObj, NveCameraAppleSessionObj* session);
NveCameraAppleSessionObj* nve_cam_apple_session_lookup(
    NveCameraAppleCoreObj* coreObj, uint32_t session_id);
NveCameraAppleSessionObj* nve_cam_apple_session_lookup_for_surface(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id);
NveCameraAppleSessionObj* nve_cam_apple_core_remove_session(
    NveCameraAppleCoreObj* coreObj, uint32_t session_id);
NveCameraAppleSessionObj* nve_cam_apple_core_remove_session_for_surface(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id);
NSArray<NveCameraAppleSessionObj*>* nve_cam_apple_core_all_sessions(NveCameraAppleCoreObj* coreObj);

int32_t nve_cam_apple_emit_pb_internal(
    NveCameraAppleCoreObj* coreObj, uint32_t session_id, CVPixelBufferRef pb,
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
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_apple_configure_session_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_apple_set_active_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id, uint8_t active);
int32_t nve_cam_apple_close_session_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id);
void nve_cam_apple_session_close_sync(NveCameraAppleSessionObj* session, NveCameraAppleCoreObj* coreObj);

int32_t nve_cam_apple_set_zoom_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id, float zoom);
int32_t nve_cam_apple_set_torch_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id, NveHybridCameraTorchMode mode);
int32_t nve_cam_apple_focus_point_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id, float x, float y);
int32_t nve_cam_apple_set_exposure_bias_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id, float ev);
int32_t nve_cam_apple_ramp_zoom_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id,
    float zoom, float rate);
int32_t nve_cam_apple_cancel_zoom_ramp_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id);
int32_t nve_cam_apple_set_manual_exposure_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id,
    float iso, uint64_t duration_ns);
int32_t nve_cam_apple_set_white_balance_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraWhiteBalanceMode mode, float temperature_k, float tint);
int32_t nve_cam_apple_set_3a_lock_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb);
int32_t nve_cam_apple_take_photo_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_apple_take_snapshot_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx);
void nve_session_update_latest_pb(
    NveCameraAppleSessionObj* session, CVPixelBufferRef pb,
    uint64_t ts_ns, uint16_t rotation_deg, bool mirrored);
void nve_session_clear_latest_pb(NveCameraAppleSessionObj* session);
uint16_t nve_cam_apple_connection_rotation_deg(AVCaptureConnection* connection);
int32_t nve_cam_apple_start_recording_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx);
int32_t nve_cam_apple_pause_recording_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id);
int32_t nve_cam_apple_resume_recording_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id);
int32_t nve_cam_apple_stop_recording_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NveAsyncBytesDone on_done, void* done_ctx);
void nve_cam_apple_cancel_session_ops(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id);
void nve_cam_apple_session_cancel_all_photos(NveCameraAppleSessionObj* session);
void nve_cam_apple_session_cancel_photo_req(NveCameraAppleSessionObj* session, uint64_t request_id);
void nve_cam_apple_session_cancel_rec_sync(NveCameraAppleSessionObj* session);

/* Photo & ARC-managed recorder internals. */
void nve_cam_apple_extract_photo_exif_ns(NSData* data, NveCameraApplePhotoExif* out);
NSData* nve_cam_apple_sanitize_photo_data_ns(
    NSData* data, bool preserve_exif, bool strip_hdr_gain_map, uint8_t quality);
void nve_cam_apple_resolve_photo_paths_ns(
    NSString* requestedPath,
    NveHybridPhotoCaptureFormat format,
    bool actualIsHeif,
    NSString** outMainPath,
    NSString** outRawPath);

NveCameraApplePhotoOp* nve_cam_apple_photo_begin(
    AVCapturePhotoOutput* photoOutput, AVCaptureDevice* videoDevice, uint64_t request_id,
    const NveHybridPhotoCaptureOptionsView* opts,
    NveHybridCameraPhotoQualityPrioritization prioritization,
    uint32_t max_photo_width, uint32_t max_photo_height,
    bool is_mirrored, uint16_t orientation_deg,
    NveAsyncBytesDone on_done, void* done_ctx,
    bool (^register_op)(NveCameraApplePhotoOp* op),
    void (^on_release)(NveCameraApplePhotoOp* op));
void nve_cam_apple_photo_cancel_op(NveCameraApplePhotoOp* op, int32_t err_code);
uint64_t nve_cam_apple_photo_op_req_id(NveCameraApplePhotoOp* op);

NveCameraAppleRecorderObj* nve_cam_apple_recorder_obj_start(
    const char* output_path_utf8, uint32_t width, uint32_t height,
    uint32_t bitrate_bps, bool enable_audio, int32_t* out_status);
NveCameraAppleRecorderObj* nve_cam_apple_recorder_obj_start_ex(
    const char* output_path_utf8, uint32_t width, uint32_t height,
    uint32_t bitrate_bps, bool enable_audio, bool enable_hdr,
    OSType pixel_format, int32_t* out_status, bool* out_disk_full);
void nve_cam_apple_recorder_obj_set_min_disk_bytes(
    NveCameraAppleRecorderObj* obj, uint64_t min_stop_bytes);
int32_t nve_cam_apple_recorder_obj_append_video_dispatch(
    NveCameraAppleRecorderObj* obj, CVPixelBufferRef pb, int64_t pts_ns, bool wait_if_busy);
int32_t nve_cam_apple_recorder_obj_append_video_sb(
    NveCameraAppleRecorderObj* obj, CMSampleBufferRef sb);
int32_t nve_cam_apple_recorder_obj_append_audio_sb(
    NveCameraAppleRecorderObj* obj, CMSampleBufferRef sb);
void nve_cam_apple_recorder_obj_set_limits(
    NveCameraAppleRecorderObj* obj, uint64_t max_dur_ms, uint64_t max_bytes);
void nve_cam_apple_recorder_obj_set_progress_sink(
    NveCameraAppleRecorderObj* obj, NveCameraAppleCoreObj* coreObj,
    NveSurfaceToken surface, uint32_t session_id);
int32_t nve_cam_apple_recorder_obj_pause(NveCameraAppleRecorderObj* obj);
int32_t nve_cam_apple_recorder_obj_resume(NveCameraAppleRecorderObj* obj);
void nve_cam_apple_recorder_obj_stop_async(
    NveCameraAppleRecorderObj* obj,
    void (^completion)(int32_t, uint64_t, uint64_t, uint32_t, uint32_t, bool, NSString*));
int32_t nve_cam_apple_recorder_obj_cancel(NveCameraAppleRecorderObj* obj);
void nve_cam_apple_recorder_obj_destroy_sync(NveCameraAppleRecorderObj* obj);
AVFileType nve_cam_apple_recorder_file_type_for_path(NSString* path);
uint64_t nve_cam_apple_recorder_file_size_at_path(NSString* path);
CMSampleBufferRef nve_cam_apple_recorder_copy_sample_with_offset(
    CMSampleBufferRef sb, int64_t offset_ns);
bool nve_cam_apple_volume_available_ns(NSString* path, uint64_t* out_bytes);
bool nve_cam_apple_volume_available_statvfs_ns(NSString* path, uint64_t* out_bytes);
AVCaptureDevice* nve_cam_apple_select_device(
    const NveHybridCameraSessionConfigDecodeView* cfg,
    NveCameraAppleContinuityLens* out_continuity_lens);
const char* nve_cam_apple_continuity_lens_suffix(NveCameraAppleContinuityLens lens);
bool nve_cam_apple_device_supports_continuity_lens_switch(AVCaptureDevice* dev);
bool nve_cam_apple_continuity_set_lens_ns(NSString* unique_id, NveCameraAppleContinuityLens lens);
NveCameraAppleContinuityLens nve_cam_apple_continuity_get_lens_ns(NSString* unique_id);
void nve_cam_apple_record_session_topology_locked(
    NveCameraAppleSessionObj* session,
    const NveHybridCameraSessionConfigDecodeView* cfg);
bool nve_cam_apple_try_fast_continuity_lens_switch(
    NveCameraAppleSessionObj* session,
    AVCaptureDevice* dev,
    const NveHybridCameraSessionConfigDecodeView* cfg,
    NveCameraAppleContinuityLens target_lens,
    bool start_if_active);
void nve_cam_apple_init_default_video_effects(void);
id nve_cam_apple_install_effects_observer(NveCameraAppleCoreObj* obj);
void nve_cam_apple_uninstall_effects_observer(id observer);
int32_t nve_cam_apple_get_video_effects_impl(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, NveBytesSink on_ok, void* ok_ctx);
int32_t nve_cam_apple_set_video_effect_enabled_impl(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraVideoEffectKind effect, uint8_t enabled);
int32_t nve_cam_apple_set_video_effect_intensity_impl(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraVideoEffectKind effect, float value);
int32_t nve_cam_apple_set_background_replacement_url_impl(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    const uint8_t* url_ptr, size_t url_len);
int32_t nve_cam_apple_perform_reaction_impl(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraReactionKind reaction);
int32_t nve_cam_apple_show_system_video_effects_ui_impl(
    void* host_ctx, NveSurfaceToken surface);
size_t nve_cam_apple_collect_supported_photo_dims(
    AVCaptureDeviceFormat* fmt, NveHybridCameraDimensions* out_dims, size_t cap,
    uint32_t* out_max_w, uint32_t* out_max_h);
int32_t nve_cam_apple_apply_device_format_and_controls(
    AVCaptureDevice* dev, const NveHybridCameraSessionConfigDecodeView* cfg,
    uint32_t* out_w, uint32_t* out_h, bool* out_hdr_active,
    AVCaptureDeviceFormat* __strong* out_desired_format,
    bool* out_has_frame_dur, CMTime* out_frame_dur);
void nve_cam_apple_commit_config_preserving_format(
    AVCaptureSession* cs, AVCaptureDevice* dev,
    AVCaptureDeviceFormat* desired_format, bool has_frame_dur, CMTime frame_dur);
void nve_cam_apple_commit_and_reconcile_config(
    AVCaptureSession* cs, AVCaptureDevice* dev,
    AVCaptureDeviceFormat* desired_format, bool has_frame_dur, CMTime frame_dur,
    AVCapturePhotoOutput* photoOutput, uint32_t desired_max_w, uint32_t desired_max_h,
    uint32_t* out_w, uint32_t* out_h);
void nve_cam_apple_reconcile_photo_output_dims(
    AVCaptureSession* cs, AVCaptureDevice* dev, AVCapturePhotoOutput* photoOutput,
    uint32_t desired_max_w, uint32_t desired_max_h);
void nve_cam_apple_start_running_preserving_format(NveCameraAppleSessionObj* session);
void nve_cam_apple_configure_photo_output(
    AVCapturePhotoOutput* photoOutput,
    AVCaptureDevice* dev,
    const NveHybridCameraSessionConfigDecodeView* cfg,
    NveHybridCameraPhotoQualityPrioritization* out_prio,
    uint32_t* out_max_pw,
    uint32_t* out_max_ph);
void nve_cam_apple_apply_preview_props(
    AVCaptureVideoPreviewLayer* layer, uint8_t resize_mode, uint8_t mirror_mode,
    uint8_t orientation_lock, bool is_front_camera);

#endif /* NVE_CAMERA_APPLE_INTERNAL_H */
