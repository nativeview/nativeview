/* Kernel V4L2 (`<linux/videodev2.h>`) control probing & 3A/zoom/torch/WB setters, including
 * `VIDIOC_QUERYMENU` enumeration for `V4L2_CTRL_TYPE_INTEGER_MENU` (EV bias & ISO sensitivity). */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_internal.h"

#if defined(__linux__)

#include <errno.h>
#include <limits.h>
#include <linux/videodev2.h>
#include <math.h>
#include <string.h>
#include <sys/ioctl.h>

#if defined(__GLIBC__)
int nve_cam_linux_v4l2_xioctl(int fd, unsigned long req, void* arg) {
#else
int nve_cam_linux_v4l2_xioctl(int fd, int req, void* arg) {
#endif
  int r;
  do { r = ioctl(fd, req, arg); } while (r == -1 && errno == EINTR);
  return r;
}

static bool v4l2_query_ctrl(int fd, uint32_t id, struct v4l2_queryctrl* out) {
  memset(out, 0, sizeof(*out));
  out->id = id;
  return nve_cam_linux_v4l2_xioctl(fd, VIDIOC_QUERYCTRL, out) == 0 &&
         (out->flags & V4L2_CTRL_FLAG_DISABLED) == 0u;
}

static int32_t v4l2_set_ctrl(int fd, uint32_t id, int32_t value) {
  struct v4l2_control ctrl = {.id = id, .value = value};
  return nve_cam_linux_v4l2_xioctl(fd, VIDIOC_S_CTRL, &ctrl) == 0 ? NVE_MOD_OK : NVE_MOD_UNSUPPORTED;
}

static bool v4l2_query_integer_menu_range(
    int fd, uint32_t id, const struct v4l2_queryctrl* qc, int64_t* out_min, int64_t* out_max) {
  bool any = false;
  int64_t lo = 0, hi = 0;
  for (int64_t idx = qc->minimum; idx <= qc->maximum && idx - qc->minimum < 64; ++idx) {
    struct v4l2_querymenu qm;
    memset(&qm, 0, sizeof(qm));
    qm.id = id;
    qm.index = (uint32_t)idx;
    if (nve_cam_linux_v4l2_xioctl(fd, VIDIOC_QUERYMENU, &qm) != 0) continue;
    const int64_t val = (int64_t)qm.value;
    if (!any) { lo = val; hi = val; any = true; }
    else { if (val < lo) lo = val; if (val > hi) hi = val; }
  }
  if (any) { *out_min = lo; *out_max = hi; }
  return any;
}

static bool v4l2_find_integer_menu_index(
    int fd, uint32_t id, const struct v4l2_queryctrl* qc, int64_t target, int32_t* out_idx) {
  bool found = false;
  int32_t best_idx = qc->minimum;
  uint64_t best_dist = UINT64_MAX;
  for (int64_t idx = qc->minimum; idx <= qc->maximum && idx - qc->minimum < 64; ++idx) {
    struct v4l2_querymenu qm;
    memset(&qm, 0, sizeof(qm));
    qm.id = id;
    qm.index = (uint32_t)idx;
    if (nve_cam_linux_v4l2_xioctl(fd, VIDIOC_QUERYMENU, &qm) != 0) continue;
    const int64_t val = (int64_t)qm.value;
    const uint64_t dist = val >= target ? (uint64_t)(val - target) : (uint64_t)(target - val);
    if (!found || dist < best_dist) {
      found = true;
      best_dist = dist;
      best_idx = (int32_t)idx;
    }
  }
  if (found) *out_idx = best_idx;
  return found;
}

void nve_cam_linux_v4l2_probe_device_controls(int fd, NveCamLinuxDeviceInfo* d) {
  if (fd < 0 || d == NULL) return;
  struct v4l2_queryctrl qc;
  if (v4l2_query_ctrl(fd, V4L2_CID_ZOOM_ABSOLUTE, &qc) && qc.maximum > qc.minimum) {
    d->max_zoom = 4.0f;
  }
  if (v4l2_query_ctrl(fd, V4L2_CID_AUTO_EXPOSURE_BIAS, &qc) && qc.maximum >= qc.minimum) {
    int64_t lo = qc.minimum, hi = qc.maximum;
    const bool ev_ok = (qc.type == V4L2_CTRL_TYPE_INTEGER_MENU)
                           ? v4l2_query_integer_menu_range(
                                 fd, V4L2_CID_AUTO_EXPOSURE_BIAS, &qc, &lo, &hi)
                           : (qc.type == V4L2_CTRL_TYPE_INTEGER);
    if (ev_ok && hi > lo) {
      d->min_exposure_bias = (float)lo / 1000.0f;
      d->max_exposure_bias = (float)hi / 1000.0f;
    }
  }
  if (v4l2_query_ctrl(fd, V4L2_CID_EXPOSURE_ABSOLUTE, &qc) && qc.maximum > qc.minimum) {
    d->supports_manual_3a = true;
    d->min_exposure_duration_ns = (uint64_t)(qc.minimum > 0 ? qc.minimum : 1) * UINT64_C(100000);
    d->max_exposure_duration_ns = (uint64_t)qc.maximum * UINT64_C(100000);
    d->min_iso = 50.0f;
    d->max_iso = 3200.0f;
    struct v4l2_queryctrl iso_qc;
    if (v4l2_query_ctrl(fd, V4L2_CID_ISO_SENSITIVITY, &iso_qc) && iso_qc.maximum >= iso_qc.minimum) {
      int64_t lo = iso_qc.minimum, hi = iso_qc.maximum;
      /* Per Linux V4L2 spec (`ext-ctrls-camera.rst`), ISO menu entries are scaled by 1000. */
      if (iso_qc.type == V4L2_CTRL_TYPE_INTEGER_MENU &&
          v4l2_query_integer_menu_range(fd, V4L2_CID_ISO_SENSITIVITY, &iso_qc, &lo, &hi) &&
          hi > lo && lo > 0) {
        d->min_iso = (float)lo / 1000.0f;
        d->max_iso = (float)hi / 1000.0f;
      } else if (iso_qc.type == V4L2_CTRL_TYPE_INTEGER && hi > lo && lo > 0) {
        d->min_iso = (float)lo / 1000.0f;
        d->max_iso = (float)hi / 1000.0f;
      }
    }
  }
  if (v4l2_query_ctrl(fd, V4L2_CID_WHITE_BALANCE_TEMPERATURE, &qc) && qc.maximum > qc.minimum) {
    d->supports_wb_gains = true;
  }
#ifdef V4L2_CID_FLASH_LED_MODE
  if (v4l2_query_ctrl(fd, V4L2_CID_FLASH_LED_MODE, &qc)) {
    d->has_flash = true;
    d->has_torch = true;
  }
#endif
}

int32_t nve_cam_linux_v4l2_set_zoom(int fd, float zoom) {
  if (fd < 0 || !isfinite(zoom)) return NVE_MOD_INVALID_ARG;
  struct v4l2_queryctrl qc;
  if (!v4l2_query_ctrl(fd, V4L2_CID_ZOOM_ABSOLUTE, &qc) || qc.maximum <= qc.minimum) {
    return NVE_MOD_UNSUPPORTED;
  }
  const double norm = ((double)zoom - 1.0) / 3.0;
  const double c = norm < 0.0 ? 0.0 : (norm > 1.0 ? 1.0 : norm);
  const int64_t span = (int64_t)qc.maximum - (int64_t)qc.minimum;
  const int64_t val = (int64_t)qc.minimum + (int64_t)llround(c * (double)span);
  return v4l2_set_ctrl(fd, V4L2_CID_ZOOM_ABSOLUTE, (int32_t)val);
}

int32_t nve_cam_linux_v4l2_set_torch(int fd, NveHybridCameraTorchMode mode) {
#ifdef V4L2_CID_FLASH_LED_MODE
  if (fd < 0) return NVE_MOD_INVALID_ARG;
  return v4l2_set_ctrl(
      fd, V4L2_CID_FLASH_LED_MODE,
      mode == NVE_HYBRID_CAMERA_TORCH_MODE_ON ? V4L2_FLASH_LED_MODE_TORCH
                                              : V4L2_FLASH_LED_MODE_NONE);
#else
  (void)fd; (void)mode; return NVE_MOD_UNSUPPORTED;
#endif
}

int32_t nve_cam_linux_v4l2_focus_point(int fd, float x, float y) {
  (void)x; (void)y;
  return fd < 0 ? NVE_MOD_INVALID_ARG : v4l2_set_ctrl(fd, V4L2_CID_FOCUS_AUTO, 1);
}

int32_t nve_cam_linux_v4l2_set_exposure_bias(int fd, float ev) {
  if (fd < 0 || !isfinite(ev)) return NVE_MOD_INVALID_ARG;
  struct v4l2_queryctrl qc;
  if (!v4l2_query_ctrl(fd, V4L2_CID_AUTO_EXPOSURE_BIAS, &qc)) return NVE_MOD_UNSUPPORTED;
  const double clamped_ev = (double)ev < -100.0 ? -100.0 : ((double)ev > 100.0 ? 100.0 : (double)ev);
  const int64_t milli_ev = (int64_t)llround(clamped_ev * 1000.0);
  if (qc.type == V4L2_CTRL_TYPE_INTEGER_MENU) {
    int32_t idx = qc.minimum;
    if (!v4l2_find_integer_menu_index(fd, V4L2_CID_AUTO_EXPOSURE_BIAS, &qc, milli_ev, &idx)) {
      return NVE_MOD_UNSUPPORTED;
    }
    return v4l2_set_ctrl(fd, V4L2_CID_AUTO_EXPOSURE_BIAS, idx);
  }
  int64_t val = milli_ev;
  if (val < qc.minimum) val = qc.minimum;
  if (val > qc.maximum) val = qc.maximum;
  return v4l2_set_ctrl(fd, V4L2_CID_AUTO_EXPOSURE_BIAS, (int32_t)val);
}

int32_t nve_cam_linux_v4l2_set_manual_exposure(int fd, float iso, uint64_t duration_ns) {
  if (fd < 0 || !isfinite(iso)) return NVE_MOD_INVALID_ARG;
  (void)v4l2_set_ctrl(fd, V4L2_CID_EXPOSURE_AUTO, V4L2_EXPOSURE_MANUAL);
#ifdef V4L2_CID_ISO_SENSITIVITY_AUTO
  (void)v4l2_set_ctrl(fd, V4L2_CID_ISO_SENSITIVITY_AUTO, V4L2_ISO_SENSITIVITY_MANUAL);
#endif
  struct v4l2_queryctrl iso_qc;
  if (v4l2_query_ctrl(fd, V4L2_CID_ISO_SENSITIVITY, &iso_qc)) {
    const double c_iso = (double)iso < 1.0 ? 1.0 : ((double)iso > 1000000.0 ? 1000000.0 : (double)iso);
    const int64_t target_iso_x1000 = (int64_t)llround(c_iso * 1000.0);
    if (iso_qc.type == V4L2_CTRL_TYPE_INTEGER_MENU) {
      int32_t idx = iso_qc.minimum;
      if (v4l2_find_integer_menu_index(
              fd, V4L2_CID_ISO_SENSITIVITY, &iso_qc, target_iso_x1000, &idx)) {
        (void)v4l2_set_ctrl(fd, V4L2_CID_ISO_SENSITIVITY, idx);
      }
    } else {
      int64_t val = target_iso_x1000;
      if (val < iso_qc.minimum) val = iso_qc.minimum;
      if (val > iso_qc.maximum) val = iso_qc.maximum;
      (void)v4l2_set_ctrl(fd, V4L2_CID_ISO_SENSITIVITY, (int32_t)val);
    }
  }
  const uint64_t raw_100us = duration_ns / UINT64_C(100000);
  const int32_t exp_100us =
      raw_100us == 0u ? 1 : (raw_100us > (uint64_t)INT32_MAX ? INT32_MAX : (int32_t)raw_100us);
  return v4l2_set_ctrl(fd, V4L2_CID_EXPOSURE_ABSOLUTE, exp_100us);
}

int32_t nve_cam_linux_v4l2_set_white_balance(
    int fd, NveHybridCameraWhiteBalanceMode mode, float temperature_k, float tint) {
  (void)tint;
  if (fd < 0 || !isfinite(temperature_k)) return NVE_MOD_INVALID_ARG;
  if (mode == NVE_HYBRID_CAMERA_WHITE_BALANCE_MODE_AUTO) {
    return v4l2_set_ctrl(fd, V4L2_CID_AUTO_WHITE_BALANCE, 1);
  }
  if (mode == NVE_HYBRID_CAMERA_WHITE_BALANCE_MODE_LOCKED) {
    return v4l2_set_ctrl(fd, V4L2_CID_AUTO_WHITE_BALANCE, 0);
  }
  (void)v4l2_set_ctrl(fd, V4L2_CID_AUTO_WHITE_BALANCE, 0);
  const double clamped =
      (double)temperature_k < (double)NVE_CAMERA_MIN_WB_TEMPERATURE_K
          ? (double)NVE_CAMERA_MIN_WB_TEMPERATURE_K
          : ((double)temperature_k > (double)NVE_CAMERA_MAX_WB_TEMPERATURE_K
                 ? (double)NVE_CAMERA_MAX_WB_TEMPERATURE_K : (double)temperature_k);
  return v4l2_set_ctrl(fd, V4L2_CID_WHITE_BALANCE_TEMPERATURE, (int32_t)llround(clamped));
}

int32_t nve_cam_linux_v4l2_set_3a_lock(int fd, bool lock_af, bool lock_ae, bool lock_awb) {
  if (fd < 0) return NVE_MOD_INVALID_ARG;
#ifdef V4L2_CID_3A_LOCK
  const int32_t mask = (lock_af ? V4L2_LOCK_FOCUS : 0) | (lock_ae ? V4L2_LOCK_EXPOSURE : 0) |
                       (lock_awb ? V4L2_LOCK_WHITE_BALANCE : 0);
  return v4l2_set_ctrl(fd, V4L2_CID_3A_LOCK, mask);
#else
  (void)lock_af; (void)lock_ae; (void)lock_awb; return NVE_MOD_UNSUPPORTED;
#endif
}

#else

int nve_cam_linux_v4l2_xioctl(int fd, int req, void* arg) { (void)fd; (void)req; (void)arg; return -1; }
void nve_cam_linux_v4l2_probe_device_controls(int fd, NveCamLinuxDeviceInfo* d) { (void)fd; (void)d; }
int32_t nve_cam_linux_v4l2_set_zoom(int fd, float z) { (void)fd; (void)z; return NVE_MOD_UNSUPPORTED; }
int32_t nve_cam_linux_v4l2_set_torch(int fd, NveHybridCameraTorchMode m) { (void)fd; (void)m; return NVE_MOD_UNSUPPORTED; }
int32_t nve_cam_linux_v4l2_focus_point(int fd, float x, float y) { (void)fd; (void)x; (void)y; return NVE_MOD_UNSUPPORTED; }
int32_t nve_cam_linux_v4l2_set_exposure_bias(int fd, float e) { (void)fd; (void)e; return NVE_MOD_UNSUPPORTED; }
int32_t nve_cam_linux_v4l2_set_manual_exposure(int fd, float i, uint64_t d) { (void)fd; (void)i; (void)d; return NVE_MOD_UNSUPPORTED; }
int32_t nve_cam_linux_v4l2_set_white_balance(int fd, NveHybridCameraWhiteBalanceMode m, float k, float t) { (void)fd; (void)m; (void)k; (void)t; return NVE_MOD_UNSUPPORTED; }
int32_t nve_cam_linux_v4l2_set_3a_lock(int fd, bool a, bool b, bool c) { (void)fd; (void)a; (void)b; (void)c; return NVE_MOD_UNSUPPORTED; }

#endif /* __linux__ */
