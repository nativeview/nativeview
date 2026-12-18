/* Portable POSIX C11 photo capture (MJPEG pass-through + baseline JPEG encoding with honest
 * `NV_MOD_UNSUPPORTED` for RAW/ProRAW/HEIF) and RIFF MJPEG-AVI video recording with pause/resume
 * PTS offset adjustment, 4 GiB RIFF ceiling, `statvfs` + `ENOSPC` disk-full handling, and
 * lock-free event emission. */
#define _POSIX_C_SOURCE 200809L

#include "internal.h"

#include <errno.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static const int64_t kNvLinuxProgressThrottleNs = 250000000LL;
static const uint64_t kNvLinuxDiskCheckCadence = 15u;
/* Leave generous headroom below 32-bit RIFF/AVI 4 GiB offset ceiling (for `idx1` + headers). */
static const uint64_t kNvLinuxAviMaxBytes = UINT64_C(0xF0000000);

static void nv_cam_linux_ensure_parent_dirs(const char* file_path) {
  char buf[NV_CAM_LINUX_PATH_CAP];
  const size_t len = strlen(file_path);
  if (len == 0u || len >= sizeof(buf)) return;
  memcpy(buf, file_path, len + 1u);
  for (size_t i = 1u; i < len; ++i) {
    if (buf[i] == '/') {
      buf[i] = '\0';
      if (buf[0] != '\0') (void)mkdir(buf, 0755);
      buf[i] = '/';
    }
  }
}

static int32_t nv_cam_linux_capture_jpeg_common(
    NvCameraLinuxCore* core,
    NvCamLinuxSession* session,
    NvHybridPhotoCaptureFormat format,
    uint8_t quality,
    bool has_output_path,
    NvC11StrView output_path,
    bool wait_for_next_frame,
    const char* default_fmt,
    char* out_path,
    size_t out_path_cap,
    uint32_t* out_w,
    uint32_t* out_h,
    uint64_t* out_ts_ns) {
  if (core == NULL || session == NULL || out_path == NULL || out_path_cap < 16u) {
    return NV_MOD_INVALID_ARG;
  }
  if (wait_for_next_frame && quality > 100u) return NV_MOD_INVALID_ARG;
  if (format != NV_HYBRID_PHOTO_CAPTURE_FORMAT_JPEG) return NV_MOD_UNSUPPORTED;
  if (has_output_path && output_path.len > 0u) {
    if (output_path.ptr == NULL || output_path.len >= out_path_cap ||
        memchr(output_path.ptr, '\0', output_path.len) != NULL) {
      return NV_MOD_INVALID_ARG;
    }
  }

  bool has_frame = false;
  NvVideoFrame frame;
  memset(&frame, 0, sizeof(frame));
  uint8_t* mjpeg_copy = NULL;
  size_t mjpeg_len = 0u;
  uint32_t w = 0u, h = 0u;
  uint64_t ts_ns = 0u;

  pthread_mutex_lock(&session->state_lock);
  if (!wait_for_next_frame && !atomic_load_explicit(&session->active, memory_order_acquire)) {
    pthread_mutex_unlock(&session->state_lock);
    return NV_MOD_NOT_FOUND;
  }
  if (wait_for_next_frame && !session->headless &&
      !atomic_load_explicit(&session->closed, memory_order_acquire)) {
    const uint64_t prev_gen = session->latest.generation;
    atomic_fetch_add_explicit(&session->photo_waiters, 1u, memory_order_acq_rel);
    const uint64_t deadline_ns = nv_cam_linux_monotonic_ns() + UINT64_C(2000000000);
    while (session->latest.generation == prev_gen &&
           !atomic_load_explicit(&session->closed, memory_order_acquire)) {
      const uint64_t now_ns = nv_cam_linux_monotonic_ns();
      if (now_ns >= deadline_ns) break;
      const uint32_t rem_ms = (uint32_t)((deadline_ns - now_ns) / UINT64_C(1000000));
      const int wrc = nv_cam_linux_cond_timedwait_ms(
          &session->photo_cond, &session->state_lock, session->photo_cond_monotonic,
          rem_ms > 0u ? rem_ms : 1u);
      if (wrc == ETIMEDOUT) break;
    }
    atomic_fetch_sub_explicit(&session->photo_waiters, 1u, memory_order_acq_rel);
  }
  if (session->latest.has_frame) {
    frame = session->latest.frame;
    if (frame.retain_fn != NULL) frame.retain_fn(frame.lease_ctx);
    has_frame = true;
    w = session->latest.width;
    h = session->latest.height;
    ts_ns = session->latest.timestamp_ns;
  } else if (session->latest.is_mjpeg && session->latest.mjpeg_data != NULL &&
             session->latest.mjpeg_len > 0u) {
    mjpeg_copy = (uint8_t*)malloc(session->latest.mjpeg_len);
    if (mjpeg_copy != NULL) {
      memcpy(mjpeg_copy, session->latest.mjpeg_data, session->latest.mjpeg_len);
      mjpeg_len = session->latest.mjpeg_len;
      w = session->latest.width;
      h = session->latest.height;
      ts_ns = session->latest.timestamp_ns;
    }
  }
  pthread_mutex_unlock(&session->state_lock);

  if ((!has_frame && (mjpeg_copy == NULL || mjpeg_len == 0u)) || w == 0u || h == 0u) {
    if (has_frame && frame.release_fn != NULL) frame.release_fn(frame.lease_ctx);
    free(mjpeg_copy);
    return NV_MOD_NOT_FOUND;
  }

  if (has_output_path && output_path.len > 0u) {
    memcpy(out_path, output_path.ptr, output_path.len);
    out_path[output_path.len] = '\0';
  } else {
    pthread_mutex_lock(&core->lock);
    const uint32_t seq = ++core->photo_seq;
    pthread_mutex_unlock(&core->lock);
    (void)snprintf(out_path, out_path_cap, default_fmt, seq);
  }

  const uint8_t* write_ptr = mjpeg_copy;
  size_t write_len = mjpeg_len;
  uint8_t* encoded = NULL;
  if (has_frame) {
    bool enc_ok = false;
    if (frame.map_cpu_fn != NULL) {
      NvMappedPlane planes[NV_VIDEO_FRAME_MAX_PLANES];
      uint32_t plane_count = 0u;
      if (frame.map_cpu_fn(frame.lease_ctx, planes, NV_VIDEO_FRAME_MAX_PLANES, &plane_count) &&
          plane_count > 0u) {
        enc_ok = nv_cam_linux_encode_baseline_jpeg_planes(
            planes, plane_count, w, h, frame.pixel_format, quality, &encoded, &write_len);
        if (frame.unmap_cpu_fn != NULL) frame.unmap_cpu_fn(frame.lease_ctx);
      }
    }
    if (frame.release_fn != NULL) frame.release_fn(frame.lease_ctx);
    if (!enc_ok) {
      free(encoded);
      return NV_MOD_INTERNAL_ERROR;
    }
    write_ptr = encoded;
  }

  nv_cam_linux_ensure_parent_dirs(out_path);
  FILE* f = fopen(out_path, "wb");
  if (f == NULL) {
    free(encoded);
    free(mjpeg_copy);
    return NV_MOD_IO_ERROR;
  }
  const size_t written = fwrite(write_ptr, 1u, write_len, f);
  const int close_rc = fclose(f);
  free(encoded);
  free(mjpeg_copy);
  if (written != write_len || close_rc != 0) {
    (void)unlink(out_path);
    return NV_MOD_IO_ERROR;
  }
  if (out_w != NULL) *out_w = w;
  if (out_h != NULL) *out_h = h;
  if (out_ts_ns != NULL) *out_ts_ns = ts_ns;
  return NV_MOD_OK;
}

int32_t nv_cam_linux_session_take_photo(
    NvCameraLinuxCore* core,
    NvCamLinuxSession* session,
    const NvHybridPhotoCaptureOptionsView* opts,
    char* out_path,
    size_t out_path_cap,
    uint32_t* out_w,
    uint32_t* out_h,
    uint64_t* out_ts_ns) {
  if (opts == NULL) return NV_MOD_INVALID_ARG;
  return nv_cam_linux_capture_jpeg_common(
      core, session, opts->format, opts->quality, opts->has_output_path, opts->output_path,
      true, "/tmp/nv_camera_photo_%u.jpg", out_path, out_path_cap, out_w, out_h, out_ts_ns);
}

int32_t nv_cam_linux_session_take_snapshot(
    NvCameraLinuxCore* core,
    NvCamLinuxSession* session,
    const NvHybridSnapshotOptionsView* opts,
    char* out_path,
    size_t out_path_cap,
    uint32_t* out_w,
    uint32_t* out_h,
    uint64_t* out_ts_ns) {
  if (opts == NULL) return NV_MOD_INVALID_ARG;
  const uint8_t quality =
      opts->quality == 0u
          ? (uint8_t)NV_CAMERA_DEFAULT_SNAPSHOT_QUALITY
          : (opts->quality > 100u ? 100u : opts->quality);
  return nv_cam_linux_capture_jpeg_common(
      core, session, opts->format, quality, opts->has_output_path, opts->output_path,
      false, "/tmp/nv_camera_snapshot_%u.jpg", out_path, out_path_cap, out_w, out_h, out_ts_ns);
}

/* ---------------- RIFF MJPEG-AVI Video Recorder ---------------- */

typedef struct AviIndexEntry {
  uint32_t offset;
  uint32_t size;
} AviIndexEntry;

struct NvCamLinuxRecorder {
  atomic_uint_fast32_t refs;
  pthread_mutex_t lock;
  NvCameraLinuxCore* core;
  NvSurfaceToken surface;
  uint32_t session_id;
  char output_path[NV_CAM_LINUX_PATH_CAP];
  FILE* file;
  uint32_t width;
  uint32_t height;
  float fps;
  uint64_t max_duration_ms;
  uint64_t max_file_size_bytes;
  uint64_t min_stop_disk_bytes;
  uint64_t check_counter;
  uint64_t bytes_written;
  int64_t last_progress_adj_ns;
  long movi_list_pos;
  bool active;
  bool finalized;
  bool finalize_ok;
  bool cancelled;
  bool limit_reached;
  bool error_emitted;
  NvCamLinuxPtsTracker pts;
  AviIndexEntry* idx;
  size_t idx_len;
  size_t idx_cap;
};

static void put_le32(uint8_t* p, uint32_t v) {
  p[0] = (uint8_t)(v & 0xFFu);
  p[1] = (uint8_t)((v >> 8u) & 0xFFu);
  p[2] = (uint8_t)((v >> 16u) & 0xFFu);
  p[3] = (uint8_t)((v >> 24u) & 0xFFu);
}

static void put_le16(uint8_t* p, uint16_t v) {
  p[0] = (uint8_t)(v & 0xFFu);
  p[1] = (uint8_t)((v >> 8u) & 0xFFu);
}

static bool avi_write_header(NvCamLinuxRecorder* rec, uint32_t riff_size, uint32_t movi_size) {
  uint8_t hdr[224];
  memset(hdr, 0, sizeof(hdr));
  const uint32_t total_frames = (uint32_t)rec->idx_len;
  const float clamped_fps = rec->fps < 1.0f ? 30.0f : (rec->fps > 240.0f ? 240.0f : rec->fps);
  const uint32_t eff_fps = (uint32_t)lroundf(clamped_fps);
  const uint32_t usec_per_frame = eff_fps > 0u ? (1000000u / eff_fps) : 33333u;

  memcpy(hdr + 0, "RIFF", 4u); put_le32(hdr + 4, riff_size); memcpy(hdr + 8, "AVI ", 4u);
  memcpy(hdr + 12, "LIST", 4u); put_le32(hdr + 16, 192u); memcpy(hdr + 20, "hdrl", 4u);
  memcpy(hdr + 24, "avih", 4u); put_le32(hdr + 28, 56u);
  put_le32(hdr + 32, usec_per_frame); put_le32(hdr + 44, 0x10u);
  put_le32(hdr + 48, total_frames); put_le32(hdr + 56, 1u);
  put_le32(hdr + 64, rec->width); put_le32(hdr + 68, rec->height);
  memcpy(hdr + 88, "LIST", 4u); put_le32(hdr + 92, 116u); memcpy(hdr + 96, "strl", 4u);
  memcpy(hdr + 100, "strh", 4u); put_le32(hdr + 104, 56u);
  memcpy(hdr + 108, "vids", 4u); memcpy(hdr + 112, "MJPG", 4u);
  put_le32(hdr + 128, 1u); put_le32(hdr + 132, eff_fps); put_le32(hdr + 140, total_frames);
  memcpy(hdr + 164, "strf", 4u); put_le32(hdr + 168, 40u); put_le32(hdr + 172, 40u);
  put_le32(hdr + 176, rec->width); put_le32(hdr + 180, rec->height);
  put_le16(hdr + 184, 1u); put_le16(hdr + 186, 24u);
  memcpy(hdr + 188, "MJPG", 4u); put_le32(hdr + 192, rec->width * rec->height * 3u);
  memcpy(hdr + 212, "LIST", 4u); put_le32(hdr + 216, movi_size); memcpy(hdr + 220, "movi", 4u);

  return fseek(rec->file, 0L, SEEK_SET) == 0 && fwrite(hdr, 1u, sizeof(hdr), rec->file) == sizeof(hdr);
}

static bool avi_finalize_file_locked(NvCamLinuxRecorder* rec) {
  if (rec->finalized) return rec->finalize_ok;
  rec->finalized = true;
  if (rec->file == NULL) {
    rec->finalize_ok = false;
    return false;
  }

  bool ok = false;
  do {
    if (fseek(rec->file, 0L, SEEK_END) != 0) break;
    const long movi_end = ftell(rec->file);
    if (movi_end < 224L || (uint64_t)movi_end >= kNvLinuxAviMaxBytes) break;
    const uint32_t movi_size = (uint32_t)(movi_end - 220L);
    const uint64_t idx_bytes = (uint64_t)rec->idx_len * 16u;
    if (idx_bytes > (uint64_t)UINT32_MAX || (uint64_t)movi_end + 8u + idx_bytes >= UINT64_C(0xFFFFFFF0)) {
      break;
    }

    uint8_t idx_hdr[8];
    memcpy(idx_hdr, "idx1", 4u);
    put_le32(idx_hdr + 4, (uint32_t)idx_bytes);
    if (fwrite(idx_hdr, 1u, 8u, rec->file) != 8u) break;
    bool idx_ok = true;
    for (size_t i = 0u; i < rec->idx_len; ++i) {
      uint8_t ent[16];
      memcpy(ent, "00dc", 4u);
      put_le32(ent + 4, 0x10u);
      put_le32(ent + 8, rec->idx[i].offset);
      put_le32(ent + 12, rec->idx[i].size);
      if (fwrite(ent, 1u, 16u, rec->file) != 16u) { idx_ok = false; break; }
    }
    if (!idx_ok) break;
    const long total_end = ftell(rec->file);
    if (total_end < 8L || (uint64_t)(total_end - 8L) > (uint64_t)UINT32_MAX) break;
    if (!avi_write_header(rec, (uint32_t)(total_end - 8L), movi_size)) break;
    if (fflush(rec->file) != 0) break;
    rec->bytes_written = (uint64_t)total_end;
    ok = true;
  } while (false);

  const int close_rc = fclose(rec->file);
  rec->file = NULL;
  rec->finalize_ok = ok && (close_rc == 0);
  return rec->finalize_ok;
}

void nv_cam_linux_recorder_retain(NvCamLinuxRecorder* rec) {
  if (rec != NULL) atomic_fetch_add_explicit(&rec->refs, 1u, memory_order_relaxed);
}

void nv_cam_linux_recorder_release(NvCamLinuxRecorder* rec) {
  if (rec == NULL) return;
  if (atomic_fetch_sub_explicit(&rec->refs, 1u, memory_order_acq_rel) == 1u) {
    if (rec->file != NULL) fclose(rec->file);
    pthread_mutex_destroy(&rec->lock);
    free(rec->idx);
    free(rec);
  }
}

NvCamLinuxRecorder* nv_cam_linux_recorder_start(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id,
    const char* output_path_utf8, uint32_t width, uint32_t height, float fps,
    uint64_t max_duration_ms, uint64_t max_file_size_bytes,
    uint64_t min_start_disk_bytes, uint64_t min_stop_disk_bytes,
    int32_t* out_status, bool* out_disk_full) {
  if (out_status != NULL) *out_status = NV_MOD_INVALID_ARG;
  if (out_disk_full != NULL) *out_disk_full = false;
  if (output_path_utf8 == NULL || output_path_utf8[0] == '\0' || width == 0u || height == 0u) {
    return NULL;
  }

  uint64_t avail = 0u;
  const bool q_ok = nv_cam_linux_volume_available_bytes_checked(output_path_utf8, &avail);
  if (!nv_cam_linux_can_start_recording(q_ok, avail, min_start_disk_bytes)) {
    if (out_disk_full != NULL) *out_disk_full = true;
    if (out_status != NULL) *out_status = NV_MOD_IO_ERROR;
    return NULL;
  }

  NvCamLinuxRecorder* rec = (NvCamLinuxRecorder*)calloc(1u, sizeof(*rec));
  if (rec == NULL) {
    if (out_status != NULL) *out_status = NV_MOD_INTERNAL_ERROR;
    return NULL;
  }
  atomic_init(&rec->refs, 1u);
  pthread_mutex_init(&rec->lock, NULL);
  rec->core = core;
  rec->surface = surface;
  rec->session_id = session_id;
  (void)snprintf(rec->output_path, sizeof(rec->output_path), "%s", output_path_utf8);
  rec->width = width;
  rec->height = height;
  rec->fps = (isfinite(fps) && fps >= 1.0f) ? fps : 30.0f;
  rec->max_duration_ms = max_duration_ms;
  rec->max_file_size_bytes = max_file_size_bytes;
  rec->min_stop_disk_bytes =
      min_stop_disk_bytes > 0u ? min_stop_disk_bytes : (uint64_t)NV_CAMERA_MIN_STOP_DISK_BYTES;
  nv_cam_linux_pts_init(&rec->pts);

  rec->file = fopen(rec->output_path, "wb");
  if (rec->file == NULL || !avi_write_header(rec, 216u, 4u)) {
    if (rec->file != NULL) { fclose(rec->file); rec->file = NULL; }
    (void)unlink(rec->output_path);
    pthread_mutex_destroy(&rec->lock);
    free(rec);
    if (out_status != NULL) *out_status = NV_MOD_IO_ERROR;
    return NULL;
  }
  rec->movi_list_pos = 220L;
  rec->bytes_written = 224u;
  rec->active = true;
  if (out_status != NULL) *out_status = NV_MOD_OK;
  return rec;
}

static int32_t recorder_append_jpeg_chunk(
    NvCamLinuxRecorder* rec, const uint8_t* chunk_ptr, size_t chunk_len, int64_t pts_ns) {
  bool emit_disk_full = false;
  bool emit_progress = false;
  uint64_t prog_dur_ms = 0u;
  uint64_t prog_bytes = 0u;
  NvCameraLinuxCore* core = rec->core;
  const NvSurfaceToken surface = rec->surface;
  const uint32_t sid = rec->session_id;
  int32_t rc = NV_MOD_OK;

  pthread_mutex_lock(&rec->lock);
  if (!rec->active || rec->finalized || rec->cancelled) {
    rc = NV_MOD_INVALID_ARG;
  } else if (rec->pts.paused || rec->limit_reached) {
    rc = NV_MOD_OK;
  } else {
    NvCamLinuxPtsTracker next_pts = rec->pts;
    int64_t adj_ns = 0;
    if (nv_cam_linux_pts_ingest(&next_pts, pts_ns, &adj_ns)) {
      const uint64_t dur_ms = nv_cam_linux_pts_duration_ms(&next_pts);
      const bool check_disk = (rec->check_counter % kNvLinuxDiskCheckCadence) == 0u;
      rec->check_counter += 1u;
      bool q_ok = false;
      uint64_t avail = 0u;
      if (check_disk) q_ok = nv_cam_linux_volume_available_bytes_checked(rec->output_path, &avail);

      const uint64_t eff_max_bytes =
          (rec->max_file_size_bytes > 0u && rec->max_file_size_bytes < kNvLinuxAviMaxBytes)
              ? rec->max_file_size_bytes
              : kNvLinuxAviMaxBytes;
      const uint64_t projected_bytes =
          rec->bytes_written + 8u + (uint64_t)chunk_len + ((uint64_t)chunk_len & 1u) +
          ((uint64_t)rec->idx_len + 1u) * 16u + 64u;
      const NvCamLinuxRecordLimitDecision decision = nv_cam_linux_check_runtime_stop(
          q_ok, avail, rec->min_stop_disk_bytes, projected_bytes, eff_max_bytes, dur_ms,
          rec->max_duration_ms);
      if (decision != NV_CAM_LINUX_RECORD_CONTINUE) {
        rec->limit_reached = true;
        if (decision == NV_CAM_LINUX_RECORD_LIMIT_LOW_SPACE && !rec->error_emitted) {
          rec->error_emitted = true;
          emit_disk_full = true;
        }
        (void)avi_finalize_file_locked(rec);
        rc = decision == NV_CAM_LINUX_RECORD_LIMIT_LOW_SPACE ? NV_MOD_IO_ERROR : NV_MOD_OK;
      } else {
        if (rec->idx_len == rec->idx_cap) {
          const size_t next = rec->idx_cap == 0u ? 256u : rec->idx_cap * 2u;
          AviIndexEntry* p = (AviIndexEntry*)realloc(rec->idx, next * sizeof(*p));
          if (p == NULL) {
            rc = NV_MOD_INTERNAL_ERROR;
          } else {
            rec->idx = p;
            rec->idx_cap = next;
          }
        }
        if (rc == NV_MOD_OK) {
          const long pos = ftell(rec->file);
          if (pos < rec->movi_list_pos || (uint64_t)(pos - rec->movi_list_pos) > (uint64_t)UINT32_MAX ||
              chunk_len > (size_t)UINT32_MAX) {
            rec->limit_reached = true;
            (void)avi_finalize_file_locked(rec);
            rc = NV_MOD_IO_ERROR;
          } else {
            uint8_t chdr[8];
            memcpy(chdr, "00dc", 4u);
            put_le32(chdr + 4, (uint32_t)chunk_len);
            errno = 0;
            const bool wrote_ok = fwrite(chdr, 1u, 8u, rec->file) == 8u &&
                                  fwrite(chunk_ptr, 1u, chunk_len, rec->file) == chunk_len &&
                                  ((chunk_len & 1u) == 0u || fputc(0, rec->file) != EOF);
            const int write_err = errno;
            if (!wrote_ok) {
              rec->limit_reached = true;
              if (write_err == ENOSPC && !rec->error_emitted) {
                rec->error_emitted = true;
                emit_disk_full = true;
              }
              (void)avi_finalize_file_locked(rec);
              rc = NV_MOD_IO_ERROR;
            } else {
              rec->pts = next_pts;
              rec->idx[rec->idx_len].offset = (uint32_t)(pos - rec->movi_list_pos);
              rec->idx[rec->idx_len].size = (uint32_t)chunk_len;
              rec->idx_len += 1u;
              rec->bytes_written += 8u + chunk_len + (chunk_len & 1u);
              if (rec->pts.frame_count == 1u) {
                rec->last_progress_adj_ns = adj_ns;
              } else if ((adj_ns - rec->last_progress_adj_ns) >= kNvLinuxProgressThrottleNs) {
                rec->last_progress_adj_ns = adj_ns;
                emit_progress = true;
                prog_dur_ms = dur_ms;
                prog_bytes = rec->bytes_written;
              }
            }
          }
        }
      }
    }
  }
  pthread_mutex_unlock(&rec->lock);

  /* Emit push events strictly AFTER releasing `rec->lock`. */
  if (emit_disk_full) {
    nv_cam_linux_core_emit_error(
        core, surface, sid, NV_HYBRID_CAMERA_ERROR_CODE_DISK_FULL,
        "disk full: auto-stopping video recording");
  }
  if (emit_progress) {
    nv_cam_linux_core_emit_recording_progress(core, surface, sid, prog_dur_ms, prog_bytes);
  }
  return rc;
}

static bool recorder_ready_for_encode(NvCamLinuxRecorder* rec, int32_t* out_early_rc) {
  pthread_mutex_lock(&rec->lock);
  if (!rec->active || rec->finalized || rec->cancelled) {
    pthread_mutex_unlock(&rec->lock);
    *out_early_rc = NV_MOD_INVALID_ARG;
    return false;
  }
  if (rec->pts.paused || rec->limit_reached) {
    pthread_mutex_unlock(&rec->lock);
    *out_early_rc = NV_MOD_OK;
    return false;
  }
  pthread_mutex_unlock(&rec->lock);
  return true;
}

int32_t nv_cam_linux_recorder_append_planes(
    NvCamLinuxRecorder* rec, uint32_t width, uint32_t height, uint8_t pixel_format,
    const NvMappedPlane* planes, uint32_t plane_count, int64_t pts_ns) {
  if (rec == NULL || planes == NULL || plane_count == 0u) return NV_MOD_INVALID_ARG;
  int32_t early_rc = NV_MOD_OK;
  if (!recorder_ready_for_encode(rec, &early_rc)) return early_rc;

  uint8_t* encoded = NULL;
  size_t chunk_len = 0u;
  if (!nv_cam_linux_encode_baseline_jpeg_planes(
          planes, plane_count, width, height, pixel_format, 80u, &encoded, &chunk_len)) {
    return NV_MOD_INTERNAL_ERROR;
  }
  const int32_t rc = recorder_append_jpeg_chunk(rec, encoded, chunk_len, pts_ns);
  free(encoded);
  return rc;
}

int32_t nv_cam_linux_recorder_append_frame(
    NvCamLinuxRecorder* rec, uint32_t width, uint32_t height, uint8_t pixel_format,
    const uint8_t* data, size_t len, uint32_t stride_bytes, int64_t pts_ns,
    bool is_mjpeg, bool is_yuyv) {
  if (rec == NULL || data == NULL || len == 0u) return NV_MOD_INVALID_ARG;
  int32_t early_rc = NV_MOD_OK;
  if (!recorder_ready_for_encode(rec, &early_rc)) return early_rc;

  const uint8_t* chunk_ptr = data;
  size_t chunk_len = len;
  uint8_t* encoded = NULL;
  if (!is_mjpeg) {
    if (!nv_cam_linux_encode_baseline_jpeg(
            data, len, width, height, stride_bytes, pixel_format, is_yuyv, 80u,
            &encoded, &chunk_len)) {
      return NV_MOD_INTERNAL_ERROR;
    }
    chunk_ptr = encoded;
  }
  const int32_t rc = recorder_append_jpeg_chunk(rec, chunk_ptr, chunk_len, pts_ns);
  free(encoded);
  return rc;
}

int32_t nv_cam_linux_recorder_pause(NvCamLinuxRecorder* rec) {
  if (rec == NULL) return NV_MOD_INVALID_ARG;
  pthread_mutex_lock(&rec->lock);
  const int32_t rc = (!rec->active || rec->finalized || rec->cancelled)
                         ? NV_MOD_INVALID_ARG
                         : (nv_cam_linux_pts_pause(&rec->pts) ? NV_MOD_OK : NV_MOD_INVALID_ARG);
  pthread_mutex_unlock(&rec->lock);
  return rc;
}

int32_t nv_cam_linux_recorder_resume(NvCamLinuxRecorder* rec) {
  if (rec == NULL) return NV_MOD_INVALID_ARG;
  pthread_mutex_lock(&rec->lock);
  const int32_t rc = (!rec->active || rec->finalized || rec->cancelled)
                         ? NV_MOD_INVALID_ARG
                         : (nv_cam_linux_pts_resume(&rec->pts) ? NV_MOD_OK : NV_MOD_INVALID_ARG);
  pthread_mutex_unlock(&rec->lock);
  return rc;
}

int32_t nv_cam_linux_recorder_stop(
    NvCamLinuxRecorder* rec, char* out_path, size_t out_path_cap,
    uint64_t* out_duration_ms, uint64_t* out_bytes_written,
    uint32_t* out_width, uint32_t* out_height) {
  if (rec == NULL) return NV_MOD_INVALID_ARG;
  pthread_mutex_lock(&rec->lock);
  if (rec->cancelled) {
    pthread_mutex_unlock(&rec->lock);
    return NV_MOD_INVALID_ARG;
  }
  const bool ok = avi_finalize_file_locked(rec);
  rec->active = false;
  if (ok) {
    if (out_path != NULL && out_path_cap > 0u) {
      (void)snprintf(out_path, out_path_cap, "%s", rec->output_path);
    }
    if (out_duration_ms != NULL) *out_duration_ms = nv_cam_linux_pts_duration_ms(&rec->pts);
    if (out_bytes_written != NULL) *out_bytes_written = rec->bytes_written;
    if (out_width != NULL) *out_width = rec->width;
    if (out_height != NULL) *out_height = rec->height;
  }
  pthread_mutex_unlock(&rec->lock);
  return ok ? NV_MOD_OK : NV_MOD_IO_ERROR;
}

int32_t nv_cam_linux_recorder_cancel(NvCamLinuxRecorder* rec) {
  if (rec == NULL) return NV_MOD_INVALID_ARG;
  pthread_mutex_lock(&rec->lock);
  rec->cancelled = true;
  rec->active = false;
  if (rec->file != NULL) {
    fclose(rec->file);
    rec->file = NULL;
  }
  if (rec->output_path[0] != '\0') (void)unlink(rec->output_path);
  pthread_mutex_unlock(&rec->lock);
  return NV_MOD_OK;
}
