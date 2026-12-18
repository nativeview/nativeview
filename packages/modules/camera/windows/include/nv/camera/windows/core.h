/* Canonical Windows (Media Foundation / IMFCaptureEngine / D3D11) pure-C11 camera core
 * directly implementing codegen'd `NvModCameraHostOps`.
 * Compiled identically by Cargo (`build.rs` with `-DNV_CAMERA_WIN_RUST_BUILD=1`) and CMake
 * (`packages/modules/camera/CMakeLists.txt`). Zero `<windows.h>` dependency in this header. */
#ifndef NV_CAMERA_WIN_CORE_H
#define NV_CAMERA_WIN_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include <nv/camera/CameraHybridAbi.generated.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Cargo builds rename exported symbols so static Rust + C++ host linkage never collides. */
#ifdef NV_CAMERA_WIN_RUST_BUILD
#define nv_camera_win_core_create nv_camera_win_rs_core_create
#define nv_camera_win_core_destroy nv_camera_win_rs_core_destroy
#define nv_camera_win_core_get_ops nv_camera_win_rs_core_get_ops
#define nv_camera_win_core_set_event_sink nv_camera_win_rs_core_set_event_sink
#define nv_camera_win_core_set_frame_callback nv_camera_win_rs_core_set_frame_callback
#define nv_camera_win_core_set_session_closed_callback nv_camera_win_rs_core_set_session_closed_callback
#define nv_camera_win_core_set_barcode_config_callback nv_camera_win_rs_core_set_barcode_config_callback
#define nv_camera_win_core_attach_preview nv_camera_win_rs_core_attach_preview
#define nv_camera_win_core_detach_preview nv_camera_win_rs_core_detach_preview
#define nv_camera_win_core_update_preview_layout nv_camera_win_rs_core_update_preview_layout
#define nv_camera_win_core_insert_headless_session nv_camera_win_rs_core_insert_headless_session
#define nv_camera_win_fourcc_to_pixel_format nv_camera_win_rs_fourcc_to_pixel_format
#define nv_camera_win_fourcc_native_rank nv_camera_win_rs_fourcc_native_rank
#define nv_camera_win_make_format_id nv_camera_win_rs_make_format_id
#define nv_camera_win_select_best_format nv_camera_win_rs_select_best_format
#define nv_camera_win_zoom_ramp_step nv_camera_win_rs_zoom_ramp_step
#define nv_camera_win_clamp_manual_exposure nv_camera_win_rs_clamp_manual_exposure
#define nv_camera_win_clamp_white_balance nv_camera_win_rs_clamp_white_balance
#define nv_camera_win_map_unit_to_range nv_camera_win_rs_map_unit_to_range
#define nv_camera_win_pts_init nv_camera_win_rs_pts_init
#define nv_camera_win_pts_pause nv_camera_win_rs_pts_pause
#define nv_camera_win_pts_resume nv_camera_win_rs_pts_resume
#define nv_camera_win_pts_adjust_video nv_camera_win_rs_pts_adjust_video
#define nv_camera_win_pts_adjust_audio nv_camera_win_rs_pts_adjust_audio
#define nv_camera_win_pts_duration_ms nv_camera_win_rs_pts_duration_ms
#define nv_camera_win_disk_can_start nv_camera_win_rs_disk_can_start
#define nv_camera_win_disk_should_stop nv_camera_win_rs_disk_should_stop
#define nv_camera_win_resolve_photo_paths nv_camera_win_rs_resolve_photo_paths
#define nv_camera_win_normalize_snapshot_quality nv_camera_win_rs_normalize_snapshot_quality
#define nv_camera_win_exif_orientation_deg nv_camera_win_rs_exif_orientation_deg
#define nv_camera_win_bgra_to_bgr24 nv_camera_win_rs_bgra_to_bgr24
#define nv_camera_win_flip_rows_into nv_camera_win_rs_flip_rows_into
#define nv_camera_win_ensure_scratch_buf nv_camera_win_rs_ensure_scratch_buf
#define nv_camera_win_surface_canonical nv_camera_win_rs_surface_canonical
#define nv_camera_win_surface_allows nv_camera_win_rs_surface_allows
#define nv_camera_win_init_test_ops nv_camera_win_rs_init_test_ops
#endif

typedef struct NvCameraWinCore NvCameraWinCore;

/* Zero-copy frame callback receiving ownership of one retained `NvVideoFrame`
 * (`NV_FRAME_BACKING_D3D11_SHARED_HANDLE` BGRA8 + optional shared fence `aux_handle` and
 * `frame_seq >= 1`, or CPU-mapped fallback). Callee MUST adopt it into
 * `ExternalFrameLease::from_raw_owned` or invoke `frame->release_fn(frame->lease_ctx)`. */
typedef void (*NvCameraWinFrameFn)(
    void* ctx,
    uint32_t session_id,
    const NvVideoFrame* frame);

/* Lifecycle callback invoked whenever a camera session closes (`close_session` or
 * `on_surface_teardown`) so frame hubs can evict cached leases for that session. */
typedef void (*NvCameraWinSessionClosedFn)(
    void* ctx,
    uint32_t session_id);

/* Callback invoked on `open_session` / `configure_session` with decoded `barcode_scan` settings. */
typedef void (*NvCameraWinBarcodeConfigFn)(
    void* ctx,
    uint32_t session_id,
    NvSurfaceToken surface,
    bool enabled,
    uint32_t formats_mask,
    uint32_t throttle_ms);

/* Core lifecycle and Direct-FFI ops table getter (Windows targets only for live MF runtime). */
NvCameraWinCore* nv_camera_win_core_create(void);
void nv_camera_win_core_destroy(NvCameraWinCore* core);
const NvModCameraHostOps* nv_camera_win_core_get_ops(const NvCameraWinCore* core);
void nv_camera_win_core_set_event_sink(NvCameraWinCore* core, NvDirectEventSink sink);
void nv_camera_win_core_set_frame_callback(
    NvCameraWinCore* core,
    NvCameraWinFrameFn cb,
    void* ctx);
void nv_camera_win_core_set_session_closed_callback(
    NvCameraWinCore* core,
    NvCameraWinSessionClosedFn cb,
    void* ctx);
void nv_camera_win_core_set_barcode_config_callback(
    NvCameraWinCore* core,
    NvCameraWinBarcodeConfigFn cb,
    void* ctx);

/* Native preview binding onto a Win32 `HWND`. `resize_mode`, `mirror_mode`, and
 * `orientation_lock` match `CameraResizeMode`, `CameraMirrorMode`, `CameraOrientationLock`. */
int32_t nv_camera_win_core_attach_preview(
    NvCameraWinCore* core,
    uint32_t session_id,
    void* hwnd,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock);
void nv_camera_win_core_detach_preview(
    NvCameraWinCore* core,
    void* hwnd);
void nv_camera_win_core_update_preview_layout(
    NvCameraWinCore* core,
    void* hwnd,
    uint8_t resize_mode,
    uint8_t mirror_mode,
    uint8_t orientation_lock);

/* Registers a lightweight headless session bound to `surface` without opening capture hardware. */
uint32_t nv_camera_win_core_insert_headless_session(
    NvCameraWinCore* core,
    NvSurfaceToken surface);

/* --- Portable Pure-C11 Logic API (compiled and tested on macOS, Linux, and Windows) --- */

/* Canonical FourCC tags for Media Foundation video subtypes (host-endian ASCII). */
#define NV_WIN_CAM_FCC(a, b, c, d)                                       \
  ((uint32_t)(uint8_t)(a) | ((uint32_t)(uint8_t)(b) << 8u) |              \
   ((uint32_t)(uint8_t)(c) << 16u) | ((uint32_t)(uint8_t)(d) << 24u))

#define NV_WIN_CAM_FCC_NV12 NV_WIN_CAM_FCC('N', 'V', '1', '2')
#define NV_WIN_CAM_FCC_P010 NV_WIN_CAM_FCC('P', '0', '1', '0')
#define NV_WIN_CAM_FCC_YUY2 NV_WIN_CAM_FCC('Y', 'U', 'Y', '2')
#define NV_WIN_CAM_FCC_MJPG NV_WIN_CAM_FCC('M', 'J', 'P', 'G')
#define NV_WIN_CAM_FCC_BGRA NV_WIN_CAM_FCC('B', 'G', 'R', 'A')
#define NV_WIN_CAM_FCC_RGBA NV_WIN_CAM_FCC('R', 'G', 'B', 'A')

typedef struct NvCamWinFormatCandidate {
  uint32_t format_id;
  uint32_t width;
  uint32_t height;
  float min_fps;
  float max_fps;
  uint32_t fourcc;
  bool is_hdr;
} NvCamWinFormatCandidate;

typedef struct NvCamWinFormatRequest {
  bool has_format_id;
  uint32_t format_id;
  uint32_t target_width;
  uint32_t target_height;
  float target_fps;
  bool want_hdr;
  bool has_max_photo_dims;
  uint32_t max_photo_width;
  uint32_t max_photo_height;
} NvCamWinFormatRequest;

typedef struct NvCamWinPtsState {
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
} NvCamWinPtsState;

typedef enum NvCamWinRecordBudgetAction {
  NV_CAM_WIN_BUDGET_OK = 0,
  NV_CAM_WIN_BUDGET_LOW_SPACE = 1,
  NV_CAM_WIN_BUDGET_MAX_FILE_SIZE = 2,
} NvCamWinRecordBudgetAction;

/* Maps a Windows MF FourCC subtype to `NvHybridCameraPixelFormatKind`. Returns `false` if unknown. */
bool nv_camera_win_fourcc_to_pixel_format(
    uint32_t fourcc,
    NvHybridCameraPixelFormatKind* out_kind);

/* Returns preference score (higher = preferred: NV12 > P010 > BGRA > YUY2 > MJPG, 0 = unsupported). */
uint32_t nv_camera_win_fourcc_native_rank(uint32_t fourcc, bool want_hdr);

/* Computes a stable non-zero format ID shared identically between `list_formats` and session
 * media-type negotiation regardless of MF stream index ordering. */
uint32_t nv_camera_win_make_format_id(
    uint32_t width,
    uint32_t height,
    uint32_t fourcc,
    float fps);

/* Selects the best format index in `candidates[0..count)`. Returns `SIZE_MAX` when `count == 0`
 * or when `req->has_format_id` does not match any candidate. */
size_t nv_camera_win_select_best_format(
    const NvCamWinFormatCandidate* candidates,
    size_t count,
    const NvCamWinFormatRequest* req);

/* Advances an exponential smooth zoom ramp: `cur * pow(2.0, sign * clamped_rate * dt_sec)`
 * bounded by `NV_CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS`..`NV_CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS`
 * and hardware `[min_zoom, max_zoom]`. Sets `*out_done = true` when target is reached. */
float nv_camera_win_zoom_ramp_step(
    float current_zoom,
    float target_zoom,
    float rate_pow2_per_sec,
    double dt_sec,
    float min_zoom,
    float max_zoom,
    bool* out_done);

/* Validates and clamps manual exposure ISO and shutter duration (ns) against device limits. */
int32_t nv_camera_win_clamp_manual_exposure(
    float iso,
    uint64_t duration_ns,
    float min_iso,
    float max_iso,
    uint64_t min_duration_ns,
    uint64_t max_duration_ns,
    float* out_iso,
    uint64_t* out_duration_ns);

/* Validates and clamps white-balance Kelvin temperature and green/magenta tint using shared
 * `NV_CAMERA_MIN_WB_TEMPERATURE_K`, `NV_CAMERA_MAX_WB_TEMPERATURE_K`, `NV_CAMERA_MAX_WB_TINT_ABS`. */
int32_t nv_camera_win_clamp_white_balance(
    NvHybridCameraWhiteBalanceMode mode,
    float temperature_k,
    float tint,
    float* out_temperature_k,
    float* out_tint);

/* Maps a normalized `[0.0, 1.0]` parameter onto an integer DirectShow/KS stepped range. */
int32_t nv_camera_win_map_unit_to_range(
    double unit_val,
    int32_t range_min,
    int32_t range_max,
    int32_t step);

/* Pause/resume monotonic 100ns-tick PTS state machine for `IMFSinkWriter` recording. */
void nv_camera_win_pts_init(NvCamWinPtsState* state);
void nv_camera_win_pts_pause(NvCamWinPtsState* state);
void nv_camera_win_pts_resume(NvCamWinPtsState* state);
bool nv_camera_win_pts_adjust_video(
    NvCamWinPtsState* state,
    int64_t raw_pts_100ns,
    int64_t* out_adj_100ns);
bool nv_camera_win_pts_adjust_audio(
    NvCamWinPtsState* state,
    int64_t raw_pts_100ns,
    int64_t* out_adj_100ns);
uint64_t nv_camera_win_pts_duration_ms(const NvCamWinPtsState* state);

/* Checked disk-space preflight & runtime stop policy (`query_ok` distinguishes 0 free bytes from
 * a failed OS query — NEVER treats 0 bytes as a failure sentinel!). Pass `0` for `min_start_bytes`
 * or `min_stop_bytes` to use `NV_CAMERA_MIN_START_DISK_BYTES` / `NV_CAMERA_MIN_STOP_DISK_BYTES`. */
int32_t nv_camera_win_disk_can_start(
    bool query_ok,
    uint64_t avail_bytes,
    uint64_t min_start_bytes,
    bool* out_disk_full);
NvCamWinRecordBudgetAction nv_camera_win_disk_should_stop(
    bool query_ok,
    uint64_t avail_bytes,
    uint64_t min_stop_bytes,
    uint64_t bytes_written,
    uint64_t max_file_size_bytes);

/* Resolves output photo path(s) for JPEG / HEIF / RAW / RAW+JPEG into caller buffers. */
void nv_camera_win_resolve_photo_paths(
    const char* requested_path_utf8,
    const char* temp_dir_utf8,
    const char* unique_stem_utf8,
    NvHybridPhotoCaptureFormat format,
    char* out_main_buf,
    size_t out_main_cap,
    char* out_raw_buf,
    size_t out_raw_cap);

/* Normalizes `SnapshotOptions.quality`: 0 -> `NV_CAMERA_DEFAULT_SNAPSHOT_QUALITY`, >100 -> 100. */
uint8_t nv_camera_win_normalize_snapshot_quality(uint8_t quality);

/* Converts TIFF/EXIF orientation tag (`1..=8`) to clockwise rotation degrees (`0/90/180/270`). */
uint16_t nv_camera_win_exif_orientation_deg(uint16_t exif_tag);

/* Packs 32-bpp BGRA pixels into tightly-packed 24-bpp BGR rows (`dst_stride == w * 3`) for WIC
 * JPEG encoders that negotiate `GUID_WICPixelFormat24bppBGR`. Returns `false` on invalid args. */
bool nv_camera_win_bgra_to_bgr24(
    const uint8_t* src_bgra,
    uint32_t width,
    uint32_t height,
    uint32_t src_stride_bytes,
    uint8_t* dst_bgr24,
    size_t dst_cap_bytes);

/* Copies `height` rows of `row_bytes` from `scan0` with signed row pitch (`src_pitch_bytes < 0`
 * walks bottom-up from the bottom scanline) into caller-reused `dst` with 0 allocations. */
bool nv_camera_win_flip_rows_into(
    const uint8_t* scan0,
    ptrdiff_t src_pitch_bytes,
    uint32_t row_bytes,
    uint32_t height,
    uint8_t* dst,
    size_t dst_cap);

/* Grows `*buf_ptr` only when `*cap_ptr < needed_bytes`; steady-state calls allocate 0 bytes. */
uint8_t* nv_camera_win_ensure_scratch_buf(
    uint8_t** buf_ptr,
    size_t* cap_ptr,
    size_t needed_bytes);

/* Surface-scoped token helpers matching Direct-FFI ownership semantics. */
NvSurfaceToken nv_camera_win_surface_canonical(NvSurfaceToken surface);
bool nv_camera_win_surface_allows(NvSurfaceToken caller, NvSurfaceToken owner);

/* Initializes a portable `NvModCameraHostOps` header/vtable for cross-platform ABI layout tests. */
void nv_camera_win_init_test_ops(NvModCameraHostOps* out_ops, void* host_ctx);

#ifdef __cplusplus
}
#endif

#endif /* NV_CAMERA_WIN_CORE_H */
