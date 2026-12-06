/* 100% portable C11 logic declarations for the Linux camera core (Zero Linux-only headers).
 * Compiles cleanly on both Linux and macOS for strict `-std=c11 -Wall -Wextra -Werror` ASan/UBSan
 * unit tests. */
#ifndef NV_CAMERA_LINUX_LOGIC_H
#define NV_CAMERA_LINUX_LOGIC_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include <nv/camera/CameraHybridAbi.generated.h>
#include <nv/camera/CameraHybridWire.generated.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifdef NV_CAMERA_LINUX_RUST_BUILD
#define nv_cam_linux_v4l2_fourcc_info nv_cam_linux_rs_v4l2_fourcc_info
#define nv_cam_linux_spa_format_info nv_cam_linux_rs_spa_format_info
#define nv_cam_linux_select_best_format nv_cam_linux_rs_select_best_format
#define nv_cam_linux_select_best_format_ex nv_cam_linux_rs_select_best_format_ex
#define nv_cam_linux_convert_yuyv_to_rgba nv_cam_linux_rs_convert_yuyv_to_rgba
#define nv_cam_linux_min_plane_stride nv_cam_linux_rs_min_plane_stride
#define nv_cam_linux_validate_dmabuf nv_cam_linux_rs_validate_dmabuf
#define nv_cam_linux_populate_dmabuf_frame nv_cam_linux_rs_populate_dmabuf_frame
#define nv_cam_linux_clamp_zoom_ramp_params nv_cam_linux_rs_clamp_zoom_ramp_params
#define nv_cam_linux_zoom_ramp_step nv_cam_linux_rs_zoom_ramp_step
#define nv_cam_linux_validate_manual_exposure nv_cam_linux_rs_validate_manual_exposure
#define nv_cam_linux_validate_white_balance nv_cam_linux_rs_validate_white_balance
#define nv_cam_linux_pts_init nv_cam_linux_rs_pts_init
#define nv_cam_linux_pts_pause nv_cam_linux_rs_pts_pause
#define nv_cam_linux_pts_resume nv_cam_linux_rs_pts_resume
#define nv_cam_linux_pts_ingest nv_cam_linux_rs_pts_ingest
#define nv_cam_linux_pts_duration_ms nv_cam_linux_rs_pts_duration_ms
#define nv_cam_linux_volume_available_bytes_checked nv_cam_linux_rs_volume_available_bytes_checked
#define nv_cam_linux_can_start_recording nv_cam_linux_rs_can_start_recording
#define nv_cam_linux_check_runtime_stop nv_cam_linux_rs_check_runtime_stop
#endif

/* Portable V4L2 FourCC macro matching `<linux/videodev2.h>` `v4l2_fourcc`. */
#define NV_CAM_FOURCC(a, b, c, d) \
  ((uint32_t)(uint8_t)(a) | ((uint32_t)(uint8_t)(b) << 8u) | \
   ((uint32_t)(uint8_t)(c) << 16u) | ((uint32_t)(uint8_t)(d) << 24u))

#define NV_CAM_FOURCC_NV12 NV_CAM_FOURCC('N', 'V', '1', '2')
#define NV_CAM_FOURCC_P010 NV_CAM_FOURCC('P', '0', '1', '0')
#define NV_CAM_FOURCC_YUYV NV_CAM_FOURCC('Y', 'U', 'Y', 'V')
#define NV_CAM_FOURCC_MJPG NV_CAM_FOURCC('M', 'J', 'P', 'G')
#define NV_CAM_FOURCC_AB24 NV_CAM_FOURCC('A', 'B', '2', '4')
#define NV_CAM_FOURCC_XR24 NV_CAM_FOURCC('X', 'R', '2', '4')
#define NV_CAM_FOURCC_XB24 NV_CAM_FOURCC('X', 'B', '2', '4')
#define NV_CAM_FOURCC_BA24 NV_CAM_FOURCC('B', 'A', '2', '4')
#define NV_CAM_FOURCC_YU12 NV_CAM_FOURCC('Y', 'U', '1', '2')

/* Standard PipeWire SPA `enum spa_video_format` constants (portable numeric IDs from SPA). */
#define NV_CAM_SPA_VIDEO_FORMAT_I420 2u
#define NV_CAM_SPA_VIDEO_FORMAT_YUY2 4u
#define NV_CAM_SPA_VIDEO_FORMAT_RGBx 7u
#define NV_CAM_SPA_VIDEO_FORMAT_BGRx 8u
#define NV_CAM_SPA_VIDEO_FORMAT_RGBA 11u
#define NV_CAM_SPA_VIDEO_FORMAT_BGRA 12u
#define NV_CAM_SPA_VIDEO_FORMAT_NV12 23u
#define NV_CAM_SPA_VIDEO_FORMAT_P010_10LE 62u

/* Matches `DRM_FORMAT_MOD_INVALID` in `external_texture_vulkan/dmabuf.rs`. */
#define NV_CAM_LINUX_DRM_MOD_INVALID UINT64_C(0x00ffffffffffffff)
#define NV_CAM_LINUX_DRM_MOD_LINEAR UINT64_C(0)

typedef struct NvCamLinuxFourccInfo {
  uint32_t native_code;
  NvHybridCameraPixelFormatKind hybrid_format;
  uint8_t frame_pixel_format;
  uint8_t plane_count;
  uint8_t zero_copy_tier; /* Higher = better zero-copy Vulkan DMA-BUF match. */
  bool is_mjpeg;
  bool is_yuyv;
  bool is_hdr;
  bool supports_dmabuf;
} NvCamLinuxFourccInfo;

typedef struct NvCamLinuxFormatCandidate {
  uint32_t format_id;
  uint32_t native_code;
  uint32_t width;
  uint32_t height;
  float min_fps;
  float max_fps;
  NvHybridCameraPixelFormatKind pixel_format;
  uint8_t zero_copy_tier;
  bool supports_hdr;
} NvCamLinuxFormatCandidate;

typedef struct NvCamLinuxDmabufDesc {
  int32_t fd;
  uint32_t width;
  uint32_t height;
  uint8_t pixel_format; /* `NvFramePixelFormat` */
  uint8_t color_space;  /* `NvFrameColorSpace` */
  uint8_t transfer;     /* `NvFrameTransfer` */
  uint8_t color_range;  /* `NvFrameColorRange` */
  uint16_t rotation_deg;
  bool mirrored;
  bool cpu_mappable;
  uint64_t drm_modifier;
  uint8_t plane_count;
  uint32_t offsets[2];
  uint32_t strides[2];
} NvCamLinuxDmabufDesc;

typedef struct NvCamLinuxPtsTracker {
  bool started;
  bool paused;
  bool needs_resume_offset;
  int64_t start_adj_ns;
  int64_t last_raw_ns;
  int64_t last_adj_ns;
  int64_t last_delta_ns;
  int64_t pause_offset_ns;
  uint64_t frame_count;
} NvCamLinuxPtsTracker;

typedef enum NvCamLinuxRecordLimitDecision {
  NV_CAM_LINUX_RECORD_CONTINUE = 0,
  NV_CAM_LINUX_RECORD_LIMIT_LOW_SPACE = 1,
  NV_CAM_LINUX_RECORD_LIMIT_MAX_SIZE = 2,
  NV_CAM_LINUX_RECORD_LIMIT_MAX_DURATION = 3,
} NvCamLinuxRecordLimitDecision;

bool nv_cam_linux_v4l2_fourcc_info(uint32_t fourcc, NvCamLinuxFourccInfo* out_info);
bool nv_cam_linux_spa_format_info(uint32_t spa_video_format, NvCamLinuxFourccInfo* out_info);

/* Bounds-checked YUYV/YUY2 (4:2:2 packed) -> RGBA8 conversion, including odd widths. */
bool nv_cam_linux_convert_yuyv_to_rgba(
    const uint8_t* src,
    size_t src_len,
    uint32_t width,
    uint32_t height,
    uint32_t src_stride,
    uint8_t* dst,
    size_t dst_len);

/* Selects the best format index (`SIZE_MAX` if `count == 0`) respecting priority-ordered soft
 * constraints, optional `max_photo_width`/`max_photo_height` cap, target FPS, HDR preference,
 * resolution area, and zero-copy Vulkan format tier. */
size_t nv_cam_linux_select_best_format_ex(
    const NvCamLinuxFormatCandidate* candidates,
    size_t count,
    const NvHybridCameraConstraintView* constraints,
    size_t constraint_count,
    float target_fps,
    bool want_hdr,
    uint32_t max_photo_width,
    uint32_t max_photo_height);

size_t nv_cam_linux_select_best_format(
    const NvCamLinuxFormatCandidate* candidates,
    size_t count,
    const NvHybridCameraConstraintView* constraints,
    size_t constraint_count,
    float target_fps,
    bool want_hdr);

/* Computes minimum valid row stride for `(pixel_format, plane_idx, width)`, or `0` if invalid. */
uint32_t nv_cam_linux_min_plane_stride(uint8_t pixel_format, uint8_t plane_idx, uint32_t width);

/* Validates DMA-BUF descriptors identically to Wave 1B `external_texture_vulkan/dmabuf.rs`. */
bool nv_cam_linux_validate_dmabuf(const NvCamLinuxDmabufDesc* desc);

/* Populates a validated zero-copy `NvVideoFrame` (`NV_FRAME_BACKING_DMA_BUF`). */
bool nv_cam_linux_populate_dmabuf_frame(
    const NvCamLinuxDmabufDesc* desc,
    uint32_t source_id,
    uint64_t timestamp_ns,
    uint64_t frame_seq,
    void* lease_ctx,
    NvFrameRetainFn retain_fn,
    NvFrameReleaseFn release_fn,
    NvFrameMapCpuFn map_cpu_fn,
    NvFrameUnmapCpuFn unmap_cpu_fn,
    NvVideoFrame* out_frame);

/* Zoom ramp parameter clamping & exponential step math (`cur * pow(2.0, sign * rate * dt)`). */
int32_t nv_cam_linux_clamp_zoom_ramp_params(
    float target_zoom,
    float rate,
    float min_zoom,
    float max_zoom,
    float* out_zoom,
    float* out_rate);

bool nv_cam_linux_zoom_ramp_step(
    double cur_zoom,
    double target_zoom,
    double rate,
    double dt_sec,
    double min_zoom,
    double max_zoom,
    double* out_next_zoom,
    bool* out_done);

/* Manual 3A & white-balance validation/clamping against single-source `nv_camera_policy`. */
int32_t nv_cam_linux_validate_manual_exposure(
    float iso,
    uint64_t duration_ns,
    bool supports_manual_3a,
    float min_iso,
    float max_iso,
    uint64_t min_dur_ns,
    uint64_t max_dur_ns,
    float* out_iso,
    uint64_t* out_dur_ns);

int32_t nv_cam_linux_validate_white_balance(
    NvHybridCameraWhiteBalanceMode mode,
    float temperature_k,
    float tint,
    bool supports_wb_gains,
    float* out_temperature_k,
    float* out_tint);

/* Monotonic pause/resume PTS offset adjustment and duration accounting. */
void nv_cam_linux_pts_init(NvCamLinuxPtsTracker* t);
bool nv_cam_linux_pts_pause(NvCamLinuxPtsTracker* t);
bool nv_cam_linux_pts_resume(NvCamLinuxPtsTracker* t);
bool nv_cam_linux_pts_ingest(
    NvCamLinuxPtsTracker* t,
    int64_t raw_pts_ns,
    int64_t* out_adj_pts_ns);
uint64_t nv_cam_linux_pts_duration_ms(const NvCamLinuxPtsTracker* t);

/* Checked `statvfs` volume space query (returns `false` on query failure, never a `0` sentinel). */
bool nv_cam_linux_volume_available_bytes_checked(const char* path_utf8, uint64_t* out_bytes);
bool nv_cam_linux_can_start_recording(
    bool query_ok,
    uint64_t avail_bytes,
    uint64_t min_start_bytes);
NvCamLinuxRecordLimitDecision nv_cam_linux_check_runtime_stop(
    bool query_ok,
    uint64_t avail_bytes,
    uint64_t min_stop_bytes,
    uint64_t bytes_written,
    uint64_t max_file_size_bytes,
    uint64_t duration_ms,
    uint64_t max_duration_ms);

/* Surface token canonicalization & ownership checks. */
static inline NvSurfaceToken nv_cam_linux_canonicalize_surface(NvSurfaceToken surface) {
  if (surface.surface_id == 0u) {
    surface.reload_gen = 0u;
  }
  return surface;
}

static inline bool nv_cam_linux_surface_is_null(NvSurfaceToken surface) {
  return surface.surface_id == 0u;
}

static inline bool nv_cam_linux_surface_eq(NvSurfaceToken a, NvSurfaceToken b) {
  a = nv_cam_linux_canonicalize_surface(a);
  b = nv_cam_linux_canonicalize_surface(b);
  return a.surface_id == b.surface_id && a.reload_gen == b.reload_gen;
}

static inline bool nv_cam_linux_surface_allows_session(
    NvSurfaceToken caller, NvSurfaceToken owner) {
  caller = nv_cam_linux_canonicalize_surface(caller);
  owner = nv_cam_linux_canonicalize_surface(owner);
  if (caller.surface_id == 0u || owner.surface_id == 0u) {
    return true;
  }
  return caller.surface_id == owner.surface_id && caller.reload_gen == owner.reload_gen;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_CAMERA_LINUX_LOGIC_H */
