/* Clean `NV_MOD_UNSUPPORTED` / empty-device-list camera implementations for Apple platforms
 * without full `AVCapture*` / `VideoToolbox` capture support (watchOS and visionOS). */
#import "internal.h"

#if !NV_CAMERA_APPLE_HAS_AVCAPTURE

#include <string.h>

@implementation NvCameraAppleSessionObj

- (instancetype)initWithCoreObj:(NvCameraAppleCoreObj*)coreObj surface:(NvSurfaceToken)surface {
  self = [super init];
  if (self != nil) {
    _stateLock = OS_UNFAIR_LOCK_INIT;
    atomic_init(&_closed, false);
    _active = true;
    _coreObj = coreObj;
    _surface = nv_cam_canonicalize_surface(surface);
    _sessionQueue = dispatch_queue_create("nv.camera.session", DISPATCH_QUEUE_SERIAL);
    _videoQueue = dispatch_queue_create("nv.camera.video", DISPATCH_QUEUE_SERIAL);
    _snapshotQueue = dispatch_queue_create("nv.camera.snapshot", DISPATCH_QUEUE_SERIAL);
    _observers = [NSMutableArray array];
  }
  return self;
}

- (void)dealloc {
  nv_session_clear_latest_pb(self);
}

- (void)emitSessionState:(NvHybridCameraSessionState)state {
  NvCameraAppleCoreObj* coreObj = self.coreObj;
  if (coreObj == nil || self.sessionId == 0u) return;
  NvDirectEventSink sink;
  if (nv_cam_apple_begin_sink_cb(coreObj, &sink)) {
    (void)nv_mod_camera_push_session_state_changed(sink, self.surface, self.sessionId, state);
    nv_cam_apple_end_sink_cb(coreObj);
  }
}

@end

int32_t nv_cam_apple_capabilities_impl(
    void* host_ctx, NvSurfaceToken surface, NvHybridCameraCapabilities* out_ok) {
  (void)surface;
  if (host_ctx == NULL || out_ok == NULL) return NV_MOD_INVALID_ARG;
  memset(out_ok, 0, sizeof(*out_ok));
  return NV_MOD_OK;
}

int32_t nv_cam_apple_check_permission_impl(
    void* host_ctx, NvSurfaceToken surface, uint8_t include_audio,
    NvHybridCameraPermissionState* out_ok) {
  (void)surface;
  (void)include_audio;
  if (host_ctx == NULL || out_ok == NULL) return NV_MOD_INVALID_ARG;
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_cam_apple_request_permission_impl(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint8_t include_audio,
    NvAsyncBytesDone on_done, void* done_ctx) {
  (void)surface;
  (void)include_audio;
  if (host_ctx == NULL || on_done == NULL) return NV_MOD_INVALID_ARG;
  nv_mod_camera_request_permission_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
  return NV_MOD_OK;
}

int32_t nv_cam_apple_list_devices_impl(
    void* host_ctx, NvSurfaceToken surface, NvBytesSink on_ok, void* ok_ctx) {
  (void)surface;
  if (host_ctx == NULL || on_ok == NULL) return NV_MOD_INVALID_ARG;
  NvC11WireWriter w;
  nv_c11_writer_init(&w);
  const bool ok = nv_c11_writer_write_len_max(&w, 0u, (size_t)NV_C11_WIRE_MAX_ITEMS);
  const int32_t rc = ok ? nv_mod_camera_list_devices_reply_writer(on_ok, ok_ctx, &w) : NV_MOD_CODEC;
  nv_c11_writer_free(&w);
  return rc;
}

int32_t nv_cam_apple_list_formats_impl(
    void* host_ctx, NvSurfaceToken surface, const uint8_t* device_id_ptr, size_t device_id_len,
    NvBytesSink on_ok, void* ok_ctx) {
  (void)surface;
  (void)ok_ctx;
  if (host_ctx == NULL || on_ok == NULL || (device_id_len > 0u && device_id_ptr == NULL)) {
    return NV_MOD_INVALID_ARG;
  }
  return NV_MOD_NOT_FOUND;
}

int32_t nv_cam_apple_open_session_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx) {
  (void)surface;
  (void)config_ptr;
  (void)config_len;
  if (coreObj == nil || on_done == NULL) return NV_MOD_INVALID_ARG;
  nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
  return NV_MOD_OK;
}

int32_t nv_cam_apple_configure_session_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx) {
  (void)surface;
  (void)session_id;
  (void)config_ptr;
  (void)config_len;
  if (coreObj == nil || on_done == NULL) return NV_MOD_INVALID_ARG;
  nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
  return NV_MOD_OK;
}

int32_t nv_cam_apple_set_active_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, uint8_t active) {
  (void)coreObj;
  (void)surface;
  (void)session_id;
  (void)active;
  return NV_MOD_UNSUPPORTED;
}

void nv_cam_apple_session_close_sync(
    NvCameraAppleSessionObj* session, NvCameraAppleCoreObj* coreObj) {
  if (session == nil) return;
  os_unfair_lock_lock(&session->_stateLock);
  atomic_store_explicit(&session->_closed, true, memory_order_release);
  session->_active = false;
  os_unfair_lock_unlock(&session->_stateLock);
  nv_cam_apple_remove_observers(session.observers);
  dispatch_sync(session.sessionQueue, ^{});
  dispatch_sync(session.videoQueue, ^{});
  nv_session_clear_latest_pb(session);
  dispatch_sync(session.snapshotQueue, ^{});
  [session emitSessionState:NV_HYBRID_CAMERA_SESSION_STATE_CLOSED];
  if (coreObj != nil && session.sessionId != 0u) {
    nv_cam_apple_notify_session_closed(coreObj, session.sessionId);
  }
}

int32_t nv_cam_apple_close_session_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id) {
  NvCameraAppleSessionObj* session =
      nv_cam_apple_core_remove_session_for_surface(coreObj, surface, session_id);
  if (session == nil) return NV_MOD_NOT_FOUND;
  nv_cam_apple_session_close_sync(session, coreObj);
  return NV_MOD_OK;
}

int32_t nv_cam_apple_set_zoom_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, float zoom) {
  (void)coreObj; (void)surface; (void)session_id; (void)zoom;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_set_torch_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraTorchMode mode) {
  (void)coreObj; (void)surface; (void)session_id; (void)mode;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_focus_point_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, float x, float y) {
  (void)coreObj; (void)surface; (void)session_id; (void)x; (void)y;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_set_exposure_bias_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, float ev) {
  (void)coreObj; (void)surface; (void)session_id; (void)ev;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_ramp_zoom_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    float zoom, float rate) {
  (void)coreObj; (void)surface; (void)session_id; (void)zoom; (void)rate;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_cancel_zoom_ramp_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id) {
  (void)coreObj; (void)surface; (void)session_id;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_set_manual_exposure_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    float iso, uint64_t duration_ns) {
  (void)coreObj; (void)surface; (void)session_id; (void)iso; (void)duration_ns;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_set_white_balance_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraWhiteBalanceMode mode, float temperature_k, float tint) {
  (void)coreObj; (void)surface; (void)session_id; (void)mode; (void)temperature_k; (void)tint;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_set_3a_lock_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb) {
  (void)coreObj; (void)surface; (void)session_id; (void)lock_af; (void)lock_ae; (void)lock_awb;
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_cam_apple_take_photo_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx) {
  (void)surface; (void)session_id; (void)opts_ptr; (void)opts_len;
  if (coreObj == nil || on_done == NULL) return NV_MOD_INVALID_ARG;
  nv_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
  return NV_MOD_OK;
}

int32_t nv_cam_apple_take_snapshot_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx) {
  (void)surface; (void)session_id; (void)opts_ptr; (void)opts_len;
  if (coreObj == nil || on_done == NULL) return NV_MOD_INVALID_ARG;
  nv_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
  return NV_MOD_OK;
}

int32_t nv_cam_apple_start_recording_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx) {
  (void)surface; (void)session_id; (void)opts_ptr; (void)opts_len;
  if (coreObj == nil || on_done == NULL) return NV_MOD_INVALID_ARG;
  nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
  return NV_MOD_OK;
}

int32_t nv_cam_apple_pause_recording_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id) {
  (void)coreObj; (void)surface; (void)session_id;
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_cam_apple_resume_recording_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id) {
  (void)coreObj; (void)surface; (void)session_id;
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_cam_apple_stop_recording_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NvAsyncBytesDone on_done, void* done_ctx) {
  (void)surface; (void)session_id;
  if (coreObj == nil || on_done == NULL) return NV_MOD_INVALID_ARG;
  nv_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
  return NV_MOD_OK;
}

void nv_cam_apple_cancel_session_ops(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id) {
  (void)coreObj; (void)surface; (void)request_id;
}
void nv_cam_apple_barcode_drain(NvCameraAppleSessionObj* session) { (void)session; }
bool nv_camera_apple_barcode_format_supported(NvHybridBarcodeFormat fmt) {
  (void)fmt;
  return false;
}
int32_t nv_camera_apple_core_configure_headless_barcode(
    NativeViewCameraAppleCore* core, uint32_t session_id, bool enabled,
    uint32_t formats_mask, uint32_t throttle_ms) {
  (void)core; (void)session_id; (void)enabled; (void)formats_mask; (void)throttle_ms;
  return NV_MOD_UNSUPPORTED;
}
bool nv_camera_apple_core_emit_barcode_for_test(
    NativeViewCameraAppleCore* core, uint32_t session_id, NvHybridBarcodeFormat format,
    const char* value_utf8, float x, float y, float width, float height, uint64_t now_ms) {
  (void)core; (void)session_id; (void)format; (void)value_utf8;
  (void)x; (void)y; (void)width; (void)height; (void)now_ms;
  return false;
}

void nv_cam_apple_init_default_video_effects(void) {}
id nv_cam_apple_install_effects_observer(NvCameraAppleCoreObj* obj) { (void)obj; return nil; }
void nv_cam_apple_uninstall_effects_observer(id observer) { (void)observer; }
int32_t nv_cam_apple_get_video_effects_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, NvBytesSink on_ok, void* ok_ctx) {
  (void)host_ctx; (void)surface; (void)session_id; (void)on_ok; (void)ok_ctx;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_set_video_effect_enabled_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraVideoEffectKind effect, uint8_t enabled) {
  (void)host_ctx; (void)surface; (void)session_id; (void)effect; (void)enabled;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_set_video_effect_intensity_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraVideoEffectKind effect, float value) {
  (void)host_ctx; (void)surface; (void)session_id; (void)effect; (void)value;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_set_background_replacement_url_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    const uint8_t* url_ptr, size_t url_len) {
  (void)host_ctx; (void)surface; (void)session_id; (void)url_ptr; (void)url_len;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_perform_reaction_impl(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraReactionKind reaction) {
  (void)host_ctx; (void)surface; (void)session_id; (void)reaction;
  return NV_MOD_UNSUPPORTED;
}
int32_t nv_cam_apple_show_system_video_effects_ui_impl(
    void* host_ctx, NvSurfaceToken surface) {
  (void)host_ctx; (void)surface;
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_camera_apple_core_objc_attach_preview(
    void* core_objc_handle, uint32_t session_id, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  (void)core_objc_handle; (void)session_id; (void)target_view_or_layer;
  (void)is_layer; (void)resize_mode; (void)mirror_mode; (void)orientation_lock;
  return NV_MOD_UNSUPPORTED;
}
void nv_camera_apple_core_objc_detach_preview(
    void* core_objc_handle, void* target_view_or_layer, bool is_layer) {
  (void)core_objc_handle; (void)target_view_or_layer; (void)is_layer;
}
void nv_camera_apple_core_objc_update_preview_layout(
    void* core_objc_handle, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  (void)core_objc_handle; (void)target_view_or_layer; (void)is_layer;
  (void)resize_mode; (void)mirror_mode; (void)orientation_lock;
}
int32_t nv_camera_apple_core_attach_preview(
    NativeViewCameraAppleCore* core, uint32_t session_id, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  (void)core; (void)session_id; (void)target_view_or_layer;
  (void)is_layer; (void)resize_mode; (void)mirror_mode; (void)orientation_lock;
  return NV_MOD_UNSUPPORTED;
}
void nv_camera_apple_core_detach_preview(
    NativeViewCameraAppleCore* core, void* target_view_or_layer, bool is_layer) {
  (void)core; (void)target_view_or_layer; (void)is_layer;
}
void nv_camera_apple_core_update_preview_layout(
    NativeViewCameraAppleCore* core, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  (void)core; (void)target_view_or_layer; (void)is_layer;
  (void)resize_mode; (void)mirror_mode; (void)orientation_lock;
}

#endif /* !NV_CAMERA_APPLE_HAS_AVCAPTURE */
