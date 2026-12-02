/* 100% portable C11 policy math for the Linux camera core: exponential zoom-ramp stepping,
 * manual 3A & white-balance clamping against single-source `nve_camera_policy.generated.h`,
 * pause/resume PTS offset tracking, and checked `statvfs` disk-space preflight/auto-stop. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_logic.h"

#include <nve/camera/nve_camera_policy.generated.h>

#include <limits.h>
#include <math.h>
#include <string.h>
#include <sys/statvfs.h>

static const int64_t kNveLinuxDefaultFrameStepNs = 33333333LL; /* 30 fps fallback step */
static const int64_t kNveLinuxMaxDeltaNs = 1000000000LL;       /* 1 s delta cap */

int32_t nve_cam_linux_clamp_zoom_ramp_params(
    float target_zoom,
    float rate,
    float min_zoom,
    float max_zoom,
    float* out_zoom,
    float* out_rate) {
  if (!isfinite(target_zoom) || target_zoom <= 0.0f || !isfinite(rate) || rate <= 0.0f) {
    return NVE_MOD_INVALID_ARG;
  }
  const float lo_z = (isfinite(min_zoom) && min_zoom > 0.0f) ? min_zoom : 1.0f;
  const float hi_z = (isfinite(max_zoom) && max_zoom >= lo_z) ? max_zoom : lo_z;
  float cz = target_zoom < lo_z ? lo_z : (target_zoom > hi_z ? hi_z : target_zoom);

  const float min_rate = (float)NVE_CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS / 10.0f;
  const float max_rate = (float)NVE_CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS / 10.0f;
  float cr = rate < min_rate ? min_rate : (rate > max_rate ? max_rate : rate);

  if (out_zoom != NULL) *out_zoom = cz;
  if (out_rate != NULL) *out_rate = cr;
  return NVE_MOD_OK;
}

bool nve_cam_linux_zoom_ramp_step(
    double cur_zoom,
    double target_zoom,
    double rate,
    double dt_sec,
    double min_zoom,
    double max_zoom,
    double* out_next_zoom,
    bool* out_done) {
  if (!isfinite(cur_zoom) || cur_zoom <= 0.0 || !isfinite(target_zoom) || target_zoom <= 0.0 ||
      !isfinite(rate) || rate <= 0.0 || !isfinite(dt_sec) || dt_sec < 0.0) {
    return false;
  }
  const double lo_z = (isfinite(min_zoom) && min_zoom > 0.0) ? min_zoom : 1.0;
  const double hi_z = (isfinite(max_zoom) && max_zoom >= lo_z) ? max_zoom : lo_z;
  const double tgt = target_zoom < lo_z ? lo_z : (target_zoom > hi_z ? hi_z : target_zoom);
  const double cur = cur_zoom < lo_z ? lo_z : (cur_zoom > hi_z ? hi_z : cur_zoom);

  const double min_rate = (double)NVE_CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS / 10.0;
  const double max_rate = (double)NVE_CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS / 10.0;
  const double clamped_rate = rate < min_rate ? min_rate : (rate > max_rate ? max_rate : rate);

  if (fabs(tgt - cur) <= 1e-4) {
    if (out_next_zoom != NULL) *out_next_zoom = tgt;
    if (out_done != NULL) *out_done = true;
    return true;
  }

  const double sign = (tgt > cur) ? 1.0 : -1.0;
  double next = cur * pow(2.0, sign * clamped_rate * dt_sec);
  bool done = false;
  if ((sign > 0.0 && next >= tgt) || (sign < 0.0 && next <= tgt)) {
    next = tgt;
    done = true;
  }
  if (next < lo_z) next = lo_z;
  if (next > hi_z) next = hi_z;
  if (out_next_zoom != NULL) *out_next_zoom = next;
  if (out_done != NULL) *out_done = done;
  return true;
}

int32_t nve_cam_linux_validate_manual_exposure(
    float iso,
    uint64_t duration_ns,
    bool supports_manual_3a,
    float min_iso,
    float max_iso,
    uint64_t min_dur_ns,
    uint64_t max_dur_ns,
    float* out_iso,
    uint64_t* out_dur_ns) {
  if (!isfinite(iso) || iso <= 0.0f || duration_ns == 0u) return NVE_MOD_INVALID_ARG;
  if (!supports_manual_3a) return NVE_MOD_UNSUPPORTED;

  const float lo_iso = (isfinite(min_iso) && min_iso > 0.0f) ? min_iso : 1.0f;
  const float hi_iso = (isfinite(max_iso) && max_iso >= lo_iso) ? max_iso : lo_iso;
  const float c_iso = iso < lo_iso ? lo_iso : (iso > hi_iso ? hi_iso : iso);

  const uint64_t lo_dur = min_dur_ns > 0u ? min_dur_ns : 1u;
  const uint64_t hi_dur = max_dur_ns >= lo_dur ? max_dur_ns : lo_dur;
  const uint64_t c_dur =
      duration_ns < lo_dur ? lo_dur : (duration_ns > hi_dur ? hi_dur : duration_ns);

  if (out_iso != NULL) *out_iso = c_iso;
  if (out_dur_ns != NULL) *out_dur_ns = c_dur;
  return NVE_MOD_OK;
}

int32_t nve_cam_linux_validate_white_balance(
    NveHybridCameraWhiteBalanceMode mode,
    float temperature_k,
    float tint,
    bool supports_wb_gains,
    float* out_temperature_k,
    float* out_tint) {
  if (!nve_hybrid_camera_is_valid_camera_white_balance_mode(mode) ||
      !isfinite(temperature_k) || !isfinite(tint)) {
    return NVE_MOD_INVALID_ARG;
  }
  if (mode == NVE_HYBRID_CAMERA_WHITE_BALANCE_MODE_MANUAL) {
    if (temperature_k <= 0.0f) return NVE_MOD_INVALID_ARG;
    if (!supports_wb_gains) return NVE_MOD_UNSUPPORTED;
  }
  const float min_k = (float)NVE_CAMERA_MIN_WB_TEMPERATURE_K;
  const float max_k = (float)NVE_CAMERA_MAX_WB_TEMPERATURE_K;
  const float max_tint = (float)NVE_CAMERA_MAX_WB_TINT_ABS;
  const float ck = temperature_k < min_k ? min_k : (temperature_k > max_k ? max_k : temperature_k);
  const float ct = tint < -max_tint ? -max_tint : (tint > max_tint ? max_tint : tint);

  if (out_temperature_k != NULL) *out_temperature_k = ck;
  if (out_tint != NULL) *out_tint = ct;
  return NVE_MOD_OK;
}

void nve_cam_linux_pts_init(NveCamLinuxPtsTracker* t) {
  if (t != NULL) memset(t, 0, sizeof(*t));
}

bool nve_cam_linux_pts_pause(NveCamLinuxPtsTracker* t) {
  if (t == NULL || t->paused) return false;
  t->paused = true;
  return true;
}

bool nve_cam_linux_pts_resume(NveCamLinuxPtsTracker* t) {
  if (t == NULL || !t->paused) return false;
  t->paused = false;
  if (t->started) t->needs_resume_offset = true;
  return true;
}

bool nve_cam_linux_pts_ingest(
    NveCamLinuxPtsTracker* t, int64_t raw_pts_ns, int64_t* out_adj_pts_ns) {
  if (t == NULL || t->paused) return false;
  if (t->needs_resume_offset) {
    if (t->started) {
      const int64_t step = t->last_delta_ns > 0 ? t->last_delta_ns : kNveLinuxDefaultFrameStepNs;
      const int64_t gap = raw_pts_ns - (t->last_raw_ns + step);
      if (gap > 0) t->pause_offset_ns += gap;
    }
    t->needs_resume_offset = false;
  }

  int64_t adj_ns = raw_pts_ns - t->pause_offset_ns;
  if (!t->started) {
    t->started = true;
    t->start_adj_ns = adj_ns;
  } else if (adj_ns <= t->last_adj_ns) {
    const int64_t min_step = t->last_delta_ns > 0 ? t->last_delta_ns : 1000000LL;
    const int64_t bumped = t->last_adj_ns + min_step;
    t->pause_offset_ns = raw_pts_ns - bumped;
    adj_ns = bumped;
  } else {
    const int64_t delta = adj_ns - t->last_adj_ns;
    if (delta > 0 && delta < kNveLinuxMaxDeltaNs) t->last_delta_ns = delta;
  }

  t->last_raw_ns = raw_pts_ns;
  t->last_adj_ns = adj_ns;
  t->frame_count += 1u;
  if (out_adj_pts_ns != NULL) *out_adj_pts_ns = adj_ns;
  return true;
}

uint64_t nve_cam_linux_pts_duration_ms(const NveCamLinuxPtsTracker* t) {
  if (t == NULL || !t->started || t->frame_count == 0u) return 0u;
  int64_t span = t->last_adj_ns - t->start_adj_ns;
  if (span < 0) span = 0;
  const int64_t step = t->last_delta_ns > 0 ? t->last_delta_ns : kNveLinuxDefaultFrameStepNs;
  return (uint64_t)((span + step) / 1000000LL);
}

bool nve_cam_linux_volume_available_bytes_checked(const char* path_utf8, uint64_t* out_bytes) {
  if (out_bytes != NULL) *out_bytes = 0u;
  if (path_utf8 == NULL || path_utf8[0] == '\0' || out_bytes == NULL) return false;

  char probe[PATH_MAX];
  const size_t in_len = strlen(path_utf8);
  if (in_len >= sizeof(probe)) return false;
  memcpy(probe, path_utf8, in_len + 1u);

  for (;;) {
    struct statvfs st;
    if (statvfs(probe, &st) == 0) {
      const uint64_t unit = st.f_frsize > 0u ? (uint64_t)st.f_frsize : (uint64_t)st.f_bsize;
      const uint64_t blocks = (uint64_t)st.f_bavail;
      if (unit == 0u || blocks == 0u) *out_bytes = 0u;
      else if (blocks > UINT64_MAX / unit) *out_bytes = UINT64_MAX;
      else *out_bytes = blocks * unit;
      return true;
    }
    char* slash = strrchr(probe, '/');
    if (slash == NULL) {
      if (strcmp(probe, ".") == 0) return false;
      probe[0] = '.';
      probe[1] = '\0';
    } else if (slash == probe) {
      if (probe[1] == '\0') return false;
      probe[1] = '\0';
    } else {
      *slash = '\0';
    }
  }
}

bool nve_cam_linux_can_start_recording(
    bool query_ok, uint64_t avail_bytes, uint64_t min_start_bytes) {
  if (!query_ok) return true;
  const uint64_t thresh =
      min_start_bytes > 0u ? min_start_bytes : (uint64_t)NVE_CAMERA_MIN_START_DISK_BYTES;
  return avail_bytes >= thresh;
}

NveCamLinuxRecordLimitDecision nve_cam_linux_check_runtime_stop(
    bool query_ok,
    uint64_t avail_bytes,
    uint64_t min_stop_bytes,
    uint64_t bytes_written,
    uint64_t max_file_size_bytes,
    uint64_t duration_ms,
    uint64_t max_duration_ms) {
  const uint64_t stop_thresh =
      min_stop_bytes > 0u ? min_stop_bytes : (uint64_t)NVE_CAMERA_MIN_STOP_DISK_BYTES;
  if (query_ok && avail_bytes < stop_thresh) return NVE_CAM_LINUX_RECORD_LIMIT_LOW_SPACE;
  if (max_file_size_bytes > 0u && bytes_written >= max_file_size_bytes) {
    return NVE_CAM_LINUX_RECORD_LIMIT_MAX_SIZE;
  }
  if (max_duration_ms > 0u && duration_ms >= max_duration_ms) {
    return NVE_CAM_LINUX_RECORD_LIMIT_MAX_DURATION;
  }
  return NVE_CAM_LINUX_RECORD_CONTINUE;
}
