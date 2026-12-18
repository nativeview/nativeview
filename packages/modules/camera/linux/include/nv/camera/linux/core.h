/* Canonical Linux (PipeWire / XDG Portal / V4L2) pure-C11 camera core directly implementing
 * codegen'd `NvModCameraHostOps`. Shared identically by Cargo (`build.rs`), CMake
 * (`packages/modules/camera/CMakeLists.txt`), `hosts/skia-shell`, `hosts/gtk-shell`, and
 * `hosts/qt-shell`. */
#ifndef NV_CAMERA_LINUX_CORE_H
#define NV_CAMERA_LINUX_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include <nv/camera/CameraHybridAbi.generated.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Cargo builds rename exported symbols so static Rust + C/C++ host linkage never collides. */
#ifdef NV_CAMERA_LINUX_RUST_BUILD
#define nv_camera_linux_core_create nv_camera_linux_rs_core_create
#define nv_camera_linux_core_destroy nv_camera_linux_rs_core_destroy
#define nv_camera_linux_core_get_ops nv_camera_linux_rs_core_get_ops
#define nv_camera_linux_core_set_event_sink nv_camera_linux_rs_core_set_event_sink
#define nv_camera_linux_core_set_frame_callback nv_camera_linux_rs_core_set_frame_callback
#define nv_camera_linux_core_set_session_closed_callback \
  nv_camera_linux_rs_core_set_session_closed_callback
#define nv_camera_linux_core_set_barcode_config_callback \
  nv_camera_linux_rs_core_set_barcode_config_callback
#define nv_camera_linux_core_insert_headless_session \
  nv_camera_linux_rs_core_insert_headless_session
#define nv_camera_linux_core_submit_synthetic_frame \
  nv_camera_linux_rs_core_submit_synthetic_frame
#define nv_camera_linux_core_submit_leased_frame \
  nv_camera_linux_rs_core_submit_leased_frame
#define nv_camera_linux_core_cancel_recording nv_camera_linux_rs_core_cancel_recording
#define nv_camera_linux_core_set_min_disk_bytes nv_camera_linux_rs_core_set_min_disk_bytes
#endif

typedef struct NvCameraLinuxCore NvCameraLinuxCore;

/* Zero-copy frame callback receiving ownership of one retained `NvVideoFrame` (`DMA-BUF` or
 * `CPU_BUFFER`). The callee MUST either adopt it via `ExternalFrameLease::from_raw_owned` or
 * invoke `frame->release_fn(frame->lease_ctx)`. */
typedef void (*NvCameraLinuxFrameFn)(
    void* ctx,
    uint32_t session_id,
    const NvVideoFrame* frame);

/* Lifecycle callback invoked whenever a camera session finishes closing (`close_session` or
 * `on_surface_teardown`) so frame hubs can evict its buffered lease. */
typedef void (*NvCameraLinuxSessionClosedFn)(
    void* ctx,
    uint32_t session_id);

/* Callback invoked on `open_session` / `configure_session` with the decoded `barcode_scan`
 * settings (`formats_mask == 0` means all formats). */
typedef void (*NvCameraLinuxBarcodeConfigFn)(
    void* ctx,
    uint32_t session_id,
    NvSurfaceToken surface,
    bool enabled,
    uint32_t formats_mask,
    uint32_t throttle_ms);

/* Lifecycle and codegen'd Direct-FFI ops table getter. */
NvCameraLinuxCore* nv_camera_linux_core_create(void);
void nv_camera_linux_core_destroy(NvCameraLinuxCore* core);
const NvModCameraHostOps* nv_camera_linux_core_get_ops(const NvCameraLinuxCore* core);
void nv_camera_linux_core_set_event_sink(NvCameraLinuxCore* core, NvDirectEventSink sink);
void nv_camera_linux_core_set_frame_callback(
    NvCameraLinuxCore* core,
    NvCameraLinuxFrameFn cb,
    void* ctx);
void nv_camera_linux_core_set_session_closed_callback(
    NvCameraLinuxCore* core,
    NvCameraLinuxSessionClosedFn cb,
    void* ctx);
void nv_camera_linux_core_set_barcode_config_callback(
    NvCameraLinuxCore* core,
    NvCameraLinuxBarcodeConfigFn cb,
    void* ctx);

/* Cancels any active recording on `session_id` and removes the partial output file. */
int32_t nv_camera_linux_core_cancel_recording(
    NvCameraLinuxCore* core,
    NvSurfaceToken surface,
    uint32_t session_id);

/* Overrides the recording disk-space thresholds on `core` (`0` restores policy defaults). */
void nv_camera_linux_core_set_min_disk_bytes(
    NvCameraLinuxCore* core,
    uint64_t min_start_bytes,
    uint64_t min_stop_bytes);

/* Registers a lightweight headless session bound to `surface` without opening capture hardware,
 * enabling deterministic `on_surface_teardown`, capture, and event routing tests without a webcam. */
uint32_t nv_camera_linux_core_insert_headless_session(
    NvCameraLinuxCore* core,
    NvSurfaceToken surface);

/* Feeds a synthetic CPU frame into an active/headless session for deterministic photo/video tests. */
int32_t nv_camera_linux_core_submit_synthetic_frame(
    NvCameraLinuxCore* core,
    uint32_t session_id,
    uint32_t width,
    uint32_t height,
    uint8_t pixel_format,
    const uint8_t* data_ptr,
    size_t data_len,
    uint32_t stride_bytes,
    int64_t pts_ns,
    bool is_mjpeg);

/* Submits an already-leased refcounted `NvVideoFrame` (taking ownership of 1 ref) with zero pixel
 * copies and zero heap allocations: retains it as `session->latest` and forwards it to `frame_cb`. */
int32_t nv_camera_linux_core_submit_leased_frame(
    NvCameraLinuxCore* core,
    uint32_t session_id,
    const NvVideoFrame* frame);

#ifdef __cplusplus
}
#endif

#endif /* NV_CAMERA_LINUX_CORE_H */
