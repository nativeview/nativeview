/* Portable C11 unit & end-to-end ops test suite for the Linux camera core (`nve_camera_linux_*`).
 * Compiles and executes on both macOS and Linux under strict `-std=c11 -Wall -Wextra -Werror`
 * with AddressSanitizer + UndefinedBehaviorSanitizer. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_core.h"
#include "nve_camera_linux_internal.h"
#include "nve_camera_linux_logic.h"

#include <nve/camera/CameraHybridWire.generated.h>
#include <nve/camera/nve_camera_policy.generated.h>

#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define CHECK(expr)                                                               \
  do {                                                                            \
    if (!(expr)) {                                                                \
      fprintf(stderr, "CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, #expr);  \
      abort();                                                                    \
    }                                                                             \
  } while (0)

typedef struct TestEventLog {
  uint32_t session_closed_cb_count;
  uint32_t last_closed_sid;
  uint32_t frame_cb_count;
  uint32_t state_events;
  uint32_t last_state_sid;
  NveHybridCameraSessionState last_state;
  uint32_t error_events;
  uint32_t last_error_code;
  uint32_t progress_events;
} TestEventLog;

typedef struct AsyncCapture {
  uint32_t calls;
  uint64_t req_id;
  int32_t status;
  uint8_t* data;
  size_t len;
} AsyncCapture;

static void async_reset(AsyncCapture* c) {
  free(c->data);
  memset(c, 0, sizeof(*c));
}

static void on_async_done(
    void* ctx, uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) {
  AsyncCapture* c = (AsyncCapture*)ctx;
  c->calls += 1u;
  c->req_id = req_id;
  c->status = status;
  free(c->data);
  c->data = NULL;
  c->len = len;
  if (len > 0u && ptr != NULL) {
    c->data = (uint8_t*)malloc(len);
    CHECK(c->data != NULL);
    memcpy(c->data, ptr, len);
  }
}

static int32_t on_direct_event(
    void* ctx, NveSurfaceToken target, NveHostServiceId service_id, uint32_t event_id,
    uint32_t flags, const uint8_t* ptr, size_t len) {
  (void)target;
  (void)flags;
  CHECK(service_id == NVE_MOD_CAMERA_SERVICE_ID);
  TestEventLog* log = (TestEventLog*)ctx;
  if (event_id == NVE_MOD_CAMERA_EVENT_SESSION_STATE_CHANGED) {
    NveC11WireReader r;
    uint32_t sid = 0u;
    uint8_t st = 0u;
    CHECK(nve_c11_reader_init(&r, ptr, len));
    CHECK(nve_c11_reader_read_u32(&r, &sid) && nve_c11_reader_read_u8(&r, &st));
    log->state_events += 1u;
    log->last_state_sid = sid;
    log->last_state = st;
  } else if (event_id == NVE_MOD_CAMERA_EVENT_ERROR) {
    NveC11WireReader r;
    uint32_t sid = 0u, code = 0u;
    NveC11StrView msg;
    CHECK(nve_c11_reader_init(&r, ptr, len));
    CHECK(nve_c11_reader_read_u32(&r, &sid) && nve_c11_reader_read_u32(&r, &code) &&
          nve_c11_reader_read_str(&r, &msg));
    log->error_events += 1u;
    log->last_error_code = code;
  } else if (event_id == NVE_MOD_CAMERA_EVENT_RECORDING_PROGRESS) {
    log->progress_events += 1u;
  }
  return NVE_MOD_OK;
}

static void on_session_closed_cb(void* ctx, uint32_t sid) {
  TestEventLog* log = (TestEventLog*)ctx;
  log->session_closed_cb_count += 1u;
  log->last_closed_sid = sid;
}

static void on_frame_cb(void* ctx, uint32_t sid, const NveVideoFrame* frame) {
  (void)sid;
  TestEventLog* log = (TestEventLog*)ctx;
  log->frame_cb_count += 1u;
  CHECK(frame != NULL && frame->version == NVE_VIDEO_FRAME_VERSION);
  if (frame->release_fn != NULL) frame->release_fn(frame->lease_ctx);
}

static void test_fourcc_spa_and_format_scoring(void) {
  NveCamLinuxFourccInfo fi;
  CHECK(nve_cam_linux_v4l2_fourcc_info(NVE_CAM_FOURCC_NV12, &fi));
  CHECK(fi.hybrid_format == NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12 && fi.plane_count == 2u &&
        fi.supports_dmabuf && !fi.is_hdr);
  CHECK(nve_cam_linux_v4l2_fourcc_info(NVE_CAM_FOURCC_P010, &fi));
  CHECK(fi.hybrid_format == NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_P010 && fi.is_hdr &&
        fi.supports_dmabuf && fi.zero_copy_tier == 5u);
  CHECK(nve_cam_linux_v4l2_fourcc_info(NVE_CAM_FOURCC_YUYV, &fi) && fi.is_yuyv &&
        !fi.supports_dmabuf);
  CHECK(nve_cam_linux_v4l2_fourcc_info(NVE_CAM_FOURCC_MJPG, &fi) && fi.is_mjpeg &&
        !fi.supports_dmabuf && fi.zero_copy_tier == 0u);
  CHECK(nve_cam_linux_v4l2_fourcc_info(NVE_CAM_FOURCC_XR24, &fi) &&
        fi.hybrid_format == NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_BGRA8 && fi.supports_dmabuf);
  CHECK(nve_cam_linux_v4l2_fourcc_info(NVE_CAM_FOURCC_AB24, &fi) &&
        fi.hybrid_format == NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_RGBA8 && fi.supports_dmabuf);
  CHECK(nve_cam_linux_v4l2_fourcc_info(NVE_CAM_FOURCC_YU12, &fi) &&
        fi.hybrid_format == NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_YUV420_888 && fi.plane_count == 3u);
  CHECK(!nve_cam_linux_v4l2_fourcc_info(NVE_CAM_FOURCC('B', 'A', 'D', '!'), &fi));

  CHECK(nve_cam_linux_spa_format_info(NVE_CAM_SPA_VIDEO_FORMAT_NV12, &fi) && fi.supports_dmabuf);
  CHECK(nve_cam_linux_spa_format_info(NVE_CAM_SPA_VIDEO_FORMAT_P010_10LE, &fi) && fi.is_hdr);
  CHECK(nve_cam_linux_spa_format_info(NVE_CAM_SPA_VIDEO_FORMAT_BGRA, &fi) && fi.plane_count == 1u);
  CHECK(nve_cam_linux_spa_format_info(NVE_CAM_SPA_VIDEO_FORMAT_I420, &fi) && fi.plane_count == 3u);
  CHECK(!nve_cam_linux_spa_format_info(9999u, &fi));

  const NveCamLinuxFormatCandidate cands[3] = {
      {1u, NVE_CAM_FOURCC_MJPG, 1920u, 1080u, 15.0f, 30.0f,
       NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_RGBA8, 0u, false},
      {2u, NVE_CAM_FOURCC_NV12, 1920u, 1080u, 15.0f, 60.0f,
       NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12, 4u, false},
      {3u, NVE_CAM_FOURCC_P010, 1280u, 720u, 15.0f, 60.0f,
       NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_P010, 5u, true},
  };
  CHECK(nve_cam_linux_select_best_format(cands, 0u, NULL, 0u, 30.0f, false) == SIZE_MAX);
  /* Prefer 1080p60 NV12 over 1080p30 MJPG when target_fps=60. */
  CHECK(nve_cam_linux_select_best_format(cands, 3u, NULL, 0u, 60.0f, false) == 2u);
  /* Explicit 1080p resolution constraint beats 720p P010 and picks NV12 over MJPG. */
  const NveHybridCameraConstraintView res_c = {
      NVE_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_RESOLUTION, 1920u, 1080u, 0.0f, false,
      NVE_HYBRID_CAMERA_STABILIZATION_MODE_OFF};
  CHECK(nve_cam_linux_select_best_format(cands, 3u, &res_c, 1u, 30.0f, false) == 1u);
  /* HDR constraint selects P010 candidate. */
  const NveHybridCameraConstraintView hdr_c = {
      NVE_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_HDR, 0u, 0u, 0.0f, true,
      NVE_HYBRID_CAMERA_STABILIZATION_MODE_OFF};
  CHECK(nve_cam_linux_select_best_format(cands, 3u, &hdr_c, 1u, 30.0f, true) == 2u);

  /* Unconstrained max_photo_dimensions cap prefers fitting 720p over 1080p. */
  CHECK(nve_cam_linux_select_best_format_ex(cands, 3u, NULL, 0u, 30.0f, false, 1280u, 720u) == 2u);
}

static void dummy_retain(void* ctx) { (void)ctx; }
static void dummy_release(void* ctx) { (void)ctx; }

static void test_dmabuf_validation_and_population(void) {
  /* Valid NV12 with explicit linear DRM modifier. */
  NveCamLinuxDmabufDesc d;
  memset(&d, 0, sizeof(d));
  d.fd = 7;
  d.width = 1920u;
  d.height = 1080u;
  d.pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_NV12;
  d.color_space = (uint8_t)NVE_FRAME_COLOR_SPACE_REC709;
  d.transfer = (uint8_t)NVE_FRAME_TRANSFER_SRGB;
  d.color_range = (uint8_t)NVE_FRAME_COLOR_RANGE_VIDEO;
  d.drm_modifier = NVE_CAM_LINUX_DRM_MOD_LINEAR;
  d.plane_count = 2u;
  d.offsets[0] = 0u;
  d.strides[0] = 1920u;
  d.offsets[1] = 1920u * 1080u;
  d.strides[1] = 1920u;
  CHECK(nve_cam_linux_validate_dmabuf(&d));

  NveVideoFrame frame;
  CHECK(nve_cam_linux_populate_dmabuf_frame(
      &d, 42u, 123456ull, 9ull, &d, &dummy_retain, &dummy_release, NULL, NULL, &frame));
  CHECK(frame.backing_kind == NVE_FRAME_BACKING_DMA_BUF);
  CHECK(frame.raw_handle == 7u && frame.aux_handle == NVE_CAM_LINUX_DRM_MOD_LINEAR);
  CHECK(frame.plane_count == 2u && frame.planes[0].stride_bytes == 1920u &&
        frame.planes[1].offset == 1920u * 1080u);
  CHECK((frame.flags & NVE_FRAME_FLAG_GPU_BACKED) != 0u);

  /* NV12 with DRM_MOD_INVALID MUST be rejected (matching dmabuf.rs). */
  d.drm_modifier = NVE_CAM_LINUX_DRM_MOD_INVALID;
  CHECK(!nve_cam_linux_validate_dmabuf(&d));

  /* Too-small chroma stride rejected. */
  d.drm_modifier = NVE_CAM_LINUX_DRM_MOD_LINEAR;
  d.strides[1] = 1000u;
  CHECK(!nve_cam_linux_validate_dmabuf(&d));

  /* P010 requires 2 bytes/pixel on Y and 4 bytes per chroma pair. */
  d.pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_P010;
  d.strides[0] = 1920u * 2u;
  d.strides[1] = 1920u * 2u;
  CHECK(nve_cam_linux_validate_dmabuf(&d));
  d.strides[0] = 1920u;
  CHECK(!nve_cam_linux_validate_dmabuf(&d));

  /* BGRA8 with DRM_MOD_INVALID valid ONLY when offset=0 and tightly-packed stride=w*4. */
  memset(&d, 0, sizeof(d));
  d.fd = 9;
  d.width = 640u;
  d.height = 480u;
  d.pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_BGRA8;
  d.drm_modifier = NVE_CAM_LINUX_DRM_MOD_INVALID;
  d.plane_count = 1u;
  d.strides[0] = 640u * 4u;
  CHECK(nve_cam_linux_validate_dmabuf(&d));
  d.strides[0] = 640u * 4u + 64u;
  CHECK(!nve_cam_linux_validate_dmabuf(&d));
  d.drm_modifier = NVE_CAM_LINUX_DRM_MOD_LINEAR;
  CHECK(nve_cam_linux_validate_dmabuf(&d));

  /* 3-plane YUV420_888 and invalid fd/rotation rejected. */
  d.pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_YUV420_888;
  d.plane_count = 3u;
  CHECK(!nve_cam_linux_validate_dmabuf(&d));
  d.pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_BGRA8;
  d.plane_count = 1u;
  d.fd = -1;
  CHECK(!nve_cam_linux_validate_dmabuf(&d));
  d.fd = 3;
  d.rotation_deg = 45u;
  CHECK(!nve_cam_linux_validate_dmabuf(&d));
}

static void test_zoom_ramp_and_3a_clamping(void) {
  float cz = 0.0f, cr = 0.0f;
  CHECK(nve_cam_linux_clamp_zoom_ramp_params(100.0f, 5000.0f, 1.0f, 8.0f, &cz, &cr) == NVE_MOD_OK);
  CHECK(fabsf(cz - 8.0f) < 1e-5f);
  CHECK(fabsf(cr - ((float)NVE_CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS / 10.0f)) < 1e-5f);

  CHECK(nve_cam_linux_clamp_zoom_ramp_params(0.5f, 0.001f, 1.0f, 8.0f, &cz, &cr) == NVE_MOD_OK);
  CHECK(fabsf(cz - 1.0f) < 1e-5f);
  CHECK(fabsf(cr - ((float)NVE_CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS / 10.0f)) < 1e-5f);

  CHECK(nve_cam_linux_clamp_zoom_ramp_params(0.0f, 1.0f, 1.0f, 8.0f, &cz, &cr) == NVE_MOD_INVALID_ARG);
  CHECK(nve_cam_linux_clamp_zoom_ramp_params(2.0f, -1.0f, 1.0f, 8.0f, &cz, &cr) == NVE_MOD_INVALID_ARG);

  /* Exponential zoom step: 1.0 * 2^(1.0 * 0.5) = sqrt(2), reaches 4.0 after 2.0s. */
  double next = 0.0;
  bool done = false;
  CHECK(nve_cam_linux_zoom_ramp_step(1.0, 4.0, 1.0, 0.5, 1.0, 8.0, &next, &done));
  CHECK(!done && fabs(next - sqrt(2.0)) < 1e-6);
  CHECK(nve_cam_linux_zoom_ramp_step(next, 4.0, 1.0, 2.0, 1.0, 8.0, &next, &done));
  CHECK(done && fabs(next - 4.0) < 1e-6);
  /* Zooming back down halves after 1.0s at rate 1.0. */
  CHECK(nve_cam_linux_zoom_ramp_step(4.0, 1.0, 1.0, 1.0, 1.0, 8.0, &next, &done));
  CHECK(!done && fabs(next - 2.0) < 1e-6);

  /* Manual exposure validation & clamping. */
  float iso = 0.0f;
  uint64_t dur = 0u;
  CHECK(nve_cam_linux_validate_manual_exposure(
            100.0f, 1000000ull, false, 50.0f, 3200.0f, 100000ull, 500000000ull, &iso, &dur) ==
        NVE_MOD_UNSUPPORTED);
  CHECK(nve_cam_linux_validate_manual_exposure(
            0.0f, 1000000ull, true, 50.0f, 3200.0f, 100000ull, 500000000ull, &iso, &dur) ==
        NVE_MOD_INVALID_ARG);
  CHECK(nve_cam_linux_validate_manual_exposure(
            9999.0f, 10ull, true, 50.0f, 3200.0f, 100000ull, 500000000ull, &iso, &dur) ==
        NVE_MOD_OK);
  CHECK(fabsf(iso - 3200.0f) < 1e-5f && dur == 100000ull);

  /* White balance Kelvin & tint clamping against NVE_CAMERA_* policy macros. */
  float ck = 0.0f, ct = 0.0f;
  CHECK(nve_cam_linux_validate_white_balance(
            NVE_HYBRID_CAMERA_WHITE_BALANCE_MODE_MANUAL, 500.0f, -999.0f, true, &ck, &ct) ==
        NVE_MOD_OK);
  CHECK(fabsf(ck - (float)NVE_CAMERA_MIN_WB_TEMPERATURE_K) < 1e-5f);
  CHECK(fabsf(ct - (-(float)NVE_CAMERA_MAX_WB_TINT_ABS)) < 1e-5f);
  CHECK(nve_cam_linux_validate_white_balance(
            NVE_HYBRID_CAMERA_WHITE_BALANCE_MODE_MANUAL, 50000.0f, 999.0f, true, &ck, &ct) ==
        NVE_MOD_OK);
  CHECK(fabsf(ck - (float)NVE_CAMERA_MAX_WB_TEMPERATURE_K) < 1e-5f);
  CHECK(fabsf(ct - (float)NVE_CAMERA_MAX_WB_TINT_ABS) < 1e-5f);
  CHECK(nve_cam_linux_validate_white_balance(
            NVE_HYBRID_CAMERA_WHITE_BALANCE_MODE_MANUAL, 5000.0f, 0.0f, false, &ck, &ct) ==
        NVE_MOD_UNSUPPORTED);
  CHECK(nve_cam_linux_validate_white_balance(99u, 5000.0f, 0.0f, true, &ck, &ct) ==
        NVE_MOD_INVALID_ARG);
}

static void test_pts_pause_resume_and_disk_policy(void) {
  NveCamLinuxPtsTracker pts;
  nve_cam_linux_pts_init(&pts);
  int64_t adj = 0;
  const int64_t step = 33333333LL; /* 30 fps */

  CHECK(nve_cam_linux_pts_ingest(&pts, 1000000000LL, &adj) && adj == 1000000000LL);
  CHECK(nve_cam_linux_pts_ingest(&pts, 1000000000LL + step, &adj) && adj == 1000000000LL + step);
  CHECK(nve_cam_linux_pts_pause(&pts));
  CHECK(!nve_cam_linux_pts_pause(&pts)); /* double pause rejected */
  /* Frames while paused are dropped. */
  CHECK(!nve_cam_linux_pts_ingest(&pts, 2000000000LL, &adj));
  CHECK(nve_cam_linux_pts_resume(&pts));
  /* 10-second wall-clock gap collapses cleanly into 1 frame step! */
  CHECK(nve_cam_linux_pts_ingest(&pts, 11000000000LL, &adj));
  CHECK(adj == 1000000000LL + 2 * step);
  CHECK(nve_cam_linux_pts_ingest(&pts, 11000000000LL + step, &adj));
  CHECK(adj == 1000000000LL + 3 * step);
  const uint64_t dur_ms = nve_cam_linux_pts_duration_ms(&pts);
  CHECK(dur_ms >= 130u && dur_ms <= 136u); /* 4 frames at 30fps ~= 133ms, NOT 10133ms! */

  /* Checked statvfs & 0-byte free vs query error distinction. */
  uint64_t avail = 0u;
  CHECK(nve_cam_linux_volume_available_bytes_checked("/tmp/nve_cam_nonexistent/file.avi", &avail));
  CHECK(avail > 0u);
  CHECK(!nve_cam_linux_volume_available_bytes_checked("", &avail));
  CHECK(!nve_cam_linux_volume_available_bytes_checked(NULL, &avail));

  /* 0 bytes free with query_ok=true MUST block start and auto-stop runtime! */
  CHECK(!nve_cam_linux_can_start_recording(true, 0u, 0u));
  CHECK(!nve_cam_linux_can_start_recording(true, (uint64_t)NVE_CAMERA_MIN_START_DISK_BYTES - 1u, 0u));
  CHECK(nve_cam_linux_can_start_recording(true, (uint64_t)NVE_CAMERA_MIN_START_DISK_BYTES, 0u));
  /* Query error (query_ok=false) fails open instead of treating 0 as disk-full. */
  CHECK(nve_cam_linux_can_start_recording(false, 0u, 0u));

  CHECK(nve_cam_linux_check_runtime_stop(true, 0u, 0u, 0u, 0u, 0u, 0u) ==
        NVE_CAM_LINUX_RECORD_LIMIT_LOW_SPACE);
  CHECK(nve_cam_linux_check_runtime_stop(
            true, (uint64_t)NVE_CAMERA_MIN_STOP_DISK_BYTES - 1u, 0u, 0u, 0u, 0u, 0u) ==
        NVE_CAM_LINUX_RECORD_LIMIT_LOW_SPACE);
  CHECK(nve_cam_linux_check_runtime_stop(false, 0u, 0u, 0u, 0u, 0u, 0u) ==
        NVE_CAM_LINUX_RECORD_CONTINUE);
  CHECK(nve_cam_linux_check_runtime_stop(
            true, (uint64_t)NVE_CAMERA_MIN_STOP_DISK_BYTES, 0u, 5000u, 4096u, 0u, 0u) ==
        NVE_CAM_LINUX_RECORD_LIMIT_MAX_SIZE);
  CHECK(nve_cam_linux_check_runtime_stop(
            true, (uint64_t)NVE_CAMERA_MIN_STOP_DISK_BYTES, 0u, 100u, 4096u, 5000u, 5000u) ==
        NVE_CAM_LINUX_RECORD_LIMIT_MAX_DURATION);
}

static uint32_t read_le32(const uint8_t* p) {
  return (uint32_t)p[0] | ((uint32_t)p[1] << 8u) | ((uint32_t)p[2] << 16u) | ((uint32_t)p[3] << 24u);
}

static uint16_t read_be16(const uint8_t* p) {
  return (uint16_t)(((uint16_t)p[0] << 8u) | (uint16_t)p[1]);
}

/* Parses all Baseline JPEG markers and verifies SOI, APP0, 2xDQT, SOF0(w,h), 2xDHT, SOS, EOI. */
static size_t verify_baseline_jpeg_structure(
    const uint8_t* data, size_t len, uint32_t expect_w, uint32_t expect_h) {
  CHECK(data != NULL && len >= 64u);
  CHECK(data[0] == 0xFFu && data[1] == 0xD8u);
  CHECK(data[len - 2u] == 0xFFu && data[len - 1u] == 0xD9u);
  size_t pos = 2u;
  uint32_t dqt_count = 0u, dht_count = 0u;
  bool saw_app0 = false, saw_sof0 = false, saw_sos = false;
  size_t scan_bytes = 0u;
  while (pos + 4u <= len) {
    CHECK(data[pos] == 0xFFu);
    const uint8_t marker = data[pos + 1u];
    const uint16_t seg_len = read_be16(data + pos + 2u);
    CHECK(seg_len >= 2u && pos + 2u + seg_len <= len);
    if (marker == 0xE0u) saw_app0 = true;
    else if (marker == 0xDBu) dqt_count += 1u;
    else if (marker == 0xC0u) {
      CHECK(seg_len >= 17u && data[pos + 4u] == 8u);
      CHECK(read_be16(data + pos + 5u) == expect_h);
      CHECK(read_be16(data + pos + 7u) == expect_w);
      saw_sof0 = true;
    } else if (marker == 0xC4u) dht_count += 1u;
    else if (marker == 0xDAu) {
      saw_sos = true;
      pos += 2u + seg_len;
      CHECK(pos <= len - 2u);
      scan_bytes = (len - 2u) - pos;
      break;
    }
    pos += 2u + seg_len;
  }
  CHECK(saw_app0 && saw_sof0 && saw_sos && dqt_count == 2u && dht_count == 2u);
  return scan_bytes;
}

static void test_jpeg_dct_quality_odd_dims_and_yuyv(void) {
  /* 64x64 high-frequency checkerboard + color gradient -> non-trivial AC energy & q100 > q50. */
  const uint32_t w = 64u, h = 64u;
  uint8_t* rgba = (uint8_t*)malloc((size_t)w * (size_t)h * 4u);
  CHECK(rgba != NULL);
  for (uint32_t y = 0u; y < h; ++y) {
    for (uint32_t x = 0u; x < w; ++x) {
      const bool hi = (((x ^ y) & 1u) != 0u);
      const size_t idx = ((size_t)y * (size_t)w + (size_t)x) * 4u;
      rgba[idx + 0u] = hi ? 255u : 0u;
      rgba[idx + 1u] = (uint8_t)((x * 4u) & 0xFFu);
      rgba[idx + 2u] = (uint8_t)((y * 4u) & 0xFFu);
      rgba[idx + 3u] = 255u;
    }
  }
  uint8_t* jpg50 = NULL;
  uint8_t* jpg100 = NULL;
  size_t len50 = 0u, len100 = 0u;
  CHECK(!nve_cam_linux_encode_baseline_jpeg(
      rgba, (size_t)w * h * 4u, w, h, w * 4u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, false, 80u,
      NULL, &len50));
  CHECK(nve_cam_linux_encode_baseline_jpeg(
      rgba, (size_t)w * h * 4u, w, h, w * 4u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, false, 50u,
      &jpg50, &len50));
  CHECK(nve_cam_linux_encode_baseline_jpeg(
      rgba, (size_t)w * h * 4u, w, h, w * 4u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, false, 100u,
      &jpg100, &len100));
  const size_t scan50 = verify_baseline_jpeg_structure(jpg50, len50, w, h);
  const size_t scan100 = verify_baseline_jpeg_structure(jpg100, len100, w, h);
  CHECK(scan50 > 200u && scan100 > scan50 && len100 > len50);
  free(jpg50); free(jpg100); free(rgba);

  /* Odd 17x13 dimensions across RGBA8, NV12, P010, and YUYV under ASan/UBSan (zero OOB). */
  const uint32_t ow = 17u, oh = 13u;
  uint8_t odd_rgba[17u * 13u * 4u];
  memset(odd_rgba, 0xA5, sizeof(odd_rgba));
  uint8_t* out = NULL;
  size_t out_len = 0u;
  CHECK(nve_cam_linux_encode_baseline_jpeg(
      odd_rgba, sizeof(odd_rgba), ow, oh, ow * 4u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, false,
      95u, &out, &out_len));
  CHECK(verify_baseline_jpeg_structure(out, out_len, ow, oh) > 0u);
  free(out); out = NULL;

  uint8_t odd_nv12[17u * 13u + 17u * 7u];
  memset(odd_nv12, 128, sizeof(odd_nv12));
  CHECK(nve_cam_linux_encode_baseline_jpeg(
      odd_nv12, sizeof(odd_nv12), ow, oh, ow, (uint8_t)NVE_FRAME_PIXEL_FORMAT_NV12, false,
      90u, &out, &out_len));
  CHECK(verify_baseline_jpeg_structure(out, out_len, ow, oh) > 0u);
  free(out); out = NULL;

  uint8_t odd_p010[17u * 2u * 13u + 17u * 2u * 7u];
  memset(odd_p010, 128, sizeof(odd_p010));
  CHECK(nve_cam_linux_encode_baseline_jpeg(
      odd_p010, sizeof(odd_p010), ow, oh, ow * 2u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_P010, false,
      90u, &out, &out_len));
  CHECK(verify_baseline_jpeg_structure(out, out_len, ow, oh) > 0u);
  free(out); out = NULL;

  /* Odd-width YUYV->RGBA conversion initializes every pixel including column ow - 1. */
  uint8_t odd_yuyv[17u * 2u * 13u];
  for (size_t i = 0u; i < sizeof(odd_yuyv); i += 2u) {
    odd_yuyv[i] = 200u;
    odd_yuyv[i + 1u] = 128u;
  }
  uint8_t conv_rgba[17u * 13u * 4u];
  memset(conv_rgba, 0, sizeof(conv_rgba));
  CHECK(!nve_cam_linux_convert_yuyv_to_rgba(
      odd_yuyv, sizeof(odd_yuyv) - 1u, ow, oh, ow * 2u, conv_rgba, sizeof(conv_rgba)));
  CHECK(nve_cam_linux_convert_yuyv_to_rgba(
      odd_yuyv, sizeof(odd_yuyv), ow, oh, ow * 2u, conv_rgba, sizeof(conv_rgba)));
  const size_t last_px = ((size_t)(oh - 1u) * (size_t)ow + (size_t)(ow - 1u)) * 4u;
  CHECK(conv_rgba[last_px + 0u] == 200u && conv_rgba[last_px + 3u] == 255u);
  CHECK(nve_cam_linux_encode_baseline_jpeg(
      odd_yuyv, sizeof(odd_yuyv), ow, oh, ow * 2u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, true,
      90u, &out, &out_len));
  CHECK(verify_baseline_jpeg_structure(out, out_len, ow, oh) > 0u);
  free(out);
}

static void test_core_ops_lifecycle_photo_and_recording(void) {
  NveCameraLinuxCore* core = nve_camera_linux_core_create();
  CHECK(core != NULL);
  const NveModCameraHostOps* ops = nve_camera_linux_core_get_ops(core);
  CHECK(ops != NULL);
  CHECK(ops->abi_version == NVE_DIRECT_ABI_VERSION);
  CHECK(ops->struct_size == (uint32_t)sizeof(NveModCameraHostOps));
  CHECK(ops->interface_id == NVE_MOD_CAMERA_SERVICE_ID);
  CHECK(ops->reserved == NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED);
  CHECK(ops->schema_hash == NVE_MOD_CAMERA_SCHEMA_HASH);
  CHECK(ops->on_surface_teardown != NULL && ops->capabilities != NULL &&
        ops->check_permission != NULL && ops->request_permission != NULL &&
        ops->list_devices != NULL && ops->list_formats != NULL &&
        ops->open_session != NULL && ops->configure_session != NULL &&
        ops->set_active != NULL && ops->close_session != NULL &&
        ops->set_zoom != NULL && ops->ramp_zoom != NULL && ops->cancel_zoom_ramp != NULL &&
        ops->set_torch != NULL && ops->focus_point != NULL && ops->set_exposure_bias != NULL &&
        ops->set_manual_exposure != NULL && ops->set_white_balance != NULL &&
        ops->set_3a_lock != NULL && ops->take_photo != NULL && ops->take_snapshot != NULL &&
        ops->start_recording != NULL && ops->pause_recording != NULL &&
        ops->resume_recording != NULL && ops->stop_recording != NULL && ops->cancel != NULL);

  TestEventLog log;
  memset(&log, 0, sizeof(log));
  NveDirectEventSink sink = {&log, &on_direct_event};
  nve_camera_linux_core_set_event_sink(core, sink);
  nve_camera_linux_core_set_session_closed_callback(core, &on_session_closed_cb, &log);
  nve_camera_linux_core_set_frame_callback(core, &on_frame_cb, &log);

  const NveSurfaceToken surf_a = {10u, 1u};
  const NveSurfaceToken surf_b = {20u, 1u};
  const uint32_t sid_a = nve_camera_linux_core_insert_headless_session(core, surf_a);
  const uint32_t sid_b = nve_camera_linux_core_insert_headless_session(core, surf_b);
  CHECK(sid_a > 0u && sid_b > 0u && sid_a != sid_b);

  /* Surface isolation: surface B cannot control or close surface A's session. */
  CHECK(ops->set_zoom(ops->host_ctx, surf_b, sid_a, 2.0f) == NVE_MOD_NOT_FOUND);
  CHECK(ops->close_session(ops->host_ctx, surf_b, sid_a) == NVE_MOD_NOT_FOUND);
  /* Fast cached capabilities() returns cleanly on repeated calls. */
  NveHybridCameraCapabilities caps1, caps2;
  CHECK(ops->capabilities(ops->host_ctx, surf_a, &caps1) == NVE_MOD_OK);
  CHECK(ops->capabilities(ops->host_ctx, surf_a, &caps2) == NVE_MOD_OK);
  CHECK(caps1.has_camera == caps2.has_camera && caps1.supports_hdr == caps2.supports_hdr);

  CHECK(ops->set_zoom(ops->host_ctx, surf_a, sid_a, 2.0f) == NVE_MOD_OK);
  CHECK(ops->ramp_zoom(ops->host_ctx, surf_a, sid_a, 6.0f, 8.0f) == NVE_MOD_OK);
  struct timespec nap = {0, 40000000L};
  nanosleep(&nap, NULL);
  CHECK(ops->cancel_zoom_ramp(ops->host_ctx, surf_a, sid_a) == NVE_MOD_OK);
  CHECK(ops->set_manual_exposure(ops->host_ctx, surf_a, sid_a, 400.0f, 10000000ull) == NVE_MOD_OK);
  CHECK(ops->set_white_balance(
            ops->host_ctx, surf_a, sid_a, NVE_HYBRID_CAMERA_WHITE_BALANCE_MODE_MANUAL,
            5600.0f, 10.0f) == NVE_MOD_OK);
  CHECK(ops->set_3a_lock(ops->host_ctx, surf_a, sid_a, 1u, 1u, 0u) == NVE_MOD_OK);

  /* Synthetic 32x32 RGBA frame -> frame callback + valid JPEG photo capture + RAW unsupported. */
  uint8_t rgba[32u * 32u * 4u];
  for (size_t i = 0u; i < sizeof(rgba); i += 4u) {
    rgba[i + 0u] = 200u;
    rgba[i + 1u] = 120u;
    rgba[i + 2u] = 60u;
    rgba[i + 3u] = 255u;
  }
  CHECK(nve_camera_linux_core_submit_synthetic_frame(
            core, sid_a, 32u, 32u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, rgba, sizeof(rgba),
            32u * 4u, 1000000000LL, false) == NVE_MOD_OK);
  CHECK(log.frame_cb_count == 1u);

  char photo_path[128];
  (void)snprintf(photo_path, sizeof(photo_path), "/tmp/nve_cam_linux_test_%ld.jpg", (long)getpid());
  NveC11WireWriter w;
  nve_c11_writer_init(&w);
  NveHybridPhotoCaptureOptionsView popts = {
      NVE_HYBRID_CAMERA_FLASH_MODE_OFF, 85u, false, false, true, nve_c11_str_view(photo_path),
      NVE_HYBRID_PHOTO_CAPTURE_FORMAT_JPEG, true};
  CHECK(nve_hybrid_camera_encode_photo_capture_options(&w, &popts));
  AsyncCapture cap = {0};
  CHECK(ops->take_photo(ops->host_ctx, surf_a, 1ull, sid_a,
                        nve_c11_writer_data(&w), nve_c11_writer_len(&w),
                        &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.calls == 1u && cap.status == NVE_MOD_OK);
  NveHybridCapturedPhotoView photo_out;
  CHECK(nve_hybrid_camera_decode_captured_photo_exact(cap.data, cap.len, &photo_out));
  CHECK(photo_out.width == 32u && photo_out.height == 32u);
  FILE* pf = fopen(photo_path, "rb");
  CHECK(pf != NULL);
  uint8_t jpeg_head[2] = {0u, 0u};
  CHECK(fread(jpeg_head, 1u, 2u, pf) == 2u && jpeg_head[0] == 0xFFu && jpeg_head[1] == 0xD8u);
  CHECK(fseek(pf, -2L, SEEK_END) == 0);
  uint8_t jpeg_tail[2] = {0u, 0u};
  CHECK(fread(jpeg_tail, 1u, 2u, pf) == 2u && jpeg_tail[0] == 0xFFu && jpeg_tail[1] == 0xD9u);
  fclose(pf);
  (void)unlink(photo_path);

  /* Honest NVE_MOD_UNSUPPORTED for RAW_DNG and NVE_MOD_INVALID_ARG for quality > 100. */
  nve_c11_writer_reset(&w);
  popts.format = NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_DNG;
  CHECK(nve_hybrid_camera_encode_photo_capture_options(&w, &popts));
  async_reset(&cap);
  CHECK(ops->take_photo(ops->host_ctx, surf_a, 2ull, sid_a,
                        nve_c11_writer_data(&w), nve_c11_writer_len(&w),
                        &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.status == NVE_MOD_UNSUPPORTED);

  nve_c11_writer_reset(&w);
  popts.format = NVE_HYBRID_PHOTO_CAPTURE_FORMAT_JPEG;
  popts.quality = 101u;
  CHECK(nve_hybrid_camera_encode_photo_capture_options(&w, &popts));
  async_reset(&cap);
  CHECK(ops->take_photo(ops->host_ctx, surf_a, 21ull, sid_a,
                        nve_c11_writer_data(&w), nve_c11_writer_len(&w),
                        &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.status == NVE_MOD_INVALID_ARG);
  popts.quality = 85u;

  /* Zero max_photo_dimensions rejected with NVE_MOD_INVALID_ARG in open_session & configure_session. */
  nve_c11_writer_reset(&w);
  NveHybridCameraSessionConfigEncodeView bad_cfg;
  memset(&bad_cfg, 0, sizeof(bad_cfg));
  bad_cfg.has_max_photo_dimensions = true;
  bad_cfg.max_photo_dimensions.width = 0u;
  bad_cfg.max_photo_dimensions.height = 1080u;
  CHECK(nve_hybrid_camera_encode_camera_session_config(&w, &bad_cfg));
  async_reset(&cap);
  CHECK(ops->open_session(ops->host_ctx, surf_a, 22ull,
                          nve_c11_writer_data(&w), nve_c11_writer_len(&w),
                          &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.status == NVE_MOD_INVALID_ARG);
  async_reset(&cap);
  CHECK(ops->configure_session(ops->host_ctx, surf_a, 23ull, sid_a,
                               nve_c11_writer_data(&w), nve_c11_writer_len(&w),
                               &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.status == NVE_MOD_INVALID_ARG);

  /* Instant preview-frame snapshot (`take_snapshot`): NOT_FOUND before first frame on sid_b,
   * valid JPEG + zero EXIF on sid_a, UNSUPPORTED on RAW/HEIF, and foreign-surface isolation. */
  char snap_path[128];
  (void)snprintf(snap_path, sizeof(snap_path), "/tmp/nve_cam_linux_snap_%ld.jpg", (long)getpid());
  NveC11WireWriter sw;
  nve_c11_writer_init(&sw);
  NveHybridSnapshotOptionsView sopts = {
      0u, true, nve_c11_str_view(snap_path), NVE_HYBRID_PHOTO_CAPTURE_FORMAT_JPEG};
  CHECK(nve_hybrid_camera_encode_snapshot_options(&sw, &sopts));
  async_reset(&cap);
  CHECK(ops->take_snapshot(ops->host_ctx, surf_b, 10ull, sid_b,
                           nve_c11_writer_data(&sw), nve_c11_writer_len(&sw),
                           &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.calls == 1u && cap.status == NVE_MOD_NOT_FOUND);
  async_reset(&cap);
  CHECK(ops->take_snapshot(ops->host_ctx, surf_b, 11ull, sid_a,
                           nve_c11_writer_data(&sw), nve_c11_writer_len(&sw),
                           &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.calls == 1u && cap.status == NVE_MOD_NOT_FOUND);
  async_reset(&cap);
  CHECK(ops->take_snapshot(ops->host_ctx, surf_a, 12ull, sid_a,
                           nve_c11_writer_data(&sw), nve_c11_writer_len(&sw),
                           &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.calls == 1u && cap.status == NVE_MOD_OK);
  NveHybridCapturedPhotoView snap_out;
  CHECK(nve_hybrid_camera_decode_captured_photo_exact(cap.data, cap.len, &snap_out));
  CHECK(snap_out.width == 32u && snap_out.height == 32u && !snap_out.has_raw_file_path &&
        snap_out.iso == 0.0f && snap_out.exposure_duration_ns == 0ull);
  FILE* sf = fopen(snap_path, "rb");
  CHECK(sf != NULL);
  uint8_t s_head[2] = {0u, 0u};
  CHECK(fread(s_head, 1u, 2u, sf) == 2u && s_head[0] == 0xFFu && s_head[1] == 0xD8u);
  fclose(sf);
  (void)unlink(snap_path);
  nve_c11_writer_reset(&sw);
  sopts.format = NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_DNG;
  CHECK(nve_hybrid_camera_encode_snapshot_options(&sw, &sopts));
  async_reset(&cap);
  CHECK(ops->take_snapshot(ops->host_ctx, surf_a, 13ull, sid_a,
                           nve_c11_writer_data(&sw), nve_c11_writer_len(&sw),
                           &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.calls == 1u && cap.status == NVE_MOD_UNSUPPORTED);

  /* Embedded NUL in output_path -> NVE_MOD_INVALID_ARG. */
  const char nul_path_raw[14] = {'/', 't', 'm', 'p', '/', 'a', '\0', 'b', '.', 'j', 'p', 'g', 0, 0};
  nve_c11_writer_reset(&sw);
  sopts.format = NVE_HYBRID_PHOTO_CAPTURE_FORMAT_JPEG;
  sopts.has_output_path = true;
  sopts.output_path = (NveC11StrView){(const uint8_t*)nul_path_raw, 12u};
  CHECK(nve_hybrid_camera_encode_snapshot_options(&sw, &sopts));
  async_reset(&cap);
  CHECK(ops->take_snapshot(ops->host_ctx, surf_a, 14ull, sid_a,
                           nve_c11_writer_data(&sw), nve_c11_writer_len(&sw),
                           &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.calls == 1u && cap.status == NVE_MOD_INVALID_ARG);

  /* Non-headless active session populates latest without photo_waiters, reuses buffer,
   * creates missing parent dirs, and clears cached frame / returns NOT_FOUND when paused. */
  NveCamLinuxSession* live_s = nve_cam_linux_core_find_session(core, surf_a, sid_a);
  CHECK(live_s != NULL);
  live_s->headless = false;
  CHECK(nve_cam_linux_session_wants_snapshot(live_s));
  nve_cam_linux_session_update_latest_frame(
      live_s, 32u, 32u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, rgba, sizeof(rgba),
      32u * 4u, 1100000000LL, false, false);
  uint8_t* first_buf = live_s->latest.data;
  CHECK(first_buf != NULL && live_s->latest.len == sizeof(rgba));
  nve_cam_linux_session_update_latest_frame(
      live_s, 32u, 32u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, rgba, sizeof(rgba),
      32u * 4u, 1200000000LL, false, false);
  CHECK(live_s->latest.data == first_buf);
  char nested_dir[128], nested_path[160];
  (void)snprintf(nested_dir, sizeof(nested_dir), "/tmp/nve_cam_linux_nested_%ld", (long)getpid());
  (void)snprintf(nested_path, sizeof(nested_path), "%s/sub/snap.jpg", nested_dir);
  nve_c11_writer_reset(&sw);
  sopts.output_path = nve_c11_str_view(nested_path);
  CHECK(nve_hybrid_camera_encode_snapshot_options(&sw, &sopts));
  async_reset(&cap);
  CHECK(ops->take_snapshot(ops->host_ctx, surf_a, 15ull, sid_a,
                           nve_c11_writer_data(&sw), nve_c11_writer_len(&sw),
                           &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.calls == 1u && cap.status == NVE_MOD_OK && access(nested_path, F_OK) == 0);
  (void)unlink(nested_path);
  char nested_sub[144];
  (void)snprintf(nested_sub, sizeof(nested_sub), "%s/sub", nested_dir);
  (void)rmdir(nested_sub);
  (void)rmdir(nested_dir);

  /* Pause clears latest frame and rejects snapshot immediately with NOT_FOUND. */
  CHECK(ops->set_active(ops->host_ctx, surf_a, sid_a, 0u) == NVE_MOD_OK);
  CHECK(live_s->latest.len == 0u && !nve_cam_linux_session_wants_snapshot(live_s));
  async_reset(&cap);
  CHECK(ops->take_snapshot(ops->host_ctx, surf_a, 16ull, sid_a,
                           nve_c11_writer_data(&sw), nve_c11_writer_len(&sw),
                           &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.calls == 1u && cap.status == NVE_MOD_NOT_FOUND);
  live_s->headless = true;
  nve_cam_linux_session_release(live_s);
  CHECK(ops->set_active(ops->host_ctx, surf_a, sid_a, 1u) == NVE_MOD_OK);
  CHECK(nve_camera_linux_core_submit_synthetic_frame(
            core, sid_a, 32u, 32u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, rgba, sizeof(rgba),
            32u * 4u, 1300000000LL, false) == NVE_MOD_OK);
  nve_c11_writer_free(&sw);

  /* Cancel tombstone rejects pre-cancelled async request with NVE_MOD_CANCELLED. */
  nve_c11_writer_reset(&w);
  CHECK(nve_hybrid_camera_encode_photo_capture_options(&w, &popts));
  ops->cancel(ops->host_ctx, surf_a, 99ull);
  async_reset(&cap);
  CHECK(ops->take_photo(ops->host_ctx, surf_a, 99ull, sid_a,
                        nve_c11_writer_data(&w), nve_c11_writer_len(&w),
                        &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.calls == 1u && cap.status == NVE_MOD_CANCELLED);

  /* Video recording: start -> frames -> pause -> 10s gap -> resume -> frames -> stop -> AVI check. */
  char vid_path[128];
  (void)snprintf(vid_path, sizeof(vid_path), "/tmp/nve_cam_linux_test_%ld.avi", (long)getpid());
  nve_c11_writer_reset(&w);
  NveHybridRecordingOptionsView ropts = {nve_c11_str_view(vid_path), false, 0u, 0u, 4000000u};
  CHECK(nve_hybrid_camera_encode_recording_options(&w, &ropts));
  async_reset(&cap);
  CHECK(ops->start_recording(ops->host_ctx, surf_a, 3ull, sid_a,
                             nve_c11_writer_data(&w), nve_c11_writer_len(&w),
                             &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.status == NVE_MOD_OK);

  const int64_t fstep = 33333333LL;
  CHECK(nve_camera_linux_core_submit_synthetic_frame(
            core, sid_a, 32u, 32u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, rgba, sizeof(rgba),
            32u * 4u, 2000000000LL, false) == NVE_MOD_OK);
  CHECK(nve_camera_linux_core_submit_synthetic_frame(
            core, sid_a, 32u, 32u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, rgba, sizeof(rgba),
            32u * 4u, 2000000000LL + fstep, false) == NVE_MOD_OK);
  CHECK(ops->pause_recording(ops->host_ctx, surf_a, sid_a) == NVE_MOD_OK);
  CHECK(ops->resume_recording(ops->host_ctx, surf_a, sid_a) == NVE_MOD_OK);
  CHECK(nve_camera_linux_core_submit_synthetic_frame(
            core, sid_a, 32u, 32u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, rgba, sizeof(rgba),
            32u * 4u, 12000000000LL, false) == NVE_MOD_OK);
  async_reset(&cap);
  CHECK(ops->stop_recording(ops->host_ctx, surf_a, 4ull, sid_a, &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.status == NVE_MOD_OK);
  NveHybridRecordedVideoView vid_out;
  CHECK(nve_hybrid_camera_decode_recorded_video_exact(cap.data, cap.len, &vid_out));
  CHECK(vid_out.bytes_written > 224u && vid_out.duration_ms >= 95u && vid_out.duration_ms <= 110u);
  FILE* vf = fopen(vid_path, "rb");
  CHECK(vf != NULL);
  CHECK(fseek(vf, 0L, SEEK_END) == 0);
  const long vlen = ftell(vf);
  CHECK(vlen > 224L && (uint64_t)vlen == vid_out.bytes_written);
  uint8_t* vbuf = (uint8_t*)malloc((size_t)vlen);
  CHECK(vbuf != NULL && fseek(vf, 0L, SEEK_SET) == 0 &&
        fread(vbuf, 1u, (size_t)vlen, vf) == (size_t)vlen);
  fclose(vf);
  CHECK(memcmp(vbuf, "RIFF", 4u) == 0 && read_le32(vbuf + 4u) == (uint32_t)(vlen - 8L) &&
        memcmp(vbuf + 8u, "AVI ", 4u) == 0 && memcmp(vbuf + 220u, "movi", 4u) == 0);
  const size_t idx1_off = (size_t)vlen - (8u + 3u * 16u);
  CHECK(memcmp(vbuf + idx1_off, "idx1", 4u) == 0 && read_le32(vbuf + idx1_off + 4u) == 3u * 16u);
  free(vbuf);
  (void)unlink(vid_path);

  /* Cancel recording deletes partial file cleanly. */
  async_reset(&cap);
  CHECK(ops->start_recording(ops->host_ctx, surf_a, 50ull, sid_a,
                             nve_c11_writer_data(&w), nve_c11_writer_len(&w),
                             &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.status == NVE_MOD_OK && access(vid_path, F_OK) == 0);
  CHECK(nve_camera_linux_core_cancel_recording(core, surf_a, sid_a) == NVE_MOD_OK);
  CHECK(access(vid_path, F_OK) != 0);

  /* Runtime disk-full auto-stop emits DISK_FULL and finalizes cleanly. */
  nve_camera_linux_core_set_min_disk_bytes(core, 1u, UINT64_MAX);
  async_reset(&cap);
  CHECK(ops->start_recording(ops->host_ctx, surf_a, 51ull, sid_a,
                             nve_c11_writer_data(&w), nve_c11_writer_len(&w),
                             &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.status == NVE_MOD_OK);
  log.error_events = 0u; log.last_error_code = 0u;
  CHECK(nve_camera_linux_core_submit_synthetic_frame(
            core, sid_a, 32u, 32u, (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8, rgba, sizeof(rgba),
            32u * 4u, 20000000000LL, false) == NVE_MOD_OK);
  CHECK(log.error_events == 1u && log.last_error_code == NVE_HYBRID_CAMERA_ERROR_CODE_DISK_FULL);
  async_reset(&cap);
  CHECK(ops->stop_recording(ops->host_ctx, surf_a, 52ull, sid_a, &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.status == NVE_MOD_OK);
  (void)unlink(vid_path);

  /* Disk-full preflight emits NVE_HYBRID_CAMERA_ERROR_CODE_DISK_FULL. */
  nve_camera_linux_core_set_min_disk_bytes(core, UINT64_MAX, UINT64_MAX);
  log.error_events = 0u; log.last_error_code = 0u;
  async_reset(&cap);
  CHECK(ops->start_recording(ops->host_ctx, surf_a, 5ull, sid_a,
                             nve_c11_writer_data(&w), nve_c11_writer_len(&w),
                             &on_async_done, &cap) == NVE_MOD_OK);
  CHECK(cap.status == NVE_MOD_IO_ERROR);
  CHECK(log.error_events == 1u && log.last_error_code == NVE_HYBRID_CAMERA_ERROR_CODE_DISK_FULL);

  /* on_surface_teardown closes ONLY surf_a, leaving surf_b alive. */
  ops->on_surface_teardown(ops->host_ctx, surf_a);
  CHECK(log.session_closed_cb_count == 1u && log.last_closed_sid == sid_a);
  CHECK(log.last_state_sid == sid_a && log.last_state == NVE_HYBRID_CAMERA_SESSION_STATE_CLOSED);
  CHECK(ops->set_zoom(ops->host_ctx, surf_a, sid_a, 1.5f) == NVE_MOD_NOT_FOUND);
  CHECK(ops->set_zoom(ops->host_ctx, surf_b, sid_b, 1.5f) == NVE_MOD_OK);

  async_reset(&cap);
  nve_c11_writer_free(&w);
  nve_camera_linux_core_destroy(core);
}

int main(void) {
  test_fourcc_spa_and_format_scoring();
  test_dmabuf_validation_and_population();
  test_zoom_ramp_and_3a_clamping();
  test_pts_pause_resume_and_disk_policy();
  test_jpeg_dct_quality_odd_dims_and_yuyv();
  test_core_ops_lifecycle_photo_and_recording();
  puts("camera_linux_logic_test: ALL PASSED");
  return 0;
}
