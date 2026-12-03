/* Windows Media Foundation format negotiation, preview stream attachment/reconfiguration,
 * and DXGI HWND preview binding (never `SetRenderHandle`). */
#include "nve_camera_win_internal.h"

#ifdef _WIN32

#include <string.h>

enum { NVE_WIN_CAM_MAX_NEGOTIATE_FORMATS = 256u };

static void nve_win_build_format_request(
    const NveHybridCameraSessionConfigDecodeView* cfg, NveCamWinFormatRequest* out_req) {
  memset(out_req, 0, sizeof(*out_req));
  if (cfg == NULL) return;
  out_req->has_format_id = cfg->has_format_id;
  out_req->format_id = cfg->format_id;
  out_req->target_fps = cfg->target_fps;
  out_req->want_hdr = cfg->enable_hdr;
  out_req->has_max_photo_dims = cfg->has_max_photo_dimensions;
  out_req->max_photo_width = cfg->max_photo_dimensions.width;
  out_req->max_photo_height = cfg->max_photo_dimensions.height;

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

/* Pure read-only enumeration & negotiation over `cap_src` (must succeed BEFORE stopping preview).
 * Deduplicates by `format_id` up to `NVE_WIN_CAM_MAX_NEGOTIATE_FORMATS` (256), matching
 * `nve_win_cam_list_formats_impl` identically so every advertised format ID resolves. */
static int32_t nve_win_select_preview_media_type(
    IMFCaptureSource* cap_src,
    const NveHybridCameraSessionConfigDecodeView* cfg,
    IMFMediaType** out_chosen,
    NveCamWinFormatCandidate* out_cand) {
  *out_chosen = NULL;
  memset(out_cand, 0, sizeof(*out_cand));
  if (cap_src == NULL) return (cfg != NULL && cfg->has_format_id) ? NVE_MOD_NOT_FOUND : NVE_MOD_OK;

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
        const uint32_t fid = nve_camera_win_make_format_id(fw, fh, fcc, fps);
        bool dup = false;
        for (size_t k = 0u; k < count; ++k) {
          if (cands[k].format_id == fid) {
            dup = true;
            break;
          }
        }
        if (!dup) {
          cands[count].format_id = fid;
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
    }
    IUnknown_Release((IUnknown*)mt);
  }

  if (count == 0u) {
    return (cfg != NULL && cfg->has_format_id) ? NVE_MOD_NOT_FOUND : NVE_MOD_OK;
  }
  NveCamWinFormatRequest req;
  nve_win_build_format_request(cfg, &req);
  const size_t best = nve_camera_win_select_best_format(cands, count, &req);
  if (best >= count) {
    for (size_t i = 0u; i < count; ++i) IUnknown_Release((IUnknown*)types[i]);
    return NVE_MOD_NOT_FOUND;
  }
  IMFMediaType* chosen = types[best];
  IUnknown_AddRef((IUnknown*)chosen);
  *out_cand = cands[best];
  for (size_t i = 0u; i < count; ++i) IUnknown_Release((IUnknown*)types[i]);
  *out_chosen = chosen;
  return NVE_MOD_OK;
}

int32_t nve_win_cam_apply_preview_format(
    NveWinCameraSession* s,
    const NveHybridCameraSessionConfigDecodeView* cfg,
    bool stop_preview_first) {
  if (s == NULL) return NVE_MOD_INVALID_ARG;
  IMFCaptureEngine* eng = nve_win_cam_session_get_engine(s);
  if (eng == NULL) return NVE_MOD_NOT_FOUND;

  /* 1. Negotiate and validate target format BEFORE stopping preview so invalid format_id leaves
   *    the live capture stream untouched. */
  IMFCaptureSource* cap_src = NULL;
  IMFMediaType* chosen_mt = NULL;
  NveCamWinFormatCandidate chosen_cand;
  memset(&chosen_cand, 0, sizeof(chosen_cand));
  if (SUCCEEDED(IMFCaptureEngine_GetSource(eng, &cap_src)) && cap_src != NULL) {
    const int32_t nrc = nve_win_select_preview_media_type(cap_src, cfg, &chosen_mt, &chosen_cand);
    if (nrc != NVE_MOD_OK) {
      IUnknown_Release((IUnknown*)cap_src);
      IUnknown_Release((IUnknown*)eng);
      return nrc;
    }
  } else if (cfg != NULL && cfg->has_format_id) {
    IUnknown_Release((IUnknown*)eng);
    return NVE_MOD_NOT_FOUND;
  }

  /* 2. Now safe to stop preview (when reconfiguring an open session) and apply the media type. */
  if (stop_preview_first) {
    if (s->stop_event != NULL) ResetEvent(s->stop_event);
    if (SUCCEEDED(IMFCaptureEngine_StopPreview(eng)) && s->stop_event != NULL) {
      (void)WaitForSingleObject(s->stop_event, 2000u);
    }
  }

  if (cap_src != NULL) {
    if (chosen_mt != NULL) {
      (void)IMFCaptureSource_SetCurrentDeviceMediaType(
          cap_src, (DWORD)MF_CAPTURE_ENGINE_PREFERRED_SOURCE_STREAM_FOR_VIDEO_PREVIEW, chosen_mt);
    }
    IUnknown_Release((IUnknown*)cap_src);
    cap_src = NULL;
  }

  /* 3. Atomically update session geometry & snapshot COM handles under `s->state_lock`. */
  uint32_t cur_w = 0u, cur_h = 0u, cur_fps_num = 30u, cur_fps_den = 1u;
  IMFCaptureEngineOnSampleCallback* sample_cb = NULL;
  IMFCapturePreviewSink* preview_sink = NULL;

  AcquireSRWLockExclusive(&s->state_lock);
  if (InterlockedCompareExchange(&s->closed, 0, 0) != 0) {
    ReleaseSRWLockExclusive(&s->state_lock);
    NVE_COM_SAFE_RELEASE(chosen_mt);
    IUnknown_Release((IUnknown*)eng);
    return NVE_MOD_NOT_FOUND;
  }
  if (chosen_mt != NULL) {
    s->width = chosen_cand.width;
    s->height = chosen_cand.height;
    s->hdr_enabled = (cfg != NULL && cfg->enable_hdr) && chosen_cand.is_hdr;
    UINT64 fps_packed = 0u;
    if (SUCCEEDED(IMFMediaType_GetUINT64(chosen_mt, &MF_MT_FRAME_RATE, &fps_packed)) &&
        (uint32_t)(fps_packed >> 32u) > 0u && (uint32_t)(fps_packed & 0xFFFFFFFFu) > 0u) {
      s->fps_num = (uint32_t)(fps_packed >> 32u);
      s->fps_den = (uint32_t)(fps_packed & 0xFFFFFFFFu);
    } else {
      s->fps_num = 30u;
      s->fps_den = 1u;
    }
    GUID sub = MFVideoFormat_NV12;
    if (SUCCEEDED(IMFMediaType_GetGUID(chosen_mt, &MF_MT_SUBTYPE, &sub))) {
      s->video_subtype = sub;
    }
  }
  cur_w = s->width;
  cur_h = s->height;
  cur_fps_num = s->fps_num;
  cur_fps_den = s->fps_den;
  sample_cb = s->sample_cb;
  if (sample_cb != NULL) IUnknown_AddRef((IUnknown*)sample_cb);
  preview_sink = s->preview_sink;
  if (preview_sink != NULL) IUnknown_AddRef((IUnknown*)preview_sink);
  ReleaseSRWLockExclusive(&s->state_lock);

  if (cur_w > 0u && cur_h > 0u) {
    (void)nve_win_cam_d3d_ring_resize(&s->ring, cur_w, cur_h);
  }

  if (preview_sink == NULL) {
    IMFCaptureSink* sink = NULL;
    if (FAILED(IMFCaptureEngine_GetSink(eng, MF_CAPTURE_ENGINE_SINK_TYPE_PREVIEW, &sink)) ||
        sink == NULL) {
      NVE_COM_SAFE_RELEASE(chosen_mt);
      NVE_COM_SAFE_RELEASE(sample_cb);
      IUnknown_Release((IUnknown*)eng);
      return NVE_MOD_IO_ERROR;
    }
    const HRESULT hr =
        IMFCaptureSink_QueryInterface(sink, &IID_IMFCapturePreviewSink, (void**)&preview_sink);
    IUnknown_Release((IUnknown*)sink);
    if (FAILED(hr) || preview_sink == NULL) {
      NVE_COM_SAFE_RELEASE(chosen_mt);
      NVE_COM_SAFE_RELEASE(sample_cb);
      IUnknown_Release((IUnknown*)eng);
      return NVE_MOD_IO_ERROR;
    }
    AcquireSRWLockExclusive(&s->state_lock);
    if (InterlockedCompareExchange(&s->closed, 0, 0) != 0) {
      ReleaseSRWLockExclusive(&s->state_lock);
      IUnknown_Release((IUnknown*)preview_sink);
      NVE_COM_SAFE_RELEASE(chosen_mt);
      NVE_COM_SAFE_RELEASE(sample_cb);
      IUnknown_Release((IUnknown*)eng);
      return NVE_MOD_NOT_FOUND;
    }
    if (s->preview_sink == NULL) {
      s->preview_sink = preview_sink;
      IUnknown_AddRef((IUnknown*)s->preview_sink);
    }
    ReleaseSRWLockExclusive(&s->state_lock);
  }

  (void)IMFCapturePreviewSink_RemoveAllStreams(preview_sink);
  IMFMediaType* preview_mt = chosen_mt;
  if (preview_mt == NULL && SUCCEEDED(MFCreateMediaType(&preview_mt)) && preview_mt != NULL) {
    (void)IMFMediaType_SetGUID(preview_mt, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
    (void)IMFMediaType_SetGUID(preview_mt, &MF_MT_SUBTYPE, &MFVideoFormat_NV12);
    (void)IMFMediaType_SetUINT64(
        preview_mt, &MF_MT_FRAME_SIZE, ((UINT64)cur_w << 32u) | (UINT64)cur_h);
    (void)IMFMediaType_SetUINT64(
        preview_mt, &MF_MT_FRAME_RATE, ((UINT64)cur_fps_num << 32u) | (UINT64)cur_fps_den);
  }
  DWORD stream_sink_idx = 0u;
  HRESULT hr = IMFCapturePreviewSink_AddStream(
      preview_sink, (DWORD)MF_CAPTURE_ENGINE_PREFERRED_SOURCE_STREAM_FOR_VIDEO_PREVIEW,
      preview_mt, NULL, &stream_sink_idx);
  NVE_COM_SAFE_RELEASE(preview_mt);
  if (SUCCEEDED(hr)) {
    AcquireSRWLockExclusive(&s->state_lock);
    s->preview_stream_idx = stream_sink_idx;
    ReleaseSRWLockExclusive(&s->state_lock);
    hr = IMFCapturePreviewSink_SetSampleCallback(preview_sink, stream_sink_idx, sample_cb);
  }
  IUnknown_Release((IUnknown*)preview_sink);
  NVE_COM_SAFE_RELEASE(sample_cb);
  IUnknown_Release((IUnknown*)eng);
  return SUCCEEDED(hr) ? NVE_MOD_OK : NVE_MOD_IO_ERROR;
}

int32_t nve_win_cam_session_attach_preview(
    NveWinCameraSession* s, HWND hwnd, uint8_t resize_mode,
    uint8_t mirror_mode, uint8_t orientation_lock) {
  if (s == NULL || hwnd == NULL) return NVE_MOD_INVALID_ARG;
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
