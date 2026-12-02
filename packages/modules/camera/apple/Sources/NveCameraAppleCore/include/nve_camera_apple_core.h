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

#ifdef __cplusplus
}
#endif

#endif /* NVE_CAMERA_APPLE_CORE_H */
