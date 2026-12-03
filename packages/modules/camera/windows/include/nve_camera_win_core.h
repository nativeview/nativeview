/* Canonical Windows (Media Foundation / IMFCaptureEngine / D3D11) pure-C11 camera core
 * directly implementing codegen'd `NveModCameraHostOps`.
 * Compiled identically by Cargo (`build.rs` with `-DNVE_CAMERA_WIN_RUST_BUILD=1`) and CMake
 * (`packages/modules/camera/CMakeLists.txt`). Zero `<windows.h>` dependency in this header. */
#ifndef NVE_CAMERA_WIN_CORE_H
#define NVE_CAMERA_WIN_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include <nve/camera/CameraHybridAbi.generated.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Cargo builds rename exported symbols so static Rust + C++ host linkage never collides. */
#ifdef NVE_CAMERA_WIN_RUST_BUILD
#define nve_camera_win_core_create nve_camera_win_rs_core_create
#define nve_camera_win_core_destroy nve_camera_win_rs_core_destroy
#define nve_camera_win_core_get_ops nve_camera_win_rs_core_get_ops
#define nve_camera_win_core_set_event_sink nve_camera_win_rs_core_set_event_sink
#define nve_camera_win_core_set_frame_callback nve_camera_win_rs_core_set_frame_callback
#define nve_camera_win_core_set_session_closed_callback nve_camera_win_rs_core_set_session_closed_callback
#define nve_camera_win_core_attach_preview nve_camera_win_rs_core_attach_preview
#define nve_camera_win_core_detach_preview nve_camera_win_rs_core_detach_preview
#define nve_camera_win_core_update_preview_layout nve_camera_win_rs_core_update_preview_layout
#define nve_camera_win_core_insert_headless_session nve_camera_win_rs_core_insert_headless_session
#define nve_camera_win_fourcc_to_pixel_format nve_camera_win_rs_fourcc_to_pixel_format
#define nve_camera_win_fourcc_native_rank nve_camera_win_rs_fourcc_native_rank
#define nve_camera_win_make_format_id nve_camera_win_rs_make_format_id
#define nve_camera_win_select_best_format nve_camera_win_rs_select_best_format
#define nve_camera_win_zoom_ramp_step nve_camera_win_rs_zoom_ramp_step
#define nve_camera_win_clamp_manual_exposure nve_camera_win_rs_clamp_manual_exposure
#define nve_camera_win_clamp_white_balance nve_camera_win_rs_clamp_white_balance
#define nve_camera_win_map_unit_to_range nve_camera_win_rs_map_unit_to_range
#define nve_camera_win_pts_init nve_camera_win_rs_pts_init
#define nve_camera_win_pts_pause nve_camera_win_rs_pts_pause
#define nve_camera_win_pts_resume nve_camera_win_rs_pts_resume
#define nve_camera_win_pts_adjust_video nve_camera_win_rs_pts_adjust_video
#define nve_camera_win_pts_adjust_audio nve_camera_win_rs_pts_adjust_audio
#define nve_camera_win_pts_duration_ms nve_camera_win_rs_pts_duration_ms
#define nve_camera_win_disk_can_start nve_camera_win_rs_disk_can_start
#define nve_camera_win_disk_should_stop nve_camera_win_rs_disk_should_stop
#define nve_camera_win_resolve_photo_paths nve_camera_win_rs_resolve_photo_paths
#define nve_camera_win_normalize_snapshot_quality nve_camera_win_rs_normalize_snapshot_quality
#define nve_camera_win_exif_orientation_deg nve_camera_win_rs_exif_orientation_deg
#define nve_camera_win_bgra_to_bgr24 nve_camera_win_rs_bgra_to_bgr24
#define nve_camera_win_surface_canonical nve_camera_win_rs_surface_canonical
#define nve_camera_win_surface_allows nve_camera_win_rs_surface_allows
#define nve_camera_win_init_test_ops nve_camera_win_rs_init_test_ops
#endif

typedef struct NveCameraWinCore NveCameraWinCore;

/* Zero-copy frame callback receiving ownership of one retained `NveVideoFrame`
 * (`NVE_FRAME_BACKING_D3D11_SHARED_HANDLE` BGRA8 + optional shared fence `aux_handle` and
 * `frame_seq >= 1`, or CPU-mapped fallback). Callee MUST adopt it into
 * `ExternalFrameLease::from_raw_owned` or invoke `frame->release_fn(frame->lease_ctx)`. */
typedef void (*NveCameraWinFrameFn)(
    void* ctx,
    uint32_t session_id,
    const NveVideoFrame* frame);

/* Lifecycle callback invoked whenever a camera session closes (`close_session` or
 * `on_surface_teardown`) so frame hubs can evict cached leases for that session. */
typedef void (*NveCameraWinSessionClosedFn)(
    void* ctx,
    uint32_t session_id);

/* Core lifecycle and Direct-FFI ops table getter (Windows targets only for live MF runtime). */
NveCameraWinCore* nve_camera_win_core_create(void);
void nve_camera_win_core_destroy(NveCameraWinCore* core);
const NveModCameraHostOps* nve_camera_win_core_get_ops(const NveCameraWinCore* core);
void nve_camera_win_core_set_event_sink(NveCameraWinCore* core, NveDirectEventSink sink);
void nve_camera_win_core_set_frame_callback(
    NveCameraWinCore* core,
    NveCameraWinFrameFn cb,
    void* ctx);
void nve_camera_win_core_set_session_closed_callback(
    NveCameraWinCore* core,
    NveCameraWinSessionClosedFn cb,
    void* ctx);

/* Native preview binding onto a Win32 `HWND`. `resize_mode`, `mirror_mode`, and
 * `orientation_lock` match `CameraResizeMode`, `CameraMirrorMode`, `CameraOrientationLock`. */
int32_t nve_camera_win_core_attach_preview(
    NveCameraWinCore* core,
    uint32_t session_id,
    void* hwnd,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock);
void nve_camera_win_core_detach_preview(
    NveCameraWinCore* core,
    void* hwnd);
void nve_camera_win_core_update_preview_layout(
    NveCameraWinCore* core,
    void* hwnd,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock);

/* Registers a lightweight headless session bound to `surface` without opening capture hardware. */
uint32_t nve_camera_win_core_insert_headless_session(
    NveCameraWinCore* core,
    NveSurfaceToken surface);

/* --- Portable Pure-C11 Logic API (compiled and tested on macOS, Linux, and Windows) --- */

/* Canonical FourCC tags for Media Foundation video subtypes (host-endian ASCII). */
#define NVE_WIN_CAM_FCC(a, b, c, d)                                       \
  ((uint32_t)(uint8_t)(a) | ((uint32_t)(uint8_t)(b) << 8u) |              \
   ((uint32_t)(uint8_t)(c) << 16u) | ((uint32_t)(uint8_t)(d) << 24u))

#define NVE_WIN_CAM_FCC_NV12 NVE_WIN_CAM_FCC('N', 'V', '1', '2')
#define NVE_WIN_CAM_FCC_P010 NVE_WIN_CAM_FCC('P', '0', '1', '0')
#define NVE_WIN_CAM_FCC_YUY2 NVE_WIN_CAM_FCC('Y', 'U', 'Y', '2')
#define NVE_WIN_CAM_FCC_MJPG NVE_WIN_CAM_FCC('M', 'J', 'P', 'G')
#define NVE_WIN_CAM_FCC_BGRA NVE_WIN_CAM_FCC('B', 'G', 'R', 'A')
#define NVE_WIN_CAM_FCC_RGBA NVE_WIN_CAM_FCC('R', 'G', 'B', 'A')

typedef struct NveCamWinFormatCandidate {
  uint32_t format_id;
  uint32_t width;
  uint32_t height;
  float min_fps;
  float max_fps;
  uint32_t fourcc;
  bool is_hdr;
} NveCamWinFormatCandidate;

typedef struct NveCamWinFormatRequest {
  bool has_format_id;
  uint32_t format_id;
  uint32_t target_width;
  uint32_t target_height;
  float target_fps;
  bool want_hdr;
  bool has_max_photo_dims;
  uint32_t max_photo_width;
  uint32_t max_photo_height;
} NveCamWinFormatRequest;

typedef struct NveCamWinPtsState {
  bool started;
  bool paused;
  bool needs_resume_offset;
  bool has_audio_pts;
  int64_t start_adj_100ns;
  int64_t last_raw_100ns;
  int64_t last_adj_100ns;
  int64_t last_delta_100ns;
  int64_t last_audio_adj_100ns;
  int64_t pause_offset_100ns;
  uint64_t video_frames;
} NveCamWinPtsState;

typedef enum NveCamWinRecordBudgetAction {
  NVE_CAM_WIN_BUDGET_OK = 0,
  NVE_CAM_WIN_BUDGET_LOW_SPACE = 1,
  NVE_CAM_WIN_BUDGET_MAX_FILE_SIZE = 2,
} NveCamWinRecordBudgetAction;

/* Maps a Windows MF FourCC subtype to `NveHybridCameraPixelFormatKind`. Returns `false` if unknown. */
bool nve_camera_win_fourcc_to_pixel_format(
    uint32_t fourcc,
    NveHybridCameraPixelFormatKind* out_kind);

/* Returns preference score (higher = preferred: NV12 > P010 > BGRA > YUY2 > MJPG, 0 = unsupported). */
uint32_t nve_camera_win_fourcc_native_rank(uint32_t fourcc, bool want_hdr);

/* Computes a stable non-zero format ID shared identically between `list_formats` and session
 * media-type negotiation regardless of MF stream index ordering. */
uint32_t nve_camera_win_make_format_id(
    uint32_t width,
    uint32_t height,
    uint32_t fourcc,
    float fps);

/* Selects the best format index in `candidates[0..count)`. Returns `SIZE_MAX` when `count == 0`
 * or when `req->has_format_id` does not match any candidate. */
size_t nve_camera_win_select_best_format(
    const NveCamWinFormatCandidate* candidates,
    size_t count,
    const NveCamWinFormatRequest* req);

/* Advances an exponential smooth zoom ramp: `cur * pow(2.0, sign * clamped_rate * dt_sec)`
 * bounded by `NVE_CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS`..`NVE_CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS`
 * and hardware `[min_zoom, max_zoom]`. Sets `*out_done = true` when target is reached. */
float nve_camera_win_zoom_ramp_step(
    float current_zoom,
    float target_zoom,
    float rate_pow2_per_sec,
    double dt_sec,
    float min_zoom,
    float max_zoom,
    bool* out_done);

/* Validates and clamps manual exposure ISO and shutter duration (ns) against device limits. */
int32_t nve_camera_win_clamp_manual_exposure(
    float iso,
    uint64_t duration_ns,
    float min_iso,
    float max_iso,
    uint64_t min_duration_ns,
    uint64_t max_duration_ns,
    float* out_iso,
    uint64_t* out_duration_ns);

/* Validates and clamps white-balance Kelvin temperature and green/magenta tint using shared
 * `NVE_CAMERA_MIN_WB_TEMPERATURE_K`, `NVE_CAMERA_MAX_WB_TEMPERATURE_K`, `NVE_CAMERA_MAX_WB_TINT_ABS`. */
int32_t nve_camera_win_clamp_white_balance(
    NveHybridCameraWhiteBalanceMode mode,
    float temperature_k,
    float tint,
    float* out_temperature_k,
    float* out_tint);

/* Maps a normalized `[0.0, 1.0]` parameter onto an integer DirectShow/KS stepped range. */
int32_t nve_camera_win_map_unit_to_range(
    double unit_val,
    int32_t range_min,
    int32_t range_max,
    int32_t step);

/* Pause/resume monotonic 100ns-tick PTS state machine for `IMFSinkWriter` recording. */
void nve_camera_win_pts_init(NveCamWinPtsState* state);
void nve_camera_win_pts_pause(NveCamWinPtsState* state);
void nve_camera_win_pts_resume(NveCamWinPtsState* state);
bool nve_camera_win_pts_adjust_video(
    NveCamWinPtsState* state,
    int64_t raw_pts_100ns,
    int64_t* out_adj_100ns);
bool nve_camera_win_pts_adjust_audio(
    NveCamWinPtsState* state,
    int64_t raw_pts_100ns,
    int64_t* out_adj_100ns);
uint64_t nve_camera_win_pts_duration_ms(const NveCamWinPtsState* state);

/* Checked disk-space preflight & runtime stop policy (`query_ok` distinguishes 0 free bytes from
 * a failed OS query — NEVER treats 0 bytes as a failure sentinel!). Pass `0` for `min_start_bytes`
 * or `min_stop_bytes` to use `NVE_CAMERA_MIN_START_DISK_BYTES` / `NVE_CAMERA_MIN_STOP_DISK_BYTES`. */
int32_t nve_camera_win_disk_can_start(
    bool query_ok,
    uint64_t avail_bytes,
    uint64_t min_start_bytes,
    bool* out_disk_full);
NveCamWinRecordBudgetAction nve_camera_win_disk_should_stop(
    bool query_ok,
    uint64_t avail_bytes,
    uint64_t min_stop_bytes,
    uint64_t bytes_written,
    uint64_t max_file_size_bytes);

/* Resolves output photo path(s) for JPEG / HEIF / RAW / RAW+JPEG into caller buffers. */
void nve_camera_win_resolve_photo_paths(
    const char* requested_path_utf8,
    const char* temp_dir_utf8,
    const char* unique_stem_utf8,
    NveHybridPhotoCaptureFormat format,
    char* out_main_buf,
    size_t out_main_cap,
    char* out_raw_buf,
    size_t out_raw_cap);

/* Normalizes `SnapshotOptions.quality`: 0 -> `NVE_CAMERA_DEFAULT_SNAPSHOT_QUALITY`, >100 -> 100. */
uint8_t nve_camera_win_normalize_snapshot_quality(uint8_t quality);

/* Converts TIFF/EXIF orientation tag (`1..=8`) to clockwise rotation degrees (`0/90/180/270`). */
uint16_t nve_camera_win_exif_orientation_deg(uint16_t exif_tag);

/* Packs 32-bpp BGRA pixels into tightly-packed 24-bpp BGR rows (`dst_stride == w * 3`) for WIC
 * JPEG encoders that negotiate `GUID_WICPixelFormat24bppBGR`. Returns `false` on invalid args. */
bool nve_camera_win_bgra_to_bgr24(
    const uint8_t* src_bgra,
    uint32_t width,
    uint32_t height,
    uint32_t src_stride_bytes,
    uint8_t* dst_bgr24,
    size_t dst_cap_bytes);

/* Surface-scoped token helpers matching Direct-FFI ownership semantics. */
NveSurfaceToken nve_camera_win_surface_canonical(NveSurfaceToken surface);
bool nve_camera_win_surface_allows(NveSurfaceToken caller, NveSurfaceToken owner);

/* Initializes a portable `NveModCameraHostOps` header/vtable for cross-platform ABI layout tests. */
void nve_camera_win_init_test_ops(NveModCameraHostOps* out_ops, void* host_ctx);

#ifdef __cplusplus
}
#endif

#endif /* NVE_CAMERA_WIN_CORE_H */
