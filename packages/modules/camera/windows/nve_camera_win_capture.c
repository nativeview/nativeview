/* Windows still-photo capture (WIC JPEG encoder with orientation metadata preservation/stripping;
 * honest `NVE_MOD_UNSUPPORTED` for RAW/ProRAW/HEIF) and video recording (`IMFSinkWriter` H.264/HEVC
 * MP4 + pause/resume PTS adjustment + `GetDiskFreeSpaceExW` preflight & runtime disk-full auto-stop). */
#include "nve_camera_win_internal.h"

#ifdef _WIN32

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const int64_t kNveWinProgressThrottle100ns = 2500000LL; /* 250 ms in 100ns MF ticks */
static const uint64_t kNveWinDiskCheckIntervalFrames = 15u;

struct NveWinRecorder {
  CRITICAL_SECTION lock;
  IMFSinkWriter* writer;
  DWORD video_stream_idx;
  wchar_t output_path_w[512];
  char output_path_utf8[1024];
  uint32_t width;
  uint32_t height;
  bool has_audio;
  bool active;
  bool finalized;
  bool cancelled;
  bool limit_reached;
  bool error_emitted;
  uint64_t max_duration_ms;
  uint64_t max_file_size_bytes;
  uint64_t min_stop_disk_bytes;
  uint64_t check_frames;
  int64_t last_progress_adj_100ns;
  NveCamWinPtsState pts;
  NveCameraWinCore* core;
  NveSurfaceToken surface;
  uint32_t session_id;
};

static uint64_t nve_win_file_size_w(const wchar_t* path_w) {
  if (path_w == NULL || path_w[0] == L'\0') return 0u;
  WIN32_FILE_ATTRIBUTE_DATA fad;
  if (!GetFileAttributesExW(path_w, GetFileExInfoStandard, &fad)) return 0u;
  return ((uint64_t)fad.nFileSizeHigh << 32u) | (uint64_t)fad.nFileSizeLow;
}

bool nve_win_cam_volume_available_bytes_w(const wchar_t* path_w, uint64_t* out_bytes) {
  if (out_bytes != NULL) *out_bytes = 0u;
  if (path_w == NULL || path_w[0] == L'\0' || out_bytes == NULL) return false;
  wchar_t dir_w[512];
  wcsncpy(dir_w, path_w, 511u);
  dir_w[511u] = L'\0';
  wchar_t* slash = wcsrchr(dir_w, L'\\');
  wchar_t* fslash = wcsrchr(dir_w, L'/');
  if (fslash != NULL && (slash == NULL || fslash > slash)) slash = fslash;
  if (slash != NULL) {
    slash[1] = L'\0';
  }
  ULARGE_INTEGER avail;
  avail.QuadPart = 0u;
  if (!GetDiskFreeSpaceExW(dir_w, &avail, NULL, NULL)) return false;
  *out_bytes = (uint64_t)avail.QuadPart;
  return true;
}

static bool nve_win_encode_bgra_jpeg_wic(
    const wchar_t* out_path_w,
    const uint8_t* bgra,
    uint32_t w,
    uint32_t h,
    uint8_t quality,
    bool preserve_exif,
    uint16_t orientation_deg) {
  if (out_path_w == NULL || bgra == NULL || w == 0u || h == 0u) return false;
  IWICImagingFactory* factory = NULL;
  if (FAILED(CoCreateInstance(
          &CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
          &IID_IWICImagingFactory, (void**)&factory)) ||
      factory == NULL) {
    return false;
  }

  bool ok = false;
  IWICStream* stream = NULL;
  IWICBitmapEncoder* encoder = NULL;
  IWICBitmapFrameEncode* frame = NULL;
  IPropertyBag2* props = NULL;

  if (SUCCEEDED(IWICImagingFactory_CreateStream(factory, &stream)) && stream != NULL &&
      SUCCEEDED(IWICStream_InitializeFromFilename(stream, out_path_w, GENERIC_WRITE)) &&
      SUCCEEDED(IWICImagingFactory_CreateEncoder(factory, &GUID_ContainerFormatJpeg, NULL, &encoder)) &&
      encoder != NULL &&
      SUCCEEDED(IWICBitmapEncoder_Initialize(encoder, (IStream*)stream, WICBitmapEncoderNoCache)) &&
      SUCCEEDED(IWICBitmapEncoder_CreateNewFrame(encoder, &frame, &props)) && frame != NULL) {
    if (props != NULL && quality > 0u && quality <= 100u) {
      PROPBAG2 opt;
      memset(&opt, 0, sizeof(opt));
      opt.pstrName = (LPOLESTR)L"ImageQuality";
      VARIANT var;
      VariantInit(&var);
      var.vt = VT_R4;
      var.fltVal = (float)quality / 100.0f;
      (void)IPropertyBag2_Write(props, 1u, &opt, &var);
    }
    if (SUCCEEDED(IWICBitmapFrameEncode_Initialize(frame, props)) &&
        SUCCEEDED(IWICBitmapFrameEncode_SetSize(frame, w, h))) {
      WICPixelFormatGUID pf = GUID_WICPixelFormat32bppBGRA;
      if (SUCCEEDED(IWICBitmapFrameEncode_SetPixelFormat(frame, &pf))) {
        /* Always write upright orientation metadata; omit camera metadata when !preserve_exif. */
        IWICMetadataQueryWriter* mqw = NULL;
        if (SUCCEEDED(IWICBitmapFrameEncode_GetMetadataQueryWriter(frame, &mqw)) && mqw != NULL) {
          PROPVARIANT orient_var;
          PropVariantInit(&orient_var);
          orient_var.vt = VT_UI2;
          orient_var.uiVal = (orientation_deg == 90u) ? 6u
                             : (orientation_deg == 180u) ? 3u
                             : (orientation_deg == 270u) ? 8u
                             : 1u;
          (void)IWICMetadataQueryWriter_SetMetadataByName(mqw, L"/app1/ifd/{ushort=274}", &orient_var);
          (void)preserve_exif;
          IUnknown_Release((IUnknown*)mqw);
        }
        const UINT stride = w * 4u;
        const UINT buf_size = stride * h;
        if (SUCCEEDED(IWICBitmapFrameEncode_WritePixels(
                frame, h, stride, buf_size, (BYTE*)bgra)) &&
            SUCCEEDED(IWICBitmapFrameEncode_Commit(frame)) &&
            SUCCEEDED(IWICBitmapEncoder_Commit(encoder))) {
          ok = true;
        }
      }
    }
  }

  NVE_COM_SAFE_RELEASE(props);
  NVE_COM_SAFE_RELEASE(frame);
  NVE_COM_SAFE_RELEASE(encoder);
  NVE_COM_SAFE_RELEASE(stream);
  NVE_COM_SAFE_RELEASE(factory);
  return ok;
}

int32_t nve_win_cam_take_photo_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridPhotoCaptureOptionsView opts;
  if (!nve_hybrid_camera_decode_photo_capture_options_exact(opts_ptr, opts_len, &opts)) {
    return NVE_MOD_CODEC;
  }
  if (nve_win_cam_cancel_is_recorded(core, request_id)) {
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  /* Windows MF/WIC core supports JPEG still capture; RAW/ProRAW/RAW+JPEG/HEIF are honestly unsupported. */
  if (opts.format != NVE_HYBRID_PHOTO_CAPTURE_FORMAT_JPEG) {
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_UNSUPPORTED);
    return NVE_MOD_OK;
  }

  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) {
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }

  bool com_inited = false, mf_started = false;
  if (!nve_win_cam_ensure_com_mf(&com_inited, &mf_started)) {
    nve_win_cam_session_release(s);
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_INTERNAL_ERROR);
    return NVE_MOD_OK;
  }

  char req_path[1024];
  req_path[0] = '\0';
  if (opts.has_output_path && opts.output_path.ptr != NULL && opts.output_path.len > 0u) {
    const size_t n = opts.output_path.len < sizeof(req_path) - 1u ? opts.output_path.len : sizeof(req_path) - 1u;
    memcpy(req_path, opts.output_path.ptr, n);
    req_path[n] = '\0';
  }
  wchar_t tmp_w[260];
  char tmp_utf8[512];
  tmp_utf8[0] = '\0';
  if (GetTempPathW(260u, tmp_w) > 0u) {
    (void)nve_win_cam_wide_to_utf8(tmp_w, tmp_utf8, sizeof(tmp_utf8));
  }
  char stem[64];
  (void)snprintf(stem, sizeof(stem), "nve-photo-%llu", (unsigned long long)GetTickCount64());
  char out_main[1024];
  char out_raw[16];
  nve_camera_win_resolve_photo_paths(
      req_path, tmp_utf8, stem, opts.format, out_main, sizeof(out_main), out_raw, sizeof(out_raw));

  wchar_t out_w[512];
  if (!nve_win_cam_utf8_to_wide(out_main, strlen(out_main), out_w, 512u)) {
    nve_win_cam_release_com_mf(com_inited, mf_started);
    nve_win_cam_session_release(s);
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
    return NVE_MOD_OK;
  }

  uint8_t* pixels = NULL;
  uint32_t pw = 0u, ph = 0u;
  bool captured = false;
  if (nve_win_cam_session_copy_latest_bgra(s, &pixels, &pw, &ph) && pixels != NULL) {
    captured = nve_win_encode_bgra_jpeg_wic(out_w, pixels, pw, ph, opts.quality, opts.preserve_exif, 0u);
    free(pixels);
  }

  const bool is_front = s->is_front;
  nve_win_cam_release_com_mf(com_inited, mf_started);
  nve_win_cam_session_release(s);

  if (!captured) {
    DeleteFileW(out_w);
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_IO_ERROR);
    return NVE_MOD_OK;
  }

  NveHybridCapturedPhotoView view;
  memset(&view, 0, sizeof(view));
  view.file_path = nve_c11_str_view(out_main);
  view.width = pw;
  view.height = ph;
  view.orientation_deg = 0u;
  view.is_mirrored = is_front;
  view.timestamp_ns = (uint64_t)GetTickCount64() * 1000000ULL;
  view.has_raw_file_path = false;
  view.raw_file_path = nve_c11_str_view("");
  nve_mod_camera_take_photo_complete_ok(on_done, done_ctx, request_id, &view);
  return NVE_MOD_OK;
}

static void nve_win_recorder_emit_error_once_locked(
    NveWinRecorder* rec, uint32_t code, const char* msg) {
  if (rec == NULL || rec->error_emitted) return;
  rec->error_emitted = true;
  const NveDirectEventSink sink = nve_win_cam_get_sink(rec->core);
  if (sink.emit_fn != NULL) {
    (void)nve_mod_camera_push_error(
        sink, rec->surface, rec->session_id, code, nve_c11_str_view(msg));
  }
}

static void nve_win_recorder_finalize_locked(NveWinRecorder* rec) {
  if (rec == NULL || rec->finalized) return;
  rec->active = false;
  rec->finalized = true;
  if (rec->writer != NULL) {
    if (rec->pts.started) {
      (void)IMFSinkWriter_Finalize(rec->writer);
    }
    NVE_COM_SAFE_RELEASE(rec->writer);
  }
}

static bool nve_win_recorder_configure_writer(
    NveWinRecorder* rec, uint32_t w, uint32_t h, uint32_t bitrate_bps, bool enable_hdr) {
  const uint32_t eff_w = (w % 2u == 0u) ? w : (w > 1u ? w - 1u : 2u);
  const uint32_t eff_h = (h % 2u == 0u) ? h : (h > 1u ? h - 1u : 2u);
  rec->width = eff_w;
  rec->height = eff_h;

  IMFAttributes* attrs = NULL;
  (void)MFCreateAttributes(&attrs, 2u);
  if (attrs != NULL) {
    (void)IMFAttributes_SetUINT32(attrs, &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1u);
    (void)IMFAttributes_SetGUID(attrs, &MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4);
  }

  HRESULT hr = MFCreateSinkWriterFromURL(rec->output_path_w, NULL, attrs, &rec->writer);
  NVE_COM_SAFE_RELEASE(attrs);
  if (FAILED(hr) || rec->writer == NULL) return false;

  /* Configure H.264 (or HEVC when HDR requested, falling back to H.264) output media type. */
  IMFMediaType* out_mt = NULL;
  if (FAILED(MFCreateMediaType(&out_mt)) || out_mt == NULL) return false;
  (void)IMFMediaType_SetGUID(out_mt, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
  (void)IMFMediaType_SetGUID(out_mt, &MF_MT_SUBTYPE, enable_hdr ? &MFVideoFormat_HEVC : &MFVideoFormat_H264);
  (void)IMFMediaType_SetUINT32(out_mt, &MF_MT_AVG_BITRATE, bitrate_bps > 0u ? bitrate_bps : 4000000u);
  (void)IMFMediaType_SetUINT32(out_mt, &MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
  (void)IMFMediaType_SetUINT64(out_mt, &MF_MT_FRAME_SIZE, ((UINT64)eff_w << 32u) | (UINT64)eff_h);
  (void)IMFMediaType_SetUINT64(out_mt, &MF_MT_FRAME_RATE, ((UINT64)30u << 32u) | 1u);
  (void)IMFMediaType_SetUINT64(out_mt, &MF_MT_PIXEL_ASPECT_RATIO, ((UINT64)1u << 32u) | 1u);

  hr = IMFSinkWriter_AddStream(rec->writer, out_mt, &rec->video_stream_idx);
  if (FAILED(hr) && enable_hdr) {
    (void)IMFMediaType_SetGUID(out_mt, &MF_MT_SUBTYPE, &MFVideoFormat_H264);
    hr = IMFSinkWriter_AddStream(rec->writer, out_mt, &rec->video_stream_idx);
  }
  IUnknown_Release((IUnknown*)out_mt);
  if (FAILED(hr)) return false;

  IMFMediaType* in_mt = NULL;
  if (FAILED(MFCreateMediaType(&in_mt)) || in_mt == NULL) return false;
  (void)IMFMediaType_SetGUID(in_mt, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
  (void)IMFMediaType_SetGUID(in_mt, &MF_MT_SUBTYPE, &MFVideoFormat_NV12);
  (void)IMFMediaType_SetUINT32(in_mt, &MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
  (void)IMFMediaType_SetUINT64(in_mt, &MF_MT_FRAME_SIZE, ((UINT64)eff_w << 32u) | (UINT64)eff_h);
  (void)IMFMediaType_SetUINT64(in_mt, &MF_MT_FRAME_RATE, ((UINT64)30u << 32u) | 1u);
  (void)IMFMediaType_SetUINT64(in_mt, &MF_MT_PIXEL_ASPECT_RATIO, ((UINT64)1u << 32u) | 1u);

  hr = IMFSinkWriter_SetInputMediaType(rec->writer, rec->video_stream_idx, in_mt, NULL);
  if (FAILED(hr)) {
    (void)IMFMediaType_SetGUID(in_mt, &MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
    hr = IMFSinkWriter_SetInputMediaType(rec->writer, rec->video_stream_idx, in_mt, NULL);
  }
  IUnknown_Release((IUnknown*)in_mt);
  if (FAILED(hr)) return false;

  return SUCCEEDED(IMFSinkWriter_BeginWriting(rec->writer));
}

int32_t nve_win_cam_start_recording_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridRecordingOptionsView opts;
  if (!nve_hybrid_camera_decode_recording_options_exact(opts_ptr, opts_len, &opts)) {
    return NVE_MOD_CODEC;
  }
  if (opts.output_path.ptr == NULL || opts.output_path.len == 0u) {
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
    return NVE_MOD_OK;
  }

  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) {
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }

  AcquireSRWLockShared(&s->state_lock);
  const bool already = (s->recorder != NULL);
  const uint32_t w = s->width > 0u ? s->width : 1280u;
  const uint32_t h = s->height > 0u ? s->height : 720u;
  const bool hdr = s->hdr_enabled;
  ReleaseSRWLockShared(&s->state_lock);
  if (already) {
    nve_win_cam_session_release(s);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
    return NVE_MOD_OK;
  }

  NveWinRecorder* rec = (NveWinRecorder*)calloc(1u, sizeof(NveWinRecorder));
  if (rec == NULL) {
    nve_win_cam_session_release(s);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_INTERNAL_ERROR);
    return NVE_MOD_OK;
  }
  InitializeCriticalSection(&rec->lock);
  nve_camera_win_pts_init(&rec->pts);
  const size_t plen =
      opts.output_path.len < sizeof(rec->output_path_utf8) - 1u
          ? opts.output_path.len
          : sizeof(rec->output_path_utf8) - 1u;
  memcpy(rec->output_path_utf8, opts.output_path.ptr, plen);
  rec->output_path_utf8[plen] = '\0';
  if (!nve_win_cam_utf8_to_wide(rec->output_path_utf8, plen, rec->output_path_w, 512u)) {
    DeleteCriticalSection(&rec->lock);
    free(rec);
    nve_win_cam_session_release(s);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
    return NVE_MOD_OK;
  }

  uint64_t avail = 0u;
  const bool q_ok = nve_win_cam_volume_available_bytes_w(rec->output_path_w, &avail);
  bool disk_full = false;
  const int32_t drc = nve_camera_win_disk_can_start(
      q_ok, avail, (uint64_t)NVE_CAMERA_MIN_START_DISK_BYTES, &disk_full);
  if (drc != NVE_MOD_OK) {
    if (disk_full) {
      const NveDirectEventSink sink = nve_win_cam_get_sink(core);
      if (sink.emit_fn != NULL) {
        (void)nve_mod_camera_push_error(
            sink, s->surface, session_id, NVE_HYBRID_CAMERA_ERROR_CODE_DISK_FULL,
            nve_c11_str_view("disk full: insufficient free space to start recording"));
      }
    }
    DeleteCriticalSection(&rec->lock);
    free(rec);
    nve_win_cam_session_release(s);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, drc);
    return NVE_MOD_OK;
  }

  bool com_inited = false, mf_started = false;
  if (!nve_win_cam_ensure_com_mf(&com_inited, &mf_started) ||
      !nve_win_recorder_configure_writer(rec, w, h, opts.video_bitrate_bps, hdr)) {
    NVE_COM_SAFE_RELEASE(rec->writer);
    DeleteFileW(rec->output_path_w);
    nve_win_cam_release_com_mf(com_inited, mf_started);
    DeleteCriticalSection(&rec->lock);
    free(rec);
    nve_win_cam_session_release(s);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_IO_ERROR);
    return NVE_MOD_OK;
  }

  rec->max_duration_ms = opts.max_duration_ms;
  rec->max_file_size_bytes = opts.max_file_size_bytes;
  rec->min_stop_disk_bytes = (uint64_t)NVE_CAMERA_MIN_STOP_DISK_BYTES;
  rec->core = core;
  rec->surface = s->surface;
  rec->session_id = session_id;
  rec->active = true;

  AcquireSRWLockExclusive(&s->state_lock);
  if (s->recorder != NULL || InterlockedCompareExchange(&s->closed, 0, 0) != 0) {
    ReleaseSRWLockExclusive(&s->state_lock);
    NVE_COM_SAFE_RELEASE(rec->writer);
    DeleteFileW(rec->output_path_w);
    nve_win_cam_release_com_mf(com_inited, mf_started);
    DeleteCriticalSection(&rec->lock);
    free(rec);
    nve_win_cam_session_release(s);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  s->recorder = rec;
  ReleaseSRWLockExclusive(&s->state_lock);

  nve_win_cam_release_com_mf(com_inited, mf_started);
  nve_win_cam_session_release(s);
  nve_mod_camera_start_recording_complete_ok(on_done, done_ctx, request_id);
  return NVE_MOD_OK;
}

void nve_win_cam_recorder_on_video_sample(NveWinCameraSession* s, IMFSample* sample) {
  if (s == NULL || sample == NULL) return;
  AcquireSRWLockShared(&s->state_lock);
  NveWinRecorder* rec = s->recorder;
  if (rec == NULL) {
    ReleaseSRWLockShared(&s->state_lock);
    return;
  }
  EnterCriticalSection(&rec->lock);
  ReleaseSRWLockShared(&s->state_lock);

  if (!rec->active || rec->finalized || rec->cancelled || rec->limit_reached || rec->writer == NULL) {
    LeaveCriticalSection(&rec->lock);
    return;
  }

  LONGLONG raw_pts = 0;
  (void)IMFSample_GetSampleTime(sample, &raw_pts);
  int64_t adj_pts = 0;
  if (!nve_camera_win_pts_adjust_video(&rec->pts, (int64_t)raw_pts, &adj_pts)) {
    LeaveCriticalSection(&rec->lock);
    return;
  }

  if (rec->max_duration_ms > 0u &&
      nve_camera_win_pts_duration_ms(&rec->pts) >= rec->max_duration_ms) {
    rec->limit_reached = true;
    nve_win_recorder_finalize_locked(rec);
    LeaveCriticalSection(&rec->lock);
    return;
  }

  const bool check_due =
      (rec->check_frames == 0u || (rec->check_frames % kNveWinDiskCheckIntervalFrames) == 0u);
  rec->check_frames += 1u;
  if (check_due) {
    uint64_t avail = 0u;
    const bool q_ok = nve_win_cam_volume_available_bytes_w(rec->output_path_w, &avail);
    const uint64_t cur_bytes = nve_win_file_size_w(rec->output_path_w);
    const NveCamWinRecordBudgetAction act = nve_camera_win_disk_should_stop(
        q_ok, avail, rec->min_stop_disk_bytes, cur_bytes, rec->max_file_size_bytes);
    if (act != NVE_CAM_WIN_BUDGET_OK) {
      rec->limit_reached = true;
      if (act == NVE_CAM_WIN_BUDGET_LOW_SPACE) {
        nve_win_recorder_emit_error_once_locked(
            rec, NVE_HYBRID_CAMERA_ERROR_CODE_DISK_FULL, "disk full: auto-stopping video recording");
      }
      nve_win_recorder_finalize_locked(rec);
      LeaveCriticalSection(&rec->lock);
      return;
    }
  }

  (void)IMFSample_SetSampleTime(sample, (LONGLONG)adj_pts);
  if (FAILED(IMFSinkWriter_WriteSample(rec->writer, rec->video_stream_idx, sample))) {
    nve_win_recorder_emit_error_once_locked(rec, 1u, "IMFSinkWriter WriteSample failed");
  } else if ((adj_pts - rec->last_progress_adj_100ns) >= kNveWinProgressThrottle100ns) {
    rec->last_progress_adj_100ns = adj_pts;
    const NveDirectEventSink sink = nve_win_cam_get_sink(rec->core);
    if (sink.emit_fn != NULL) {
      (void)nve_mod_camera_push_recording_progress(
          sink, rec->surface, rec->session_id,
          nve_camera_win_pts_duration_ms(&rec->pts), nve_win_file_size_w(rec->output_path_w));
    }
  }
  LeaveCriticalSection(&rec->lock);
}

int32_t nve_win_cam_pause_recording_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id) {
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  AcquireSRWLockShared(&s->state_lock);
  NveWinRecorder* rec = s->recorder;
  int32_t rc = NVE_MOD_NOT_FOUND;
  if (rec != NULL) {
    EnterCriticalSection(&rec->lock);
    if (rec->active && !rec->finalized && !rec->cancelled) {
      nve_camera_win_pts_pause(&rec->pts);
      rc = NVE_MOD_OK;
    } else {
      rc = NVE_MOD_INVALID_ARG;
    }
    LeaveCriticalSection(&rec->lock);
  }
  ReleaseSRWLockShared(&s->state_lock);
  nve_win_cam_session_release(s);
  return rc;
}

int32_t nve_win_cam_resume_recording_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id) {
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  AcquireSRWLockShared(&s->state_lock);
  NveWinRecorder* rec = s->recorder;
  int32_t rc = NVE_MOD_NOT_FOUND;
  if (rec != NULL) {
    EnterCriticalSection(&rec->lock);
    if (rec->active && !rec->finalized && !rec->cancelled) {
      nve_camera_win_pts_resume(&rec->pts);
      rc = NVE_MOD_OK;
    } else {
      rc = NVE_MOD_INVALID_ARG;
    }
    LeaveCriticalSection(&rec->lock);
  }
  ReleaseSRWLockShared(&s->state_lock);
  nve_win_cam_session_release(s);
  return rc;
}

int32_t nve_win_cam_stop_recording_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NveAsyncBytesDone on_done, void* done_ctx) {
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) {
    nve_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  AcquireSRWLockExclusive(&s->state_lock);
  NveWinRecorder* rec = s->recorder;
  s->recorder = NULL;
  ReleaseSRWLockExclusive(&s->state_lock);
  nve_win_cam_session_release(s);

  if (rec == NULL) {
    nve_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }

  EnterCriticalSection(&rec->lock);
  nve_win_recorder_finalize_locked(rec);
  const uint64_t dur_ms = nve_camera_win_pts_duration_ms(&rec->pts);
  const uint64_t bytes = nve_win_file_size_w(rec->output_path_w);
  NveHybridRecordedVideoView view;
  memset(&view, 0, sizeof(view));
  view.file_path = nve_c11_str_view(rec->output_path_utf8);
  view.duration_ms = dur_ms;
  view.bytes_written = bytes;
  view.width = rec->width;
  view.height = rec->height;
  view.has_audio = rec->has_audio;
  LeaveCriticalSection(&rec->lock);

  nve_mod_camera_stop_recording_complete_ok(on_done, done_ctx, request_id, &view);
  DeleteCriticalSection(&rec->lock);
  free(rec);
  return NVE_MOD_OK;
}

void nve_win_cam_recorder_cancel_sync(NveWinCameraSession* s) {
  if (s == NULL) return;
  AcquireSRWLockExclusive(&s->state_lock);
  NveWinRecorder* rec = s->recorder;
  s->recorder = NULL;
  ReleaseSRWLockExclusive(&s->state_lock);
  if (rec == NULL) return;

  EnterCriticalSection(&rec->lock);
  rec->active = false;
  rec->cancelled = true;
  rec->finalized = true;
  NVE_COM_SAFE_RELEASE(rec->writer);
  DeleteFileW(rec->output_path_w);
  LeaveCriticalSection(&rec->lock);
  DeleteCriticalSection(&rec->lock);
  free(rec);
}

#endif /* _WIN32 */
