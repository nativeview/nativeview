/* Canonical Apple (macOS & iOS AVFoundation) C11/ObjC camera core directly implementing
 * codegen'd `NveModCameraHostOps`. Compiled identically by Cargo (`build.rs`), CMake
 * (`packages/modules/camera/CMakeLists.txt`), SwiftPM (`NveCameraAppleCore`), and
 * `hosts/ios-shell/run-simulator.sh`. */
#ifndef NVE_CAMERA_APPLE_CORE_H
#define NVE_CAMERA_APPLE_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define NVE_CAM_APPLE_USE_CLANG_MODULES 0
#if defined(__clang__) && defined(__has_feature) && defined(__has_include)
#if __has_feature(modules) && !__has_include(<nve/camera/CameraHybridAbi.generated.h>)
#undef NVE_CAM_APPLE_USE_CLANG_MODULES
#define NVE_CAM_APPLE_USE_CLANG_MODULES 1
#endif
#endif
#if NVE_CAM_APPLE_USE_CLANG_MODULES
#pragma clang module import CNveAbi
#pragma clang module import CameraHybridAbi
#else
#include <nve/camera/CameraHybridAbi.generated.h>
#endif
#undef NVE_CAM_APPLE_USE_CLANG_MODULES

#ifdef __cplusplus
extern "C" {
#endif

/* Cargo builds rename exported symbols so static Rust + Swift/ObjC linkage never collides. */
#ifdef NVE_CAMERA_APPLE_RUST_BUILD
#define nve_camera_apple_core_create nve_camera_apple_rs_core_create
#define nve_camera_apple_core_destroy nve_camera_apple_rs_core_destroy
#define nve_camera_apple_core_host_ops nve_camera_apple_rs_core_host_ops
#define nve_camera_apple_core_objc_handle nve_camera_apple_rs_core_objc_handle
#define nve_camera_apple_core_set_event_sink nve_camera_apple_rs_core_set_event_sink
#define nve_camera_apple_core_set_frame_callback nve_camera_apple_rs_core_set_frame_callback
#define nve_camera_apple_core_set_session_closed_callback nve_camera_apple_rs_core_set_session_closed_callback
#define nve_camera_apple_core_attach_preview nve_camera_apple_rs_core_attach_preview
#define nve_camera_apple_core_detach_preview nve_camera_apple_rs_core_detach_preview
#define nve_camera_apple_core_update_preview_layout nve_camera_apple_rs_core_update_preview_layout
#define nve_camera_apple_core_objc_attach_preview nve_camera_apple_rs_core_objc_attach_preview
#define nve_camera_apple_core_objc_detach_preview nve_camera_apple_rs_core_objc_detach_preview
#define nve_camera_apple_core_objc_update_preview_layout nve_camera_apple_rs_core_objc_update_preview_layout
#define nve_camera_apple_core_emit_pixel_buffer nve_camera_apple_rs_core_emit_pixel_buffer
#define nve_camera_apple_core_insert_headless_session nve_camera_apple_rs_core_insert_headless_session
#define nve_camera_apple_recorder_start nve_camera_apple_rs_recorder_start
#define nve_camera_apple_recorder_start_ex nve_camera_apple_rs_recorder_start_ex
#define nve_camera_apple_recorder_set_min_disk_bytes nve_camera_apple_rs_recorder_set_min_disk_bytes
#define nve_camera_apple_recorder_append_video_pb nve_camera_apple_rs_recorder_append_video_pb
#define nve_camera_apple_recorder_pause nve_camera_apple_rs_recorder_pause
#define nve_camera_apple_recorder_resume nve_camera_apple_rs_recorder_resume
#define nve_camera_apple_recorder_stop nve_camera_apple_rs_recorder_stop
#define nve_camera_apple_recorder_cancel nve_camera_apple_rs_recorder_cancel
#define nve_camera_apple_recorder_destroy nve_camera_apple_rs_recorder_destroy
#define nve_camera_apple_volume_available_bytes nve_camera_apple_rs_volume_available_bytes
#define nve_camera_apple_volume_available_bytes_checked nve_camera_apple_rs_volume_available_bytes_checked
#define nve_camera_apple_extract_photo_exif nve_camera_apple_rs_extract_photo_exif
#define nve_camera_apple_strip_exif_preserving_orientation nve_camera_apple_rs_strip_exif_preserving_orientation
#define nve_camera_apple_sanitize_photo_data nve_camera_apple_rs_sanitize_photo_data
#define nve_camera_apple_free_bytes nve_camera_apple_rs_free_bytes
#define nve_camera_apple_resolve_photo_paths nve_camera_apple_rs_resolve_photo_paths
#define nve_camera_apple_pick_video_pixel_format nve_camera_apple_rs_pick_video_pixel_format
#define nve_camera_apple_resolve_max_photo_dims nve_camera_apple_rs_resolve_max_photo_dims
#define nve_camera_apple_match_live_photo_dims nve_camera_apple_rs_match_live_photo_dims
#define nve_camera_apple_select_format_candidate nve_camera_apple_rs_select_format_candidate
#define nve_camera_apple_clamp_frame_duration nve_camera_apple_rs_clamp_frame_duration
#define nve_camera_apple_parse_continuity_device_id nve_camera_apple_rs_parse_continuity_device_id
#define nve_camera_apple_resolve_continuity_lens nve_camera_apple_rs_resolve_continuity_lens
#define nve_camera_apple_continuity_lens_supported nve_camera_apple_rs_continuity_lens_supported
#define nve_camera_apple_continuity_get_lens nve_camera_apple_rs_continuity_get_lens
#define nve_camera_apple_continuity_set_lens nve_camera_apple_rs_continuity_set_lens
#endif

typedef struct NveCameraAppleCore NveCameraAppleCore;
typedef struct NveCameraAppleRecorder NveCameraAppleRecorder;

/* Zero-copy frame callback receiving ownership of one retained `NveVideoFrame` (`CVPixelBuffer`
 * + optional `IOSurface`). The callee MUST either adopt it into `ExternalFrameLease::from_raw_owned`
 * or call `frame->release_fn(frame->lease_ctx)`. */
typedef void (*NveCameraAppleFrameFn)(
    void* ctx,
    uint32_t session_id,
    const NveVideoFrame* frame);

/* Lifecycle callback invoked whenever a camera session finishes closing (`close_session` or
 * `on_surface_teardown`) so frame hubs can evict its buffered lease. */
typedef void (*NveCameraAppleSessionClosedFn)(
    void* ctx,
    uint32_t session_id);

/* Lifecycle and codegen'd Direct-FFI ops table getter. */
NveCameraAppleCore* nve_camera_apple_core_create(void);
void nve_camera_apple_core_destroy(NveCameraAppleCore* core);
const NveModCameraHostOps* nve_camera_apple_core_host_ops(const NveCameraAppleCore* core);
/* Returns an unretained ObjC handle (`id`) for weak-holding by native preview views. */
void* nve_camera_apple_core_objc_handle(const NveCameraAppleCore* core);
void nve_camera_apple_core_set_event_sink(NveCameraAppleCore* core, NveDirectEventSink sink);
void nve_camera_apple_core_set_frame_callback(
    NveCameraAppleCore* core,
    NveCameraAppleFrameFn cb,
    void* ctx);
void nve_camera_apple_core_set_session_closed_callback(
    NveCameraAppleCore* core,
    NveCameraAppleSessionClosedFn cb,
    void* ctx);

/* Native-only `AVCaptureVideoPreviewLayer` attachment onto an `NSView`/`UIView` (`is_layer = false`)
 * or `CALayer` (`is_layer = true`). `resize_mode` matches `CameraResizeMode`, `mirror_mode` matches
 * `CameraMirrorMode`, and `orientation_lock` matches `CameraOrientationLock`. */
int32_t nve_camera_apple_core_attach_preview(
    NveCameraAppleCore* core,
    uint32_t session_id,
    void* target_view_or_layer,
    bool is_layer,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock);
void nve_camera_apple_core_detach_preview(
    NveCameraAppleCore* core,
    void* target_view_or_layer,
    bool is_layer);
void nve_camera_apple_core_update_preview_layout(
    NveCameraAppleCore* core,
    void* target_view_or_layer,
    bool is_layer,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock);

/* Weak-safe ObjC-handle variants accepting a promoted `id` from `nve_camera_apple_core_objc_handle`. */
int32_t nve_camera_apple_core_objc_attach_preview(
    void* core_objc_handle,
    uint32_t session_id,
    void* target_view_or_layer,
    bool is_layer,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock);
void nve_camera_apple_core_objc_detach_preview(
    void* core_objc_handle,
    void* target_view_or_layer,
    bool is_layer);
void nve_camera_apple_core_objc_update_preview_layout(
    void* core_objc_handle,
    void* target_view_or_layer,
    bool is_layer,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock);

/* Production `CVPixelBuffer` -> `NveVideoFrame` emitter entry point (also used by headless tests
 * to verify exact zero-copy Metal preview and `CVPixelBuffer` refcount teardown without a webcam). */
int32_t nve_camera_apple_core_emit_pixel_buffer(
    NveCameraAppleCore* core,
    uint32_t session_id,
    void* cv_pixel_buffer,
    uint64_t timestamp_ns,
    uint16_t rotation_deg,
    bool mirrored);

/* Registers a lightweight headless session bound to `surface` without opening capture hardware,
 * allowing deterministic `on_surface_teardown` and per-surface event routing tests on headless Macs. */
uint32_t nve_camera_apple_core_insert_headless_session(
    NveCameraAppleCore* core,
    NveSurfaceToken surface);

/* Production `AVAssetWriter` pause-offset PTS recorder entry points (shared by live sessions and
 * deterministic synthetic `CVPixelBuffer` pause/resume MP4 tests). */
NveCameraAppleRecorder* nve_camera_apple_recorder_start(
    const char* output_path_utf8,
    uint32_t width,
    uint32_t height,
    uint32_t bitrate_bps,
    bool enable_audio,
    int32_t* out_status);
NveCameraAppleRecorder* nve_camera_apple_recorder_start_ex(
    const char* output_path_utf8,
    uint32_t width,
    uint32_t height,
    uint32_t bitrate_bps,
    bool enable_audio,
    bool enable_hdr,
    int32_t* out_status);
void nve_camera_apple_recorder_set_min_disk_bytes(
    NveCameraAppleRecorder* rec,
    uint64_t min_stop_bytes);
uint64_t nve_camera_apple_volume_available_bytes(const char* path_utf8);
/* Distinct query-status variant: returns `true` and sets `*out_bytes` (including `0` bytes free)
 * on success; returns `false` when the volume query itself failed. */
bool nve_camera_apple_volume_available_bytes_checked(
    const char* path_utf8,
    uint64_t* out_bytes);
int32_t nve_camera_apple_recorder_append_video_pb(
    NveCameraAppleRecorder* rec,
    void* cv_pixel_buffer,
    int64_t pts_ns);
int32_t nve_camera_apple_recorder_pause(NveCameraAppleRecorder* rec);
int32_t nve_camera_apple_recorder_resume(NveCameraAppleRecorder* rec);
int32_t nve_camera_apple_recorder_stop(
    NveCameraAppleRecorder* rec,
    uint64_t* out_duration_ms,
    uint64_t* out_bytes_written,
    uint32_t* out_width,
    uint32_t* out_height);
int32_t nve_camera_apple_recorder_cancel(NveCameraAppleRecorder* rec);
void nve_camera_apple_recorder_destroy(NveCameraAppleRecorder* rec);

/* Photo EXIF metadata extraction, orientation-preserving EXIF stripping, and deterministic
 * paired `RAW+JPEG` path resolution (used by production photo capture and direct tests). */
typedef struct NveCameraApplePhotoExif {
  uint32_t width;
  uint32_t height;
  uint16_t orientation_deg;
  bool has_orientation;
  float iso;
  uint64_t exposure_duration_ns;
  float aperture_f_number;
  float focal_length_mm;
} NveCameraApplePhotoExif;

void nve_camera_apple_extract_photo_exif(
    const uint8_t* data_ptr,
    size_t data_len,
    NveCameraApplePhotoExif* out_exif);
size_t nve_camera_apple_strip_exif_preserving_orientation(
    const uint8_t* data_ptr,
    size_t data_len,
    uint8_t** out_ptr);
size_t nve_camera_apple_sanitize_photo_data(
    const uint8_t* data_ptr,
    size_t data_len,
    bool preserve_exif,
    bool strip_hdr_gain_map,
    uint8_t quality,
    uint8_t** out_ptr);
void nve_camera_apple_free_bytes(uint8_t* ptr);
void nve_camera_apple_resolve_photo_paths(
    const char* requested_path_utf8,
    uint8_t format,
    bool actual_is_heif,
    char* out_main_buf,
    size_t out_main_cap,
    char* out_raw_buf,
    size_t out_raw_cap);

/* Pure Apple format/pixel-format/maxPhotoDimensions policy helpers (used in production and tests). */
typedef struct NveCameraAppleFormatCandidate {
  uint32_t video_width;
  uint32_t video_height;
  uint32_t photo_width;
  uint32_t photo_height;
  float min_fps;
  float max_fps;
  uint32_t fourcc;
  bool is_video_hdr;
  bool is_multi_cam_supported;
  const NveHybridCameraDimensions* supported_photo_dims;
  size_t supported_photo_dims_len;
} NveCameraAppleFormatCandidate;

uint32_t nve_camera_apple_pick_video_pixel_format(
    uint32_t active_fourcc,
    bool hdr_active,
    const uint32_t* available,
    size_t avail_len);

NveHybridCameraDimensions nve_camera_apple_resolve_max_photo_dims(
    const NveHybridCameraDimensions* supported,
    size_t supported_len,
    bool has_requested,
    NveHybridCameraDimensions requested,
    uint32_t constraint_w,
    uint32_t constraint_h);

/* Validates capture-time photo dimensions against BOTH the live `activeFormat`'s
 * `supportedMaxPhotoDimensions` and `photoOutput.maxPhotoDimensions`, returning an exact member of
 * `live_supported` with `width <= output_max.width && height <= output_max.height`, or `{0, 0}`
 * when none fits (caller leaves `settings.maxPhotoDimensions` unset so AVFoundation never throws). */
NveHybridCameraDimensions nve_camera_apple_match_live_photo_dims(
    const NveHybridCameraDimensions* live_supported,
    size_t live_supported_len,
    NveHybridCameraDimensions output_max,
    NveHybridCameraDimensions desired_max);

size_t nve_camera_apple_select_format_candidate(
    const NveCameraAppleFormatCandidate* cands,
    size_t count,
    bool want_multi_cam,
    bool want_hdr,
    float target_fps,
    const NveHybridCameraConstraint* constraints,
    size_t constraint_count);

/* Clamps `CMTimeMake(1, round(target_fps))` strictly into `[min_val/min_scale, max_val/max_scale]`
 * via `CMTimeCompare` so fractional UVC/Continuity rates (e.g. 29.97 vs 30.0) never throw. */
void nve_camera_apple_clamp_frame_duration(
    float target_fps,
    int64_t min_val,
    int32_t min_scale,
    int64_t max_val,
    int32_t max_scale,
    int64_t* out_val,
    int32_t* out_scale);

/* macOS Continuity Camera lens-switch protocol (`Main` / `Wide` vs `Ultra-Wide`). */
typedef enum NveCameraAppleContinuityLens {
  NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE = 0,
  NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE = 1,
  NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE = 2,
} NveCameraAppleContinuityLens;

NveCameraAppleContinuityLens nve_camera_apple_parse_continuity_device_id(
    const char* device_id_ptr,
    size_t device_id_len,
    size_t* out_base_len);

NveCameraAppleContinuityLens nve_camera_apple_resolve_continuity_lens(
    NveCameraAppleContinuityLens id_lens,
    NveHybridCameraLensKind config_lens_kind);

bool nve_camera_apple_continuity_lens_supported(void);
NveCameraAppleContinuityLens nve_camera_apple_continuity_get_lens(const char* device_id_utf8);
int32_t nve_camera_apple_continuity_set_lens(
    const char* device_id_utf8,
    NveCameraAppleContinuityLens lens);

#ifdef __cplusplus
}
#endif

#endif /* NVE_CAMERA_APPLE_CORE_H */
