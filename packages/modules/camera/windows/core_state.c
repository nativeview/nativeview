/* Shared Win32 UTF-8/UTF-16, bounded wide-string, COM/MF lifetime, callback-drain, and
 * SRWLOCK-synchronized session table helpers for `NvCameraWinCore`. */
#include "internal.h"

#ifdef _WIN32

#include <limits.h>
#include <stdlib.h>
#include <string.h>

bool nv_win_cam_utf8_to_wide(
    const char* utf8, size_t utf8_len, wchar_t* out_w, size_t out_cap) {
  if (out_w == NULL || out_cap == 0u) return false;
  out_w[0] = L'\0';
  if (utf8 == NULL || utf8_len == 0u) return true;
  if (utf8_len > (size_t)INT_MAX) return false;
  if (memchr(utf8, '\0', utf8_len) != NULL) return false;
  const int needed = MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, utf8, (int)utf8_len, NULL, 0);
  if (needed <= 0 || (size_t)needed >= out_cap) return false;
  const int written = MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, utf8, (int)utf8_len, out_w, (int)(out_cap - 1u));
  if (written <= 0) {
    out_w[0] = L'\0';
    return false;
  }
  out_w[written] = L'\0';
  return true;
}

size_t nv_win_cam_wide_to_utf8(
    const wchar_t* wide, char* out_utf8, size_t out_cap) {
  if (out_utf8 == NULL || out_cap == 0u) return 0u;
  out_utf8[0] = '\0';
  if (wide == NULL || wide[0] == L'\0') return 0u;
  const int needed = WideCharToMultiByte(
      CP_UTF8, 0, wide, -1, NULL, 0, NULL, NULL);
  if (needed <= 1 || (size_t)needed > out_cap) return 0u;
  const int written = WideCharToMultiByte(
      CP_UTF8, 0, wide, -1, out_utf8, (int)out_cap, NULL, NULL);
  if (written <= 1) {
    out_utf8[0] = '\0';
    return 0u;
  }
  out_utf8[written - 1] = '\0';
  return (size_t)(written - 1);
}

void nv_win_cam_wcs_copy(wchar_t* dst, size_t dst_cap, const wchar_t* src) {
  if (dst == NULL || dst_cap == 0u) return;
  size_t i = 0u;
  if (src != NULL) {
    while (i + 1u < dst_cap && src[i] != L'\0') {
      dst[i] = src[i];
      ++i;
    }
  }
  dst[i] = L'\0';
}

void nv_win_cam_wcs_append(wchar_t* dst, size_t dst_cap, const wchar_t* suffix) {
  if (dst == NULL || dst_cap == 0u || suffix == NULL) return;
  size_t pos = 0u;
  while (pos < dst_cap && dst[pos] != L'\0') ++pos;
  if (pos >= dst_cap) {
    dst[dst_cap - 1u] = L'\0';
    return;
  }
  size_t j = 0u;
  while (pos + 1u < dst_cap && suffix[j] != L'\0') {
    dst[pos++] = suffix[j++];
  }
  dst[pos] = L'\0';
}

bool nv_win_cam_thread_com_enter(bool* out_com_inited) {
  if (out_com_inited != NULL) *out_com_inited = false;
  const HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
  if (SUCCEEDED(hr)) {
    if (out_com_inited != NULL) *out_com_inited = true;
    return true;
  }
  return hr == RPC_E_CHANGED_MODE;
}

void nv_win_cam_thread_com_leave(bool com_inited) {
  if (com_inited) CoUninitialize();
}

static void nv_win_cb_tid_push_locked(NvCameraWinCore* core, uint8_t kind) {
  const DWORD tid = GetCurrentThreadId();
  for (uint32_t i = 0u; i < NV_WIN_CAM_MAX_INFLIGHT_TIDS; ++i) {
    if (core->inflight_tids[i].kind == 0u) {
      core->inflight_tids[i].tid = tid;
      core->inflight_tids[i].kind = kind;
      return;
    }
  }
}

static void nv_win_cb_tid_pop_locked(NvCameraWinCore* core, uint8_t kind) {
  const DWORD tid = GetCurrentThreadId();
  for (uint32_t i = 0u; i < NV_WIN_CAM_MAX_INFLIGHT_TIDS; ++i) {
    if (core->inflight_tids[i].kind == kind && core->inflight_tids[i].tid == tid) {
      core->inflight_tids[i].tid = 0u;
      core->inflight_tids[i].kind = 0u;
      return;
    }
  }
}

uint32_t nv_win_cam_cb_other_inflight(NvCameraWinCore* core, uint8_t kind) {
  if (core == NULL) return 0u;
  const uint32_t total =
      (kind == NV_WIN_CAM_CB_KIND_SINK) ? core->inflight_sink_cb
      : (kind == NV_WIN_CAM_CB_KIND_FRAME) ? core->inflight_frame_cb
      : (kind == NV_WIN_CAM_CB_KIND_CLOSED) ? core->inflight_closed_cb
      : (kind == NV_WIN_CAM_CB_KIND_BARCODE) ? core->inflight_barcode_cb
      : (core->inflight_sink_cb + core->inflight_frame_cb +
         core->inflight_closed_cb + core->inflight_barcode_cb);
  if (total == 0u) return 0u;
  const DWORD self_tid = GetCurrentThreadId();
  uint32_t self_count = 0u;
  for (uint32_t i = 0u; i < NV_WIN_CAM_MAX_INFLIGHT_TIDS; ++i) {
    if (core->inflight_tids[i].kind != 0u &&
        (kind == 0u || core->inflight_tids[i].kind == kind) &&
        core->inflight_tids[i].tid == self_tid) {
      self_count += 1u;
    }
  }
  return total > self_count ? (total - self_count) : 0u;
}

bool nv_win_cam_core_ensure_mf(NvCameraWinCore* core) {
  if (core == NULL) return false;
  AcquireSRWLockExclusive(&core->lock);
  const bool dead = (InterlockedCompareExchange(&core->destroyed, 0, 0) != 0);
  if (!core->mf_started && !dead) {
    if (SUCCEEDED(MFStartup(MF_VERSION, MFSTARTUP_FULL))) {
      core->mf_started = true;
    }
  }
  const bool ok = core->mf_started && !dead;
  ReleaseSRWLockExclusive(&core->lock);
  return ok;
}

void nv_win_cam_core_acquire(NvCameraWinCore* core) {
  if (core != NULL) InterlockedIncrement(&core->ref_count);
}

void nv_win_cam_core_release(NvCameraWinCore* core) {
  if (core == NULL) return;
  if (InterlockedDecrement(&core->ref_count) == 0) {
    /* `MFShutdown()` is balanced on the caller thread in `nv_camera_win_core_destroy`,
     * never from an MF work-queue callback thread. */
    free(core);
  }
}

bool nv_win_cam_begin_sink_cb(NvCameraWinCore* core, NvDirectEventSink* out_sink) {
  if (out_sink != NULL) {
    out_sink->sink_ctx = NULL;
    out_sink->emit_fn = NULL;
  }
  if (core == NULL || out_sink == NULL) return false;
  bool ok = false;
  AcquireSRWLockExclusive(&core->cb_lock);
  if (InterlockedCompareExchange(&core->destroyed, 0, 0) == 0 && core->sink.emit_fn != NULL) {
    *out_sink = core->sink;
    core->inflight_sink_cb += 1u;
    nv_win_cb_tid_push_locked(core, NV_WIN_CAM_CB_KIND_SINK);
    ok = true;
  }
  ReleaseSRWLockExclusive(&core->cb_lock);
  return ok;
}

void nv_win_cam_end_sink_cb(NvCameraWinCore* core) {
  if (core == NULL) return;
  AcquireSRWLockExclusive(&core->cb_lock);
  if (core->inflight_sink_cb > 0u) core->inflight_sink_cb -= 1u;
  nv_win_cb_tid_pop_locked(core, NV_WIN_CAM_CB_KIND_SINK);
  WakeAllConditionVariable(&core->cb_cv);
  ReleaseSRWLockExclusive(&core->cb_lock);
}

bool nv_win_cam_begin_frame_cb(
    NvCameraWinCore* core, NvCameraWinFrameFn* out_cb, void** out_ctx) {
  if (out_cb != NULL) *out_cb = NULL;
  if (out_ctx != NULL) *out_ctx = NULL;
  if (core == NULL || out_cb == NULL || out_ctx == NULL) return false;
  bool ok = false;
  AcquireSRWLockExclusive(&core->cb_lock);
  if (InterlockedCompareExchange(&core->destroyed, 0, 0) == 0 && core->frame_cb != NULL) {
    *out_cb = core->frame_cb;
    *out_ctx = core->frame_ctx;
    core->inflight_frame_cb += 1u;
    nv_win_cb_tid_push_locked(core, NV_WIN_CAM_CB_KIND_FRAME);
    ok = true;
  }
  ReleaseSRWLockExclusive(&core->cb_lock);
  return ok;
}

void nv_win_cam_end_frame_cb(NvCameraWinCore* core) {
  if (core == NULL) return;
  AcquireSRWLockExclusive(&core->cb_lock);
  if (core->inflight_frame_cb > 0u) core->inflight_frame_cb -= 1u;
  nv_win_cb_tid_pop_locked(core, NV_WIN_CAM_CB_KIND_FRAME);
  WakeAllConditionVariable(&core->cb_cv);
  ReleaseSRWLockExclusive(&core->cb_lock);
}

void nv_win_cam_notify_session_closed(NvCameraWinCore* core, uint32_t session_id) {
  if (core == NULL || session_id == 0u) return;
  NvCameraWinSessionClosedFn cb = NULL;
  void* ctx = NULL;
  AcquireSRWLockExclusive(&core->cb_lock);
  if (InterlockedCompareExchange(&core->destroyed, 0, 0) == 0 && core->session_closed_cb != NULL) {
    cb = core->session_closed_cb;
    ctx = core->session_closed_ctx;
    core->inflight_closed_cb += 1u;
    nv_win_cb_tid_push_locked(core, NV_WIN_CAM_CB_KIND_CLOSED);
  }
  ReleaseSRWLockExclusive(&core->cb_lock);
  if (cb != NULL) {
    cb(ctx, session_id);
    AcquireSRWLockExclusive(&core->cb_lock);
    if (core->inflight_closed_cb > 0u) core->inflight_closed_cb -= 1u;
    nv_win_cb_tid_pop_locked(core, NV_WIN_CAM_CB_KIND_CLOSED);
    WakeAllConditionVariable(&core->cb_cv);
    ReleaseSRWLockExclusive(&core->cb_lock);
  }
}

void nv_win_cam_notify_barcode_config(
    NvCameraWinCore* core,
    uint32_t session_id,
    NvSurfaceToken surface,
    const NvHybridBarcodeScanConfigDecodeView* scan) {
  if (core == NULL || session_id == 0u || scan == NULL) return;
  uint32_t mask = 0u;
  NvC11WireReader r;
  uint32_t count = 0u;
  if (nv_hybrid_camera_barcode_scan_config_formats_iter_init(scan, &r, &count)) {
    for (uint32_t i = 0u; i < count; ++i) {
      NvHybridBarcodeFormat fmt = NV_HYBRID_BARCODE_FORMAT_QR;
      if (nv_hybrid_camera_barcode_scan_config_formats_iter_next(&r, &fmt) && fmt < 32u) {
        mask |= (1u << (uint32_t)fmt);
      }
    }
  }
  NvCameraWinBarcodeConfigFn cb = NULL;
  void* ctx = NULL;
  AcquireSRWLockExclusive(&core->cb_lock);
  if (InterlockedCompareExchange(&core->destroyed, 0, 0) == 0 && core->barcode_config_cb != NULL) {
    cb = core->barcode_config_cb;
    ctx = core->barcode_config_ctx;
    core->inflight_barcode_cb += 1u;
    nv_win_cb_tid_push_locked(core, NV_WIN_CAM_CB_KIND_BARCODE);
  }
  ReleaseSRWLockExclusive(&core->cb_lock);
  if (cb != NULL) {
    cb(ctx, session_id, surface, scan->enabled, mask, scan->throttle_ms);
    AcquireSRWLockExclusive(&core->cb_lock);
    if (core->inflight_barcode_cb > 0u) core->inflight_barcode_cb -= 1u;
    nv_win_cb_tid_pop_locked(core, NV_WIN_CAM_CB_KIND_BARCODE);
    WakeAllConditionVariable(&core->cb_cv);
    ReleaseSRWLockExclusive(&core->cb_lock);
  }
}

uint64_t nv_win_cam_next_frame_seq(NvCameraWinCore* core) {
  if (core == NULL) return 1u;
  const LONGLONG next = InterlockedIncrement64(&core->frame_seq);
  return next > 0 ? (uint64_t)next : 1u;
}

uint64_t nv_win_cam_next_photo_seq(NvCameraWinCore* core) {
  if (core == NULL) return 1u;
  const LONGLONG next = InterlockedIncrement64(&core->photo_seq);
  return next > 0 ? (uint64_t)next : 1u;
}

void nv_win_cam_cancel_record(NvCameraWinCore* core, uint64_t request_id) {
  if (core == NULL || request_id == 0u) return;
  AcquireSRWLockExclusive(&core->lock);
  for (uint32_t i = 0u; i < core->cancel_count; ++i) {
    if (core->cancel_ring[i] == request_id) {
      ReleaseSRWLockExclusive(&core->lock);
      return;
    }
  }
  core->cancel_ring[core->cancel_head] = request_id;
  core->cancel_head = (core->cancel_head + 1u) % NV_WIN_CAM_MAX_CANCEL_TOMBSTONES;
  if (core->cancel_count < NV_WIN_CAM_MAX_CANCEL_TOMBSTONES) core->cancel_count += 1u;
  ReleaseSRWLockExclusive(&core->lock);
}

bool nv_win_cam_cancel_is_recorded(NvCameraWinCore* core, uint64_t request_id) {
  if (core == NULL || request_id == 0u) return false;
  bool found = false;
  AcquireSRWLockShared(&core->lock);
  for (uint32_t i = 0u; i < core->cancel_count; ++i) {
    if (core->cancel_ring[i] == request_id) {
      found = true;
      break;
    }
  }
  ReleaseSRWLockShared(&core->lock);
  return found;
}

void nv_win_cam_session_acquire(NvWinCameraSession* session) {
  if (session != NULL) InterlockedIncrement(&session->ref_count);
}

void nv_win_cam_session_release(NvWinCameraSession* session) {
  if (session == NULL) return;
  if (InterlockedDecrement(&session->ref_count) == 0) {
    if (session->ring.lock_init) {
      DeleteCriticalSection(&session->ring.lock);
      session->ring.lock_init = false;
    }
    if (session->init_event != NULL) {
      CloseHandle(session->init_event);
      session->init_event = NULL;
    }
    if (session->stop_event != NULL) {
      CloseHandle(session->stop_event);
      session->stop_event = NULL;
    }
    if (session->zoom_ramp.cancel_event != NULL) {
      CloseHandle(session->zoom_ramp.cancel_event);
      session->zoom_ramp.cancel_event = NULL;
    }
    NvCameraWinCore* core = session->core;
    session->core = NULL;
    free(session);
    nv_win_cam_core_release(core);
  }
}

IMFMediaSource* nv_win_cam_session_get_source(NvWinCameraSession* s) {
  if (s == NULL) return NULL;
  IMFMediaSource* src = NULL;
  AcquireSRWLockShared(&s->state_lock);
  if (InterlockedCompareExchange(&s->closed, 0, 0) == 0 && s->video_source != NULL) {
    src = s->video_source;
    IUnknown_AddRef((IUnknown*)src);
  }
  ReleaseSRWLockShared(&s->state_lock);
  return src;
}

IMFCaptureEngine* nv_win_cam_session_get_engine(NvWinCameraSession* s) {
  if (s == NULL) return NULL;
  IMFCaptureEngine* eng = NULL;
  AcquireSRWLockShared(&s->state_lock);
  if (InterlockedCompareExchange(&s->closed, 0, 0) == 0 && s->engine != NULL) {
    eng = s->engine;
    IUnknown_AddRef((IUnknown*)eng);
  }
  ReleaseSRWLockShared(&s->state_lock);
  return eng;
}

IMFCapturePreviewSink* nv_win_cam_session_get_preview_sink(NvWinCameraSession* s) {
  if (s == NULL) return NULL;
  IMFCapturePreviewSink* ps = NULL;
  AcquireSRWLockShared(&s->state_lock);
  if (InterlockedCompareExchange(&s->closed, 0, 0) == 0 && s->preview_sink != NULL) {
    ps = s->preview_sink;
    IUnknown_AddRef((IUnknown*)ps);
  }
  ReleaseSRWLockShared(&s->state_lock);
  return ps;
}

uint32_t nv_win_cam_session_register(
    NvCameraWinCore* core, NvWinCameraSession* session) {
  if (core == NULL || session == NULL) return 0u;
  AcquireSRWLockExclusive(&core->lock);
  if (InterlockedCompareExchange(&core->destroyed, 0, 0) != 0 ||
      InterlockedCompareExchange(&session->closed, 0, 0) != 0) {
    ReleaseSRWLockExclusive(&core->lock);
    return 0u;
  }
  uint32_t free_slot = NV_WIN_CAM_MAX_SESSIONS;
  for (uint32_t i = 0u; i < NV_WIN_CAM_MAX_SESSIONS; ++i) {
    if (core->sessions[i] == NULL) {
      free_slot = i;
      break;
    }
  }
  if (free_slot >= NV_WIN_CAM_MAX_SESSIONS) {
    ReleaseSRWLockExclusive(&core->lock);
    return 0u;
  }
  uint32_t sid = core->next_session_id++;
  if (sid == 0u) sid = core->next_session_id++;
  session->session_id = sid;
  nv_win_cam_session_acquire(session);
  core->sessions[free_slot] = session;
  ReleaseSRWLockExclusive(&core->lock);
  return sid;
}

NvWinCameraSession* nv_win_cam_session_lookup_for_surface(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id) {
  if (core == NULL || session_id == 0u) return NULL;
  NvWinCameraSession* found = NULL;
  AcquireSRWLockShared(&core->lock);
  if (InterlockedCompareExchange(&core->destroyed, 0, 0) == 0) {
    for (uint32_t i = 0u; i < NV_WIN_CAM_MAX_SESSIONS; ++i) {
      NvWinCameraSession* s = core->sessions[i];
      if (s != NULL && s->session_id == session_id &&
          nv_camera_win_surface_allows(surface, s->surface)) {
        nv_win_cam_session_acquire(s);
        found = s;
        break;
      }
    }
  }
  ReleaseSRWLockShared(&core->lock);
  return found;
}

NvWinCameraSession* nv_win_cam_session_lookup_by_device(
    NvCameraWinCore* core, const wchar_t* device_id_w) {
  if (core == NULL || device_id_w == NULL || device_id_w[0] == L'\0') return NULL;
  NvWinCameraSession* found = NULL;
  AcquireSRWLockShared(&core->lock);
  if (InterlockedCompareExchange(&core->destroyed, 0, 0) == 0) {
    for (uint32_t i = 0u; i < NV_WIN_CAM_MAX_SESSIONS; ++i) {
      NvWinCameraSession* s = core->sessions[i];
      if (s != NULL && !s->headless && s->device_id_w[0] != L'\0' &&
          wcscmp(s->device_id_w, device_id_w) == 0) {
        nv_win_cam_session_acquire(s);
        found = s;
        break;
      }
    }
  }
  ReleaseSRWLockShared(&core->lock);
  return found;
}

NvWinCameraSession* nv_win_cam_session_remove_for_surface(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id) {
  if (core == NULL || session_id == 0u) return NULL;
  NvWinCameraSession* removed = NULL;
  AcquireSRWLockExclusive(&core->lock);
  for (uint32_t i = 0u; i < NV_WIN_CAM_MAX_SESSIONS; ++i) {
    NvWinCameraSession* s = core->sessions[i];
    if (s != NULL && s->session_id == session_id &&
        nv_camera_win_surface_allows(surface, s->surface)) {
      core->sessions[i] = NULL;
      removed = s;
      break;
    }
  }
  ReleaseSRWLockExclusive(&core->lock);
  return removed;
}

#endif /* _WIN32 */
