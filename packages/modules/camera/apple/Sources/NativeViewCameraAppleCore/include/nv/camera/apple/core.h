/* Canonical Apple (macOS & iOS AVFoundation) C11/ObjC camera core directly implementing
 * codegen'd `NvModCameraHostOps`. Compiled identically by Cargo (`build.rs`), CMake
 * (`packages/modules/camera/CMakeLists.txt`), SwiftPM (`NativeViewCameraAppleCore`), and
 * `hosts/ios-shell/CMakeLists.txt`. */
#ifndef NV_CAMERA_APPLE_CORE_H
#define NV_CAMERA_APPLE_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define NV_CAM_APPLE_USE_CLANG_MODULES 0
#if defined(__clang__) && defined(__has_feature) && defined(__has_include)
#if __has_feature(modules) && !__has_include(<nv/camera/CameraHybridAbi.generated.h>)
#undef NV_CAM_APPLE_USE_CLANG_MODULES
#define NV_CAM_APPLE_USE_CLANG_MODULES 1
#endif
#endif
#if NV_CAM_APPLE_USE_CLANG_MODULES
#pragma clang module import CNvAbi
#pragma clang module import CameraHybridAbi
#else
#include <nv/camera/CameraHybridAbi.generated.h>
#endif
#undef NV_CAM_APPLE_USE_CLANG_MODULES

#ifdef __cplusplus
extern "C" {
#endif

/* Cargo builds rename exported symbols so static Rust + Swift/ObjC linkage never collides. */
#ifdef NV_CAMERA_APPLE_RUST_BUILD
#define nv_camera_apple_core_create nv_camera_apple_rs_core_create
#define nv_camera_apple_core_destroy nv_camera_apple_rs_core_destroy
#define nv_camera_apple_core_host_ops nv_camera_apple_rs_core_host_ops
#define nv_camera_apple_core_objc_handle nv_camera_apple_rs_core_objc_handle
#define nv_camera_apple_core_set_event_sink nv_camera_apple_rs_core_set_event_sink
#define nv_camera_apple_core_clear_event_sink_if_ctx nv_camera_apple_rs_core_clear_event_sink_if_ctx
#define nv_camera_apple_core_set_frame_callback nv_camera_apple_rs_core_set_frame_callback
#define nv_camera_apple_core_set_session_closed_callback nv_camera_apple_rs_core_set_session_closed_callback
#define nv_camera_apple_core_attach_preview nv_camera_apple_rs_core_attach_preview
#define nv_camera_apple_core_detach_preview nv_camera_apple_rs_core_detach_preview
#define nv_camera_apple_core_update_preview_layout nv_camera_apple_rs_core_update_preview_layout
#define nv_camera_apple_core_update_preview_framing nv_camera_apple_rs_core_update_preview_framing
#define nv_camera_apple_core_objc_attach_preview nv_camera_apple_rs_core_objc_attach_preview
#define nv_camera_apple_core_objc_detach_preview nv_camera_apple_rs_core_objc_detach_preview
#define nv_camera_apple_core_objc_update_preview_layout nv_camera_apple_rs_core_objc_update_preview_layout
#define nv_camera_apple_core_objc_update_preview_framing nv_camera_apple_rs_core_objc_update_preview_framing
#define nv_camera_apple_core_emit_pixel_buffer nv_camera_apple_rs_core_emit_pixel_buffer
#define nv_camera_apple_core_insert_headless_session nv_camera_apple_rs_core_insert_headless_session
#define nv_camera_apple_core_sink_is_draining nv_camera_apple_rs_core_sink_is_draining
#define nv_camera_apple_core_sink_waiter_count nv_camera_apple_rs_core_sink_waiter_count
#define nv_camera_apple_core_sink_mark_destroyed_and_drain nv_camera_apple_rs_core_sink_mark_destroyed_and_drain
#define nv_camera_apple_recorder_start nv_camera_apple_rs_recorder_start
#define nv_camera_apple_recorder_start_ex nv_camera_apple_rs_recorder_start_ex
#define nv_camera_apple_recorder_set_min_disk_bytes nv_camera_apple_rs_recorder_set_min_disk_bytes
#define nv_camera_apple_recorder_append_video_pb nv_camera_apple_rs_recorder_append_video_pb
#define nv_camera_apple_recorder_pause nv_camera_apple_rs_recorder_pause
#define nv_camera_apple_recorder_resume nv_camera_apple_rs_recorder_resume
#define nv_camera_apple_recorder_stop nv_camera_apple_rs_recorder_stop
#define nv_camera_apple_recorder_cancel nv_camera_apple_rs_recorder_cancel
#define nv_camera_apple_recorder_destroy nv_camera_apple_rs_recorder_destroy
#define nv_camera_apple_volume_available_bytes nv_camera_apple_rs_volume_available_bytes
#define nv_camera_apple_volume_available_bytes_checked nv_camera_apple_rs_volume_available_bytes_checked
#define nv_camera_apple_extract_photo_exif nv_camera_apple_rs_extract_photo_exif
#define nv_camera_apple_strip_exif_preserving_orientation nv_camera_apple_rs_strip_exif_preserving_orientation
#define nv_camera_apple_sanitize_photo_data nv_camera_apple_rs_sanitize_photo_data
#define nv_camera_apple_free_bytes nv_camera_apple_rs_free_bytes
#define nv_camera_apple_resolve_photo_paths nv_camera_apple_rs_resolve_photo_paths
#define nv_camera_apple_pick_video_pixel_format nv_camera_apple_rs_pick_video_pixel_format
#define nv_camera_apple_resolve_max_photo_dims nv_camera_apple_rs_resolve_max_photo_dims
#define nv_camera_apple_match_live_photo_dims nv_camera_apple_rs_match_live_photo_dims
#define nv_camera_apple_select_format_candidate nv_camera_apple_rs_select_format_candidate
#define nv_camera_apple_clamp_frame_duration nv_camera_apple_rs_clamp_frame_duration
#define nv_camera_apple_parse_continuity_device_id nv_camera_apple_rs_parse_continuity_device_id
#define nv_camera_apple_resolve_continuity_lens nv_camera_apple_rs_resolve_continuity_lens
#define nv_camera_apple_continuity_lens_supported nv_camera_apple_rs_continuity_lens_supported
#define nv_camera_apple_continuity_get_lens nv_camera_apple_rs_continuity_get_lens
#define nv_camera_apple_continuity_set_lens nv_camera_apple_rs_continuity_set_lens
#define nv_camera_apple_barcode_format_supported nv_camera_apple_rs_barcode_format_supported
#define nv_camera_apple_core_configure_headless_barcode nv_camera_apple_rs_core_configure_headless_barcode
#define nv_camera_apple_core_emit_barcode_for_test nv_camera_apple_rs_core_emit_barcode_for_test
#endif

typedef struct NativeViewCameraAppleCore NativeViewCameraAppleCore;
typedef struct NvCameraAppleRecorder NvCameraAppleRecorder;

/* Zero-copy frame callback receiving ownership of one retained `NvVideoFrame` (`CVPixelBuffer`
 * + optional `IOSurface`). The callee MUST either adopt it into `ExternalFrameLease::from_raw_owned`
 * or call `frame->release_fn(frame->lease_ctx)`. */
typedef void (*NvCameraAppleFrameFn)(
    void* ctx,
    uint32_t session_id,
    const NvVideoFrame* frame);

/* Lifecycle callback invoked whenever a camera session finishes closing (`close_session` or
 * `on_surface_teardown`) so frame hubs can evict its buffered lease. */
typedef void (*NvCameraAppleSessionClosedFn)(
    void* ctx,
    uint32_t session_id);

/* Lifecycle and codegen'd Direct-FFI ops table getter. */
NativeViewCameraAppleCore* nv_camera_apple_core_create(void);
void nv_camera_apple_core_destroy(NativeViewCameraAppleCore* core);
const NvModCameraHostOps* nv_camera_apple_core_host_ops(const NativeViewCameraAppleCore* core);
/* Returns an unretained ObjC handle (`id`) for weak-holding by native preview views. */
void* nv_camera_apple_core_objc_handle(const NativeViewCameraAppleCore* core);
void nv_camera_apple_core_set_event_sink(NativeViewCameraAppleCore* core, NvDirectEventSink sink);
bool nv_camera_apple_core_clear_event_sink_if_ctx(
    NativeViewCameraAppleCore* core,
    const void* expected_ctx);
void nv_camera_apple_core_set_frame_callback(
    NativeViewCameraAppleCore* core,
    NvCameraAppleFrameFn cb,
    void* ctx);
void nv_camera_apple_core_set_session_closed_callback(
    NativeViewCameraAppleCore* core,
    NvCameraAppleSessionClosedFn cb,
    void* ctx);

/* Native-only `AVCaptureVideoPreviewLayer` attachment onto an `NSView`/`UIView` (`is_layer = false`)
 * or `CALayer` (`is_layer = true`). `resize_mode` matches `CameraResizeMode`, `mirror_mode` matches
 * `CameraMirrorMode`, and `orientation_lock` matches `CameraOrientationLock`. */
int32_t nv_camera_apple_core_attach_preview(
    NativeViewCameraAppleCore* core,
    uint32_t session_id,
    void* target_view_or_layer,
    bool is_layer,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock);
void nv_camera_apple_core_detach_preview(
    NativeViewCameraAppleCore* core,
    void* target_view_or_layer,
    bool is_layer);
typedef struct NvCameraApplePreviewFraming {
  float position_x;
  float position_y;
  float view_x;
  float view_y;
  float view_w;
  float view_h;
} NvCameraApplePreviewFraming;

void nv_camera_apple_core_update_preview_layout(
    NativeViewCameraAppleCore* core,
    void* target_view_or_layer,
    bool is_layer,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock);
void nv_camera_apple_core_update_preview_framing(
    NativeViewCameraAppleCore* core,
    void* target_view_or_layer,
    bool is_layer,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock,
    const NvCameraApplePreviewFraming* framing);

/* Weak-safe ObjC-handle variants accepting a promoted `id` from `nv_camera_apple_core_objc_handle`. */
int32_t nv_camera_apple_core_objc_attach_preview(
    void* core_objc_handle,
    uint32_t session_id,
    void* target_view_or_layer,
    bool is_layer,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock);
void nv_camera_apple_core_objc_detach_preview(
    void* core_objc_handle,
    void* target_view_or_layer,
    bool is_layer);
void nv_camera_apple_core_objc_update_preview_layout(
    void* core_objc_handle,
    void* target_view_or_layer,
    bool is_layer,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock);
void nv_camera_apple_core_objc_update_preview_framing(
    void* core_objc_handle,
    void* target_view_or_layer,
    bool is_layer,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock,
    const NvCameraApplePreviewFraming* framing);

/* Production `CVPixelBuffer` -> `NvVideoFrame` emitter entry point (also used by headless tests
 * to verify exact zero-copy Metal preview and `CVPixelBuffer` refcount teardown without a webcam). */
int32_t nv_camera_apple_core_emit_pixel_buffer(
    NativeViewCameraAppleCore* core,
    uint32_t session_id,
    void* cv_pixel_buffer,
    uint64_t timestamp_ns,
    uint16_t rotation_deg,
    bool mirrored);

/* Registers a lightweight headless session bound to `surface` without opening capture hardware,
 * allowing deterministic `on_surface_teardown` and per-surface event routing tests on headless Macs. */
uint32_t nv_camera_apple_core_insert_headless_session(
    NativeViewCameraAppleCore* core,
    NvSurfaceToken surface);

/* Diagnostic / test-synchronization helpers for deterministic event-sink drain barrier tests. */
bool nv_camera_apple_core_sink_is_draining(const NativeViewCameraAppleCore* core);
uint32_t nv_camera_apple_core_sink_waiter_count(const NativeViewCameraAppleCore* core);
void nv_camera_apple_core_sink_mark_destroyed_and_drain(NativeViewCameraAppleCore* core);

/* Production `AVAssetWriter` pause-offset PTS recorder entry points (shared by live sessions and
 * deterministic synthetic `CVPixelBuffer` pause/resume MP4 tests). */
NvCameraAppleRecorder* nv_camera_apple_recorder_start(
    const char* output_path_utf8,
    uint32_t width,
    uint32_t height,
    uint32_t bitrate_bps,
    bool enable_audio,
    int32_t* out_status);
NvCameraAppleRecorder* nv_camera_apple_recorder_start_ex(
    const char* output_path_utf8,
    uint32_t width,
    uint32_t height,
    uint32_t bitrate_bps,
    bool enable_audio,
    bool enable_hdr,
    int32_t* out_status);
void nv_camera_apple_recorder_set_min_disk_bytes(
    NvCameraAppleRecorder* rec,
    uint64_t min_stop_bytes);
uint64_t nv_camera_apple_volume_available_bytes(const char* path_utf8);
/* Distinct query-status variant: returns `true` and sets `*out_bytes` (including `0` bytes free)
 * on success; returns `false` when the volume query itself failed. */
bool nv_camera_apple_volume_available_bytes_checked(
    const char* path_utf8,
    uint64_t* out_bytes);
int32_t nv_camera_apple_recorder_append_video_pb(
    NvCameraAppleRecorder* rec,
    void* cv_pixel_buffer,
    int64_t pts_ns);
int32_t nv_camera_apple_recorder_pause(NvCameraAppleRecorder* rec);
int32_t nv_camera_apple_recorder_resume(NvCameraAppleRecorder* rec);
int32_t nv_camera_apple_recorder_stop(
    NvCameraAppleRecorder* rec,
    uint64_t* out_duration_ms,
    uint64_t* out_bytes_written,
    uint32_t* out_width,
    uint32_t* out_height);
int32_t nv_camera_apple_recorder_cancel(NvCameraAppleRecorder* rec);
void nv_camera_apple_recorder_destroy(NvCameraAppleRecorder* rec);

/* Photo EXIF metadata extraction, orientation-preserving EXIF stripping, and deterministic
 * paired `RAW+JPEG` path resolution (used by production photo capture and direct tests). */
typedef struct NvCameraApplePhotoExif {
  uint32_t width;
  uint32_t height;
  uint16_t orientation_deg;
  bool has_orientation;
  float iso;
  uint64_t exposure_duration_ns;
  float aperture_f_number;
  float focal_length_mm;
} NvCameraApplePhotoExif;

void nv_camera_apple_extract_photo_exif(
    const uint8_t* data_ptr,
    size_t data_len,
    NvCameraApplePhotoExif* out_exif);
size_t nv_camera_apple_strip_exif_preserving_orientation(
    const uint8_t* data_ptr,
    size_t data_len,
    uint8_t** out_ptr);
size_t nv_camera_apple_sanitize_photo_data(
    const uint8_t* data_ptr,
    size_t data_len,
    bool preserve_exif,
    bool strip_hdr_gain_map,
    uint8_t quality,
    uint8_t** out_ptr);
void nv_camera_apple_free_bytes(uint8_t* ptr);
void nv_camera_apple_resolve_photo_paths(
    const char* requested_path_utf8,
    uint8_t format,
    bool actual_is_heif,
    char* out_main_buf,
    size_t out_main_cap,
    char* out_raw_buf,
    size_t out_raw_cap);

/* Pure Apple format/pixel-format/maxPhotoDimensions policy helpers (used in production and tests). */
typedef struct NvCameraAppleFormatCandidate {
  uint32_t video_width;
  uint32_t video_height;
  uint32_t photo_width;
  uint32_t photo_height;
  float min_fps;
  float max_fps;
  uint32_t fourcc;
  bool is_video_hdr;
  bool is_multi_cam_supported;
  const NvHybridCameraDimensions* supported_photo_dims;
  size_t supported_photo_dims_len;
} NvCameraAppleFormatCandidate;

uint32_t nv_camera_apple_pick_video_pixel_format(
    uint32_t active_fourcc,
    bool hdr_active,
    const uint32_t* available,
    size_t avail_len);

NvHybridCameraDimensions nv_camera_apple_resolve_max_photo_dims(
    const NvHybridCameraDimensions* supported,
    size_t supported_len,
    bool has_requested,
    NvHybridCameraDimensions requested,
    uint32_t constraint_w,
    uint32_t constraint_h);

/* Validates capture-time photo dimensions against BOTH the live `activeFormat`'s
 * `supportedMaxPhotoDimensions` and `photoOutput.maxPhotoDimensions`, returning an exact member of
 * `live_supported` with `width <= output_max.width && height <= output_max.height`, or `{0, 0}`
 * when none fits (caller leaves `settings.maxPhotoDimensions` unset so AVFoundation never throws). */
NvHybridCameraDimensions nv_camera_apple_match_live_photo_dims(
    const NvHybridCameraDimensions* live_supported,
    size_t live_supported_len,
    NvHybridCameraDimensions output_max,
    NvHybridCameraDimensions desired_max);

size_t nv_camera_apple_select_format_candidate(
    const NvCameraAppleFormatCandidate* cands,
    size_t count,
    bool want_multi_cam,
    bool want_hdr,
    float target_fps,
    const NvHybridCameraConstraint* constraints,
    size_t constraint_count);

/* Clamps `CMTimeMake(1, round(target_fps))` strictly into `[min_val/min_scale, max_val/max_scale]`
 * via `CMTimeCompare` so fractional UVC/Continuity rates (e.g. 29.97 vs 30.0) never throw. */
void nv_camera_apple_clamp_frame_duration(
    float target_fps,
    int64_t min_val,
    int32_t min_scale,
    int64_t max_val,
    int32_t max_scale,
    int64_t* out_val,
    int32_t* out_scale);

/* macOS Continuity Camera lens-switch protocol (`Main` / `Wide` vs `Ultra-Wide`). */
typedef enum NvCameraAppleContinuityLens {
  NV_CAMERA_APPLE_CONTINUITY_LENS_NONE = 0,
  NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE = 1,
  NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE = 2,
} NvCameraAppleContinuityLens;

NvCameraAppleContinuityLens nv_camera_apple_parse_continuity_device_id(
    const char* device_id_ptr,
    size_t device_id_len,
    size_t* out_base_len);

NvCameraAppleContinuityLens nv_camera_apple_resolve_continuity_lens(
    NvCameraAppleContinuityLens id_lens,
    NvHybridCameraLensKind config_lens_kind);

bool nv_camera_apple_continuity_lens_supported(void);
NvCameraAppleContinuityLens nv_camera_apple_continuity_get_lens(const char* device_id_utf8);
int32_t nv_camera_apple_continuity_set_lens(
    const char* device_id_utf8,
    NvCameraAppleContinuityLens lens);

/* Barcode / QR scanning support (`AVCaptureMetadataOutput`) and headless test helpers. */
bool nv_camera_apple_barcode_format_supported(NvHybridBarcodeFormat fmt);
int32_t nv_camera_apple_core_configure_headless_barcode(
    NativeViewCameraAppleCore* core,
    uint32_t session_id,
    bool enabled,
    uint32_t formats_mask,
    uint32_t throttle_ms);
bool nv_camera_apple_core_emit_barcode_for_test(
    NativeViewCameraAppleCore* core,
    uint32_t session_id,
    NvHybridBarcodeFormat format,
    const char* value_utf8,
    float x,
    float y,
    float width,
    float height,
    uint64_t now_ms);

#ifdef __cplusplus
}
#endif

#endif /* NV_CAMERA_APPLE_CORE_H */
