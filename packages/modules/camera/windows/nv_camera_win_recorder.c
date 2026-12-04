/* Windows Media Foundation `IMFSinkWriter` H.264/HEVC MP4 + optional AAC audio recording,
 * non-mutating sample PTS cloning, pause/resume PTS adjustment, checked disk-space preflight &
 * runtime disk-full auto-stop (unlocked event emission to prevent ABBA deadlocks). */
#include "nv_camera_win_internal.h"

#ifdef _WIN32

#include <stdlib.h>
#include <string.h>

static const int64_t kNvWinProgressThrottle100ns = 2500000LL; /* 250 ms in 100ns MF ticks */
static const uint64_t kNvWinDiskCheckIntervalFrames = 15u;

struct NvWinRecorder {
  CRITICAL_SECTION lock;
  IMFSinkWriter* writer;
  DWORD video_stream_idx;
  DWORD audio_stream_idx;
  IMFSourceReader* audio_reader;
  IMFMediaSource* audio_source;
  HANDLE audio_thread;
  volatile LONG audio_stop;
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
  NvCamWinPtsState pts;
  NvCameraWinCore* core;
  NvSurfaceToken surface;
  uint32_t session_id;
};

static uint64_t nv_win_file_size_w(const wchar_t* path_w) {
  if (path_w == NULL || path_w[0] == L'\0') return 0u;
  WIN32_FILE_ATTRIBUTE_DATA fad;
  if (!GetFileAttributesExW(path_w, GetFileExInfoStandard, &fad)) return 0u;
  return ((uint64_t)fad.nFileSizeHigh << 32u) | (uint64_t)fad.nFileSizeLow;
}

/* Clones an `IMFSample` sharing its underlying `IMFMediaBuffer`s (zero pixel copy) with an
 * adjusted timestamp so the live preview sample's `timestamp_ns` is never mutated in place. */
static IMFSample* nv_win_clone_sample_with_pts(IMFSample* src, int64_t adj_pts_100ns) {
  if (src == NULL) return NULL;
  IMFSample* dst = NULL;
  if (FAILED(MFCreateSample(&dst)) || dst == NULL) return NULL;
  DWORD buf_count = 0u;
  if (FAILED(IMFSample_GetBufferCount(src, &buf_count)) || buf_count == 0u) {
    IUnknown_Release((IUnknown*)dst);
    return NULL;
  }
  for (DWORD i = 0u; i < buf_count; ++i) {
    IMFMediaBuffer* b = NULL;
    if (SUCCEEDED(IMFSample_GetBufferByIndex(src, i, &b)) && b != NULL) {
      const HRESULT hr = IMFSample_AddBuffer(dst, b);
      IUnknown_Release((IUnknown*)b);
      if (FAILED(hr)) {
        IUnknown_Release((IUnknown*)dst);
        return NULL;
      }
    }
  }
  LONGLONG dur = 0;
  if (SUCCEEDED(IMFSample_GetSampleDuration(src, &dur)) && dur > 0) {
    (void)IMFSample_SetSampleDuration(dst, dur);
  }
  (void)IMFSample_SetSampleTime(dst, (LONGLONG)adj_pts_100ns);
  return dst;
}

static void nv_win_recorder_stop_audio_thread(NvWinRecorder* rec) {
  if (rec == NULL) return;
  InterlockedExchange(&rec->audio_stop, 1);
  /* Shut down the audio source and flush the reader FIRST so `ReadSample` unblocks immediately,
   * then join with INFINITE before releasing COM objects or freeing `rec`. */
  if (rec->audio_source != NULL) {
    (void)IMFMediaSource_Shutdown(rec->audio_source);
  }
  if (rec->audio_reader != NULL) {
    (void)IMFSourceReader_Flush(rec->audio_reader, (DWORD)MF_SOURCE_READER_ALL_STREAMS);
  }
  if (rec->audio_thread != NULL) {
    (void)WaitForSingleObject(rec->audio_thread, INFINITE);
    CloseHandle(rec->audio_thread);
    rec->audio_thread = NULL;
  }
  NV_COM_SAFE_RELEASE(rec->audio_reader);
  NV_COM_SAFE_RELEASE(rec->audio_source);
}

static void nv_win_recorder_finalize_locked(NvWinRecorder* rec) {
  if (rec == NULL || rec->finalized) return;
  rec->active = false;
  rec->finalized = true;
  InterlockedExchange(&rec->audio_stop, 1);
  if (rec->writer != NULL) {
    if (rec->pts.started) (void)IMFSinkWriter_Finalize(rec->writer);
    NV_COM_SAFE_RELEASE(rec->writer);
  }
}

static DWORD WINAPI nv_win_recorder_audio_thread(LPVOID param) {
  NvWinRecorder* rec = (NvWinRecorder*)param;
  if (rec == NULL || rec->audio_reader == NULL) return 0u;
  bool com_inited = false;
  (void)nv_win_cam_thread_com_enter(&com_inited);

  while (InterlockedCompareExchange(&rec->audio_stop, 0, 0) == 0) {
    DWORD stream_idx = 0u, flags = 0u;
    LONGLONG ts = 0;
    IMFSample* sample = NULL;
    const HRESULT hr = IMFSourceReader_ReadSample(
        rec->audio_reader, (DWORD)MF_SOURCE_READER_FIRST_AUDIO_STREAM, 0u,
        &stream_idx, &flags, &ts, &sample);
    if (FAILED(hr) || (flags & MF_SOURCE_READERF_ENDOFSTREAM)) {
      NV_COM_SAFE_RELEASE(sample);
      break;
    }
    if (sample == NULL) continue;

    EnterCriticalSection(&rec->lock);
    if (rec->active && !rec->finalized && !rec->cancelled && !rec->limit_reached &&
        rec->writer != NULL && rec->has_audio) {
      int64_t adj_pts = 0;
      if (nv_camera_win_pts_adjust_audio(&rec->pts, (int64_t)ts, &adj_pts)) {
        IMFSample* cloned = nv_win_clone_sample_with_pts(sample, adj_pts);
        if (cloned != NULL) {
          (void)IMFSinkWriter_WriteSample(rec->writer, rec->audio_stream_idx, cloned);
          IUnknown_Release((IUnknown*)cloned);
        }
      }
    }
    LeaveCriticalSection(&rec->lock);
    IUnknown_Release((IUnknown*)sample);
  }

  nv_win_cam_thread_com_leave(com_inited);
  return 0u;
}

static bool nv_win_recorder_open_audio(NvWinRecorder* rec, bool* out_writer_dirty) {
  if (out_writer_dirty != NULL) *out_writer_dirty = false;
  IMFAttributes* attrs = NULL;
  if (FAILED(MFCreateAttributes(&attrs, 1u)) || attrs == NULL) return false;
  HRESULT hr = IMFAttributes_SetGUID(
      attrs, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_AUDCAP_GUID);
  IMFActivate** devs = NULL;
  UINT32 count = 0u;
  if (SUCCEEDED(hr)) hr = MFEnumDeviceSources(attrs, &devs, &count);
  IUnknown_Release((IUnknown*)attrs);
  if (FAILED(hr) || count == 0u || devs == NULL) {
    if (devs != NULL) CoTaskMemFree(devs);
    return false;
  }

  IMFMediaSource* asrc = NULL;
  hr = IMFActivate_ActivateObject(devs[0], &IID_IMFMediaSource, (void**)&asrc);
  for (UINT32 i = 0u; i < count; ++i) NV_COM_SAFE_RELEASE(devs[i]);
  CoTaskMemFree(devs);
  if (FAILED(hr) || asrc == NULL) return false;

  IMFSourceReader* reader = NULL;
  if (FAILED(MFCreateSourceReaderFromMediaSource(asrc, NULL, &reader)) || reader == NULL) {
    (void)IMFMediaSource_Shutdown(asrc);
    IUnknown_Release((IUnknown*)asrc);
    return false;
  }

  IMFMediaType* pcm_mt = NULL;
  bool ok = false;
  if (SUCCEEDED(MFCreateMediaType(&pcm_mt)) && pcm_mt != NULL) {
    (void)IMFMediaType_SetGUID(pcm_mt, &MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
    (void)IMFMediaType_SetGUID(pcm_mt, &MF_MT_SUBTYPE, &MFAudioFormat_PCM);
    (void)IMFMediaType_SetUINT32(pcm_mt, &MF_MT_AUDIO_NUM_CHANNELS, 2u);
    (void)IMFMediaType_SetUINT32(pcm_mt, &MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000u);
    (void)IMFMediaType_SetUINT32(pcm_mt, &MF_MT_AUDIO_BITS_PER_SAMPLE, 16u);
    (void)IMFMediaType_SetUINT32(pcm_mt, &MF_MT_AUDIO_BLOCK_ALIGNMENT, 4u);
    (void)IMFMediaType_SetUINT32(pcm_mt, &MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192000u);

    IMFMediaType* aac_mt = NULL;
    if (SUCCEEDED(IMFSourceReader_SetCurrentMediaType(
            reader, (DWORD)MF_SOURCE_READER_FIRST_AUDIO_STREAM, NULL, pcm_mt)) &&
        SUCCEEDED(MFCreateMediaType(&aac_mt)) && aac_mt != NULL) {
      (void)IMFMediaType_SetGUID(aac_mt, &MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
      (void)IMFMediaType_SetGUID(aac_mt, &MF_MT_SUBTYPE, &MFAudioFormat_AAC);
      (void)IMFMediaType_SetUINT32(aac_mt, &MF_MT_AUDIO_NUM_CHANNELS, 2u);
      (void)IMFMediaType_SetUINT32(aac_mt, &MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000u);
      (void)IMFMediaType_SetUINT32(aac_mt, &MF_MT_AUDIO_BITS_PER_SAMPLE, 16u);
      (void)IMFMediaType_SetUINT32(aac_mt, &MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16000u);
      if (SUCCEEDED(IMFSinkWriter_AddStream(rec->writer, aac_mt, &rec->audio_stream_idx))) {
        if (SUCCEEDED(IMFSinkWriter_SetInputMediaType(rec->writer, rec->audio_stream_idx, pcm_mt, NULL))) {
          rec->audio_source = asrc;
          rec->audio_reader = reader;
          rec->has_audio = true;
          ok = true;
        } else if (out_writer_dirty != NULL) {
          /* Stream was added to IMFSinkWriter without a valid input media type; caller must rebuild. */
          *out_writer_dirty = true;
        }
      }
      IUnknown_Release((IUnknown*)aac_mt);
    }
    IUnknown_Release((IUnknown*)pcm_mt);
  }
  if (!ok) {
    IUnknown_Release((IUnknown*)reader);
    (void)IMFMediaSource_Shutdown(asrc);
    IUnknown_Release((IUnknown*)asrc);
  }
  return ok;
}

static bool nv_win_recorder_configure_writer(
    NvWinRecorder* rec,
    uint32_t w,
    uint32_t h,
    uint32_t fps_num,
    uint32_t fps_den,
    const GUID* in_subtype,
    IMFDXGIDeviceManager* dxgi_mgr,
    uint32_t bitrate_bps,
    bool enable_hdr,
    bool want_audio) {
  const uint32_t eff_w = (w % 2u == 0u) ? w : (w > 1u ? w - 1u : 2u);
  const uint32_t eff_h = (h % 2u == 0u) ? h : (h > 1u ? h - 1u : 2u);
  const uint32_t fn = fps_num > 0u ? fps_num : 30u;
  const uint32_t fd = fps_den > 0u ? fps_den : 1u;
  rec->width = eff_w;
  rec->height = eff_h;

  IMFAttributes* attrs = NULL;
  (void)MFCreateAttributes(&attrs, 3u);
  if (attrs != NULL) {
    (void)IMFAttributes_SetUINT32(attrs, &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1u);
    (void)IMFAttributes_SetGUID(attrs, &MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4);
    if (dxgi_mgr != NULL) {
      (void)IMFAttributes_SetUnknown(attrs, &MF_SINK_WRITER_D3D_MANAGER, (IUnknown*)dxgi_mgr);
    }
  }

  HRESULT hr = MFCreateSinkWriterFromURL(rec->output_path_w, NULL, attrs, &rec->writer);
  NV_COM_SAFE_RELEASE(attrs);
  if (FAILED(hr) || rec->writer == NULL) return false;

  IMFMediaType* out_mt = NULL;
  if (FAILED(MFCreateMediaType(&out_mt)) || out_mt == NULL) return false;
  (void)IMFMediaType_SetGUID(out_mt, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
  (void)IMFMediaType_SetGUID(out_mt, &MF_MT_SUBTYPE, enable_hdr ? &MFVideoFormat_HEVC : &MFVideoFormat_H264);
  (void)IMFMediaType_SetUINT32(out_mt, &MF_MT_AVG_BITRATE, bitrate_bps > 0u ? bitrate_bps : 4000000u);
  (void)IMFMediaType_SetUINT32(out_mt, &MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
  (void)IMFMediaType_SetUINT64(out_mt, &MF_MT_FRAME_SIZE, ((UINT64)eff_w << 32u) | (UINT64)eff_h);
  (void)IMFMediaType_SetUINT64(out_mt, &MF_MT_FRAME_RATE, ((UINT64)fn << 32u) | (UINT64)fd);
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
  (void)IMFMediaType_SetGUID(in_mt, &MF_MT_SUBTYPE, in_subtype != NULL ? in_subtype : &MFVideoFormat_NV12);
  (void)IMFMediaType_SetUINT32(in_mt, &MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
  (void)IMFMediaType_SetUINT64(in_mt, &MF_MT_FRAME_SIZE, ((UINT64)eff_w << 32u) | (UINT64)eff_h);
  (void)IMFMediaType_SetUINT64(in_mt, &MF_MT_FRAME_RATE, ((UINT64)fn << 32u) | (UINT64)fd);
  (void)IMFMediaType_SetUINT64(in_mt, &MF_MT_PIXEL_ASPECT_RATIO, ((UINT64)1u << 32u) | 1u);

  /* Require an exact input media type match (only allow RGB32 <-> ARGB32 interchange) so we
   * never feed mismatched raw P010/MJPG/YUY2 samples into an NV12/RGB32 sink writer. */
  const GUID req_sub = in_subtype != NULL ? *in_subtype : MFVideoFormat_NV12;
  hr = IMFSinkWriter_SetInputMediaType(rec->writer, rec->video_stream_idx, in_mt, NULL);
  if (FAILED(hr) && IsEqualGUID(&req_sub, &MFVideoFormat_ARGB32)) {
    (void)IMFMediaType_SetGUID(in_mt, &MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
    hr = IMFSinkWriter_SetInputMediaType(rec->writer, rec->video_stream_idx, in_mt, NULL);
  } else if (FAILED(hr) && IsEqualGUID(&req_sub, &MFVideoFormat_RGB32)) {
    (void)IMFMediaType_SetGUID(in_mt, &MF_MT_SUBTYPE, &MFVideoFormat_ARGB32);
    hr = IMFSinkWriter_SetInputMediaType(rec->writer, rec->video_stream_idx, in_mt, NULL);
  }
  IUnknown_Release((IUnknown*)in_mt);
  if (FAILED(hr)) return false;

  if (want_audio) {
    bool writer_dirty = false;
    if (!nv_win_recorder_open_audio(rec, &writer_dirty) && writer_dirty) {
      NV_COM_SAFE_RELEASE(rec->writer);
      return nv_win_recorder_configure_writer(
          rec, w, h, fps_num, fps_den, in_subtype, dxgi_mgr, bitrate_bps, enable_hdr, false);
    }
  }
  return SUCCEEDED(IMFSinkWriter_BeginWriting(rec->writer));
}

int32_t nv_win_cam_start_recording_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx) {
  if (core == NULL || on_done == NULL) return NV_MOD_INVALID_ARG;
  NvHybridRecordingOptionsView opts;
  if (!nv_hybrid_camera_decode_recording_options_exact(opts_ptr, opts_len, &opts)) {
    return NV_MOD_CODEC;
  }
  if (nv_win_cam_cancel_is_recorded(core, request_id)) {
    nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
    return NV_MOD_OK;
  }
  if (opts.output_path.ptr == NULL || opts.output_path.len == 0u ||
      opts.output_path.len >= sizeof(((NvWinRecorder*)0)->output_path_utf8) ||
      memchr(opts.output_path.ptr, '\0', opts.output_path.len) != NULL) {
    nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_INVALID_ARG);
    return NV_MOD_OK;
  }

  NvWinCameraSession* s = nv_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) {
    nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
    return NV_MOD_OK;
  }

  AcquireSRWLockShared(&s->state_lock);
  const bool already = (s->recorder != NULL);
  const uint32_t w = s->width > 0u ? s->width : 1280u;
  const uint32_t h = s->height > 0u ? s->height : 720u;
  const uint32_t fps_n = s->fps_num > 0u ? s->fps_num : 30u;
  const uint32_t fps_d = s->fps_den > 0u ? s->fps_den : 1u;
  const GUID sub = s->video_subtype;
  const bool hdr = s->hdr_enabled;
  const bool sess_audio = s->enable_audio;
  const NvSurfaceToken owner_surface = s->surface;
  IMFDXGIDeviceManager* dxgi_mgr = s->ring.dxgi_mgr;
  if (dxgi_mgr != NULL) IUnknown_AddRef((IUnknown*)dxgi_mgr);
  ReleaseSRWLockShared(&s->state_lock);
  if (already) {
    NV_COM_SAFE_RELEASE(dxgi_mgr);
    nv_win_cam_session_release(s);
    nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_INVALID_ARG);
    return NV_MOD_OK;
  }

  NvWinRecorder* rec = (NvWinRecorder*)calloc(1u, sizeof(NvWinRecorder));
  if (rec == NULL) {
    NV_COM_SAFE_RELEASE(dxgi_mgr);
    nv_win_cam_session_release(s);
    nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_INTERNAL_ERROR);
    return NV_MOD_OK;
  }
  InitializeCriticalSection(&rec->lock);
  nv_camera_win_pts_init(&rec->pts);
  memcpy(rec->output_path_utf8, opts.output_path.ptr, opts.output_path.len);
  rec->output_path_utf8[opts.output_path.len] = '\0';
  if (!nv_win_cam_utf8_to_wide(rec->output_path_utf8, opts.output_path.len, rec->output_path_w, 512u)) {
    NV_COM_SAFE_RELEASE(dxgi_mgr);
    DeleteCriticalSection(&rec->lock);
    free(rec);
    nv_win_cam_session_release(s);
    nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_INVALID_ARG);
    return NV_MOD_OK;
  }

  uint64_t avail = 0u;
  const bool q_ok = nv_win_cam_volume_available_bytes_w(rec->output_path_w, &avail);
  bool disk_full = false;
  const int32_t drc = nv_camera_win_disk_can_start(
      q_ok, avail, (uint64_t)NV_CAMERA_MIN_START_DISK_BYTES, &disk_full);
  if (drc != NV_MOD_OK) {
    if (disk_full) {
      NvDirectEventSink sink;
      if (nv_win_cam_begin_sink_cb(core, &sink)) {
        (void)nv_mod_camera_push_error(
            sink, owner_surface, session_id, NV_HYBRID_CAMERA_ERROR_CODE_DISK_FULL,
            nv_c11_str_view("disk full: insufficient free space to start recording"));
        nv_win_cam_end_sink_cb(core);
      }
    }
    NV_COM_SAFE_RELEASE(dxgi_mgr);
    DeleteCriticalSection(&rec->lock);
    free(rec);
    nv_win_cam_session_release(s);
    nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, drc);
    return NV_MOD_OK;
  }

  bool com_inited = false;
  const bool mf_ok = nv_win_cam_thread_com_enter(&com_inited) && nv_win_cam_core_ensure_mf(core);
  const bool cfg_ok = mf_ok && nv_win_recorder_configure_writer(
      rec, w, h, fps_n, fps_d, &sub, dxgi_mgr, opts.video_bitrate_bps, hdr,
      opts.enable_audio && sess_audio);
  NV_COM_SAFE_RELEASE(dxgi_mgr);
  if (!cfg_ok) {
    nv_win_recorder_stop_audio_thread(rec);
    NV_COM_SAFE_RELEASE(rec->writer);
    DeleteFileW(rec->output_path_w);
    nv_win_cam_thread_com_leave(com_inited);
    DeleteCriticalSection(&rec->lock);
    free(rec);
    nv_win_cam_session_release(s);
    nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_IO_ERROR);
    return NV_MOD_OK;
  }

  rec->max_duration_ms = opts.max_duration_ms;
  rec->max_file_size_bytes = opts.max_file_size_bytes;
  rec->min_stop_disk_bytes = (uint64_t)NV_CAMERA_MIN_STOP_DISK_BYTES;
  rec->core = core;
  rec->surface = owner_surface;
  rec->session_id = session_id;
  rec->active = true;

  AcquireSRWLockExclusive(&s->state_lock);
  if (s->recorder != NULL || InterlockedCompareExchange(&s->closed, 0, 0) != 0) {
    ReleaseSRWLockExclusive(&s->state_lock);
    nv_win_recorder_stop_audio_thread(rec);
    NV_COM_SAFE_RELEASE(rec->writer);
    DeleteFileW(rec->output_path_w);
    nv_win_cam_thread_com_leave(com_inited);
    DeleteCriticalSection(&rec->lock);
    free(rec);
    nv_win_cam_session_release(s);
    nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
    return NV_MOD_OK;
  }
  s->recorder = rec;
  if (rec->has_audio && rec->audio_reader != NULL) {
    rec->audio_thread = CreateThread(NULL, 0u, nv_win_recorder_audio_thread, rec, 0u, NULL);
    if (rec->audio_thread == NULL) rec->has_audio = false;
  }
  ReleaseSRWLockExclusive(&s->state_lock);

  nv_win_cam_thread_com_leave(com_inited);
  nv_win_cam_session_release(s);
  nv_mod_camera_start_recording_complete_ok(on_done, done_ctx, request_id);
  return NV_MOD_OK;
}

void nv_win_cam_recorder_on_video_sample(NvWinCameraSession* s, IMFSample* sample) {
  if (s == NULL || sample == NULL) return;
  AcquireSRWLockShared(&s->state_lock);
  NvWinRecorder* rec = s->recorder;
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
  if (!nv_camera_win_pts_adjust_video(&rec->pts, (int64_t)raw_pts, &adj_pts)) {
    LeaveCriticalSection(&rec->lock);
    return;
  }

  bool emit_err = false;
  uint32_t err_code = 0u;
  const char* err_msg = NULL;
  bool emit_progress = false;
  uint64_t prog_dur_ms = 0u;
  uint64_t prog_bytes = 0u;
  NvCameraWinCore* core = rec->core;
  const NvSurfaceToken ev_surface = rec->surface;
  const uint32_t ev_sid = rec->session_id;

  if (rec->max_duration_ms > 0u &&
      nv_camera_win_pts_duration_ms(&rec->pts) >= rec->max_duration_ms) {
    rec->limit_reached = true;
    nv_win_recorder_finalize_locked(rec);
    LeaveCriticalSection(&rec->lock);
    return;
  }

  const bool check_due =
      (rec->check_frames == 0u || (rec->check_frames % kNvWinDiskCheckIntervalFrames) == 0u);
  rec->check_frames += 1u;
  if (check_due) {
    uint64_t avail = 0u;
    const bool q_ok = nv_win_cam_volume_available_bytes_w(rec->output_path_w, &avail);
    const uint64_t cur_bytes = nv_win_file_size_w(rec->output_path_w);
    const NvCamWinRecordBudgetAction act = nv_camera_win_disk_should_stop(
        q_ok, avail, rec->min_stop_disk_bytes, cur_bytes, rec->max_file_size_bytes);
    if (act != NV_CAM_WIN_BUDGET_OK) {
      rec->limit_reached = true;
      if (act == NV_CAM_WIN_BUDGET_LOW_SPACE && !rec->error_emitted) {
        rec->error_emitted = true;
        emit_err = true;
        err_code = NV_HYBRID_CAMERA_ERROR_CODE_DISK_FULL;
        err_msg = "disk full: auto-stopping video recording";
      }
      nv_win_recorder_finalize_locked(rec);
      LeaveCriticalSection(&rec->lock);
      goto emit_unlocked;
    }
  }

  /* Clone IMFSample wrapper with adjusted PTS so the original preview sample is untouched. */
  IMFSample* rec_sample = nv_win_clone_sample_with_pts(sample, adj_pts);
  const HRESULT whr = rec_sample != NULL
                          ? IMFSinkWriter_WriteSample(rec->writer, rec->video_stream_idx, rec_sample)
                          : E_OUTOFMEMORY;
  NV_COM_SAFE_RELEASE(rec_sample);

  if (FAILED(whr)) {
    if (!rec->error_emitted) {
      rec->error_emitted = true;
      emit_err = true;
      err_code = 1u;
      err_msg = "IMFSinkWriter WriteSample failed";
    }
  } else if ((adj_pts - rec->last_progress_adj_100ns) >= kNvWinProgressThrottle100ns) {
    rec->last_progress_adj_100ns = adj_pts;
    emit_progress = true;
    prog_dur_ms = nv_camera_win_pts_duration_ms(&rec->pts);
    prog_bytes = nv_win_file_size_w(rec->output_path_w);
  }
  LeaveCriticalSection(&rec->lock);

emit_unlocked:
  if (emit_err && err_msg != NULL) {
    NvDirectEventSink sink;
    if (nv_win_cam_begin_sink_cb(core, &sink)) {
      (void)nv_mod_camera_push_error(sink, ev_surface, ev_sid, err_code, nv_c11_str_view(err_msg));
      nv_win_cam_end_sink_cb(core);
    }
  } else if (emit_progress) {
    NvDirectEventSink sink;
    if (nv_win_cam_begin_sink_cb(core, &sink)) {
      (void)nv_mod_camera_push_recording_progress(sink, ev_surface, ev_sid, prog_dur_ms, prog_bytes);
      nv_win_cam_end_sink_cb(core);
    }
  }
}

static int32_t nv_win_cam_set_recording_paused(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id, bool pause) {
  NvWinCameraSession* s = nv_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NV_MOD_NOT_FOUND;
  AcquireSRWLockShared(&s->state_lock);
  NvWinRecorder* rec = s->recorder;
  int32_t rc = NV_MOD_NOT_FOUND;
  if (rec != NULL) {
    EnterCriticalSection(&rec->lock);
    if (rec->active && !rec->finalized && !rec->cancelled) {
      if (pause) nv_camera_win_pts_pause(&rec->pts);
      else nv_camera_win_pts_resume(&rec->pts);
      rc = NV_MOD_OK;
    } else {
      rc = NV_MOD_INVALID_ARG;
    }
    LeaveCriticalSection(&rec->lock);
  }
  ReleaseSRWLockShared(&s->state_lock);
  nv_win_cam_session_release(s);
  return rc;
}

int32_t nv_win_cam_pause_recording_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id) {
  return nv_win_cam_set_recording_paused(core, surface, session_id, true);
}

int32_t nv_win_cam_resume_recording_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint32_t session_id) {
  return nv_win_cam_set_recording_paused(core, surface, session_id, false);
}

int32_t nv_win_cam_stop_recording_impl(
    NvCameraWinCore* core, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NvAsyncBytesDone on_done, void* done_ctx) {
  if (core == NULL || on_done == NULL) return NV_MOD_INVALID_ARG;
  if (nv_win_cam_cancel_is_recorded(core, request_id)) {
    nv_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
    return NV_MOD_OK;
  }
  NvWinCameraSession* s = nv_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) {
    nv_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
    return NV_MOD_OK;
  }
  AcquireSRWLockExclusive(&s->state_lock);
  NvWinRecorder* rec = s->recorder;
  s->recorder = NULL;
  ReleaseSRWLockExclusive(&s->state_lock);
  nv_win_cam_session_release(s);

  if (rec == NULL) {
    nv_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
    return NV_MOD_OK;
  }

  nv_win_recorder_stop_audio_thread(rec);

  EnterCriticalSection(&rec->lock);
  nv_win_recorder_finalize_locked(rec);
  const uint64_t dur_ms = nv_camera_win_pts_duration_ms(&rec->pts);
  const uint64_t bytes = nv_win_file_size_w(rec->output_path_w);
  NvHybridRecordedVideoView view;
  memset(&view, 0, sizeof(view));
  view.file_path = nv_c11_str_view(rec->output_path_utf8);
  view.duration_ms = dur_ms;
  view.bytes_written = bytes;
  view.width = rec->width;
  view.height = rec->height;
  view.has_audio = rec->has_audio;
  LeaveCriticalSection(&rec->lock);

  nv_mod_camera_stop_recording_complete_ok(on_done, done_ctx, request_id, &view);
  DeleteCriticalSection(&rec->lock);
  free(rec);
  return NV_MOD_OK;
}

void nv_win_cam_recorder_cancel_sync(NvWinCameraSession* s) {
  if (s == NULL) return;
  AcquireSRWLockExclusive(&s->state_lock);
  NvWinRecorder* rec = s->recorder;
  s->recorder = NULL;
  ReleaseSRWLockExclusive(&s->state_lock);
  if (rec == NULL) return;

  nv_win_recorder_stop_audio_thread(rec);

  EnterCriticalSection(&rec->lock);
  rec->active = false;
  rec->cancelled = true;
  rec->finalized = true;
  NV_COM_SAFE_RELEASE(rec->writer);
  DeleteFileW(rec->output_path_w);
  LeaveCriticalSection(&rec->lock);
  DeleteCriticalSection(&rec->lock);
  free(rec);
}

#endif /* _WIN32 */
