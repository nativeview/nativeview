/* 100% portable C11 Windows camera policy, format negotiation, zoom-ramp math, 3A clamping,
 * pause/resume PTS offset accounting, checked disk-space policy, and photo path resolution.
 * ZERO `<windows.h>` dependency — compiled and tested directly on macOS, Linux, and Windows. */
#include "nv/camera/windows/core.h"

#include <nv/camera/CameraHybridWire.generated.h>
#include <nv/host/xxh64.h>

#ifdef __has_include
#if __has_include(<nv/camera/nv_camera_policy.generated.h>)
#include <nv/camera/nv_camera_policy.generated.h>
#else
#include "../cxx/include/nv/camera/nv_camera_policy.generated.h"
#endif
#else
#include <nv/camera/nv_camera_policy.generated.h>
#endif

#include <ctype.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const int64_t kNvWinDefaultFrameStep100ns = 333333LL; /* ~30 fps in 100ns MF ticks */
static const int64_t kNvWinMinFrameStep100ns = 10000LL;      /* 1 ms minimum monotonic bump */
static const int64_t kNvWinMaxNormalDelta100ns = 10000000LL; /* 1 s cap for delta tracking */

bool nv_camera_win_fourcc_to_pixel_format(
    uint32_t fourcc, NvHybridCameraPixelFormatKind* out_kind) {
  if (out_kind == NULL) return false;
  switch (fourcc) {
    case NV_WIN_CAM_FCC_NV12:
    case NV_WIN_CAM_FCC_YUY2:
    case NV_WIN_CAM_FCC_MJPG:
      *out_kind = NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12;
      return true;
    case NV_WIN_CAM_FCC_P010:
      *out_kind = NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_P010;
      return true;
    case NV_WIN_CAM_FCC_BGRA:
      *out_kind = NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_BGRA8;
      return true;
    case NV_WIN_CAM_FCC_RGBA:
      *out_kind = NV_HYBRID_CAMERA_PIXEL_FORMAT_KIND_RGBA8;
      return true;
    default:
      return false;
  }
}

uint32_t nv_camera_win_fourcc_native_rank(uint32_t fourcc, bool want_hdr) {
  if (want_hdr) {
    switch (fourcc) {
      case NV_WIN_CAM_FCC_P010: return 60u;
      case NV_WIN_CAM_FCC_NV12: return 45u;
      case NV_WIN_CAM_FCC_BGRA: return 35u;
      case NV_WIN_CAM_FCC_RGBA: return 30u;
      case NV_WIN_CAM_FCC_YUY2: return 20u;
      case NV_WIN_CAM_FCC_MJPG: return 10u;
      default: return 0u;
    }
  }
  switch (fourcc) {
    case NV_WIN_CAM_FCC_NV12: return 60u;
    case NV_WIN_CAM_FCC_P010: return 50u;
    case NV_WIN_CAM_FCC_BGRA: return 45u;
    case NV_WIN_CAM_FCC_RGBA: return 40u;
    case NV_WIN_CAM_FCC_YUY2: return 30u;
    case NV_WIN_CAM_FCC_MJPG: return 15u;
    default: return 0u;
  }
}

uint32_t nv_camera_win_make_format_id(
    uint32_t width, uint32_t height, uint32_t fourcc, float fps) {
  const uint32_t fps_centis =
      (isfinite(fps) && fps > 0.0f && fps < 10000.0f) ? (uint32_t)lroundf(fps * 100.0f) : 3000u;
  const uint32_t words[4] = {width, height, fourcc, fps_centis};
  uint8_t buf[16];
  for (size_t i = 0u; i < 4u; ++i) {
    buf[i * 4u + 0u] = (uint8_t)(words[i] & 0xFFu);
    buf[i * 4u + 1u] = (uint8_t)((words[i] >> 8u) & 0xFFu);
    buf[i * 4u + 2u] = (uint8_t)((words[i] >> 16u) & 0xFFu);
    buf[i * 4u + 3u] = (uint8_t)((words[i] >> 24u) & 0xFFu);
  }
  const uint64_t digest = nv_xxh64(buf, sizeof(buf), 0u);
  const uint32_t folded = (uint32_t)(digest ^ (digest >> 32u));
  return folded != 0u ? folded : 1u;
}

static uint64_t nv_win_abs_diff_u64(uint64_t a, uint64_t b) {
  return a >= b ? (a - b) : (b - a);
}

static int nv_win_compare_fps(
    const NvCamWinFormatCandidate* a, const NvCamWinFormatCandidate* b, float tfps) {
  const bool a_valid = isfinite(a->max_fps) && a->max_fps > 0.0f;
  const bool b_valid = isfinite(b->max_fps) && b->max_fps > 0.0f;
  const float a_lo = (isfinite(a->min_fps) && a->min_fps > 0.0f) ? a->min_fps : a->max_fps;
  const float b_lo = (isfinite(b->min_fps) && b->min_fps > 0.0f) ? b->min_fps : b->max_fps;
  const bool a_ok = a_valid && tfps >= a_lo - 0.5f && tfps <= a->max_fps + 0.5f;
  const bool b_ok = b_valid && tfps >= b_lo - 0.5f && tfps <= b->max_fps + 0.5f;
  if (a_ok != b_ok) return a_ok ? 1 : -1;
  if (!a_ok && a_valid && b_valid) {
    const float a_diff = fabsf(a->max_fps - tfps);
    const float b_diff = fabsf(b->max_fps - tfps);
    if (a_diff != b_diff) return a_diff < b_diff ? 1 : -1;
  }
  return 0;
}

static int nv_win_compare_unconstrained(
    const NvCamWinFormatCandidate* a, const NvCamWinFormatCandidate* b,
    bool want_hdr, float tfps, bool has_max_photo, uint32_t max_pw, uint32_t max_ph) {
  if (want_hdr) {
    const bool a_hdr = a->is_hdr || a->fourcc == NV_WIN_CAM_FCC_P010;
    const bool b_hdr = b->is_hdr || b->fourcc == NV_WIN_CAM_FCC_P010;
    if (a_hdr != b_hdr) return a_hdr ? 1 : -1;
  }
  const int fcmp = nv_win_compare_fps(a, b, tfps);
  if (fcmp != 0) return fcmp;

  if (has_max_photo && max_pw > 0u && max_ph > 0u) {
    const bool a_fit = a->width <= max_pw && a->height <= max_ph;
    const bool b_fit = b->width <= max_pw && b->height <= max_ph;
    if (a_fit != b_fit) return a_fit ? 1 : -1;
  }

  const uint32_t a_rank = nv_camera_win_fourcc_native_rank(a->fourcc, want_hdr);
  const uint32_t b_rank = nv_camera_win_fourcc_native_rank(b->fourcc, want_hdr);
  if (a_rank != b_rank) return a_rank > b_rank ? 1 : -1;

  const uint64_t a_area = (uint64_t)a->width * (uint64_t)a->height;
  const uint64_t b_area = (uint64_t)b->width * (uint64_t)b->height;
  if (a_area != b_area) return a_area > b_area ? 1 : -1;

  const float a_max = isfinite(a->max_fps) ? a->max_fps : 0.0f;
  const float b_max = isfinite(b->max_fps) ? b->max_fps : 0.0f;
  if (a_max != b_max) return a_max > b_max ? 1 : -1;
  return 0;
}

size_t nv_camera_win_select_best_format(
    const NvCamWinFormatCandidate* candidates, size_t count, const NvCamWinFormatRequest* req) {
  if (candidates == NULL || count == 0u) return SIZE_MAX;
  if (req != NULL && req->has_format_id) {
    for (size_t i = 0u; i < count; ++i) {
      if (candidates[i].format_id == req->format_id) return i;
    }
    return SIZE_MAX;
  }

  const bool want_hdr = req != NULL && req->want_hdr;
  const float tfps =
      (req != NULL && isfinite(req->target_fps) && req->target_fps > 0.0f) ? req->target_fps : 30.0f;
  const bool has_target_res = (req != NULL && req->target_width > 0u && req->target_height > 0u);
  if (!has_target_res) {
    const bool has_max_photo = (req != NULL && req->has_max_photo_dims);
    const uint32_t max_pw = req != NULL ? req->max_photo_width : 0u;
    const uint32_t max_ph = req != NULL ? req->max_photo_height : 0u;
    size_t best = 0u;
    for (size_t i = 1u; i < count; ++i) {
      if (nv_win_compare_unconstrained(
              &candidates[i], &candidates[best], want_hdr, tfps, has_max_photo, max_pw, max_ph) > 0) {
        best = i;
      }
    }
    return best;
  }

  const uint32_t tw = req->target_width;
  const uint32_t th = req->target_height;
  const uint64_t target_area = (uint64_t)tw * (uint64_t)th;
  size_t best_idx = 0u;
  int64_t best_score = INT64_MIN;
  for (size_t i = 0u; i < count; ++i) {
    const NvCamWinFormatCandidate* c = &candidates[i];
    int64_t score = (int64_t)nv_camera_win_fourcc_native_rank(c->fourcc, want_hdr) * 1000LL;
    if (want_hdr && (c->is_hdr || c->fourcc == NV_WIN_CAM_FCC_P010)) {
      score += 500000LL;
    }
    const uint64_t area = (uint64_t)c->width * (uint64_t)c->height;
    const uint64_t area_err = nv_win_abs_diff_u64(area, target_area);
    const int64_t area_pen = (int64_t)(area_err / 1024u);
    score -= area_pen < 400000LL ? area_pen : 400000LL;
    if (c->width == tw && c->height == th) {
      score += 80000LL;
    }
    if (isfinite(c->max_fps) && c->max_fps > 0.0f) {
      const float lo = (isfinite(c->min_fps) && c->min_fps > 0.0f) ? c->min_fps : c->max_fps;
      if (tfps >= lo - 0.5f && tfps <= c->max_fps + 0.5f) {
        score += 40000LL;
      } else {
        const float diff = fabsf(c->max_fps - tfps);
        score -= (int64_t)(diff * 500.0f);
      }
    }
    if (score > best_score) {
      best_score = score;
      best_idx = i;
    }
  }
  return best_idx;
}

float nv_camera_win_zoom_ramp_step(
    float current_zoom, float target_zoom, float rate_pow2_per_sec, double dt_sec,
    float min_zoom, float max_zoom, bool* out_done) {
  if (out_done != NULL) *out_done = false;
  float lo = (isfinite(min_zoom) && min_zoom > 0.0f) ? min_zoom : 1.0f;
  float hi = (isfinite(max_zoom) && max_zoom >= lo) ? max_zoom : lo;
  float cur = isfinite(current_zoom) ? current_zoom : lo;
  if (cur < lo) cur = lo;
  if (cur > hi) cur = hi;
  float tgt = isfinite(target_zoom) ? target_zoom : cur;
  if (tgt < lo) tgt = lo;
  if (tgt > hi) tgt = hi;

  if (fabsf(tgt - cur) <= 1e-4f) {
    if (out_done != NULL) *out_done = true;
    return tgt;
  }
  if (!isfinite(dt_sec) || dt_sec <= 0.0) {
    return cur;
  }

  const float min_rate = (float)NV_CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS / 10.0f;
  const float max_rate = (float)NV_CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS / 10.0f;
  float rate = isfinite(rate_pow2_per_sec) ? rate_pow2_per_sec : min_rate;
  if (rate < min_rate) rate = min_rate;
  if (rate > max_rate) rate = max_rate;

  const double sign = (tgt > cur) ? 1.0 : -1.0;
  const double next_d = (double)cur * pow(2.0, sign * (double)rate * dt_sec);
  float next = (float)next_d;
  if (!isfinite(next)) next = tgt;

  if ((sign > 0.0 && next >= tgt) || (sign < 0.0 && next <= tgt)) {
    next = tgt;
    if (out_done != NULL) *out_done = true;
  }
  if (next < lo) next = lo;
  if (next > hi) next = hi;
  return next;
}

int32_t nv_camera_win_clamp_manual_exposure(
    float iso, uint64_t duration_ns, float min_iso, float max_iso,
    uint64_t min_duration_ns, uint64_t max_duration_ns, float* out_iso, uint64_t* out_duration_ns) {
  if (!isfinite(iso) || iso <= 0.0f || duration_ns == 0u ||
      out_iso == NULL || out_duration_ns == NULL) {
    return NV_MOD_INVALID_ARG;
  }
  const float lo_iso = (isfinite(min_iso) && min_iso > 0.0f) ? min_iso : 1.0f;
  const float hi_iso = (isfinite(max_iso) && max_iso >= lo_iso) ? max_iso : lo_iso;
  const uint64_t lo_dur = min_duration_ns > 0u ? min_duration_ns : 1u;
  const uint64_t hi_dur = max_duration_ns >= lo_dur ? max_duration_ns : lo_dur;

  float c_iso = iso;
  if (c_iso < lo_iso) c_iso = lo_iso;
  if (c_iso > hi_iso) c_iso = hi_iso;
  uint64_t c_dur = duration_ns;
  if (c_dur < lo_dur) c_dur = lo_dur;
  if (c_dur > hi_dur) c_dur = hi_dur;

  *out_iso = c_iso;
  *out_duration_ns = c_dur;
  return NV_MOD_OK;
}

int32_t nv_camera_win_clamp_white_balance(
    NvHybridCameraWhiteBalanceMode mode,
    float temperature_k,
    float tint,
    float* out_temperature_k,
    float* out_tint) {
  if (!nv_hybrid_camera_is_valid_camera_white_balance_mode(mode) ||
      !isfinite(temperature_k) || !isfinite(tint) ||
      out_temperature_k == NULL || out_tint == NULL) {
    return NV_MOD_INVALID_ARG;
  }
  if (mode == NV_HYBRID_CAMERA_WHITE_BALANCE_MODE_MANUAL && temperature_k <= 0.0f) {
    return NV_MOD_INVALID_ARG;
  }
  const float min_k = (float)NV_CAMERA_MIN_WB_TEMPERATURE_K;
  const float max_k = (float)NV_CAMERA_MAX_WB_TEMPERATURE_K;
  const float max_t = (float)NV_CAMERA_MAX_WB_TINT_ABS;
  float k = temperature_k < min_k ? min_k : (temperature_k > max_k ? max_k : temperature_k);
  float t = tint < -max_t ? -max_t : (tint > max_t ? max_t : tint);
  *out_temperature_k = k;
  *out_tint = t;
  return NV_MOD_OK;
}

int32_t nv_camera_win_map_unit_to_range(
    double unit_val,
    int32_t range_min,
    int32_t range_max,
    int32_t step) {
  if (range_max <= range_min) return range_min;
  double u = isfinite(unit_val) ? unit_val : 0.0;
  if (u < 0.0) u = 0.0;
  if (u > 1.0) u = 1.0;
  const double span = (double)range_max - (double)range_min;
  double raw = (double)range_min + u * span;
  if (step > 1) {
    const double steps = floor(((raw - (double)range_min) / (double)step) + 0.5);
    raw = (double)range_min + steps * (double)step;
  } else {
    raw = floor(raw + 0.5);
  }
  if (raw < (double)range_min) raw = (double)range_min;
  if (raw > (double)range_max) raw = (double)range_max;
  return (int32_t)raw;
}

void nv_camera_win_pts_init(NvCamWinPtsState* state) {
  if (state == NULL) return;
  memset(state, 0, sizeof(*state));
}

void nv_camera_win_pts_pause(NvCamWinPtsState* state) {
  if (state == NULL) return;
  if (!state->paused) {
    state->paused = true;
    state->needs_resume_offset = true;
  }
}

void nv_camera_win_pts_resume(NvCamWinPtsState* state) {
  if (state == NULL) return;
  state->paused = false;
}

bool nv_camera_win_pts_adjust_video(
    NvCamWinPtsState* state,
    int64_t raw_pts_100ns,
    int64_t* out_adj_100ns) {
  if (state == NULL || out_adj_100ns == NULL || state->paused) return false;
  if (state->needs_resume_offset) {
    if (state->started) {
      const int64_t step =
          state->last_delta_100ns > 0 ? state->last_delta_100ns : kNvWinDefaultFrameStep100ns;
      const int64_t expected_next = state->last_raw_100ns + step;
      const int64_t gap = raw_pts_100ns - expected_next;
      if (gap > 0) {
        state->pause_offset_100ns += gap;
      }
    }
    state->needs_resume_offset = false;
  }

  int64_t adj = raw_pts_100ns - state->pause_offset_100ns;
  if (!state->started) {
    state->started = true;
    state->start_adj_100ns = adj;
  } else if (adj <= state->last_adj_100ns) {
    const int64_t bump =
        state->last_delta_100ns > 0 ? state->last_delta_100ns : kNvWinMinFrameStep100ns;
    adj = state->last_adj_100ns + bump;
    state->pause_offset_100ns = raw_pts_100ns - adj;
  } else {
    const int64_t delta = adj - state->last_adj_100ns;
    if (delta > 0 && delta < kNvWinMaxNormalDelta100ns) {
      state->last_delta_100ns = delta;
    }
  }

  state->last_raw_100ns = raw_pts_100ns;
  state->last_adj_100ns = adj;
  state->video_frames += 1u;
  *out_adj_100ns = adj;
  return true;
}

bool nv_camera_win_pts_adjust_audio(
    NvCamWinPtsState* state,
    int64_t raw_pts_100ns,
    int64_t* out_adj_100ns) {
  if (state == NULL || out_adj_100ns == NULL ||
      state->paused || !state->started || state->needs_resume_offset) {
    return false;
  }
  const int64_t adj = raw_pts_100ns - state->pause_offset_100ns;
  if (adj < state->start_adj_100ns) return false;
  if (state->has_audio_pts && adj <= state->last_audio_adj_100ns) return false;
  state->last_audio_adj_100ns = adj;
  state->has_audio_pts = true;
  *out_adj_100ns = adj;
  return true;
}

uint64_t nv_camera_win_pts_duration_ms(const NvCamWinPtsState* state) {
  if (state == NULL || !state->started || state->video_frames == 0u) return 0u;
  int64_t span = state->last_adj_100ns - state->start_adj_100ns;
  if (span < 0) span = 0;
  const int64_t step =
      state->last_delta_100ns > 0 ? state->last_delta_100ns : kNvWinDefaultFrameStep100ns;
  return (uint64_t)((span + step) / 10000LL);
}

int32_t nv_camera_win_disk_can_start(
    bool query_ok,
    uint64_t avail_bytes,
    uint64_t min_start_bytes,
    bool* out_disk_full) {
  if (out_disk_full != NULL) *out_disk_full = false;
  if (!query_ok) return NV_MOD_OK;
  const uint64_t threshold =
      min_start_bytes > 0u ? min_start_bytes : (uint64_t)NV_CAMERA_MIN_START_DISK_BYTES;
  if (avail_bytes < threshold) {
    if (out_disk_full != NULL) *out_disk_full = true;
    return NV_MOD_IO_ERROR;
  }
  return NV_MOD_OK;
}

NvCamWinRecordBudgetAction nv_camera_win_disk_should_stop(
    bool query_ok,
    uint64_t avail_bytes,
    uint64_t min_stop_bytes,
    uint64_t bytes_written,
    uint64_t max_file_size_bytes) {
  const uint64_t threshold =
      min_stop_bytes > 0u ? min_stop_bytes : (uint64_t)NV_CAMERA_MIN_STOP_DISK_BYTES;
  if (query_ok && avail_bytes < threshold) {
    return NV_CAM_WIN_BUDGET_LOW_SPACE;
  }
  if (max_file_size_bytes > 0u && bytes_written >= max_file_size_bytes) {
    return NV_CAM_WIN_BUDGET_MAX_FILE_SIZE;
  }
  return NV_CAM_WIN_BUDGET_OK;
}

static const char* nv_win_find_ext_dot(const char* path) {
  const char* dot = NULL;
  for (const char* p = path; *p != '\0'; ++p) {
    if (*p == '/' || *p == '\\') {
      dot = NULL;
    } else if (*p == '.') {
      dot = p;
    }
  }
  return dot;
}

static bool nv_win_ext_eq_ci(const char* dot, const char* ext) {
  if (dot == NULL || ext == NULL) return false;
  ++dot;
  while (*dot != '\0' && *ext != '\0') {
    if (tolower((unsigned char)*dot) != tolower((unsigned char)*ext)) return false;
    ++dot;
    ++ext;
  }
  return *dot == '\0' && *ext == '\0';
}

void nv_camera_win_resolve_photo_paths(
    const char* requested_path_utf8,
    const char* temp_dir_utf8,
    const char* unique_stem_utf8,
    NvHybridPhotoCaptureFormat format,
    char* out_main_buf,
    size_t out_main_cap,
    char* out_raw_buf,
    size_t out_raw_cap) {
  if (out_main_buf != NULL && out_main_cap > 0u) out_main_buf[0] = '\0';
  if (out_raw_buf != NULL && out_raw_cap > 0u) out_raw_buf[0] = '\0';

  const bool is_raw_only =
      (format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_DNG ||
       format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_APPLE_PRO_RAW);
  const bool is_raw_plus_jpeg = (format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG);
  const char* main_ext = (format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_HEIF) ? "heic" : "jpg";

  if (requested_path_utf8 == NULL || requested_path_utf8[0] == '\0') {
    const char* dir = (temp_dir_utf8 != NULL && temp_dir_utf8[0] != '\0') ? temp_dir_utf8 : ".";
    const char* stem =
        (unique_stem_utf8 != NULL && unique_stem_utf8[0] != '\0') ? unique_stem_utf8 : "nv-photo";
    const size_t dlen = strlen(dir);
    const char last = dlen > 0u ? dir[dlen - 1u] : '\0';
    const char* sep = (last == '/' || last == '\\') ? "" : "/";
    if (is_raw_only) {
      if (out_main_buf != NULL && out_main_cap > 0u) {
        (void)snprintf(out_main_buf, out_main_cap, "%s%s%s.dng", dir, sep, stem);
      }
      if (out_raw_buf != NULL && out_raw_cap > 0u) {
        (void)snprintf(out_raw_buf, out_raw_cap, "%s%s%s.dng", dir, sep, stem);
      }
    } else if (is_raw_plus_jpeg) {
      if (out_main_buf != NULL && out_main_cap > 0u) {
        (void)snprintf(out_main_buf, out_main_cap, "%s%s%s.jpg", dir, sep, stem);
      }
      if (out_raw_buf != NULL && out_raw_cap > 0u) {
        (void)snprintf(out_raw_buf, out_raw_cap, "%s%s%s.dng", dir, sep, stem);
      }
    } else {
      if (out_main_buf != NULL && out_main_cap > 0u) {
        (void)snprintf(out_main_buf, out_main_cap, "%s%s%s.%s", dir, sep, stem, main_ext);
      }
    }
    return;
  }

  if (is_raw_only) {
    if (out_main_buf != NULL && out_main_cap > 0u) {
      (void)snprintf(out_main_buf, out_main_cap, "%s", requested_path_utf8);
    }
    if (out_raw_buf != NULL && out_raw_cap > 0u) {
      (void)snprintf(out_raw_buf, out_raw_cap, "%s", requested_path_utf8);
    }
    return;
  }

  if (is_raw_plus_jpeg) {
    const char* dot = nv_win_find_ext_dot(requested_path_utf8);
    if (dot == NULL) {
      if (out_main_buf != NULL && out_main_cap > 0u) {
        (void)snprintf(out_main_buf, out_main_cap, "%s.jpg", requested_path_utf8);
      }
      if (out_raw_buf != NULL && out_raw_cap > 0u) {
        (void)snprintf(out_raw_buf, out_raw_cap, "%s.dng", requested_path_utf8);
      }
    } else if (nv_win_ext_eq_ci(dot, "dng")) {
      const size_t stem_len = (size_t)(dot - requested_path_utf8);
      if (out_main_buf != NULL && out_main_cap > 0u) {
        (void)snprintf(out_main_buf, out_main_cap, "%.*s.jpg", (int)stem_len, requested_path_utf8);
      }
      if (out_raw_buf != NULL && out_raw_cap > 0u) {
        (void)snprintf(out_raw_buf, out_raw_cap, "%s", requested_path_utf8);
      }
    } else {
      const size_t stem_len = (size_t)(dot - requested_path_utf8);
      if (out_main_buf != NULL && out_main_cap > 0u) {
        (void)snprintf(out_main_buf, out_main_cap, "%s", requested_path_utf8);
      }
      if (out_raw_buf != NULL && out_raw_cap > 0u) {
        (void)snprintf(out_raw_buf, out_raw_cap, "%.*s.dng", (int)stem_len, requested_path_utf8);
      }
    }
    return;
  }

  if (out_main_buf != NULL && out_main_cap > 0u) {
    (void)snprintf(out_main_buf, out_main_cap, "%s", requested_path_utf8);
  }
}

uint8_t nv_camera_win_normalize_snapshot_quality(uint8_t quality) {
  if (quality == 0u) return (uint8_t)NV_CAMERA_DEFAULT_SNAPSHOT_QUALITY;
  if (quality > 100u) return (uint8_t)100u;
  return quality;
}

uint16_t nv_camera_win_exif_orientation_deg(uint16_t exif_tag) {
  if (exif_tag == 3u || exif_tag == 4u) return 180u;
  if (exif_tag == 5u || exif_tag == 6u) return 90u;
  if (exif_tag == 7u || exif_tag == 8u) return 270u;
  return 0u;
}

bool nv_camera_win_bgra_to_bgr24(
    const uint8_t* src_bgra,
    uint32_t width,
    uint32_t height,
    uint32_t src_stride_bytes,
    uint8_t* dst_bgr24,
    size_t dst_cap_bytes) {
  if (src_bgra == NULL || dst_bgr24 == NULL || width == 0u || height == 0u) return false;
  if ((uint64_t)width * 4ULL > (uint64_t)src_stride_bytes) return false;
  const uint64_t dst_row = (uint64_t)width * 3ULL;
  const uint64_t dst_total = dst_row * (uint64_t)height;
  if (dst_total > (uint64_t)dst_cap_bytes) return false;
  for (uint32_t y = 0u; y < height; ++y) {
    const uint8_t* srow = src_bgra + (size_t)y * (size_t)src_stride_bytes;
    uint8_t* drow = dst_bgr24 + (size_t)y * (size_t)dst_row;
    for (uint32_t x = 0u; x < width; ++x) {
      drow[x * 3u + 0u] = srow[x * 4u + 0u];
      drow[x * 3u + 1u] = srow[x * 4u + 1u];
      drow[x * 3u + 2u] = srow[x * 4u + 2u];
    }
  }
  return true;
}

bool nv_camera_win_flip_rows_into(
    const uint8_t* scan0,
    ptrdiff_t src_pitch_bytes,
    uint32_t row_bytes,
    uint32_t height,
    uint8_t* dst,
    size_t dst_cap) {
  if (scan0 == NULL || dst == NULL || row_bytes == 0u || height == 0u || src_pitch_bytes == 0) {
    return false;
  }
  const uint64_t abs_pitch = src_pitch_bytes < 0
      ? (uint64_t)(-(src_pitch_bytes + 1)) + 1ULL : (uint64_t)src_pitch_bytes;
  if (abs_pitch < (uint64_t)row_bytes) return false;
  const uint64_t total = (uint64_t)row_bytes * (uint64_t)height;
  if (total > (uint64_t)dst_cap) return false;
  for (uint32_t y = 0u; y < height; ++y) {
    memcpy(dst + (size_t)y * (size_t)row_bytes,
           scan0 + (ptrdiff_t)y * src_pitch_bytes, (size_t)row_bytes);
  }
  return true;
}

uint8_t* nv_camera_win_ensure_scratch_buf(
    uint8_t** buf_ptr, size_t* cap_ptr, size_t needed_bytes) {
  if (buf_ptr == NULL || cap_ptr == NULL || needed_bytes == 0u) return NULL;
  if (*buf_ptr != NULL && *cap_ptr >= needed_bytes) return *buf_ptr;
  uint8_t* next = (uint8_t*)realloc(*buf_ptr, needed_bytes);
  if (next == NULL) return NULL;
  *buf_ptr = next;
  *cap_ptr = needed_bytes;
  return next;
}

NvSurfaceToken nv_camera_win_surface_canonical(NvSurfaceToken surface) {
  if (surface.surface_id == 0u) {
    surface.reload_gen = 0u;
  }
  return surface;
}

bool nv_camera_win_surface_allows(NvSurfaceToken caller, NvSurfaceToken owner) {
  caller = nv_camera_win_surface_canonical(caller);
  owner = nv_camera_win_surface_canonical(owner);
  if (caller.surface_id == 0u || owner.surface_id == 0u) return true;
  return caller.surface_id == owner.surface_id && caller.reload_gen == owner.reload_gen;
}

void nv_camera_win_init_test_ops(NvModCameraHostOps* out_ops, void* host_ctx) {
  if (out_ops == NULL) return;
  nv_mod_camera_init_host_ops(out_ops, host_ctx);
}
