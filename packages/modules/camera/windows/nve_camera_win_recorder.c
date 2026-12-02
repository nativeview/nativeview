/* Windows Media Foundation `IMFSinkWriter` H.264/HEVC MP4 + optional AAC audio recording,
 * non-mutating sample PTS cloning, pause/resume PTS adjustment, checked disk-space preflight &
 * runtime disk-full auto-stop (unlocked event emission to prevent ABBA deadlocks). */
#include "nve_camera_win_internal.h"

#ifdef _WIN32

#include <stdlib.h>
#include <string.h>

static const int64_t kNveWinProgressThrottle100ns = 2500000LL; /* 250 ms in 100ns MF ticks */
static const uint64_t kNveWinDiskCheckIntervalFrames = 15u;

struct NveWinRecorder {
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

/* Clones an `IMFSample` sharing its underlying `IMFMediaBuffer`s (zero pixel copy) with an
 * adjusted timestamp so the live preview sample's `timestamp_ns` is never mutated in place. */
static IMFSample* nve_win_clone_sample_with_pts(IMFSample* src, int64_t adj_pts_100ns) {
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

static void nve_win_recorder_stop_audio_thread(NveWinRecorder* rec) {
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
  NVE_COM_SAFE_RELEASE(rec->audio_reader);
  NVE_COM_SAFE_RELEASE(rec->audio_source);
}

static void nve_win_recorder_finalize_locked(NveWinRecorder* rec) {
  if (rec == NULL || rec->finalized) return;
  rec->active = false;
  rec->finalized = true;
  InterlockedExchange(&rec->audio_stop, 1);
  if (rec->writer != NULL) {
    if (rec->pts.started) (void)IMFSinkWriter_Finalize(rec->writer);
    NVE_COM_SAFE_RELEASE(rec->writer);
  }
}

static DWORD WINAPI nve_win_recorder_audio_thread(LPVOID param) {
  NveWinRecorder* rec = (NveWinRecorder*)param;
  if (rec == NULL || rec->audio_reader == NULL) return 0u;
  bool com_inited = false;
  (void)nve_win_cam_thread_com_enter(&com_inited);

  while (InterlockedCompareExchange(&rec->audio_stop, 0, 0) == 0) {
    DWORD stream_idx = 0u, flags = 0u;
    LONGLONG ts = 0;
    IMFSample* sample = NULL;
    const HRESULT hr = IMFSourceReader_ReadSample(
        rec->audio_reader, (DWORD)MF_SOURCE_READER_FIRST_AUDIO_STREAM, 0u,
        &stream_idx, &flags, &ts, &sample);
    if (FAILED(hr) || (flags & MF_SOURCE_READERF_ENDOFSTREAM)) {
      NVE_COM_SAFE_RELEASE(sample);
      break;
    }
    if (sample == NULL) continue;

    EnterCriticalSection(&rec->lock);
    if (rec->active && !rec->finalized && !rec->cancelled && !rec->limit_reached &&
        rec->writer != NULL && rec->has_audio) {
      int64_t adj_pts = 0;
      if (nve_camera_win_pts_adjust_audio(&rec->pts, (int64_t)ts, &adj_pts)) {
        IMFSample* cloned = nve_win_clone_sample_with_pts(sample, adj_pts);
        if (cloned != NULL) {
          (void)IMFSinkWriter_WriteSample(rec->writer, rec->audio_stream_idx, cloned);
          IUnknown_Release((IUnknown*)cloned);
        }
      }
    }
    LeaveCriticalSection(&rec->lock);
    IUnknown_Release((IUnknown*)sample);
  }

  nve_win_cam_thread_com_leave(com_inited);
  return 0u;
}

static bool nve_win_recorder_open_audio(NveWinRecorder* rec, bool* out_writer_dirty) {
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
  for (UINT32 i = 0u; i < count; ++i) NVE_COM_SAFE_RELEASE(devs[i]);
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

static bool nve_win_recorder_configure_writer(
    NveWinRecorder* rec,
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
  NVE_COM_SAFE_RELEASE(attrs);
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
    if (!nve_win_recorder_open_audio(rec, &writer_dirty) && writer_dirty) {
      NVE_COM_SAFE_RELEASE(rec->writer);
      return nve_win_recorder_configure_writer(
          rec, w, h, fps_num, fps_den, in_subtype, dxgi_mgr, bitrate_bps, enable_hdr, false);
    }
  }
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
  if (nve_win_cam_cancel_is_recorded(core, request_id)) {
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  if (opts.output_path.ptr == NULL || opts.output_path.len == 0u ||
      opts.output_path.len >= sizeof(((NveWinRecorder*)0)->output_path_utf8) ||
      memchr(opts.output_path.ptr, '\0', opts.output_path.len) != NULL) {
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
  const uint32_t fps_n = s->fps_num > 0u ? s->fps_num : 30u;
  const uint32_t fps_d = s->fps_den > 0u ? s->fps_den : 1u;
  const GUID sub = s->video_subtype;
  const bool hdr = s->hdr_enabled;
  const bool sess_audio = s->enable_audio;
  const NveSurfaceToken owner_surface = s->surface;
  IMFDXGIDeviceManager* dxgi_mgr = s->ring.dxgi_mgr;
  if (dxgi_mgr != NULL) IUnknown_AddRef((IUnknown*)dxgi_mgr);
  ReleaseSRWLockShared(&s->state_lock);
  if (already) {
    NVE_COM_SAFE_RELEASE(dxgi_mgr);
    nve_win_cam_session_release(s);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
    return NVE_MOD_OK;
  }

  NveWinRecorder* rec = (NveWinRecorder*)calloc(1u, sizeof(NveWinRecorder));
  if (rec == NULL) {
    NVE_COM_SAFE_RELEASE(dxgi_mgr);
    nve_win_cam_session_release(s);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_INTERNAL_ERROR);
    return NVE_MOD_OK;
  }
  InitializeCriticalSection(&rec->lock);
  nve_camera_win_pts_init(&rec->pts);
  memcpy(rec->output_path_utf8, opts.output_path.ptr, opts.output_path.len);
  rec->output_path_utf8[opts.output_path.len] = '\0';
  if (!nve_win_cam_utf8_to_wide(rec->output_path_utf8, opts.output_path.len, rec->output_path_w, 512u)) {
    NVE_COM_SAFE_RELEASE(dxgi_mgr);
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
      NveDirectEventSink sink;
      if (nve_win_cam_begin_sink_cb(core, &sink)) {
        (void)nve_mod_camera_push_error(
            sink, owner_surface, session_id, NVE_HYBRID_CAMERA_ERROR_CODE_DISK_FULL,
            nve_c11_str_view("disk full: insufficient free space to start recording"));
        nve_win_cam_end_sink_cb(core);
      }
    }
    NVE_COM_SAFE_RELEASE(dxgi_mgr);
    DeleteCriticalSection(&rec->lock);
    free(rec);
    nve_win_cam_session_release(s);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, drc);
    return NVE_MOD_OK;
  }

  bool com_inited = false;
  const bool mf_ok = nve_win_cam_thread_com_enter(&com_inited) && nve_win_cam_core_ensure_mf(core);
  const bool cfg_ok = mf_ok && nve_win_recorder_configure_writer(
      rec, w, h, fps_n, fps_d, &sub, dxgi_mgr, opts.video_bitrate_bps, hdr,
      opts.enable_audio && sess_audio);
  NVE_COM_SAFE_RELEASE(dxgi_mgr);
  if (!cfg_ok) {
    nve_win_recorder_stop_audio_thread(rec);
    NVE_COM_SAFE_RELEASE(rec->writer);
    DeleteFileW(rec->output_path_w);
    nve_win_cam_thread_com_leave(com_inited);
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
  rec->surface = owner_surface;
  rec->session_id = session_id;
  rec->active = true;

  AcquireSRWLockExclusive(&s->state_lock);
  if (s->recorder != NULL || InterlockedCompareExchange(&s->closed, 0, 0) != 0) {
    ReleaseSRWLockExclusive(&s->state_lock);
    nve_win_recorder_stop_audio_thread(rec);
    NVE_COM_SAFE_RELEASE(rec->writer);
    DeleteFileW(rec->output_path_w);
    nve_win_cam_thread_com_leave(com_inited);
    DeleteCriticalSection(&rec->lock);
    free(rec);
    nve_win_cam_session_release(s);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  s->recorder = rec;
  if (rec->has_audio && rec->audio_reader != NULL) {
    rec->audio_thread = CreateThread(NULL, 0u, nve_win_recorder_audio_thread, rec, 0u, NULL);
    if (rec->audio_thread == NULL) rec->has_audio = false;
  }
  ReleaseSRWLockExclusive(&s->state_lock);

  nve_win_cam_thread_com_leave(com_inited);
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

  bool emit_err = false;
  uint32_t err_code = 0u;
  const char* err_msg = NULL;
  bool emit_progress = false;
  uint64_t prog_dur_ms = 0u;
  uint64_t prog_bytes = 0u;
  NveCameraWinCore* core = rec->core;
  const NveSurfaceToken ev_surface = rec->surface;
  const uint32_t ev_sid = rec->session_id;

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
      if (act == NVE_CAM_WIN_BUDGET_LOW_SPACE && !rec->error_emitted) {
        rec->error_emitted = true;
        emit_err = true;
        err_code = NVE_HYBRID_CAMERA_ERROR_CODE_DISK_FULL;
        err_msg = "disk full: auto-stopping video recording";
      }
      nve_win_recorder_finalize_locked(rec);
      LeaveCriticalSection(&rec->lock);
      goto emit_unlocked;
    }
  }

  /* Clone IMFSample wrapper with adjusted PTS so the original preview sample is untouched. */
  IMFSample* rec_sample = nve_win_clone_sample_with_pts(sample, adj_pts);
  const HRESULT whr = rec_sample != NULL
                          ? IMFSinkWriter_WriteSample(rec->writer, rec->video_stream_idx, rec_sample)
                          : E_OUTOFMEMORY;
  NVE_COM_SAFE_RELEASE(rec_sample);

  if (FAILED(whr)) {
    if (!rec->error_emitted) {
      rec->error_emitted = true;
      emit_err = true;
      err_code = 1u;
      err_msg = "IMFSinkWriter WriteSample failed";
    }
  } else if ((adj_pts - rec->last_progress_adj_100ns) >= kNveWinProgressThrottle100ns) {
    rec->last_progress_adj_100ns = adj_pts;
    emit_progress = true;
    prog_dur_ms = nve_camera_win_pts_duration_ms(&rec->pts);
    prog_bytes = nve_win_file_size_w(rec->output_path_w);
  }
  LeaveCriticalSection(&rec->lock);

emit_unlocked:
  if (emit_err && err_msg != NULL) {
    NveDirectEventSink sink;
    if (nve_win_cam_begin_sink_cb(core, &sink)) {
      (void)nve_mod_camera_push_error(sink, ev_surface, ev_sid, err_code, nve_c11_str_view(err_msg));
      nve_win_cam_end_sink_cb(core);
    }
  } else if (emit_progress) {
    NveDirectEventSink sink;
    if (nve_win_cam_begin_sink_cb(core, &sink)) {
      (void)nve_mod_camera_push_recording_progress(sink, ev_surface, ev_sid, prog_dur_ms, prog_bytes);
      nve_win_cam_end_sink_cb(core);
    }
  }
}

static int32_t nve_win_cam_set_recording_paused(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id, bool pause) {
  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  AcquireSRWLockShared(&s->state_lock);
  NveWinRecorder* rec = s->recorder;
  int32_t rc = NVE_MOD_NOT_FOUND;
  if (rec != NULL) {
    EnterCriticalSection(&rec->lock);
    if (rec->active && !rec->finalized && !rec->cancelled) {
      if (pause) nve_camera_win_pts_pause(&rec->pts);
      else nve_camera_win_pts_resume(&rec->pts);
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

int32_t nve_win_cam_pause_recording_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id) {
  return nve_win_cam_set_recording_paused(core, surface, session_id, true);
}

int32_t nve_win_cam_resume_recording_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id) {
  return nve_win_cam_set_recording_paused(core, surface, session_id, false);
}

int32_t nve_win_cam_stop_recording_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NveAsyncBytesDone on_done, void* done_ctx) {
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  if (nve_win_cam_cancel_is_recorded(core, request_id)) {
    nve_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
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

  nve_win_recorder_stop_audio_thread(rec);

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

  nve_win_recorder_stop_audio_thread(rec);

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
