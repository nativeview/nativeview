/* Windows Media Foundation `IMFCaptureEngine` session lifecycle, async `StopPreview` drain,
 * pure-C11 COM event/sample callbacks, and session open/configure/close ops. */
#include "internal.h"

#ifdef _WIN32

#include <stdlib.h>
#include <string.h>

typedef struct NvWinEventCallback {
  IMFCaptureEngineOnEventCallback iface;
  volatile LONG ref_count;
  NvWinCameraSession* session;
} NvWinEventCallback;

static HRESULT STDMETHODCALLTYPE nv_ev_qi(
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

static ULONG STDMETHODCALLTYPE nv_ev_addref(IMFCaptureEngineOnEventCallback* self) {
  return (ULONG)InterlockedIncrement(&((NvWinEventCallback*)self)->ref_count);
}

static ULONG STDMETHODCALLTYPE nv_ev_release(IMFCaptureEngineOnEventCallback* self) {
  NvWinEventCallback* cb = (NvWinEventCallback*)self;
  const LONG rc = InterlockedDecrement(&cb->ref_count);
  if (rc == 0) {
    nv_win_cam_session_release(cb->session);
    free(cb);
  }
  return (ULONG)rc;
}

static HRESULT STDMETHODCALLTYPE nv_ev_on_event(
    IMFCaptureEngineOnEventCallback* self, IMFMediaEvent* ev) {
  NvWinEventCallback* cb = (NvWinEventCallback*)self;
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
      NvDirectEventSink sink;
      if (nv_win_cam_begin_sink_cb(cb->session->core, &sink)) {
        (void)nv_mod_camera_push_error(
            sink, cb->session->surface, cb->session->session_id,
            NV_HYBRID_CAMERA_ERROR_CODE_HARDWARE_DISCONNECTED,
            nv_c11_str_view("MF capture engine error"));
        nv_win_cam_end_sink_cb(cb->session->core);
      }
    }
  }
  return S_OK;
}

static const IMFCaptureEngineOnEventCallbackVtbl g_ev_vtbl = {
    nv_ev_qi, nv_ev_addref, nv_ev_release, nv_ev_on_event};

typedef struct NvWinSampleCallback {
  IMFCaptureEngineOnSampleCallback iface;
  volatile LONG ref_count;
  NvWinCameraSession* session;
} NvWinSampleCallback;

static HRESULT STDMETHODCALLTYPE nv_smp_qi(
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

static ULONG STDMETHODCALLTYPE nv_smp_addref(IMFCaptureEngineOnSampleCallback* self) {
  return (ULONG)InterlockedIncrement(&((NvWinSampleCallback*)self)->ref_count);
}

static ULONG STDMETHODCALLTYPE nv_smp_release(IMFCaptureEngineOnSampleCallback* self) {
  NvWinSampleCallback* cb = (NvWinSampleCallback*)self;
  const LONG rc = InterlockedDecrement(&cb->ref_count);
  if (rc == 0) {
    nv_win_cam_session_release(cb->session);
    free(cb);
  }
  return (ULONG)rc;
}

static HRESULT STDMETHODCALLTYPE nv_smp_on_sample(
    IMFCaptureEngineOnSampleCallback* self, IMFSample* sample) {
  NvWinSampleCallback* cb = (NvWinSampleCallback*)self;
  if (cb->session != NULL && sample != NULL) {
    nv_win_cam_session_emit_sample(cb->session, sample);
  }
  return S_OK;
}

static const IMFCaptureEngineOnSampleCallbackVtbl g_smp_vtbl = {
    nv_smp_qi, nv_smp_addref, nv_smp_release, nv_smp_on_sample};

static int32_t nv_win_init_engine_for_session(
    NvWinCameraSession* s, const NvHybridCameraSessionConfigDecodeView* cfg) {
  IMFActivate* act = nv_win_cam_activate_for_config(cfg, s->device_id_w, 512u, &s->is_front);
  if (act == NULL) return NV_MOD_NOT_FOUND;

  HRESULT hr = IMFActivate_ActivateObject(act, &IID_IMFMediaSource, (void**)&s->video_source);
  IUnknown_Release((IUnknown*)act);
  if (FAILED(hr) || s->video_source == NULL) return NV_MOD_IO_ERROR;

  nv_win_cam_probe_device_controls(s->video_source, &s->ranges);
  s->width = 1280u;
  s->height = 720u;
  s->fps_num = 30u;
  s->fps_den = 1u;
  s->video_subtype = MFVideoFormat_NV12;
  s->sensor_orientation_exif = 1u;
  s->hdr_enabled = cfg->enable_hdr;
  s->enable_audio = cfg->enable_audio;

  if (!nv_win_cam_d3d_ring_init(&s->ring, s->width, s->height)) {
    return NV_MOD_INTERNAL_ERROR;
  }

  IMFCaptureEngineClassFactory* factory = NULL;
  hr = CoCreateInstance(
      &CLSID_MFCaptureEngineClassFactory, NULL, CLSCTX_INPROC_SERVER,
      &IID_IMFCaptureEngineClassFactory, (void**)&factory);
  if (FAILED(hr) || factory == NULL) return NV_MOD_UNSUPPORTED;

  hr = IMFCaptureEngineClassFactory_CreateInstance(
      factory, &CLSID_MFCaptureEngine, &IID_IMFCaptureEngine, (void**)&s->engine);
  IUnknown_Release((IUnknown*)factory);
  if (FAILED(hr) || s->engine == NULL) return NV_MOD_INTERNAL_ERROR;

  NvWinEventCallback* ev_cb = (NvWinEventCallback*)calloc(1u, sizeof(NvWinEventCallback));
  NvWinSampleCallback* smp_cb = (NvWinSampleCallback*)calloc(1u, sizeof(NvWinSampleCallback));
  if (ev_cb == NULL || smp_cb == NULL) {
    free(ev_cb);
    free(smp_cb);
    return NV_MOD_INTERNAL_ERROR;
  }
  ev_cb->iface.lpVtbl = (IMFCaptureEngineOnEventCallbackVtbl*)&g_ev_vtbl;
  ev_cb->ref_count = 1;
  ev_cb->session = s;
  nv_win_cam_session_acquire(s);
  s->event_cb = &ev_cb->iface;

  smp_cb->iface.lpVtbl = (IMFCaptureEngineOnSampleCallbackVtbl*)&g_smp_vtbl;
  smp_cb->ref_count = 1;
  smp_cb->session = s;
  nv_win_cam_session_acquire(s);
  s->sample_cb = &smp_cb->iface;

  s->init_event = CreateEventW(NULL, TRUE, FALSE, NULL);
  s->stop_event = CreateEventW(NULL, TRUE, FALSE, NULL);
  if (s->init_event == NULL || s->stop_event == NULL) return NV_MOD_INTERNAL_ERROR;
  s->init_hr = E_FAIL;

  IMFAttributes* init_attrs = NULL;
  if (SUCCEEDED(MFCreateAttributes(&init_attrs, 2u)) && init_attrs != NULL) {
    if (s->ring.dxgi_mgr != NULL) {
      (void)IMFAttributes_SetUnknown(
          init_attrs, &MF_CAPTURE_ENGINE_D3D_MANAGER, (IUnknown*)s->ring.dxgi_mgr);
    }
    (void)IMFAttributes_SetUINT32(init_attrs, &MF_CAPTURE_ENGINE_USE_VIDEO_DEVICE_ONLY, 1u);
  }

  hr = IMFCaptureEngine_Initialize(
      s->engine, s->event_cb, init_attrs, NULL, (IUnknown*)s->video_source);
  NV_COM_SAFE_RELEASE(init_attrs);
  if (FAILED(hr)) return NV_MOD_IO_ERROR;

  if (WaitForSingleObject(s->init_event, 5000u) != WAIT_OBJECT_0 || FAILED(s->init_hr)) {
    return NV_MOD_IO_ERROR;
  }

  return nv_win_cam_apply_preview_format(s, cfg, false);
}

int32_t nv_win_cam_open_session_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx) {
  if (core == NULL || on_done == NULL) return NV_MOD_INVALID_ARG;
  NvHybridCameraSessionConfigDecodeView cfg;
  if (!nv_hybrid_camera_decode_camera_session_config_exact(config_ptr, config_len, &cfg)) {
    return NV_MOD_CODEC;
  }
  if (cfg.has_max_photo_dimensions &&
      (cfg.max_photo_dimensions.width == 0u || cfg.max_photo_dimensions.height == 0u)) {
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_INVALID_ARG);
    return NV_MOD_OK;
  }
  if (nv_win_cam_cancel_is_recorded(core, request_id)) {
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
    return NV_MOD_OK;
  }

  bool com_inited = false;
  if (!nv_win_cam_thread_com_enter(&com_inited) || !nv_win_cam_core_ensure_mf(core)) {
    nv_win_cam_thread_com_leave(com_inited);
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_INTERNAL_ERROR);
    return NV_MOD_OK;
  }

  NvWinCameraSession* s = (NvWinCameraSession*)calloc(1u, sizeof(NvWinCameraSession));
  if (s == NULL) {
    nv_win_cam_thread_com_leave(com_inited);
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_INTERNAL_ERROR);
    return NV_MOD_OK;
  }
  const NvSurfaceToken canon = nv_camera_win_surface_canonical(surface);
  s->ref_count = 1;
  s->core = core;
  nv_win_cam_core_acquire(core);
  s->surface = canon;
  s->current_zoom = 1.0f;
  InitializeSRWLock(&s->state_lock);
  InitializeSRWLock(&s->zoom_ramp.op_lock);

  const int32_t rc = nv_win_init_engine_for_session(s, &cfg);
  if (rc != NV_MOD_OK) {
    nv_win_cam_session_close_sync(s);
    nv_win_cam_session_release(s);
    nv_win_cam_thread_com_leave(com_inited);
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, rc);
    return NV_MOD_OK;
  }

  const uint32_t sid = nv_win_cam_session_register(core, s);
  if (sid == 0u) {
    nv_win_cam_session_close_sync(s);
    nv_win_cam_session_release(s);
    nv_win_cam_thread_com_leave(com_inited);
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_INTERNAL_ERROR);
    return NV_MOD_OK;
  }

  bool is_active = false;
  if (cfg.active) {
    IMFCaptureEngine* eng = nv_win_cam_session_get_engine(s);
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
  nv_win_cam_notify_barcode_config(core, sid, canon, &cfg.barcode_scan);
  NvDirectEventSink sink;
  if (nv_win_cam_begin_sink_cb(core, &sink)) {
    (void)nv_mod_camera_push_session_state_changed(
        sink, canon, sid,
        is_active ? NV_HYBRID_CAMERA_SESSION_STATE_ACTIVE : NV_HYBRID_CAMERA_SESSION_STATE_READY);
    nv_win_cam_end_sink_cb(core);
  }
  nv_win_cam_session_release(s);
  nv_win_cam_thread_com_leave(com_inited);
  nv_mod_camera_open_session_complete_ok(on_done, done_ctx, request_id, sid);
  return NV_MOD_OK;
}

int32_t nv_win_cam_configure_session_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx) {
  if (core == NULL || on_done == NULL) return NV_MOD_INVALID_ARG;
  NvHybridCameraSessionConfigDecodeView cfg;
  if (!nv_hybrid_camera_decode_camera_session_config_exact(config_ptr, config_len, &cfg)) {
    return NV_MOD_CODEC;
  }
  if (cfg.has_max_photo_dimensions &&
      (cfg.max_photo_dimensions.width == 0u || cfg.max_photo_dimensions.height == 0u)) {
    nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_INVALID_ARG);
    return NV_MOD_OK;
  }
  if (nv_win_cam_cancel_is_recorded(core, request_id)) {
    nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
    return NV_MOD_OK;
  }
  NvWinCameraSession* s = nv_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) {
    nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
    return NV_MOD_OK;
  }
  int32_t rc = NV_MOD_OK;
  if (!s->headless) {
    bool com_inited = false;
    if (nv_win_cam_thread_com_enter(&com_inited)) {
      rc = nv_win_cam_apply_preview_format(s, &cfg, true);
      nv_win_cam_thread_com_leave(com_inited);
    } else {
      rc = NV_MOD_INTERNAL_ERROR;
    }
  }
  if (rc == NV_MOD_OK && cfg.zoom > 0.0f && cfg.zoom != 1.0f) {
    const int32_t zrc = nv_win_cam_set_zoom_impl(core, surface, session_id, cfg.zoom);
    if (zrc != NV_MOD_OK && zrc != NV_MOD_UNSUPPORTED) rc = zrc;
  }
  if (rc == NV_MOD_OK && cfg.torch != NV_HYBRID_CAMERA_TORCH_MODE_OFF) {
    const int32_t trc = nv_win_cam_set_torch_impl(core, surface, session_id, cfg.torch);
    if (trc != NV_MOD_OK && trc != NV_MOD_UNSUPPORTED) rc = trc;
  }
  if (rc == NV_MOD_OK) {
    nv_win_cam_notify_barcode_config(core, session_id, s->surface, &cfg.barcode_scan);
    rc = nv_win_cam_set_active_impl(core, surface, session_id, cfg.active ? 1u : 0u);
  }
  nv_win_cam_session_release(s);
  if (rc != NV_MOD_OK) {
    nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, rc);
  } else {
    nv_mod_camera_configure_session_complete_ok(on_done, done_ctx, request_id);
  }
  return NV_MOD_OK;
}

int32_t nv_win_cam_set_active_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id, uint8_t active) {
  if (active > 1u) return NV_MOD_INVALID_ARG;
  NvWinCameraSession* s = nv_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NV_MOD_NOT_FOUND;
  int32_t rc = NV_MOD_OK;
  if (!s->headless) {
    IMFCaptureEngine* eng = nv_win_cam_session_get_engine(s);
    if (eng != NULL) {
      if (active == 0u && s->stop_event != NULL) ResetEvent(s->stop_event);
      const HRESULT hr = active != 0u
                             ? IMFCaptureEngine_StartPreview(eng)
                             : IMFCaptureEngine_StopPreview(eng);
      if (FAILED(hr) && hr != MF_E_INVALIDREQUEST) {
        rc = NV_MOD_IO_ERROR;
      } else if (active == 0u && SUCCEEDED(hr) && s->stop_event != NULL) {
        (void)WaitForSingleObject(s->stop_event, 2000u);
      }
      IUnknown_Release((IUnknown*)eng);
    }
  }
  if (rc == NV_MOD_OK) {
    AcquireSRWLockExclusive(&s->state_lock);
    s->active = (active != 0u);
    ReleaseSRWLockExclusive(&s->state_lock);
    if (active == 0u && s->ring.lock_init) {
      EnterCriticalSection(&s->ring.lock);
      s->ring.has_latest = false;
      LeaveCriticalSection(&s->ring.lock);
    }
    NvDirectEventSink sink;
    if (nv_win_cam_begin_sink_cb(core, &sink)) {
      (void)nv_mod_camera_push_session_state_changed(
          sink, s->surface, session_id,
          active != 0u ? NV_HYBRID_CAMERA_SESSION_STATE_ACTIVE
                       : NV_HYBRID_CAMERA_SESSION_STATE_READY);
      nv_win_cam_end_sink_cb(core);
    }
  }
  nv_win_cam_session_release(s);
  return rc;
}

void nv_win_cam_session_close_sync(NvWinCameraSession* s) {
  if (s == NULL) return;
  if (InterlockedExchange(&s->closed, 1) != 0) return;

  nv_win_cam_stop_zoom_ramp_sync(s);
  nv_win_cam_recorder_cancel_sync(s);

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
  ps = s->preview_sink; s->preview_sink = NULL;
  eng_owned = s->engine; s->engine = NULL;
  smp = s->sample_cb; s->sample_cb = NULL;
  ev = s->event_cb; s->event_cb = NULL;
  vsrc = s->video_source; s->video_source = NULL;
  ReleaseSRWLockExclusive(&s->state_lock);

  NV_COM_SAFE_RELEASE(ps);
  NV_COM_SAFE_RELEASE(eng_owned);
  NV_COM_SAFE_RELEASE(smp);
  NV_COM_SAFE_RELEASE(ev);
  if (vsrc != NULL) {
    (void)IMFMediaSource_Shutdown(vsrc);
    IUnknown_Release((IUnknown*)vsrc);
  }
  nv_win_cam_d3d_ring_destroy(&s->ring);

  if (s->session_id != 0u) {
    NvDirectEventSink sink;
    if (nv_win_cam_begin_sink_cb(s->core, &sink)) {
      (void)nv_mod_camera_push_session_state_changed(
          sink, s->surface, s->session_id, NV_HYBRID_CAMERA_SESSION_STATE_CLOSED);
      nv_win_cam_end_sink_cb(s->core);
    }
    nv_win_cam_notify_session_closed(s->core, s->session_id);
  }
}

int32_t nv_win_cam_close_session_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id) {
  NvWinCameraSession* s = nv_win_cam_session_remove_for_surface(core, surface, session_id);
  if (s == NULL) return NV_MOD_NOT_FOUND;
  nv_win_cam_session_close_sync(s);
  nv_win_cam_session_release(s);
  return NV_MOD_OK;
}

#endif /* _WIN32 */
