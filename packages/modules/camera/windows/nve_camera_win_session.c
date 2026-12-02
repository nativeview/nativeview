/* Windows Media Foundation `IMFCaptureEngine` session lifecycle, format negotiation,
 * `IMFCapturePreviewSink_AddStream` + `SetSampleCallback` wiring, async `StopPreview` drain,
 * pure-C11 COM event/sample callbacks, and DXGI HWND preview binding (never `SetRenderHandle`). */
#include "nve_camera_win_internal.h"

#ifdef _WIN32

#include <stdlib.h>
#include <string.h>

enum { NVE_WIN_CAM_MAX_NEGOTIATE_FORMATS = 128u };

typedef struct NveWinEventCallback {
  IMFCaptureEngineOnEventCallback iface;
  volatile LONG ref_count;
  NveWinCameraSession* session;
} NveWinEventCallback;

static HRESULT STDMETHODCALLTYPE nve_ev_qi(
    IMFCaptureEngineOnEventCallback* self, REFIID riid, void** ppv) {
  if (ppv == NULL) return E_POINTER;
  if (IsEqualIID(riid, &IID_IUnknown) || IsEqualIID(riid, &IID_IMFCaptureEngineOnEventCallback)) {
    *ppv = self;
    IMFCaptureEngineOnEventCallback_AddRef(self);
    return S_OK;
  }
  *ppv = NULL;
  return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE nve_ev_addref(IMFCaptureEngineOnEventCallback* self) {
  return (ULONG)InterlockedIncrement(&((NveWinEventCallback*)self)->ref_count);
}

static ULONG STDMETHODCALLTYPE nve_ev_release(IMFCaptureEngineOnEventCallback* self) {
  NveWinEventCallback* cb = (NveWinEventCallback*)self;
  const LONG rc = InterlockedDecrement(&cb->ref_count);
  if (rc == 0) {
    nve_win_cam_session_release(cb->session);
    free(cb);
  }
  return (ULONG)rc;
}

static HRESULT STDMETHODCALLTYPE nve_ev_on_event(
    IMFCaptureEngineOnEventCallback* self, IMFMediaEvent* ev) {
  NveWinEventCallback* cb = (NveWinEventCallback*)self;
  if (ev == NULL || cb->session == NULL) return S_OK;
  GUID ext_type;
  HRESULT status = S_OK;
  (void)IMFMediaEvent_GetStatus(ev, &status);
  if (SUCCEEDED(IMFMediaEvent_GetExtendedType(ev, &ext_type))) {
    if (IsEqualGUID(&ext_type, &MF_CAPTURE_ENGINE_INITIALIZED)) {
      cb->session->init_hr = status;
      if (cb->session->init_event != NULL) SetEvent(cb->session->init_event);
    } else if (IsEqualGUID(&ext_type, &MF_CAPTURE_ENGINE_PREVIEW_STOPPED)) {
      if (cb->session->stop_event != NULL) SetEvent(cb->session->stop_event);
    } else if (IsEqualGUID(&ext_type, &MF_CAPTURE_ENGINE_ERROR) && FAILED(status)) {
      NveDirectEventSink sink;
      if (nve_win_cam_begin_sink_cb(cb->session->core, &sink)) {
        (void)nve_mod_camera_push_error(
            sink, cb->session->surface, cb->session->session_id,
            NVE_HYBRID_CAMERA_ERROR_CODE_HARDWARE_DISCONNECTED,
            nve_c11_str_view("MF capture engine error"));
        nve_win_cam_end_sink_cb(cb->session->core);
      }
    }
  }
  return S_OK;
}

static const IMFCaptureEngineOnEventCallbackVtbl g_ev_vtbl = {
    nve_ev_qi, nve_ev_addref, nve_ev_release, nve_ev_on_event};

typedef struct NveWinSampleCallback {
  IMFCaptureEngineOnSampleCallback iface;
  volatile LONG ref_count;
  NveWinCameraSession* session;
} NveWinSampleCallback;

static HRESULT STDMETHODCALLTYPE nve_smp_qi(
    IMFCaptureEngineOnSampleCallback* self, REFIID riid, void** ppv) {
  if (ppv == NULL) return E_POINTER;
  if (IsEqualIID(riid, &IID_IUnknown) || IsEqualIID(riid, &IID_IMFCaptureEngineOnSampleCallback)) {
    *ppv = self;
    IMFCaptureEngineOnSampleCallback_AddRef(self);
    return S_OK;
  }
  *ppv = NULL;
  return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE nve_smp_addref(IMFCaptureEngineOnSampleCallback* self) {
  return (ULONG)InterlockedIncrement(&((NveWinSampleCallback*)self)->ref_count);
}

static ULONG STDMETHODCALLTYPE nve_smp_release(IMFCaptureEngineOnSampleCallback* self) {
  NveWinSampleCallback* cb = (NveWinSampleCallback*)self;
  const LONG rc = InterlockedDecrement(&cb->ref_count);
  if (rc == 0) {
    nve_win_cam_session_release(cb->session);
    free(cb);
  }
  return (ULONG)rc;
}

static HRESULT STDMETHODCALLTYPE nve_smp_on_sample(
    IMFCaptureEngineOnSampleCallback* self, IMFSample* sample) {
  NveWinSampleCallback* cb = (NveWinSampleCallback*)self;
  if (cb->session != NULL && sample != NULL) {
    nve_win_cam_session_emit_sample(cb->session, sample);
  }
  return S_OK;
}

static const IMFCaptureEngineOnSampleCallbackVtbl g_smp_vtbl = {
    nve_smp_qi, nve_smp_addref, nve_smp_release, nve_smp_on_sample};

static void nve_win_build_format_request(
    const NveHybridCameraSessionConfigDecodeView* cfg, NveCamWinFormatRequest* out_req) {
  memset(out_req, 0, sizeof(*out_req));
  if (cfg == NULL) return;
  out_req->has_format_id = cfg->has_format_id;
  out_req->format_id = cfg->format_id;
  out_req->target_fps = cfg->target_fps;
  out_req->want_hdr = cfg->enable_hdr;

  NveC11WireReader r;
  uint32_t count = 0u;
  if (nve_hybrid_camera_camera_session_config_constraints_iter_init(cfg, &r, &count)) {
    for (uint32_t i = 0u; i < count; ++i) {
      NveHybridCameraConstraintView c;
      if (!nve_hybrid_camera_camera_session_config_constraints_iter_next(&r, &c)) break;
      if ((c.kind == NVE_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_RESOLUTION ||
           c.kind == NVE_HYBRID_CAMERA_CONSTRAINT_KIND_PHOTO_RESOLUTION) &&
          c.target_width > 0u && c.target_height > 0u && out_req->target_width == 0u) {
        out_req->target_width = c.target_width;
        out_req->target_height = c.target_height;
      } else if (c.kind == NVE_HYBRID_CAMERA_CONSTRAINT_KIND_FPS && c.target_fps > 0.0f &&
                 out_req->target_fps <= 0.0f) {
        out_req->target_fps = c.target_fps;
      } else if (c.kind == NVE_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_HDR && c.target_bool) {
        out_req->want_hdr = true;
      }
    }
  }
}

static IMFMediaType* nve_win_negotiate_preview_media_type(
    NveWinCameraSession* s,
    IMFCaptureSource* cap_src,
    const NveHybridCameraSessionConfigDecodeView* cfg) {
  if (cap_src == NULL) return NULL;
  NveCamWinFormatCandidate cands[NVE_WIN_CAM_MAX_NEGOTIATE_FORMATS];
  IMFMediaType* types[NVE_WIN_CAM_MAX_NEGOTIATE_FORMATS];
  size_t count = 0u;

  for (DWORD idx = 0u; count < NVE_WIN_CAM_MAX_NEGOTIATE_FORMATS; ++idx) {
    IMFMediaType* mt = NULL;
    const HRESULT hr = IMFCaptureSource_GetAvailableDeviceMediaType(
        cap_src, (DWORD)MF_CAPTURE_ENGINE_PREFERRED_SOURCE_STREAM_FOR_VIDEO_PREVIEW, idx, &mt);
    if (FAILED(hr) || mt == NULL) break;

    GUID sub;
    UINT64 sz_packed = 0u;
    const uint32_t fcc =
        SUCCEEDED(IMFMediaType_GetGUID(mt, &MF_MT_SUBTYPE, &sub))
            ? nve_win_cam_mf_subtype_to_fourcc(&sub)
            : 0u;
    NveHybridCameraPixelFormatKind pf = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12;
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
        cands[count].format_id = (uint32_t)(idx + 1u);
        cands[count].width = fw;
        cands[count].height = fh;
        cands[count].min_fps = fps;
        cands[count].max_fps = fps;
        cands[count].fourcc = fcc;
        cands[count].is_hdr = (fcc == NVE_WIN_CAM_FCC_P010);
        types[count] = mt;
        count += 1u;
        continue;
      }
    }
    IUnknown_Release((IUnknown*)mt);
  }

  if (count == 0u) return NULL;
  NveCamWinFormatRequest req;
  nve_win_build_format_request(cfg, &req);
  const size_t best = nve_camera_win_select_best_format(cands, count, &req);
  const size_t pick = best < count ? best : 0u;
  IMFMediaType* chosen = types[pick];
  IUnknown_AddRef((IUnknown*)chosen);
  for (size_t i = 0u; i < count; ++i) {
    IUnknown_Release((IUnknown*)types[i]);
  }

  (void)IMFCaptureSource_SetCurrentDeviceMediaType(
      cap_src, (DWORD)MF_CAPTURE_ENGINE_PREFERRED_SOURCE_STREAM_FOR_VIDEO_PREVIEW, chosen);
  s->width = cands[pick].width;
  s->height = cands[pick].height;
  UINT64 fps_packed = 0u;
  if (SUCCEEDED(IMFMediaType_GetUINT64(chosen, &MF_MT_FRAME_RATE, &fps_packed)) &&
      (uint32_t)(fps_packed >> 32u) > 0u && (uint32_t)(fps_packed & 0xFFFFFFFFu) > 0u) {
    s->fps_num = (uint32_t)(fps_packed >> 32u);
    s->fps_den = (uint32_t)(fps_packed & 0xFFFFFFFFu);
  } else {
    s->fps_num = 30u;
    s->fps_den = 1u;
  }
  GUID sub = MFVideoFormat_NV12;
  if (SUCCEEDED(IMFMediaType_GetGUID(chosen, &MF_MT_SUBTYPE, &sub))) {
    s->video_subtype = sub;
  }
  return chosen;
}

static int32_t nve_win_init_engine_for_session(
    NveWinCameraSession* s, const NveHybridCameraSessionConfigDecodeView* cfg) {
  IMFActivate* act = nve_win_cam_activate_for_config(cfg, s->device_id_w, 512u, &s->is_front);
  if (act == NULL) return NVE_MOD_NOT_FOUND;

  HRESULT hr = IMFActivate_ActivateObject(act, &IID_IMFMediaSource, (void**)&s->video_source);
  IUnknown_Release((IUnknown*)act);
  if (FAILED(hr) || s->video_source == NULL) return NVE_MOD_IO_ERROR;

  nve_win_cam_probe_device_controls(s->video_source, &s->ranges);
  s->width = 1280u;
  s->height = 720u;
  s->fps_num = 30u;
  s->fps_den = 1u;
  s->video_subtype = MFVideoFormat_NV12;
  s->sensor_orientation_exif = 1u;
  s->hdr_enabled = cfg->enable_hdr;
  s->enable_audio = cfg->enable_audio;

  if (!nve_win_cam_d3d_ring_init(&s->ring, s->width, s->height)) {
    return NVE_MOD_INTERNAL_ERROR;
  }

  IMFCaptureEngineClassFactory* factory = NULL;
  hr = CoCreateInstance(
      &CLSID_MFCaptureEngineClassFactory, NULL, CLSCTX_INPROC_SERVER,
      &IID_IMFCaptureEngineClassFactory, (void**)&factory);
  if (FAILED(hr) || factory == NULL) return NVE_MOD_UNSUPPORTED;

  hr = IMFCaptureEngineClassFactory_CreateInstance(
      factory, &CLSID_MFCaptureEngine, &IID_IMFCaptureEngine, (void**)&s->engine);
  IUnknown_Release((IUnknown*)factory);
  if (FAILED(hr) || s->engine == NULL) return NVE_MOD_INTERNAL_ERROR;

  NveWinEventCallback* ev_cb = (NveWinEventCallback*)calloc(1u, sizeof(NveWinEventCallback));
  NveWinSampleCallback* smp_cb = (NveWinSampleCallback*)calloc(1u, sizeof(NveWinSampleCallback));
  if (ev_cb == NULL || smp_cb == NULL) {
    free(ev_cb);
    free(smp_cb);
    return NVE_MOD_INTERNAL_ERROR;
  }
  ev_cb->iface.lpVtbl = (IMFCaptureEngineOnEventCallbackVtbl*)&g_ev_vtbl;
  ev_cb->ref_count = 1;
  ev_cb->session = s;
  nve_win_cam_session_acquire(s);
  s->event_cb = &ev_cb->iface;

  smp_cb->iface.lpVtbl = (IMFCaptureEngineOnSampleCallbackVtbl*)&g_smp_vtbl;
  smp_cb->ref_count = 1;
  smp_cb->session = s;
  nve_win_cam_session_acquire(s);
  s->sample_cb = &smp_cb->iface;

  s->init_event = CreateEventW(NULL, TRUE, FALSE, NULL);
  s->stop_event = CreateEventW(NULL, TRUE, FALSE, NULL);
  if (s->init_event == NULL || s->stop_event == NULL) return NVE_MOD_INTERNAL_ERROR;
  s->init_hr = E_FAIL;

  IMFAttributes* init_attrs = NULL;
  if (SUCCEEDED(MFCreateAttributes(&init_attrs, 2u)) && init_attrs != NULL) {
    if (s->ring.dxgi_mgr != NULL) {
      (void)IMFAttributes_SetUnknown(
          init_attrs, &MF_CAPTURE_ENGINE_D3D_MANAGER, (IUnknown*)s->ring.dxgi_mgr);
    }
    /* Always video-only on IMFCaptureEngine; audio recording opens its own AUDCAP IMFSourceReader. */
    (void)IMFAttributes_SetUINT32(init_attrs, &MF_CAPTURE_ENGINE_USE_VIDEO_DEVICE_ONLY, 1u);
  }

  hr = IMFCaptureEngine_Initialize(
      s->engine, s->event_cb, init_attrs, NULL, (IUnknown*)s->video_source);
  NVE_COM_SAFE_RELEASE(init_attrs);
  if (FAILED(hr)) return NVE_MOD_IO_ERROR;

  if (WaitForSingleObject(s->init_event, 5000u) != WAIT_OBJECT_0 || FAILED(s->init_hr)) {
    return NVE_MOD_IO_ERROR;
  }

  IMFCaptureSource* cap_src = NULL;
  IMFMediaType* chosen_mt = NULL;
  if (SUCCEEDED(IMFCaptureEngine_GetSource(s->engine, &cap_src)) && cap_src != NULL) {
    chosen_mt = nve_win_negotiate_preview_media_type(s, cap_src, cfg);
    IUnknown_Release((IUnknown*)cap_src);
    if (s->width > 0u && s->height > 0u) {
      (void)nve_win_cam_d3d_ring_resize(&s->ring, s->width, s->height);
    }
  }

  IMFCaptureSink* sink = NULL;
  if (FAILED(IMFCaptureEngine_GetSink(s->engine, MF_CAPTURE_ENGINE_SINK_TYPE_PREVIEW, &sink)) ||
      sink == NULL) {
    NVE_COM_SAFE_RELEASE(chosen_mt);
    return NVE_MOD_IO_ERROR;
  }
  hr = IMFCaptureSink_QueryInterface(sink, &IID_IMFCapturePreviewSink, (void**)&s->preview_sink);
  IUnknown_Release((IUnknown*)sink);
  if (FAILED(hr) || s->preview_sink == NULL) {
    NVE_COM_SAFE_RELEASE(chosen_mt);
    return NVE_MOD_IO_ERROR;
  }

  (void)IMFCapturePreviewSink_RemoveAllStreams(s->preview_sink);
  IMFMediaType* preview_mt = chosen_mt;
  if (preview_mt == NULL && SUCCEEDED(MFCreateMediaType(&preview_mt)) && preview_mt != NULL) {
    (void)IMFMediaType_SetGUID(preview_mt, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
    (void)IMFMediaType_SetGUID(preview_mt, &MF_MT_SUBTYPE, &MFVideoFormat_NV12);
    (void)IMFMediaType_SetUINT64(
        preview_mt, &MF_MT_FRAME_SIZE, ((UINT64)s->width << 32u) | (UINT64)s->height);
    (void)IMFMediaType_SetUINT64(
        preview_mt, &MF_MT_FRAME_RATE, ((UINT64)s->fps_num << 32u) | (UINT64)s->fps_den);
  }
  DWORD stream_sink_idx = 0u;
  hr = IMFCapturePreviewSink_AddStream(
      s->preview_sink, (DWORD)MF_CAPTURE_ENGINE_PREFERRED_SOURCE_STREAM_FOR_VIDEO_PREVIEW,
      preview_mt, NULL, &stream_sink_idx);
  NVE_COM_SAFE_RELEASE(preview_mt);
  if (FAILED(hr)) return NVE_MOD_IO_ERROR;

  s->preview_stream_idx = stream_sink_idx;
  hr = IMFCapturePreviewSink_SetSampleCallback(s->preview_sink, stream_sink_idx, s->sample_cb);
  if (FAILED(hr)) return NVE_MOD_IO_ERROR;
  return NVE_MOD_OK;
}

int32_t nve_win_cam_open_session_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx) {
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridCameraSessionConfigDecodeView cfg;
  if (!nve_hybrid_camera_decode_camera_session_config_exact(config_ptr, config_len, &cfg)) {
    return NVE_MOD_CODEC;
  }
  if (nve_win_cam_cancel_is_recorded(core, request_id)) {
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }

  bool com_inited = false;
  if (!nve_win_cam_thread_com_enter(&com_inited) || !nve_win_cam_core_ensure_mf(core)) {
    nve_win_cam_thread_com_leave(com_inited);
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_INTERNAL_ERROR);
    return NVE_MOD_OK;
  }

  NveWinCameraSession* s = (NveWinCameraSession*)calloc(1u, sizeof(NveWinCameraSession));
  if (s == NULL) {
    nve_win_cam_thread_com_leave(com_inited);
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_INTERNAL_ERROR);
    return NVE_MOD_OK;
  }
  const NveSurfaceToken canon = nve_camera_win_surface_canonical(surface);
  s->ref_count = 1;
  s->core = core;
  nve_win_cam_core_acquire(core);
  s->surface = canon;
  s->current_zoom = 1.0f;
  InitializeSRWLock(&s->state_lock);
  InitializeSRWLock(&s->zoom_ramp.op_lock);

  const int32_t rc = nve_win_init_engine_for_session(s, &cfg);
  if (rc != NVE_MOD_OK) {
    nve_win_cam_session_close_sync(s);
    nve_win_cam_session_release(s);
    nve_win_cam_thread_com_leave(com_inited);
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, rc);
    return NVE_MOD_OK;
  }

  const uint32_t sid = nve_win_cam_session_register(core, s);
  if (sid == 0u) {
    nve_win_cam_session_close_sync(s);
    nve_win_cam_session_release(s);
    nve_win_cam_thread_com_leave(com_inited);
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_INTERNAL_ERROR);
    return NVE_MOD_OK;
  }

  bool is_active = false;
  if (cfg.active) {
    IMFCaptureEngine* eng = nve_win_cam_session_get_engine(s);
    if (eng != NULL) {
      if (SUCCEEDED(IMFCaptureEngine_StartPreview(eng))) {
        AcquireSRWLockExclusive(&s->state_lock);
        s->active = true;
        ReleaseSRWLockExclusive(&s->state_lock);
        is_active = true;
      }
      IUnknown_Release((IUnknown*)eng);
    }
  }
  NveDirectEventSink sink;
  if (nve_win_cam_begin_sink_cb(core, &sink)) {
    (void)nve_mod_camera_push_session_state_changed(
        sink, canon, sid,
        is_active ? NVE_HYBRID_CAMERA_SESSION_STATE_ACTIVE : NVE_HYBRID_CAMERA_SESSION_STATE_READY);
    nve_win_cam_end_sink_cb(core);
  }
  nve_win_cam_session_release(s);
  nve_win_cam_thread_com_leave(com_inited);
  nve_mod_camera_open_session_complete_ok(on_done, done_ctx, request_id, sid);
  return NVE_MOD_OK;
}

int32_t nve_win_cam_configure_session_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx) {
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridCameraSessionConfigDecodeView cfg;
  if (!nve_hybrid_camera_decode_camera_session_config_exact(config_ptr, config_len, &cfg)) {
    return NVE_MOD_CODEC;
  }
  if (nve_win_cam_cancel_is_recorded(core, request_id)) {
    nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) {
    nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  int32_t rc = NVE_MOD_OK;
  if (cfg.zoom > 0.0f && cfg.zoom != 1.0f) {
    const int32_t zrc = nve_win_cam_set_zoom_impl(core, surface, session_id, cfg.zoom);
    if (zrc != NVE_MOD_OK && zrc != NVE_MOD_UNSUPPORTED) rc = zrc;
  }
  if (rc == NVE_MOD_OK && cfg.torch != NVE_HYBRID_CAMERA_TORCH_MODE_OFF) {
    const int32_t trc = nve_win_cam_set_torch_impl(core, surface, session_id, cfg.torch);
    if (trc != NVE_MOD_OK && trc != NVE_MOD_UNSUPPORTED) rc = trc;
  }
  if (rc == NVE_MOD_OK) {
    rc = nve_win_cam_set_active_impl(core, surface, session_id, cfg.active ? 1u : 0u);
  }
  nve_win_cam_session_release(s);
  if (rc != NVE_MOD_OK) {
    nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, rc);
  } else {
    nve_mod_camera_configure_session_complete_ok(on_done, done_ctx, request_id);
  }
  return NVE_MOD_OK;
}

int32_t nve_win_cam_set_active_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id, uint8_t active) {
  if (active > 1u) return NVE_MOD_INVALID_ARG;
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  int32_t rc = NVE_MOD_OK;
  if (!s->headless) {
    IMFCaptureEngine* eng = nve_win_cam_session_get_engine(s);
    if (eng != NULL) {
      if (active == 0u && s->stop_event != NULL) ResetEvent(s->stop_event);
      const HRESULT hr = active != 0u
                             ? IMFCaptureEngine_StartPreview(eng)
                             : IMFCaptureEngine_StopPreview(eng);
      if (FAILED(hr) && hr != MF_E_INVALIDREQUEST) {
        rc = NVE_MOD_IO_ERROR;
      } else if (active == 0u && SUCCEEDED(hr) && s->stop_event != NULL) {
        (void)WaitForSingleObject(s->stop_event, 2000u);
      }
      IUnknown_Release((IUnknown*)eng);
    }
  }
  if (rc == NVE_MOD_OK) {
    AcquireSRWLockExclusive(&s->state_lock);
    s->active = (active != 0u);
    ReleaseSRWLockExclusive(&s->state_lock);
    NveDirectEventSink sink;
    if (nve_win_cam_begin_sink_cb(core, &sink)) {
      (void)nve_mod_camera_push_session_state_changed(
          sink, s->surface, session_id,
          active != 0u ? NVE_HYBRID_CAMERA_SESSION_STATE_ACTIVE
                       : NVE_HYBRID_CAMERA_SESSION_STATE_READY);
      nve_win_cam_end_sink_cb(core);
    }
  }
  nve_win_cam_session_release(s);
  return rc;
}

void nve_win_cam_session_close_sync(NveWinCameraSession* s) {
  if (s == NULL) return;
  if (InterlockedExchange(&s->closed, 1) != 0) return;

  nve_win_cam_stop_zoom_ramp_sync(s);
  nve_win_cam_recorder_cancel_sync(s);

  IMFCaptureEngine* eng = NULL;
  bool was_active = false;
  AcquireSRWLockShared(&s->state_lock);
  eng = s->engine;
  was_active = s->active;
  if (eng != NULL) IUnknown_AddRef((IUnknown*)eng);
  ReleaseSRWLockShared(&s->state_lock);

  if (eng != NULL) {
    if (s->stop_event != NULL) ResetEvent(s->stop_event);
    const HRESULT hr = IMFCaptureEngine_StopPreview(eng);
    if (was_active && SUCCEEDED(hr) && s->stop_event != NULL) {
      (void)WaitForSingleObject(s->stop_event, 2000u);
    }
    IUnknown_Release((IUnknown*)eng);
  }

  IMFCapturePreviewSink* ps = NULL;
  IMFCaptureEngine* eng_owned = NULL;
  IMFCaptureEngineOnSampleCallback* smp = NULL;
  IMFCaptureEngineOnEventCallback* ev = NULL;
  IMFMediaSource* vsrc = NULL;
  AcquireSRWLockExclusive(&s->state_lock);
  s->active = false;
  ps = s->preview_sink;
  s->preview_sink = NULL;
  eng_owned = s->engine;
  s->engine = NULL;
  smp = s->sample_cb;
  s->sample_cb = NULL;
  ev = s->event_cb;
  s->event_cb = NULL;
  vsrc = s->video_source;
  s->video_source = NULL;
  ReleaseSRWLockExclusive(&s->state_lock);

  NVE_COM_SAFE_RELEASE(ps);
  NVE_COM_SAFE_RELEASE(eng_owned);
  NVE_COM_SAFE_RELEASE(smp);
  NVE_COM_SAFE_RELEASE(ev);
  if (vsrc != NULL) {
    (void)IMFMediaSource_Shutdown(vsrc);
    IUnknown_Release((IUnknown*)vsrc);
  }
  nve_win_cam_d3d_ring_destroy(&s->ring);

  if (s->session_id != 0u) {
    NveDirectEventSink sink;
    if (nve_win_cam_begin_sink_cb(s->core, &sink)) {
      (void)nve_mod_camera_push_session_state_changed(
          sink, s->surface, s->session_id, NVE_HYBRID_CAMERA_SESSION_STATE_CLOSED);
      nve_win_cam_end_sink_cb(s->core);
    }
    nve_win_cam_notify_session_closed(s->core, s->session_id);
  }
}

int32_t nve_win_cam_close_session_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id) {
  NveWinCameraSession* s = nve_win_cam_session_remove_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  nve_win_cam_session_close_sync(s);
  nve_win_cam_session_release(s);
  return NVE_MOD_OK;
}

int32_t nve_win_cam_session_attach_preview(
    NveWinCameraSession* s, HWND hwnd, uint8_t resize_mode,
    uint8_t mirror_mode, uint8_t orientation_lock) {
  if (s == NULL || hwnd == NULL) return NVE_MOD_INVALID_ARG;
  /* Never call `IMFCapturePreviewSink_SetRenderHandle` (it conflicts with `SetSampleCallback`
   * and disables frame emission, still capture, and video recording). Render preview from the
   * D3D11 ring onto `hwnd` via our DXGI swapchain instead. */
  AcquireSRWLockExclusive(&s->state_lock);
  s->preview_hwnd = hwnd;
  s->preview_resize_mode = resize_mode;
  s->preview_mirror_mode = mirror_mode;
  s->preview_orientation_lock = orientation_lock;
  ReleaseSRWLockExclusive(&s->state_lock);
  nve_win_cam_d3d_ring_set_preview_hwnd(&s->ring, hwnd);
  return NVE_MOD_OK;
}

void nve_win_cam_session_detach_preview(NveWinCameraSession* s, HWND hwnd) {
  if (s == NULL || hwnd == NULL) return;
  bool detached = false;
  AcquireSRWLockExclusive(&s->state_lock);
  if (s->preview_hwnd == hwnd) {
    s->preview_hwnd = NULL;
    detached = true;
  }
  ReleaseSRWLockExclusive(&s->state_lock);
  if (detached) nve_win_cam_d3d_ring_set_preview_hwnd(&s->ring, NULL);
}

void nve_win_cam_session_update_preview(
    NveWinCameraSession* s, HWND hwnd, uint8_t resize_mode,
    uint8_t mirror_mode, uint8_t orientation_lock) {
  if (s == NULL || hwnd == NULL) return;
  AcquireSRWLockExclusive(&s->state_lock);
  if (s->preview_hwnd == hwnd) {
    s->preview_resize_mode = resize_mode;
    s->preview_mirror_mode = mirror_mode;
    s->preview_orientation_lock = orientation_lock;
  }
  ReleaseSRWLockExclusive(&s->state_lock);
}

#endif /* _WIN32 */
