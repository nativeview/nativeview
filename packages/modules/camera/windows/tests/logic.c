/* Portable C11 unit tests for Windows camera core logic (`logic.c`).
 * Compiled and executed on macOS, Linux, and Windows under `-Wall -Wextra -Werror` and ASan/UBSan. */
#include <nv/camera/windows/core.h>
#include <nv/camera/nv_camera_barcode_policy.generated.h>
#include <nv/camera/nv_camera_policy.generated.h>

#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(expr)                                                               \
  do {                                                                            \
    if (!(expr)) {                                                                \
      fprintf(stderr, "CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, #expr);  \
      abort();                                                                    \
    }                                                                             \
  } while (0)

static void test_fourcc_and_format_negotiation(void) {
  NvHybridCameraPixelFormatKind pf = 0u;
  CHECK(nv_camera_win_fourcc_to_pixel_format(NV_WIN_CAM_FCC_NV12, &pf) &&
        pf == NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12);
  CHECK(nv_camera_win_fourcc_to_pixel_format(NV_WIN_CAM_FCC_P010, &pf) &&
        pf == NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_P010);
  CHECK(nv_camera_win_fourcc_to_pixel_format(NV_WIN_CAM_FCC_BGRA, &pf) &&
        pf == NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_BGRA8);
  CHECK(nv_camera_win_fourcc_to_pixel_format(NV_WIN_CAM_FCC_RGBA, &pf) &&
        pf == NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_RGBA8);
  CHECK(nv_camera_win_fourcc_to_pixel_format(NV_WIN_CAM_FCC_YUY2, &pf) &&
        pf == NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12);
  CHECK(nv_camera_win_fourcc_to_pixel_format(NV_WIN_CAM_FCC_MJPG, &pf) &&
        pf == NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12);
  CHECK(!nv_camera_win_fourcc_to_pixel_format(NV_WIN_CAM_FCC('X', 'Y', 'Z', '0'), &pf));

  CHECK(nv_camera_win_fourcc_native_rank(NV_WIN_CAM_FCC_NV12, false) >
        nv_camera_win_fourcc_native_rank(NV_WIN_CAM_FCC_YUY2, false));
  CHECK(nv_camera_win_fourcc_native_rank(NV_WIN_CAM_FCC_YUY2, false) >
        nv_camera_win_fourcc_native_rank(NV_WIN_CAM_FCC_MJPG, false));
  CHECK(nv_camera_win_fourcc_native_rank(NV_WIN_CAM_FCC_P010, true) >
        nv_camera_win_fourcc_native_rank(NV_WIN_CAM_FCC_NV12, true));

  const NvCamWinFormatCandidate cands[4] = {
      {1u, 1920u, 1080u, 30.0f, 30.0f, NV_WIN_CAM_FCC_MJPG, false},
      {2u, 1920u, 1080u, 30.0f, 60.0f, NV_WIN_CAM_FCC_NV12, false},
      {3u, 1920u, 1080u, 30.0f, 30.0f, NV_WIN_CAM_FCC_P010, true},
      {4u, 1280u, 720u, 30.0f, 30.0f, NV_WIN_CAM_FCC_YUY2, false},
  };

  CHECK(nv_camera_win_select_best_format(cands, 0u, NULL) == SIZE_MAX);

  /* SDR 1080p60 prefers NV12 over MJPG and P010. */
  NvCamWinFormatRequest sdr_req = {false, 0u, 1920u, 1080u, 60.0f, false, false, 0u, 0u};
  CHECK(nv_camera_win_select_best_format(cands, 4u, &sdr_req) == 1u);

  /* HDR 1080p prefers P010. */
  NvCamWinFormatRequest hdr_req = {false, 0u, 1920u, 1080u, 30.0f, true, false, 0u, 0u};
  CHECK(nv_camera_win_select_best_format(cands, 4u, &hdr_req) == 2u);

  /* Explicit format_id wins unconditionally; unknown explicit format_id returns SIZE_MAX. */
  NvCamWinFormatRequest id_req = {true, 4u, 1920u, 1080u, 60.0f, true, false, 0u, 0u};
  CHECK(nv_camera_win_select_best_format(cands, 4u, &id_req) == 3u);
  NvCamWinFormatRequest missing_id_req = {true, 999u, 0u, 0u, 0.0f, false, false, 0u, 0u};
  CHECK(nv_camera_win_select_best_format(cands, 4u, &missing_id_req) == SIZE_MAX);

  /* Unconstrained selection maximizes area (prefers 1080p NV12 over 720p, never hardcoded 720p). */
  NvCamWinFormatRequest open_req = {false, 0u, 0u, 0u, 0.0f, false, false, 0u, 0u};
  CHECK(nv_camera_win_select_best_format(cands, 4u, &open_req) == 1u);

  /* Unconstrained with max_photo_dimensions = 1280x720 prefers fitting 720p candidate. */
  NvCamWinFormatRequest capped_req = {false, 0u, 0u, 0u, 0.0f, false, true, 1280u, 720u};
  CHECK(nv_camera_win_select_best_format(cands, 4u, &capped_req) == 3u);

  /* Deterministic non-zero format_id hash stays consistent between list_formats and open_session. */
  const uint32_t fid_a = nv_camera_win_make_format_id(1920u, 1080u, NV_WIN_CAM_FCC_NV12, 60.0f);
  const uint32_t fid_b = nv_camera_win_make_format_id(1920u, 1080u, NV_WIN_CAM_FCC_NV12, 60.0f);
  const uint32_t fid_c = nv_camera_win_make_format_id(1280u, 720u, NV_WIN_CAM_FCC_NV12, 60.0f);
  CHECK(fid_a != 0u && fid_a == fid_b && fid_a != fid_c);
}

static void test_exponential_zoom_ramp(void) {
  bool done = false;
  /* 1.0 -> 4.0 at rate 1.0 pow2/sec over 1.0s => exactly 2.0, not done yet. */
  const float step1 = nv_camera_win_zoom_ramp_step(1.0f, 4.0f, 1.0f, 1.0, 1.0f, 8.0f, &done);
  CHECK(!done && fabsf(step1 - 2.0f) < 1e-4f);

  /* Another 1.0s reaches 4.0 and marks done. */
  const float step2 = nv_camera_win_zoom_ramp_step(step1, 4.0f, 1.0f, 1.0, 1.0f, 8.0f, &done);
  CHECK(done && fabsf(step2 - 4.0f) < 1e-4f);

  /* Zoom out: 4.0 -> 1.0 at rate 1.0 over 1.0s => 2.0. */
  const float down = nv_camera_win_zoom_ramp_step(4.0f, 1.0f, 1.0f, 1.0, 1.0f, 8.0f, &done);
  CHECK(!done && fabsf(down - 2.0f) < 1e-4f);

  /* Rate clamping to policy bounds: tiny rate clamps to NV_CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS/10. */
  const float min_r = (float)NV_CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS / 10.0f;
  const float expected_min = (float)(1.0 * pow(2.0, (double)min_r * 1.0));
  const float clamped_lo = nv_camera_win_zoom_ramp_step(1.0f, 4.0f, 0.0001f, 1.0, 1.0f, 8.0f, &done);
  CHECK(!done && fabsf(clamped_lo - expected_min) < 1e-4f);

  /* Huge rate clamps to NV_CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS/10 and never overshoots max_zoom. */
  const float clamped_hi = nv_camera_win_zoom_ramp_step(1.0f, 50.0f, 99999.0f, 1.0, 1.0f, 6.0f, &done);
  CHECK(done && fabsf(clamped_hi - 6.0f) < 1e-4f);

  /* Zero/negative dt stays at current zoom without marking done. */
  const float stalled = nv_camera_win_zoom_ramp_step(1.5f, 3.0f, 1.0f, 0.0, 1.0f, 6.0f, &done);
  CHECK(!done && fabsf(stalled - 1.5f) < 1e-4f);
}

static void test_3a_clamping_and_unit_mapping(void) {
  float out_iso = 0.0f;
  uint64_t out_dur = 0u;
  CHECK(nv_camera_win_clamp_manual_exposure(
            0.0f, 1000000u, 50.0f, 3200.0f, 100000u, 500000000u, &out_iso, &out_dur) ==
        NV_MOD_INVALID_ARG);
  CHECK(nv_camera_win_clamp_manual_exposure(
            100.0f, 0u, 50.0f, 3200.0f, 100000u, 500000000u, &out_iso, &out_dur) ==
        NV_MOD_INVALID_ARG);
  CHECK(nv_camera_win_clamp_manual_exposure(
            NAN, 1000000u, 50.0f, 3200.0f, 100000u, 500000000u, &out_iso, &out_dur) ==
        NV_MOD_INVALID_ARG);

  CHECK(nv_camera_win_clamp_manual_exposure(
            10.0f, 9999999999ULL, 50.0f, 3200.0f, 100000u, 500000000u, &out_iso, &out_dur) ==
        NV_MOD_OK);
  CHECK(out_iso == 50.0f && out_dur == 500000000u);

  CHECK(nv_camera_win_clamp_manual_exposure(
            99999.0f, 50u, 50.0f, 3200.0f, 100000u, 500000000u, &out_iso, &out_dur) ==
        NV_MOD_OK);
  CHECK(out_iso == 3200.0f && out_dur == 100000u);

  /* White balance policy bounds */
  float wb_k = 0.0f, wb_t = 0.0f;
  CHECK(nv_camera_win_clamp_white_balance(99u, 5000.0f, 0.0f, &wb_k, &wb_t) == NV_MOD_INVALID_ARG);
  CHECK(nv_camera_win_clamp_white_balance(
            NV_HYBRID_CAMERA_WHITE_BALANCE_MODE_MANUAL, 0.0f, 0.0f, &wb_k, &wb_t) ==
        NV_MOD_INVALID_ARG);
  CHECK(nv_camera_win_clamp_white_balance(
            NV_HYBRID_CAMERA_WHITE_BALANCE_MODE_MANUAL, 500.0f, -999.0f, &wb_k, &wb_t) ==
        NV_MOD_OK);
  CHECK(wb_k == (float)NV_CAMERA_MIN_WB_TEMPERATURE_K &&
        wb_t == -(float)NV_CAMERA_MAX_WB_TINT_ABS);
  CHECK(nv_camera_win_clamp_white_balance(
            NV_HYBRID_CAMERA_WHITE_BALANCE_MODE_MANUAL, 25000.0f, 999.0f, &wb_k, &wb_t) ==
        NV_MOD_OK);
  CHECK(wb_k == (float)NV_CAMERA_MAX_WB_TEMPERATURE_K &&
        wb_t == (float)NV_CAMERA_MAX_WB_TINT_ABS);

  /* Unit-to-range DirectShow stepped mapping */
  CHECK(nv_camera_win_map_unit_to_range(0.0, 100, 400, 10) == 100);
  CHECK(nv_camera_win_map_unit_to_range(1.0, 100, 400, 10) == 400);
  CHECK(nv_camera_win_map_unit_to_range(0.5, 100, 400, 10) == 250);
  CHECK(nv_camera_win_map_unit_to_range(0.51, 100, 400, 50) == 250);
  CHECK(nv_camera_win_map_unit_to_range(-2.0, -10, 10, 1) == -10);
  CHECK(nv_camera_win_map_unit_to_range(2.0, -10, 10, 1) == 10);
}

static void test_pts_pause_resume_accounting(void) {
  NvCamWinPtsState pts;
  nv_camera_win_pts_init(&pts);
  CHECK(nv_camera_win_pts_duration_ms(&pts) == 0u);

  /* 30 fps frames (333333 100ns ticks ~= 33.33ms). */
  int64_t adj = 0;
  CHECK(nv_camera_win_pts_adjust_video(&pts, 1000000LL, &adj) && adj == 1000000LL);
  CHECK(nv_camera_win_pts_adjust_video(&pts, 1333333LL, &adj) && adj == 1333333LL);
  CHECK(nv_camera_win_pts_adjust_video(&pts, 1666666LL, &adj) && adj == 1666666LL);

  /* Pause for 5 seconds (50,000,000 100ns ticks). Frames during pause are dropped. */
  nv_camera_win_pts_pause(&pts);
  CHECK(!nv_camera_win_pts_adjust_video(&pts, 20000000LL, &adj));
  CHECK(!nv_camera_win_pts_adjust_audio(&pts, 20000000LL, &adj));

  /* Resume at raw PTS = 51,666,666 (5 seconds later). Adjusted PTS must continue seamlessly! */
  nv_camera_win_pts_resume(&pts);
  /* Audio before first post-resume video frame is held back until pause_offset is updated. */
  CHECK(!nv_camera_win_pts_adjust_audio(&pts, 51600000LL, &adj));

  CHECK(nv_camera_win_pts_adjust_video(&pts, 51666666LL, &adj));
  CHECK(adj == 1999999LL); /* 1666666 + 333333 step */

  /* Audio at raw 51,700,000 maps to adjusted 2,033,333 (after start_adj 1,000,000). */
  int64_t a_adj = 0;
  CHECK(nv_camera_win_pts_adjust_audio(&pts, 51700000LL, &a_adj) && a_adj == 2033333LL);
  /* Duplicate/non-monotonic audio PTS rejected. */
  CHECK(!nv_camera_win_pts_adjust_audio(&pts, 51700000LL, &a_adj));

  /* Out-of-order video frame is bumped monotonically instead of going backwards. */
  CHECK(nv_camera_win_pts_adjust_video(&pts, 51000000LL, &adj) && adj > 1999999LL);

  /* Total duration excludes the 5-second pause (~5 frames * 33.3ms ~= 166ms). */
  const uint64_t dur = nv_camera_win_pts_duration_ms(&pts);
  CHECK(dur >= 160u && dur <= 175u);
}

static void test_checked_disk_space_sentinel_and_policy(void) {
  bool disk_full = false;
  /* 0 bytes free with query_ok=true MUST trigger DISK_FULL (never treated as error sentinel!). */
  CHECK(nv_camera_win_disk_can_start(true, 0u, 0u, &disk_full) == NV_MOD_IO_ERROR);
  CHECK(disk_full);

  /* Failed OS query (query_ok=false, avail=0) must NOT falsely report DISK_FULL. */
  CHECK(nv_camera_win_disk_can_start(false, 0u, 0u, &disk_full) == NV_MOD_OK);
  CHECK(!disk_full);

  /* Exact policy boundary at NV_CAMERA_MIN_START_DISK_BYTES. */
  CHECK(nv_camera_win_disk_can_start(
            true, (uint64_t)NV_CAMERA_MIN_START_DISK_BYTES - 1u, 0u, &disk_full) ==
        NV_MOD_IO_ERROR);
  CHECK(disk_full);
  CHECK(nv_camera_win_disk_can_start(
            true, (uint64_t)NV_CAMERA_MIN_START_DISK_BYTES, 0u, &disk_full) == NV_MOD_OK);
  CHECK(!disk_full);

  /* Runtime stop policy: 0 bytes free with query_ok=true => LOW_SPACE. */
  CHECK(nv_camera_win_disk_should_stop(true, 0u, 0u, 1024u, 0u) == NV_CAM_WIN_BUDGET_LOW_SPACE);
  CHECK(nv_camera_win_disk_should_stop(false, 0u, 0u, 1024u, 0u) == NV_CAM_WIN_BUDGET_OK);
  CHECK(nv_camera_win_disk_should_stop(
            true, (uint64_t)NV_CAMERA_MIN_STOP_DISK_BYTES - 1u, 0u, 1024u, 0u) ==
        NV_CAM_WIN_BUDGET_LOW_SPACE);
  CHECK(nv_camera_win_disk_should_stop(
            true, (uint64_t)NV_CAMERA_MIN_STOP_DISK_BYTES, 0u, 1024u, 0u) ==
        NV_CAM_WIN_BUDGET_OK);
  CHECK(nv_camera_win_disk_should_stop(
            true, (uint64_t)NV_CAMERA_MIN_STOP_DISK_BYTES, 0u, 5000u, 5000u) ==
        NV_CAM_WIN_BUDGET_MAX_FILE_SIZE);
}

static void test_photo_paths_orientation_surface_and_ops_abi(void) {
  char main_buf[256];
  char raw_buf[256];

  nv_camera_win_resolve_photo_paths(
      "", "C:\\Temp\\", "shot-1", NV_HYBRID_PHOTO_CAPTURE_FORMAT_JPEG,
      main_buf, sizeof(main_buf), raw_buf, sizeof(raw_buf));
  CHECK(strcmp(main_buf, "C:\\Temp\\shot-1.jpg") == 0 && raw_buf[0] == '\0');

  nv_camera_win_resolve_photo_paths(
      "C:\\Captures\\frame.jpg", NULL, NULL, NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG,
      main_buf, sizeof(main_buf), raw_buf, sizeof(raw_buf));
  CHECK(strcmp(main_buf, "C:\\Captures\\frame.jpg") == 0 &&
        strcmp(raw_buf, "C:\\Captures\\frame.dng") == 0);

  nv_camera_win_resolve_photo_paths(
      "C:\\Captures\\frame.DNG", NULL, NULL, NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG,
      main_buf, sizeof(main_buf), raw_buf, sizeof(raw_buf));
  CHECK(strcmp(main_buf, "C:\\Captures\\frame.jpg") == 0 &&
        strcmp(raw_buf, "C:\\Captures\\frame.DNG") == 0);

  nv_camera_win_resolve_photo_paths(
      "C:\\Captures\\noext", NULL, NULL, NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG,
      main_buf, sizeof(main_buf), raw_buf, sizeof(raw_buf));
  CHECK(strcmp(main_buf, "C:\\Captures\\noext.jpg") == 0 &&
        strcmp(raw_buf, "C:\\Captures\\noext.dng") == 0);

  CHECK(nv_camera_win_exif_orientation_deg(1u) == 0u);
  CHECK(nv_camera_win_exif_orientation_deg(3u) == 180u);
  CHECK(nv_camera_win_exif_orientation_deg(6u) == 90u);
  CHECK(nv_camera_win_exif_orientation_deg(8u) == 270u);

  /* BGRA8 -> 24-bpp BGR packing (with padded source stride and bounds checks). */
  const uint8_t src_bgra[2 * 12] = {
      10, 20, 30, 255, 40, 50, 60, 128, 99, 99, 99, 99,
      70, 80, 90, 64,  11, 22, 33, 0,   88, 88, 88, 88,
  };
  uint8_t dst_bgr[2 * 6];
  memset(dst_bgr, 0xCC, sizeof(dst_bgr));
  CHECK(!nv_camera_win_bgra_to_bgr24(src_bgra, 2u, 2u, 4u, dst_bgr, sizeof(dst_bgr)));
  CHECK(!nv_camera_win_bgra_to_bgr24(src_bgra, 2u, 2u, 12u, dst_bgr, sizeof(dst_bgr) - 1u));
  CHECK(nv_camera_win_bgra_to_bgr24(src_bgra, 2u, 2u, 12u, dst_bgr, sizeof(dst_bgr)));
  const uint8_t expected_bgr[12] = {10, 20, 30, 40, 50, 60, 70, 80, 90, 11, 22, 33};
  CHECK(memcmp(dst_bgr, expected_bgr, sizeof(expected_bgr)) == 0);

  const NvSurfaceToken null_dirty = {0u, 99u};
  const NvSurfaceToken null_clean = nv_camera_win_surface_canonical(null_dirty);
  CHECK(null_clean.surface_id == 0u && null_clean.reload_gen == 0u);
  const NvSurfaceToken s1g1 = {1u, 1u};
  const NvSurfaceToken s1g2 = {1u, 2u};
  const NvSurfaceToken s2g1 = {2u, 1u};
  CHECK(nv_camera_win_surface_allows(s1g1, s1g1));
  CHECK(!nv_camera_win_surface_allows(s1g2, s1g1));
  CHECK(!nv_camera_win_surface_allows(s2g1, s1g1));
  CHECK(nv_camera_win_surface_allows(null_clean, s1g1));
  CHECK(nv_camera_win_surface_allows(s1g1, null_clean));

  NvModCameraHostOps ops;
  memset(&ops, 0x5A, sizeof(ops));
  int dummy_ctx = 42;
  nv_camera_win_init_test_ops(&ops, &dummy_ctx);
  CHECK(ops.abi_version == NV_DIRECT_ABI_VERSION);
  CHECK(ops.struct_size == (uint32_t)sizeof(NvModCameraHostOps));
  CHECK(ops.interface_id == NV_MOD_CAMERA_SERVICE_ID);
  CHECK(ops.reserved == NV_DIRECT_OPS_FLAG_SURFACE_SCOPED);
  CHECK(ops.schema_hash == NV_MOD_CAMERA_SCHEMA_HASH);
  CHECK(ops.host_ctx == &dummy_ctx);
  CHECK(ops.take_snapshot == NULL);

  /* Snapshot quality normalization + snapshot stem path resolution. */
  CHECK(nv_camera_win_normalize_snapshot_quality(0u) ==
        (uint8_t)NV_CAMERA_DEFAULT_SNAPSHOT_QUALITY);
  CHECK(nv_camera_win_normalize_snapshot_quality(1u) == 1u);
  CHECK(nv_camera_win_normalize_snapshot_quality(85u) == 85u);
  CHECK(nv_camera_win_normalize_snapshot_quality(100u) == 100u);
  CHECK(nv_camera_win_normalize_snapshot_quality(101u) == 100u);
  CHECK(nv_camera_win_normalize_snapshot_quality(255u) == 100u);
  nv_camera_win_resolve_photo_paths(
      "", "C:\\Temp\\", "nv-snapshot-1", NV_HYBRID_PHOTO_CAPTURE_FORMAT_JPEG,
      main_buf, sizeof(main_buf), raw_buf, sizeof(raw_buf));
  CHECK(strcmp(main_buf, "C:\\Temp\\nv-snapshot-1.jpg") == 0 && raw_buf[0] == '\0');
  /* Policy barcode defaults single-sourced from `nv_camera_policy.generated.h`. */
  CHECK(NV_CAMERA_DEFAULT_BARCODE_THROTTLE_MS == 250u);
  CHECK(NV_CAMERA_MAX_BARCODE_VALUE_BYTES == 8192u);
  CHECK(NV_MOD_CAMERA_EVENT_BARCODE_DETECTED == 8u);
}

int main(void) {
  test_fourcc_and_format_negotiation();
  test_exponential_zoom_ramp();
  test_3a_clamping_and_unit_mapping();
  test_pts_pause_resume_accounting();
  test_checked_disk_space_sentinel_and_policy();
  test_photo_paths_orientation_surface_and_ops_abi();
  puts("nv_camera_win_logic_test: ALL PASSED");
  return 0;
}
