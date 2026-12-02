/* Windows Media Foundation device enumeration (`MFEnumDeviceSources`), format listing
 * (`IMFMediaTypeHandler`), `IAMCameraControl` + `IAMVideoProcAmp` + `IKsControl` capability
 * probing, and Windows Camera/Microphone ConsentStore (`NonPackaged`-aware) permission queries. */
#include "nve_camera_win_internal.h"

#ifdef _WIN32

#include <math.h>
#include <stdlib.h>
#include <string.h>

uint32_t nve_win_cam_mf_subtype_to_fourcc(const GUID* sub) {
  if (sub == NULL) return 0u;
  if (IsEqualGUID(sub, &MFVideoFormat_NV12)) return NVE_WIN_CAM_FCC_NV12;
  if (IsEqualGUID(sub, &MFVideoFormat_P010)) return NVE_WIN_CAM_FCC_P010;
  if (IsEqualGUID(sub, &MFVideoFormat_RGB32) || IsEqualGUID(sub, &MFVideoFormat_ARGB32)) {
    return NVE_WIN_CAM_FCC_BGRA;
  }
  if (IsEqualGUID(sub, &MFVideoFormat_YUY2)) return NVE_WIN_CAM_FCC_YUY2;
  if (IsEqualGUID(sub, &MFVideoFormat_MJPG)) return NVE_WIN_CAM_FCC_MJPG;
  return 0u;
}

static bool nve_win_wcs_contains_ci(const wchar_t* haystack, const wchar_t* needle) {
  if (haystack == NULL || needle == NULL || needle[0] == L'\0') return false;
  const size_t nlen = wcslen(needle);
  for (const wchar_t* p = haystack; *p != L'\0'; ++p) {
    size_t i = 0u;
    while (i < nlen && p[i] != L'\0') {
      wchar_t a = p[i];
      wchar_t b = needle[i];
      if (a >= L'A' && a <= L'Z') a = (wchar_t)(a + (L'a' - L'A'));
      if (b >= L'A' && b <= L'Z') b = (wchar_t)(b + (L'a' - L'A'));
      if (a != b) break;
      ++i;
    }
    if (i == nlen) return true;
  }
  return false;
}

static NveHybridCameraPosition nve_win_infer_position(const wchar_t* name, const wchar_t* sym) {
  if (nve_win_wcs_contains_ci(name, L"rear") || nve_win_wcs_contains_ci(name, L"back")) {
    return NVE_HYBRID_CAMERA_POSITION_BACK;
  }
  if (nve_win_wcs_contains_ci(name, L"front") || nve_win_wcs_contains_ci(name, L"integrated") ||
      nve_win_wcs_contains_ci(name, L"facetime") || nve_win_wcs_contains_ci(name, L"surface")) {
    return NVE_HYBRID_CAMERA_POSITION_FRONT;
  }
  if (nve_win_wcs_contains_ci(sym, L"usb#") || nve_win_wcs_contains_ci(name, L"usb")) {
    return NVE_HYBRID_CAMERA_POSITION_EXTERNAL;
  }
  return NVE_HYBRID_CAMERA_POSITION_FRONT;
}

static bool nve_win_reg_value_is_deny(HKEY root, const wchar_t* subkey) {
  wchar_t val[64];
  memset(val, 0, sizeof(val));
  DWORD sz = (DWORD)(sizeof(val) - sizeof(wchar_t));
  const LONG rc = RegGetValueW(root, subkey, L"Value", RRF_RT_REG_SZ, NULL, val, &sz);
  val[63] = L'\0';
  return rc == ERROR_SUCCESS && nve_win_wcs_contains_ci(val, L"deny");
}

static NveHybridCameraPermissionState nve_win_read_consent_store(const wchar_t* capability) {
  const wchar_t* prefix =
      L"Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\";
  wchar_t subkey[256];
  wchar_t nonpkg[256];
  nve_win_cam_wcs_copy(subkey, 256u, prefix);
  nve_win_cam_wcs_append(subkey, 256u, capability);
  nve_win_cam_wcs_copy(nonpkg, 256u, subkey);
  nve_win_cam_wcs_append(nonpkg, 256u, L"\\NonPackaged");

  const HKEY roots[2] = {HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
  for (size_t i = 0u; i < 2u; ++i) {
    if (nve_win_reg_value_is_deny(roots[i], subkey) ||
        nve_win_reg_value_is_deny(roots[i], nonpkg)) {
      return NVE_HYBRID_CAMERA_PERMISSION_STATE_DENIED;
    }
  }
  return NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED;
}

static void nve_win_probe_ks_controls(IMFMediaSource* source, NveWinDeviceRanges* out) {
  if (source == NULL || out == NULL) return;
  IKsControl* ks = NULL;
  if (FAILED(IMFMediaSource_QueryInterface(source, &NVE_IID_IKsControl, (void**)&ks)) ||
      ks == NULL) {
    return;
  }

  KSPROPERTY prop;
  memset(&prop, 0, sizeof(prop));
  prop.Set = NVE_KSPROPERTYSETID_EXTENDED_CAMERA_CONTROL;
  prop.Flags = KSPROPERTY_TYPE_GET;

  struct {
    NveKsCameraExtHeader hdr;
    NveKsCameraExtValue val;
  } torch_p;
  memset(&torch_p, 0, sizeof(torch_p));
  torch_p.hdr.Version = 1u;
  torch_p.hdr.PinId = KSCAMERA_EXTENDEDPROP_FILTERSCOPE;
  torch_p.hdr.Size = (ULONG)sizeof(torch_p);
  prop.Id = KSPROPERTY_CAMERACONTROL_EXTENDED_TORCHMODE;
  ULONG ret_bytes = 0u;
  if (SUCCEEDED(ks->lpVtbl->KsProperty(
          ks, &prop, (ULONG)sizeof(prop), &torch_p, (ULONG)sizeof(torch_p), &ret_bytes)) &&
      ((torch_p.hdr.Capability & KSCAMERA_EXTENDEDPROP_VIDEOTORCH_ON) != 0ULL)) {
    out->has_torch = true;
  }

  struct {
    NveKsCameraExtHeader hdr;
    NveKsCameraExtEvComp ev;
  } ev_p;
  memset(&ev_p, 0, sizeof(ev_p));
  ev_p.hdr.Version = 1u;
  ev_p.hdr.PinId = KSCAMERA_EXTENDEDPROP_FILTERSCOPE;
  ev_p.hdr.Size = (ULONG)sizeof(ev_p);
  prop.Id = KSPROPERTY_CAMERACONTROL_EXTENDED_EVCOMPENSATION;
  ret_bytes = 0u;
  if (SUCCEEDED(ks->lpVtbl->KsProperty(
          ks, &prop, (ULONG)sizeof(prop), &ev_p, (ULONG)sizeof(ev_p), &ret_bytes)) &&
      ev_p.ev.Max > ev_p.ev.Min) {
    const double div = (ev_p.hdr.Capability & KSCAMERA_EXTENDEDPROP_EVCOMP_SIXTHSTEP) ? 6.0
                       : (ev_p.hdr.Capability & KSCAMERA_EXTENDEDPROP_EVCOMP_QUARTERSTEP) ? 4.0
                       : (ev_p.hdr.Capability & KSCAMERA_EXTENDEDPROP_EVCOMP_THIRDSTEP) ? 3.0
                       : (ev_p.hdr.Capability & KSCAMERA_EXTENDEDPROP_EVCOMP_HALFSTEP) ? 2.0
                       : 1.0;
    out->has_ev_comp = true;
    out->min_ev = (float)((double)ev_p.ev.Min / div);
    out->max_ev = (float)((double)ev_p.ev.Max / div);
  }
  IUnknown_Release((IUnknown*)ks);
}

void nve_win_cam_probe_device_controls(IMFMediaSource* source, NveWinDeviceRanges* out) {
  if (out == NULL) return;
  memset(out, 0, sizeof(*out));
  out->min_zoom = 1.0f;
  out->max_zoom = 1.0f;
  if (source == NULL) return;

  IAMCameraControl* cam_ctrl = NULL;
  if (SUCCEEDED(IMFMediaSource_QueryInterface(source, &IID_IAMCameraControl, (void**)&cam_ctrl)) &&
      cam_ctrl != NULL) {
    LONG mn = 0, mx = 0, st = 0, def = 0, flags = 0;
    if (SUCCEEDED(IAMCameraControl_GetRange(cam_ctrl, CameraControl_Zoom, &mn, &mx, &st, &def, &flags)) &&
        mx > mn) {
      out->has_zoom = true;
      out->zoom_min = mn;
      out->zoom_max = mx;
      out->zoom_step = st > 0 ? st : 1;
      out->min_zoom = 1.0f;
      const float ratio = (mn > 0) ? ((float)mx / (float)mn) : (1.0f + (float)(mx - mn) * 0.1f);
      out->max_zoom = (isfinite(ratio) && ratio > 1.0f) ? ratio : 2.0f;
    }
    if (SUCCEEDED(IAMCameraControl_GetRange(cam_ctrl, CameraControl_Exposure, &mn, &mx, &st, &def, &flags)) &&
        mx > mn) {
      out->has_exposure = true;
      out->exp_min = mn;
      out->exp_max = mx;
      out->exp_step = st > 0 ? st : 1;
      out->supports_manual_3a = ((flags & CameraControl_Flags_Manual) != 0);
      out->min_iso = 50.0f;
      out->max_iso = 3200.0f;
      const double min_sec = pow(2.0, (double)mn);
      const double max_sec = pow(2.0, (double)mx);
      out->min_exp_ns = (min_sec > 0.0 && min_sec < 10.0) ? (uint64_t)(min_sec * 1e9) : 100000ULL;
      out->max_exp_ns = (max_sec > 0.0 && max_sec < 10.0) ? (uint64_t)(max_sec * 1e9) : 500000000ULL;
    }
    if (SUCCEEDED(IAMCameraControl_GetRange(cam_ctrl, CameraControl_Focus, &mn, &mx, &st, &def, &flags))) {
      out->has_focus = true;
    }
    IUnknown_Release((IUnknown*)cam_ctrl);
  }

  IAMVideoProcAmp* proc_amp = NULL;
  if (SUCCEEDED(IMFMediaSource_QueryInterface(source, &IID_IAMVideoProcAmp, (void**)&proc_amp)) &&
      proc_amp != NULL) {
    LONG mn = 0, mx = 0, st = 0, def = 0, flags = 0;
    if (SUCCEEDED(IAMVideoProcAmp_GetRange(
            proc_amp, VideoProcAmp_WhiteBalance, &mn, &mx, &st, &def, &flags)) &&
        mx > mn) {
      out->has_wb = true;
      out->wb_min = mn;
      out->wb_max = mx;
      out->wb_step = st > 0 ? st : 1;
    }
    IUnknown_Release((IUnknown*)proc_amp);
  }

  nve_win_probe_ks_controls(source, out);
}

static bool nve_win_enum_video_activates(IMFActivate*** out_list, UINT32* out_count) {
  *out_list = NULL;
  *out_count = 0u;
  IMFAttributes* attrs = NULL;
  if (FAILED(MFCreateAttributes(&attrs, 1u)) || attrs == NULL) return false;
  HRESULT hr = IMFAttributes_SetGUID(
      attrs, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID);
  if (SUCCEEDED(hr)) {
    hr = MFEnumDeviceSources(attrs, out_list, out_count);
  }
  IUnknown_Release((IUnknown*)attrs);
  return SUCCEEDED(hr);
}

static void nve_win_free_activates(IMFActivate** list, UINT32 count) {
  if (list == NULL) return;
  for (UINT32 i = 0u; i < count; ++i) {
    NVE_COM_SAFE_RELEASE(list[i]);
  }
  CoTaskMemFree(list);
}

int32_t nve_win_cam_capabilities_impl(
    void* host_ctx, NveSurfaceToken surface, NveHybridCameraCapabilities* out_ok) {
  (void)surface;
  if (host_ctx == NULL || out_ok == NULL) return NVE_MOD_INVALID_ARG;
  NveCameraWinCore* core = (NveCameraWinCore*)host_ctx;
  memset(out_ok, 0, sizeof(*out_ok));

  bool com_inited = false;
  if (!nve_win_cam_thread_com_enter(&com_inited) || !nve_win_cam_core_ensure_mf(core)) {
    nve_win_cam_thread_com_leave(com_inited);
    return NVE_MOD_OK;
  }

  /* Query device count via MFEnumDeviceSources WITHOUT activating/shutting down active cameras. */
  IMFActivate** devs = NULL;
  UINT32 count = 0u;
  if (nve_win_enum_video_activates(&devs, &count) && count > 0u) {
    out_ok->has_camera = true;
    out_ok->supports_photo = true;
    out_ok->supports_video_recording = true;
    out_ok->supports_multi_cam = count >= 2u;
    out_ok->supports_raw = false;
    out_ok->max_concurrent_sessions = count >= 2u ? 2u : 1u;

    AcquireSRWLockShared(&core->lock);
    for (uint32_t i = 0u; i < NVE_WIN_CAM_MAX_SESSIONS; ++i) {
      NveWinCameraSession* s = core->sessions[i];
      if (s != NULL && !s->headless) {
        if (s->ranges.has_torch) out_ok->supports_torch = true;
        if (s->hdr_enabled) out_ok->supports_hdr = true;
      }
    }
    ReleaseSRWLockShared(&core->lock);
  }
  nve_win_free_activates(devs, count);
  nve_win_cam_thread_com_leave(com_inited);
  return NVE_MOD_OK;
}

int32_t nve_win_cam_check_permission_impl(
    void* host_ctx, NveSurfaceToken surface, uint8_t include_audio,
    NveHybridCameraPermissionState* out_ok) {
  (void)surface;
  if (host_ctx == NULL || out_ok == NULL || include_audio > 1u) return NVE_MOD_INVALID_ARG;
  NveHybridCameraPermissionState cam = nve_win_read_consent_store(L"webcam");
  if (include_audio != 0u && cam == NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED) {
    const NveHybridCameraPermissionState mic = nve_win_read_consent_store(L"microphone");
    if (mic != NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED) cam = mic;
  }
  *out_ok = cam;
  return NVE_MOD_OK;
}

int32_t nve_win_cam_request_permission_impl(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint8_t include_audio,
    NveAsyncBytesDone on_done, void* done_ctx) {
  if (host_ctx == NULL || on_done == NULL || include_audio > 1u) return NVE_MOD_INVALID_ARG;
  NveCameraWinCore* core = (NveCameraWinCore*)host_ctx;
  if (nve_win_cam_cancel_is_recorded(core, request_id)) {
    nve_mod_camera_request_permission_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  NveHybridCameraPermissionState st = NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED;
  (void)nve_win_cam_check_permission_impl(host_ctx, surface, include_audio, &st);
  nve_mod_camera_request_permission_complete_ok(on_done, done_ctx, request_id, st);
  return NVE_MOD_OK;
}

int32_t nve_win_cam_list_devices_impl(
    void* host_ctx, NveSurfaceToken surface, NveBytesSink on_ok, void* ok_ctx) {
  (void)surface;
  if (host_ctx == NULL || on_ok == NULL) return NVE_MOD_INVALID_ARG;
  NveCameraWinCore* core = (NveCameraWinCore*)host_ctx;

  bool com_inited = false;
  if (!nve_win_cam_thread_com_enter(&com_inited) || !nve_win_cam_core_ensure_mf(core)) {
    nve_win_cam_thread_com_leave(com_inited);
    return NVE_MOD_INTERNAL_ERROR;
  }

  IMFActivate** devs = NULL;
  UINT32 raw_count = 0u;
  (void)nve_win_enum_video_activates(&devs, &raw_count);
  const size_t count =
      raw_count < (UINT32)NVE_C11_WIRE_MAX_ITEMS ? (size_t)raw_count : (size_t)NVE_C11_WIRE_MAX_ITEMS;

  NveC11WireWriter w;
  nve_c11_writer_init(&w);
  bool ok = nve_c11_writer_write_len_max(&w, count, (size_t)NVE_C11_WIRE_MAX_ITEMS);

  for (size_t i = 0u; ok && i < count; ++i) {
    WCHAR* sym_w = NULL;
    UINT32 sym_cch = 0u;
    WCHAR* name_w = NULL;
    UINT32 name_cch = 0u;
    (void)IMFActivate_GetAllocatedString(
        devs[i], &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, &sym_w, &sym_cch);
    (void)IMFActivate_GetAllocatedString(
        devs[i], &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &name_w, &name_cch);

    char sym_utf8[1024];
    char name_utf8[512];
    const size_t sym_len = nve_win_cam_wide_to_utf8(sym_w, sym_utf8, sizeof(sym_utf8));
    const size_t name_len = nve_win_cam_wide_to_utf8(name_w, name_utf8, sizeof(name_utf8));

    NveWinDeviceRanges ranges;
    memset(&ranges, 0, sizeof(ranges));
    ranges.min_zoom = 1.0f;
    ranges.max_zoom = 1.0f;
    /* Reuse capabilities from an already-open session so we never ShutDown a live camera! */
    NveWinCameraSession* live = nve_win_cam_session_lookup_by_device(core, sym_w);
    if (live != NULL) {
      AcquireSRWLockShared(&live->state_lock);
      ranges = live->ranges;
      ReleaseSRWLockShared(&live->state_lock);
      nve_win_cam_session_release(live);
    } else {
      IMFMediaSource* src = NULL;
      if (SUCCEEDED(IMFActivate_ActivateObject(devs[i], &IID_IMFMediaSource, (void**)&src)) &&
          src != NULL) {
        nve_win_cam_probe_device_controls(src, &ranges);
        (void)IMFMediaSource_Shutdown(src);
        IUnknown_Release((IUnknown*)src);
      }
    }

    const NveHybridCameraPosition pos = nve_win_infer_position(name_w, sym_w);
    NveHybridCameraDeviceInfoEncodeView v;
    memset(&v, 0, sizeof(v));
    v.id = nve_c11_str_view_len(sym_utf8, sym_len);
    v.name = nve_c11_str_view_len(name_len > 0u ? name_utf8 : "Windows Camera",
                                  name_len > 0u ? name_len : 14u);
    v.position = pos;
    v.lens_kind = (pos == NVE_HYBRID_CAMERA_POSITION_EXTERNAL)
                      ? NVE_HYBRID_CAMERA_LENS_KIND_EXTERNAL
                      : NVE_HYBRID_CAMERA_LENS_KIND_WIDE;
    v.has_flash = ranges.has_torch;
    v.has_torch = ranges.has_torch;
    v.is_multi_cam = false;
    v.min_zoom = ranges.min_zoom;
    v.max_zoom = ranges.max_zoom;
    v.neutral_zoom = 1.0f;
    v.min_exposure_bias = ranges.min_ev;
    v.max_exposure_bias = ranges.max_ev;
    v.sensor_orientation_deg = 0u;
    v.min_iso = ranges.min_iso;
    v.max_iso = ranges.max_iso;
    v.min_exposure_duration_ns = ranges.min_exp_ns;
    v.max_exposure_duration_ns = ranges.max_exp_ns;
    v.supports_manual_3a = ranges.supports_manual_3a;
    v.supports_wb_gains = ranges.has_wb;
    v.supports_raw = false;
    v.virtual_switch_over_zoom_factors_ptr = NULL;
    v.virtual_switch_over_zoom_factors_len = 0u;
    ok = nve_hybrid_camera_encode_camera_device_info(&w, &v);

    if (sym_w != NULL) CoTaskMemFree(sym_w);
    if (name_w != NULL) CoTaskMemFree(name_w);
  }

  const int32_t rc = ok ? nve_mod_camera_list_devices_reply_writer(on_ok, ok_ctx, &w)
                        : NVE_MOD_CODEC;
  nve_c11_writer_free(&w);
  nve_win_free_activates(devs, raw_count);
  nve_win_cam_thread_com_leave(com_inited);
  return rc;
}

int32_t nve_win_cam_list_formats_impl(
    void* host_ctx, NveSurfaceToken surface, const uint8_t* device_id_ptr, size_t device_id_len,
    NveBytesSink on_ok, void* ok_ctx) {
  (void)surface;
  if (host_ctx == NULL || on_ok == NULL || device_id_len == 0u || device_id_ptr == NULL) {
    return NVE_MOD_INVALID_ARG;
  }
  if (!nve_c11_utf8_valid(device_id_ptr, device_id_len)) return NVE_MOD_INVALID_ARG;
  wchar_t target_w[512];
  if (!nve_win_cam_utf8_to_wide((const char*)device_id_ptr, device_id_len, target_w, 512u)) {
    return NVE_MOD_INVALID_ARG;
  }
  NveCameraWinCore* core = (NveCameraWinCore*)host_ctx;

  bool com_inited = false;
  if (!nve_win_cam_thread_com_enter(&com_inited) || !nve_win_cam_core_ensure_mf(core)) {
    nve_win_cam_thread_com_leave(com_inited);
    return NVE_MOD_INTERNAL_ERROR;
  }

  IMFMediaSource* src = NULL;
  bool should_shutdown_src = false;
  NveWinCameraSession* live = nve_win_cam_session_lookup_by_device(core, target_w);
  if (live != NULL) {
    src = nve_win_cam_session_get_source(live);
    nve_win_cam_session_release(live);
  }
  if (src == NULL) {
    IMFActivate** devs = NULL;
    UINT32 dev_count = 0u;
    IMFActivate* matched = NULL;
    if (nve_win_enum_video_activates(&devs, &dev_count)) {
      for (UINT32 i = 0u; i < dev_count; ++i) {
        WCHAR* sym_w = NULL;
        UINT32 cch = 0u;
        if (SUCCEEDED(IMFActivate_GetAllocatedString(
                devs[i], &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, &sym_w, &cch)) &&
            sym_w != NULL) {
          if (wcscmp(sym_w, target_w) == 0) {
            matched = devs[i];
            IUnknown_AddRef((IUnknown*)matched);
          }
          CoTaskMemFree(sym_w);
          if (matched != NULL) break;
        }
      }
    }
    nve_win_free_activates(devs, dev_count);
    if (matched == NULL) {
      nve_win_cam_thread_com_leave(com_inited);
      return NVE_MOD_NOT_FOUND;
    }
    if (FAILED(IMFActivate_ActivateObject(matched, &IID_IMFMediaSource, (void**)&src)) ||
        src == NULL) {
      IUnknown_Release((IUnknown*)matched);
      nve_win_cam_thread_com_leave(com_inited);
      return NVE_MOD_IO_ERROR;
    }
    IUnknown_Release((IUnknown*)matched);
    should_shutdown_src = true;
  }

  NveC11WireWriter w;
  nve_c11_writer_init(&w);
  int32_t rc = NVE_MOD_OK;
  IMFPresentationDescriptor* pd = NULL;
  if (SUCCEEDED(IMFMediaSource_CreatePresentationDescriptor(src, &pd)) && pd != NULL) {
    IMFMediaTypeHandler* video_mth = NULL;
    DWORD sc = 0u;
    (void)IMFPresentationDescriptor_GetStreamDescriptorCount(pd, &sc);
    for (DWORD s = 0u; s < sc && video_mth == NULL; ++s) {
      BOOL sel = FALSE;
      IMFStreamDescriptor* sd = NULL;
      if (SUCCEEDED(IMFPresentationDescriptor_GetStreamDescriptorByIndex(pd, s, &sel, &sd)) &&
          sd != NULL) {
        IMFMediaTypeHandler* mth = NULL;
        GUID major;
        if (SUCCEEDED(IMFStreamDescriptor_GetMediaTypeHandler(sd, &mth)) && mth != NULL) {
          if (SUCCEEDED(IMFMediaTypeHandler_GetMajorType(mth, &major)) &&
              IsEqualGUID(&major, &MFMediaType_Video)) {
            video_mth = mth;
          } else {
            IUnknown_Release((IUnknown*)mth);
          }
        }
        IUnknown_Release((IUnknown*)sd);
      }
    }

    DWORD mtc = 0u;
    if (video_mth != NULL) (void)IMFMediaTypeHandler_GetMediaTypeCount(video_mth, &mtc);
    const size_t total =
        mtc < (DWORD)NVE_C11_WIRE_MAX_ITEMS ? (size_t)mtc : (size_t)NVE_C11_WIRE_MAX_ITEMS;

    size_t valid_count = 0u;
    for (size_t i = 0u; i < total; ++i) {
      IMFMediaType* mt = NULL;
      if (SUCCEEDED(IMFMediaTypeHandler_GetMediaTypeByIndex(video_mth, (DWORD)i, &mt)) &&
          mt != NULL) {
        GUID sub;
        UINT64 sz_packed = 0u;
        NveHybridCameraPixelFormatKind pf = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12;
        if (SUCCEEDED(IMFMediaType_GetGUID(mt, &MF_MT_SUBTYPE, &sub)) &&
            nve_camera_win_fourcc_to_pixel_format(nve_win_cam_mf_subtype_to_fourcc(&sub), &pf) &&
            SUCCEEDED(IMFMediaType_GetUINT64(mt, &MF_MT_FRAME_SIZE, &sz_packed)) &&
            (uint32_t)(sz_packed >> 32u) > 0u && (uint32_t)(sz_packed & 0xFFFFFFFFu) > 0u) {
          valid_count += 1u;
        }
        IUnknown_Release((IUnknown*)mt);
      }
    }

    bool ok = nve_c11_writer_write_len_max(&w, valid_count, (size_t)NVE_C11_WIRE_MAX_ITEMS);
    const NveHybridCameraStabilizationMode stab_off[1] = {NVE_HYBRID_CAMERA_STABILIZATION_MODE_OFF};
    for (size_t i = 0u; ok && i < total; ++i) {
      IMFMediaType* mt = NULL;
      if (SUCCEEDED(IMFMediaTypeHandler_GetMediaTypeByIndex(video_mth, (DWORD)i, &mt)) &&
          mt != NULL) {
        GUID sub;
        UINT64 sz_packed = 0u;
        NveHybridCameraPixelFormatKind pf = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12;
        const uint32_t fcc =
            SUCCEEDED(IMFMediaType_GetGUID(mt, &MF_MT_SUBTYPE, &sub))
                ? nve_win_cam_mf_subtype_to_fourcc(&sub)
                : 0u;
        if (nve_camera_win_fourcc_to_pixel_format(fcc, &pf) &&
            SUCCEEDED(IMFMediaType_GetUINT64(mt, &MF_MT_FRAME_SIZE, &sz_packed))) {
          const uint32_t fw = (uint32_t)(sz_packed >> 32u);
          const uint32_t fh = (uint32_t)(sz_packed & 0xFFFFFFFFu);
          if (fw > 0u && fh > 0u) {
            UINT64 fps_packed = 0u;
            float fps = 30.0f;
            if (SUCCEEDED(IMFMediaType_GetUINT64(mt, &MF_MT_FRAME_RATE, &fps_packed))) {
              const uint32_t num = (uint32_t)(fps_packed >> 32u);
              const uint32_t den = (uint32_t)(fps_packed & 0xFFFFFFFFu);
              if (den > 0u && num > 0u) fps = (float)num / (float)den;
            }
            NveHybridCameraFormatInfoEncodeView fv;
            memset(&fv, 0, sizeof(fv));
            fv.format_id = (uint32_t)(i + 1u);
            fv.photo_width = fw;
            fv.photo_height = fh;
            fv.video_width = fw;
            fv.video_height = fh;
            fv.min_fps = fps;
            fv.max_fps = fps;
            fv.supports_video_hdr = (fcc == NVE_WIN_CAM_FCC_P010);
            fv.pixel_format = pf;
            fv.supported_stabilization_ptr = stab_off;
            fv.supported_stabilization_len = 1u;
            ok = nve_hybrid_camera_encode_camera_format_info(&w, &fv);
          }
        }
        IUnknown_Release((IUnknown*)mt);
      }
    }
    NVE_COM_SAFE_RELEASE(video_mth);
    IUnknown_Release((IUnknown*)pd);
    rc = ok ? nve_mod_camera_list_formats_reply_writer(on_ok, ok_ctx, &w) : NVE_MOD_CODEC;
  } else {
    rc = NVE_MOD_IO_ERROR;
  }

  nve_c11_writer_free(&w);
  if (should_shutdown_src) (void)IMFMediaSource_Shutdown(src);
  IUnknown_Release((IUnknown*)src);
  nve_win_cam_thread_com_leave(com_inited);
  return rc;
}

IMFActivate* nve_win_cam_activate_for_config(
    const NveHybridCameraSessionConfigDecodeView* cfg,
    wchar_t* out_symlink,
    size_t out_symlink_cap,
    bool* out_is_front) {
  if (out_symlink != NULL && out_symlink_cap > 0u) out_symlink[0] = L'\0';
  if (out_is_front != NULL) *out_is_front = false;

  IMFActivate** devs = NULL;
  UINT32 count = 0u;
  if (!nve_win_enum_video_activates(&devs, &count) || count == 0u) {
    nve_win_free_activates(devs, count);
    return NULL;
  }

  wchar_t wanted_id[512];
  bool has_wanted = false;
  if (cfg != NULL && cfg->device_id.len > 0u && cfg->device_id.ptr != NULL) {
    has_wanted = nve_win_cam_utf8_to_wide(
        (const char*)cfg->device_id.ptr, cfg->device_id.len, wanted_id, 512u);
  }

  IMFActivate* chosen = NULL;
  for (UINT32 pass = 0u; pass < 3u && chosen == NULL; ++pass) {
    for (UINT32 i = 0u; i < count; ++i) {
      WCHAR* sym_w = NULL;
      UINT32 sym_cch = 0u;
      WCHAR* name_w = NULL;
      UINT32 name_cch = 0u;
      (void)IMFActivate_GetAllocatedString(
          devs[i], &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, &sym_w, &sym_cch);
      (void)IMFActivate_GetAllocatedString(
          devs[i], &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &name_w, &name_cch);
      const NveHybridCameraPosition pos = nve_win_infer_position(name_w, sym_w);

      bool match = false;
      if (pass == 0u && has_wanted && sym_w != NULL && wcscmp(sym_w, wanted_id) == 0) {
        match = true;
      } else if (pass == 1u && cfg != NULL && pos == cfg->position) {
        match = true;
      } else if (pass == 2u) {
        match = true;
      }
      if (match) {
        chosen = devs[i];
        IUnknown_AddRef((IUnknown*)chosen);
        if (out_symlink != NULL && out_symlink_cap > 0u && sym_w != NULL) {
          nve_win_cam_wcs_copy(out_symlink, out_symlink_cap, sym_w);
        }
        if (out_is_front != NULL) *out_is_front = (pos == NVE_HYBRID_CAMERA_POSITION_FRONT);
      }
      if (sym_w != NULL) CoTaskMemFree(sym_w);
      if (name_w != NULL) CoTaskMemFree(name_w);
      if (chosen != NULL) break;
    }
  }
  nve_win_free_activates(devs, count);
  return chosen;
}

#endif /* _WIN32 */
