/* Windows camera controls via `IAMCameraControl`, `IAMVideoProcAmp`, and `IKsControl`
 * (`KSPROPERTYSETID_ExtendedCameraControl`), including COM-initialized smooth exponential zoom
 * ramp thread, torch, ROI focus/metering, EV compensation, manual ISO/shutter, WB, and 3A lock. */
#include "nve_camera_win_internal.h"

#ifdef _WIN32

#include <math.h>
#include <stdlib.h>
#include <string.h>

static HRESULT nve_win_ks_prop_call(
    IMFMediaSource* source, ULONG prop_id, ULONG ks_flags, void* data, ULONG data_len) {
  if (source == NULL || data == NULL || data_len == 0u) return E_INVALIDARG;
  IKsControl* ks = NULL;
  HRESULT hr = IMFMediaSource_QueryInterface(source, &NVE_IID_IKsControl, (void**)&ks);
  if (FAILED(hr) || ks == NULL) return E_NOINTERFACE;
  KSPROPERTY prop;
  memset(&prop, 0, sizeof(prop));
  prop.Set = NVE_KSPROPERTYSETID_EXTENDED_CAMERA_CONTROL;
  prop.Id = prop_id;
  prop.Flags = ks_flags;
  ULONG returned = 0u;
  hr = ks->lpVtbl->KsProperty(ks, &prop, (ULONG)sizeof(prop), data, data_len, &returned);
  IUnknown_Release((IUnknown*)ks);
  return hr;
}

static int32_t nve_win_apply_zoom_hw(NveWinCameraSession* s, float zoom) {
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  IMFMediaSource* src = nve_win_cam_session_get_source(s);
  if (src == NULL) return NVE_MOD_NOT_FOUND;
  if (!s->ranges.has_zoom || s->ranges.max_zoom <= s->ranges.min_zoom) {
    IUnknown_Release((IUnknown*)src);
    return NVE_MOD_UNSUPPORTED;
  }
  float z = zoom;
  if (z < s->ranges.min_zoom) z = s->ranges.min_zoom;
  if (z > s->ranges.max_zoom) z = s->ranges.max_zoom;
  const double span = (double)(s->ranges.max_zoom - s->ranges.min_zoom);
  const double unit = span > 0.0 ? ((double)(z - s->ranges.min_zoom) / span) : 0.0;
  const LONG hw_val = (LONG)nve_camera_win_map_unit_to_range(
      unit, (int32_t)s->ranges.zoom_min, (int32_t)s->ranges.zoom_max, (int32_t)s->ranges.zoom_step);

  IAMCameraControl* ctrl = NULL;
  HRESULT hr = IMFMediaSource_QueryInterface(src, &IID_IAMCameraControl, (void**)&ctrl);
  IUnknown_Release((IUnknown*)src);
  if (FAILED(hr) || ctrl == NULL) return NVE_MOD_UNSUPPORTED;
  hr = IAMCameraControl_Set(ctrl, CameraControl_Zoom, hw_val, CameraControl_Flags_Manual);
  IUnknown_Release((IUnknown*)ctrl);
  if (FAILED(hr)) return NVE_MOD_UNSUPPORTED;

  AcquireSRWLockExclusive(&s->state_lock);
  s->current_zoom = z;
  ReleaseSRWLockExclusive(&s->state_lock);
  return NVE_MOD_OK;
}

static void nve_win_cam_stop_zoom_ramp_op_locked(NveWinCameraSession* s) {
  HANDLE thread = NULL;
  AcquireSRWLockExclusive(&s->state_lock);
  if (s->zoom_ramp.cancel_event != NULL) SetEvent(s->zoom_ramp.cancel_event);
  thread = s->zoom_ramp.thread;
  s->zoom_ramp.thread = NULL;
  ReleaseSRWLockExclusive(&s->state_lock);
  if (thread != NULL) {
    /* Bounded loop sleeps at most 16ms and checks cancel_event/closed; wait INFINITE to join. */
    (void)WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
  }
  InterlockedExchange(&s->zoom_ramp.running, 0);
}

void nve_win_cam_stop_zoom_ramp_sync(NveWinCameraSession* s) {
  if (s == NULL) return;
  AcquireSRWLockExclusive(&s->zoom_ramp.op_lock);
  nve_win_cam_stop_zoom_ramp_op_locked(s);
  ReleaseSRWLockExclusive(&s->zoom_ramp.op_lock);
}

static DWORD WINAPI nve_win_zoom_ramp_thread(LPVOID param) {
  NveWinCameraSession* s = (NveWinCameraSession*)param;
  if (s == NULL) return 0u;

  bool com_inited = false;
  (void)nve_win_cam_thread_com_enter(&com_inited);

  LARGE_INTEGER freq, prev;
  QueryPerformanceFrequency(&freq);
  QueryPerformanceCounter(&prev);

  while (InterlockedCompareExchange(&s->closed, 0, 0) == 0) {
    if (WaitForSingleObject(s->zoom_ramp.cancel_event, 16u) == WAIT_OBJECT_0) break;
    LARGE_INTEGER now;
    QueryPerformanceCounter(&now);
    const double dt = (freq.QuadPart > 0)
                          ? ((double)(now.QuadPart - prev.QuadPart) / (double)freq.QuadPart)
                          : 0.016;
    prev = now;

    AcquireSRWLockShared(&s->state_lock);
    const float cur = s->current_zoom;
    const float tgt = s->zoom_ramp.target_zoom;
    const float rate = s->zoom_ramp.rate;
    ReleaseSRWLockShared(&s->state_lock);

    bool done = false;
    const float next = nve_camera_win_zoom_ramp_step(
        cur, tgt, rate, dt, s->ranges.min_zoom, s->ranges.max_zoom, &done);
    if (nve_win_apply_zoom_hw(s, next) != NVE_MOD_OK || done) break;
  }

  InterlockedExchange(&s->zoom_ramp.running, 0);
  nve_win_cam_thread_com_leave(com_inited);
  nve_win_cam_session_release(s);
  return 0u;
}

int32_t nve_win_cam_set_zoom_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id, float zoom) {
  if (!isfinite(zoom) || zoom <= 0.0f) return NVE_MOD_INVALID_ARG;
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  nve_win_cam_stop_zoom_ramp_sync(s);
  const int32_t rc = nve_win_apply_zoom_hw(s, zoom);
  nve_win_cam_session_release(s);
  return rc;
}

int32_t nve_win_cam_ramp_zoom_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id, float zoom, float rate) {
  if (!isfinite(zoom) || zoom <= 0.0f || !isfinite(rate) || rate <= 0.0f) {
    return NVE_MOD_INVALID_ARG;
  }
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  if (!s->ranges.has_zoom || s->ranges.max_zoom <= s->ranges.min_zoom) {
    nve_win_cam_session_release(s);
    return NVE_MOD_UNSUPPORTED;
  }

  AcquireSRWLockExclusive(&s->zoom_ramp.op_lock);
  nve_win_cam_stop_zoom_ramp_op_locked(s);
  AcquireSRWLockExclusive(&s->state_lock);
  if (InterlockedCompareExchange(&s->closed, 0, 0) != 0) {
    ReleaseSRWLockExclusive(&s->state_lock);
    ReleaseSRWLockExclusive(&s->zoom_ramp.op_lock);
    nve_win_cam_session_release(s);
    return NVE_MOD_NOT_FOUND;
  }
  if (s->zoom_ramp.cancel_event == NULL) {
    s->zoom_ramp.cancel_event = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (s->zoom_ramp.cancel_event == NULL) {
      ReleaseSRWLockExclusive(&s->state_lock);
      ReleaseSRWLockExclusive(&s->zoom_ramp.op_lock);
      nve_win_cam_session_release(s);
      return NVE_MOD_IO_ERROR;
    }
  } else {
    ResetEvent(s->zoom_ramp.cancel_event);
  }
  s->zoom_ramp.target_zoom = zoom;
  s->zoom_ramp.rate = rate;
  InterlockedExchange(&s->zoom_ramp.running, 1);
  nve_win_cam_session_acquire(s);
  HANDLE th = CreateThread(NULL, 0u, nve_win_zoom_ramp_thread, s, 0u, NULL);
  if (th == NULL) {
    InterlockedExchange(&s->zoom_ramp.running, 0);
    ReleaseSRWLockExclusive(&s->state_lock);
    ReleaseSRWLockExclusive(&s->zoom_ramp.op_lock);
    nve_win_cam_session_release(s);
    nve_win_cam_session_release(s);
    return NVE_MOD_INTERNAL_ERROR;
  }
  s->zoom_ramp.thread = th;
  ReleaseSRWLockExclusive(&s->state_lock);
  ReleaseSRWLockExclusive(&s->zoom_ramp.op_lock);
  nve_win_cam_session_release(s);
  return NVE_MOD_OK;
}

int32_t nve_win_cam_cancel_zoom_ramp_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id) {
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  nve_win_cam_stop_zoom_ramp_sync(s);
  nve_win_cam_session_release(s);
  return NVE_MOD_OK;
}

int32_t nve_win_cam_set_torch_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraTorchMode mode) {
  if (!nve_hybrid_camera_is_valid_camera_torch_mode(mode)) return NVE_MOD_INVALID_ARG;
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  IMFMediaSource* src = nve_win_cam_session_get_source(s);
  if (src == NULL || !s->ranges.has_torch) {
    NVE_COM_SAFE_RELEASE(src);
    nve_win_cam_session_release(s);
    return NVE_MOD_UNSUPPORTED;
  }

  struct {
    NveKsCameraExtHeader hdr;
    NveKsCameraExtValue val;
  } payload;
  memset(&payload, 0, sizeof(payload));
  payload.hdr.Version = 1u;
  payload.hdr.PinId = KSCAMERA_EXTENDEDPROP_FILTERSCOPE;
  payload.hdr.Size = (ULONG)sizeof(payload);
  payload.hdr.Flags = (mode == NVE_HYBRID_CAMERA_TORCH_MODE_OFF)
                          ? KSCAMERA_EXTENDEDPROP_VIDEOTORCH_OFF
                          : KSCAMERA_EXTENDEDPROP_VIDEOTORCH_ON;
  const HRESULT hr = nve_win_ks_prop_call(
      src, KSPROPERTY_CAMERACONTROL_EXTENDED_TORCHMODE, KSPROPERTY_TYPE_SET,
      &payload, (ULONG)sizeof(payload));
  IUnknown_Release((IUnknown*)src);
  nve_win_cam_session_release(s);
  return SUCCEEDED(hr) ? NVE_MOD_OK : NVE_MOD_UNSUPPORTED;
}

int32_t nve_win_cam_focus_point_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id, float x, float y) {
  if (!isfinite(x) || !isfinite(y) || x < 0.0f || x > 1.0f || y < 0.0f || y > 1.0f) {
    return NVE_MOD_INVALID_ARG;
  }
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  IMFMediaSource* src = nve_win_cam_session_get_source(s);
  if (src == NULL) {
    nve_win_cam_session_release(s);
    return NVE_MOD_UNSUPPORTED;
  }

  /* Normalized Q31 ROI (half-size 5% around (x, y)) prefixed with mandatory
   * `KSCAMERA_EXTENDEDPROP_HEADER` for `KSPROPERTY_CAMERACONTROL_EXTENDED_ROI_ISPCONTROL`. */
  const double half = 0.05;
  const double lf = (double)x > half ? (double)x - half : 0.0;
  const double tp = (double)y > half ? (double)y - half : 0.0;
  const double rt = (double)x + half < 1.0 ? (double)x + half : 1.0;
  const double bt = (double)y + half < 1.0 ? (double)y + half : 1.0;
  const double q31 = 2147483647.0;

  struct {
    NveKsCameraExtHeader ext_hdr;
    NveKsCameraExtRoiHeader roi_hdr;
    NveKsCameraExtRoiControl ctrl;
    NveKsCameraExtRoiFocus focus;
  } roi;
  memset(&roi, 0, sizeof(roi));
  roi.ext_hdr.Version = 1u;
  roi.ext_hdr.PinId = KSCAMERA_EXTENDEDPROP_FILTERSCOPE;
  roi.ext_hdr.Size = (ULONG)sizeof(roi);
  roi.ext_hdr.Flags = 0ULL;
  roi.roi_hdr.Size = (ULONG)(sizeof(roi) - sizeof(roi.ext_hdr));
  roi.roi_hdr.ControlCount = 1u;
  roi.ctrl.ControlId = KSPROPERTY_CAMERACONTROL_EXTENDED_FOCUSMODE;
  roi.ctrl.ROICount = 1u;
  roi.focus.ROIInfo.Region.left = (LONG)(lf * q31);
  roi.focus.ROIInfo.Region.top = (LONG)(tp * q31);
  roi.focus.ROIInfo.Region.right = (LONG)(rt * q31);
  roi.focus.ROIInfo.Region.bottom = (LONG)(bt * q31);
  roi.focus.ROIInfo.Flags = KSCAMERA_EXTENDEDPROP_FOCUS_REGIONBASED;
  roi.focus.ROIInfo.Weight = 100;

  const HRESULT hr = nve_win_ks_prop_call(
      src, KSPROPERTY_CAMERACONTROL_EXTENDED_ROI_ISPCONTROL, KSPROPERTY_TYPE_SET,
      &roi, (ULONG)sizeof(roi));
  IUnknown_Release((IUnknown*)src);
  nve_win_cam_session_release(s);
  return SUCCEEDED(hr) ? NVE_MOD_OK : NVE_MOD_UNSUPPORTED;
}

int32_t nve_win_cam_set_exposure_bias_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id, float ev) {
  if (!isfinite(ev)) return NVE_MOD_INVALID_ARG;
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  IMFMediaSource* src = nve_win_cam_session_get_source(s);
  if (src == NULL) {
    nve_win_cam_session_release(s);
    return NVE_MOD_UNSUPPORTED;
  }

  /* EV bias strictly uses `KSPROPERTY_CAMERACONTROL_EXTENDED_EVCOMPENSATION` (never DirectShow
   * `CameraControl_Exposure`, which is absolute log2 shutter seconds, not exposure bias). */
  struct {
    NveKsCameraExtHeader hdr;
    NveKsCameraExtEvComp ev;
  } payload;
  memset(&payload, 0, sizeof(payload));
  payload.hdr.Version = 1u;
  payload.hdr.PinId = KSCAMERA_EXTENDEDPROP_FILTERSCOPE;
  payload.hdr.Size = (ULONG)sizeof(payload);
  int32_t rc = NVE_MOD_UNSUPPORTED;
  if (SUCCEEDED(nve_win_ks_prop_call(
          src, KSPROPERTY_CAMERACONTROL_EXTENDED_EVCOMPENSATION, KSPROPERTY_TYPE_GET,
          &payload, (ULONG)sizeof(payload)))) {
    ULONGLONG step_flag = KSCAMERA_EXTENDEDPROP_EVCOMP_FULLSTEP;
    double mult = 1.0;
    if (payload.hdr.Capability & KSCAMERA_EXTENDEDPROP_EVCOMP_SIXTHSTEP) {
      step_flag = KSCAMERA_EXTENDEDPROP_EVCOMP_SIXTHSTEP;
      mult = 6.0;
    } else if (payload.hdr.Capability & KSCAMERA_EXTENDEDPROP_EVCOMP_QUARTERSTEP) {
      step_flag = KSCAMERA_EXTENDEDPROP_EVCOMP_QUARTERSTEP;
      mult = 4.0;
    } else if (payload.hdr.Capability & KSCAMERA_EXTENDEDPROP_EVCOMP_THIRDSTEP) {
      step_flag = KSCAMERA_EXTENDEDPROP_EVCOMP_THIRDSTEP;
      mult = 3.0;
    } else if (payload.hdr.Capability & KSCAMERA_EXTENDEDPROP_EVCOMP_HALFSTEP) {
      step_flag = KSCAMERA_EXTENDEDPROP_EVCOMP_HALFSTEP;
      mult = 2.0;
    }
    /* Per WDK, Min/Max are whole EV stops while Value is in step units (`clamped_ev * mult`). */
    double clamped_ev = (double)ev;
    if (payload.ev.Max > payload.ev.Min) {
      if (clamped_ev < (double)payload.ev.Min) clamped_ev = (double)payload.ev.Min;
      if (clamped_ev > (double)payload.ev.Max) clamped_ev = (double)payload.ev.Max;
    }
    payload.hdr.Flags = step_flag;
    payload.ev.Value = (LONG)lround(clamped_ev * mult);
    if (SUCCEEDED(nve_win_ks_prop_call(
            src, KSPROPERTY_CAMERACONTROL_EXTENDED_EVCOMPENSATION, KSPROPERTY_TYPE_SET,
            &payload, (ULONG)sizeof(payload)))) {
      rc = NVE_MOD_OK;
    }
  }
  IUnknown_Release((IUnknown*)src);
  nve_win_cam_session_release(s);
  return rc;
}

int32_t nve_win_cam_set_manual_exposure_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id,
    float iso, uint64_t duration_ns) {
  if (!isfinite(iso) || iso <= 0.0f || duration_ns == 0u) return NVE_MOD_INVALID_ARG;
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;

  float c_iso = 0.0f;
  uint64_t c_dur = 0u;
  const int32_t clamp_rc = nve_camera_win_clamp_manual_exposure(
      iso, duration_ns, s->ranges.min_iso, s->ranges.max_iso,
      s->ranges.min_exp_ns, s->ranges.max_exp_ns, &c_iso, &c_dur);
  if (clamp_rc != NVE_MOD_OK) {
    nve_win_cam_session_release(s);
    return clamp_rc;
  }
  IMFMediaSource* src = nve_win_cam_session_get_source(s);
  if (src == NULL || !s->ranges.supports_manual_3a) {
    NVE_COM_SAFE_RELEASE(src);
    nve_win_cam_session_release(s);
    return NVE_MOD_UNSUPPORTED;
  }

  bool any_applied = false;
  struct {
    NveKsCameraExtHeader hdr;
    NveKsCameraExtVideoProcSetting vp;
  } exp_req;
  memset(&exp_req, 0, sizeof(exp_req));
  exp_req.hdr.Version = 1u;
  exp_req.hdr.PinId = KSCAMERA_EXTENDEDPROP_FILTERSCOPE;
  exp_req.hdr.Size = (ULONG)sizeof(exp_req);
  exp_req.hdr.Flags = KSCAMERA_EXTENDEDPROP_VIDEOPROCFLAG_MANUAL;
  exp_req.vp.VideoProc.Value.ull = (ULONGLONG)(c_dur / 100ULL);
  if (SUCCEEDED(nve_win_ks_prop_call(
          src, KSPROPERTY_CAMERACONTROL_EXTENDED_EXPOSUREMODE, KSPROPERTY_TYPE_SET,
          &exp_req, (ULONG)sizeof(exp_req)))) {
    any_applied = true;
  }

  struct {
    NveKsCameraExtHeader hdr;
    NveKsCameraExtVideoProcSetting vp;
  } iso_req;
  memset(&iso_req, 0, sizeof(iso_req));
  iso_req.hdr.Version = 1u;
  iso_req.hdr.PinId = KSCAMERA_EXTENDEDPROP_FILTERSCOPE;
  iso_req.hdr.Size = (ULONG)sizeof(iso_req);
  iso_req.hdr.Flags = KSCAMERA_EXTENDEDPROP_ISO_MANUAL;
  iso_req.vp.VideoProc.Value.ul = (ULONG)lroundf(c_iso);
  if (SUCCEEDED(nve_win_ks_prop_call(
          src, KSPROPERTY_CAMERACONTROL_EXTENDED_ISO_ADVANCED, KSPROPERTY_TYPE_SET,
          &iso_req, (ULONG)sizeof(iso_req)))) {
    any_applied = true;
  }

  if (!any_applied && s->ranges.has_exposure) {
    IAMCameraControl* ctrl = NULL;
    if (SUCCEEDED(IMFMediaSource_QueryInterface(src, &IID_IAMCameraControl, (void**)&ctrl)) &&
        ctrl != NULL) {
      const double sec = (double)c_dur * 1e-9;
      LONG log2_val = (LONG)lround(log2(sec > 1e-6 ? sec : 1e-6));
      if (log2_val < s->ranges.exp_min) log2_val = s->ranges.exp_min;
      if (log2_val > s->ranges.exp_max) log2_val = s->ranges.exp_max;
      if (SUCCEEDED(IAMCameraControl_Set(ctrl, CameraControl_Exposure, log2_val, CameraControl_Flags_Manual))) {
        any_applied = true;
      }
      IUnknown_Release((IUnknown*)ctrl);
    }
  }
  IUnknown_Release((IUnknown*)src);
  nve_win_cam_session_release(s);
  return any_applied ? NVE_MOD_OK : NVE_MOD_UNSUPPORTED;
}

int32_t nve_win_cam_set_white_balance_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraWhiteBalanceMode mode, float temperature_k, float tint) {
  float clamped_k = 0.0f;
  float clamped_tint = 0.0f;
  const int32_t vrc = nve_camera_win_clamp_white_balance(
      mode, temperature_k, tint, &clamped_k, &clamped_tint);
  if (vrc != NVE_MOD_OK) return vrc;

  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  IMFMediaSource* src = nve_win_cam_session_get_source(s);
  if (src == NULL) {
    nve_win_cam_session_release(s);
    return NVE_MOD_UNSUPPORTED;
  }

  struct {
    NveKsCameraExtHeader hdr;
    NveKsCameraExtVideoProcSetting vp;
  } wb_req;
  memset(&wb_req, 0, sizeof(wb_req));
  wb_req.hdr.Version = 1u;
  wb_req.hdr.PinId = KSCAMERA_EXTENDEDPROP_FILTERSCOPE;
  wb_req.hdr.Size = (ULONG)sizeof(wb_req);
  if (mode == NVE_HYBRID_CAMERA_WHITE_BALANCE_MODE_AUTO) {
    wb_req.hdr.Flags = KSCAMERA_EXTENDEDPROP_VIDEOPROCFLAG_AUTO;
  } else if (mode == NVE_HYBRID_CAMERA_WHITE_BALANCE_MODE_LOCKED) {
    wb_req.hdr.Flags = KSCAMERA_EXTENDEDPROP_VIDEOPROCFLAG_LOCK;
  } else {
    wb_req.hdr.Flags = KSCAMERA_EXTENDEDPROP_VIDEOPROCFLAG_MANUAL;
    wb_req.vp.Mode = KSCAMERA_EXTENDEDPROP_WHITEBALANCE_TEMPERATURE;
    wb_req.vp.VideoProc.Value.ul = (ULONG)lroundf(clamped_k);
  }
  if (SUCCEEDED(nve_win_ks_prop_call(
          src, KSPROPERTY_CAMERACONTROL_EXTENDED_WHITEBALANCEMODE, KSPROPERTY_TYPE_SET,
          &wb_req, (ULONG)sizeof(wb_req)))) {
    IUnknown_Release((IUnknown*)src);
    nve_win_cam_session_release(s);
    return NVE_MOD_OK;
  }

  int32_t rc = NVE_MOD_UNSUPPORTED;
  if (s->ranges.has_wb) {
    IAMVideoProcAmp* amp = NULL;
    if (SUCCEEDED(IMFMediaSource_QueryInterface(src, &IID_IAMVideoProcAmp, (void**)&amp)) &&
        amp != NULL) {
      LONG cur_v = (LONG)lroundf(clamped_k);
      LONG cur_f = VideoProcAmp_Flags_Auto;
      if (mode == NVE_HYBRID_CAMERA_WHITE_BALANCE_MODE_LOCKED) {
        (void)IAMVideoProcAmp_Get(amp, VideoProcAmp_WhiteBalance, &cur_v, &cur_f);
        cur_f = VideoProcAmp_Flags_Manual;
      } else if (mode == NVE_HYBRID_CAMERA_WHITE_BALANCE_MODE_MANUAL) {
        if (cur_v < s->ranges.wb_min) cur_v = s->ranges.wb_min;
        if (cur_v > s->ranges.wb_max) cur_v = s->ranges.wb_max;
        cur_f = VideoProcAmp_Flags_Manual;
      }
      if (SUCCEEDED(IAMVideoProcAmp_Set(amp, VideoProcAmp_WhiteBalance, cur_v, cur_f))) {
        rc = NVE_MOD_OK;
      }
      IUnknown_Release((IUnknown*)amp);
    }
  }
  IUnknown_Release((IUnknown*)src);
  nve_win_cam_session_release(s);
  return rc;
}

int32_t nve_win_cam_set_3a_lock_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb) {
  if (lock_af > 1u || lock_ae > 1u || lock_awb > 1u) return NVE_MOD_INVALID_ARG;
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  IMFMediaSource* src = nve_win_cam_session_get_source(s);
  if (src == NULL) {
    nve_win_cam_session_release(s);
    return NVE_MOD_UNSUPPORTED;
  }

  bool any_ok = false;
  struct {
    NveKsCameraExtHeader hdr;
    NveKsCameraExtVideoProcSetting vp;
  } req;

  memset(&req, 0, sizeof(req));
  req.hdr.Version = 1u;
  req.hdr.PinId = KSCAMERA_EXTENDEDPROP_FILTERSCOPE;
  req.hdr.Size = (ULONG)sizeof(req);
  req.hdr.Flags = lock_af != 0u
                      ? KSCAMERA_EXTENDEDPROP_FOCUS_CONTINUOUSLOCK
                      : KSCAMERA_EXTENDEDPROP_FOCUS_CONTINUOUS;
  if (SUCCEEDED(nve_win_ks_prop_call(
          src, KSPROPERTY_CAMERACONTROL_EXTENDED_FOCUSMODE, KSPROPERTY_TYPE_SET,
          &req, (ULONG)sizeof(req)))) {
    any_ok = true;
  }

  req.hdr.Flags = lock_ae != 0u
                      ? KSCAMERA_EXTENDEDPROP_VIDEOPROCFLAG_LOCK
                      : KSCAMERA_EXTENDEDPROP_VIDEOPROCFLAG_AUTO;
  if (SUCCEEDED(nve_win_ks_prop_call(
          src, KSPROPERTY_CAMERACONTROL_EXTENDED_EXPOSUREMODE, KSPROPERTY_TYPE_SET,
          &req, (ULONG)sizeof(req)))) {
    any_ok = true;
  }

  req.hdr.Flags = lock_awb != 0u
                      ? KSCAMERA_EXTENDEDPROP_VIDEOPROCFLAG_LOCK
                      : KSCAMERA_EXTENDEDPROP_VIDEOPROCFLAG_AUTO;
  if (SUCCEEDED(nve_win_ks_prop_call(
          src, KSPROPERTY_CAMERACONTROL_EXTENDED_WHITEBALANCEMODE, KSPROPERTY_TYPE_SET,
          &req, (ULONG)sizeof(req)))) {
    any_ok = true;
  }

  if (!any_ok) {
    IAMCameraControl* ctrl = NULL;
    if (SUCCEEDED(IMFMediaSource_QueryInterface(src, &IID_IAMCameraControl, (void**)&ctrl)) &&
        ctrl != NULL) {
      LONG v = 0, f = 0;
      if (SUCCEEDED(IAMCameraControl_Get(ctrl, CameraControl_Focus, &v, &f)) &&
          SUCCEEDED(IAMCameraControl_Set(
              ctrl, CameraControl_Focus, v,
              lock_af != 0u ? CameraControl_Flags_Manual : CameraControl_Flags_Auto))) {
        any_ok = true;
      }
      if (SUCCEEDED(IAMCameraControl_Get(ctrl, CameraControl_Exposure, &v, &f)) &&
          SUCCEEDED(IAMCameraControl_Set(
              ctrl, CameraControl_Exposure, v,
              lock_ae != 0u ? CameraControl_Flags_Manual : CameraControl_Flags_Auto))) {
        any_ok = true;
      }
      IUnknown_Release((IUnknown*)ctrl);
    }
    IAMVideoProcAmp* amp = NULL;
    if (SUCCEEDED(IMFMediaSource_QueryInterface(src, &IID_IAMVideoProcAmp, (void**)&amp)) &&
        amp != NULL) {
      LONG v = 0, f = 0;
      if (SUCCEEDED(IAMVideoProcAmp_Get(amp, VideoProcAmp_WhiteBalance, &v, &f)) &&
          SUCCEEDED(IAMVideoProcAmp_Set(
              amp, VideoProcAmp_WhiteBalance, v,
              lock_awb != 0u ? VideoProcAmp_Flags_Manual : VideoProcAmp_Flags_Auto))) {
        any_ok = true;
      }
      IUnknown_Release((IUnknown*)amp);
    }
  }

  IUnknown_Release((IUnknown*)src);
  nve_win_cam_session_release(s);
  return any_ok ? NVE_MOD_OK : NVE_MOD_UNSUPPORTED;
}

#endif /* _WIN32 */
