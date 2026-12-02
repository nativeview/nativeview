/* Canonical Linux (PipeWire / XDG Portal / V4L2) pure-C11 camera core directly implementing
 * codegen'd `NveModCameraHostOps`. Shared identically by Cargo (`build.rs`), CMake
 * (`packages/modules/camera/CMakeLists.txt`), `hosts/skia-shell`, `hosts/gtk-shell`, and
 * `hosts/qt-shell`. */
#ifndef NVE_CAMERA_LINUX_CORE_H
#define NVE_CAMERA_LINUX_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include <nve/camera/CameraHybridAbi.generated.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Cargo builds rename exported symbols so static Rust + C/C++ host linkage never collides. */
#ifdef NVE_CAMERA_LINUX_RUST_BUILD
#define nve_camera_linux_core_create nve_camera_linux_rs_core_create
#define nve_camera_linux_core_destroy nve_camera_linux_rs_core_destroy
#define nve_camera_linux_core_get_ops nve_camera_linux_rs_core_get_ops
#define nve_camera_linux_core_set_event_sink nve_camera_linux_rs_core_set_event_sink
#define nve_camera_linux_core_set_frame_callback nve_camera_linux_rs_core_set_frame_callback
#define nve_camera_linux_core_set_session_closed_callback \
  nve_camera_linux_rs_core_set_session_closed_callback
#define nve_camera_linux_core_insert_headless_session \
  nve_camera_linux_rs_core_insert_headless_session
#define nve_camera_linux_core_submit_synthetic_frame \
  nve_camera_linux_rs_core_submit_synthetic_frame
#define nve_camera_linux_core_cancel_recording nve_camera_linux_rs_core_cancel_recording
#define nve_camera_linux_core_set_min_disk_bytes nve_camera_linux_rs_core_set_min_disk_bytes
#endif

typedef struct NveCameraLinuxCore NveCameraLinuxCore;

/* Zero-copy frame callback receiving ownership of one retained `NveVideoFrame` (`DMA-BUF` or
 * `CPU_BUFFER`). The callee MUST either adopt it via `ExternalFrameLease::from_raw_owned` or
 * invoke `frame->release_fn(frame->lease_ctx)`. */
typedef void (*NveCameraLinuxFrameFn)(
    void* ctx,
    uint32_t session_id,
    const NveVideoFrame* frame);

/* Lifecycle callback invoked whenever a camera session finishes closing (`close_session` or
 * `on_surface_teardown`) so frame hubs can evict its buffered lease. */
typedef void (*NveCameraLinuxSessionClosedFn)(
    void* ctx,
    uint32_t session_id);

/* Lifecycle and codegen'd Direct-FFI ops table getter. */
NveCameraLinuxCore* nve_camera_linux_core_create(void);
void nve_camera_linux_core_destroy(NveCameraLinuxCore* core);
const NveModCameraHostOps* nve_camera_linux_core_get_ops(const NveCameraLinuxCore* core);
void nve_camera_linux_core_set_event_sink(NveCameraLinuxCore* core, NveDirectEventSink sink);
void nve_camera_linux_core_set_frame_callback(
    NveCameraLinuxCore* core,
    NveCameraLinuxFrameFn cb,
    void* ctx);
void nve_camera_linux_core_set_session_closed_callback(
    NveCameraLinuxCore* core,
    NveCameraLinuxSessionClosedFn cb,
    void* ctx);

/* Cancels any active recording on `session_id` and removes the partial output file. */
int32_t nve_camera_linux_core_cancel_recording(
    NveCameraLinuxCore* core,
    NveSurfaceToken surface,
    uint32_t session_id);

/* Overrides the recording disk-space thresholds on `core` (`0` restores policy defaults). */
void nve_camera_linux_core_set_min_disk_bytes(
    NveCameraLinuxCore* core,
    uint64_t min_start_bytes,
    uint64_t min_stop_bytes);

/* Registers a lightweight headless session bound to `surface` without opening capture hardware,
 * enabling deterministic `on_surface_teardown`, capture, and event routing tests without a webcam. */
uint32_t nve_camera_linux_core_insert_headless_session(
    NveCameraLinuxCore* core,
    NveSurfaceToken surface);

/* Feeds a synthetic CPU frame into an active/headless session for deterministic photo/video tests. */
int32_t nve_camera_linux_core_submit_synthetic_frame(
    NveCameraLinuxCore* core,
    uint32_t session_id,
    uint32_t width,
    uint32_t height,
    uint8_t pixel_format,
    const uint8_t* data_ptr,
    size_t data_len,
    uint32_t stride_bytes,
    int64_t pts_ns,
    bool is_mjpeg);

#ifdef __cplusplus
}
#endif

#endif /* NVE_CAMERA_LINUX_CORE_H */
