/* Windows still-photo capture (WIC JPEG encoder with BGRA8->24bppBGR conversion and EXIF
 * orientation metadata; honest `NVE_MOD_UNSUPPORTED` for RAW/ProRAW/RAW+JPEG/HEIF) and
 * volume free-space query helper (`GetDiskFreeSpaceExW`, bare-filename safe). */
#include "nve_camera_win_internal.h"

#ifdef _WIN32

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

bool nve_win_cam_volume_available_bytes_w(const wchar_t* path_w, uint64_t* out_bytes) {
  if (out_bytes != NULL) *out_bytes = 0u;
  if (path_w == NULL || path_w[0] == L'\0' || out_bytes == NULL) return false;
  wchar_t dir_w[512];
  nve_win_cam_wcs_copy(dir_w, 512u, path_w);
  wchar_t* slash = wcsrchr(dir_w, L'\\');
  wchar_t* fslash = wcsrchr(dir_w, L'/');
  if (fslash != NULL && (slash == NULL || fslash > slash)) slash = fslash;
  if (slash != NULL) {
    slash[1] = L'\0';
  } else {
    /* Bare relative filename (e.g. "clip.mp4"): query the current working directory volume. */
    nve_win_cam_wcs_copy(dir_w, 512u, L".");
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
    uint16_t exif_orient_tag,
    bool* out_file_created) {
  if (out_file_created != NULL) *out_file_created = false;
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
      SUCCEEDED(IWICStream_InitializeFromFilename(stream, out_path_w, GENERIC_WRITE))) {
    if (out_file_created != NULL) *out_file_created = true;
    if (SUCCEEDED(IWICImagingFactory_CreateEncoder(
            factory, &GUID_ContainerFormatJpeg, NULL, &encoder)) &&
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
          IWICMetadataQueryWriter* mqw = NULL;
          if (SUCCEEDED(IWICBitmapFrameEncode_GetMetadataQueryWriter(frame, &mqw)) &&
              mqw != NULL) {
            PROPVARIANT orient_var;
            PropVariantInit(&orient_var);
            orient_var.vt = VT_UI2;
            orient_var.uiVal = (exif_orient_tag >= 1u && exif_orient_tag <= 8u)
                                   ? exif_orient_tag
                                   : (USHORT)1u;
            (void)IWICMetadataQueryWriter_SetMetadataByName(
                mqw, L"/app1/ifd/{ushort=274}", &orient_var);
            (void)preserve_exif;
            IUnknown_Release((IUnknown*)mqw);
          }

          /* WIC JPEG encoder typically negotiates `pf` to 24-bpp BGR; convert BGRA8 -> BGR24. */
          if (IsEqualGUID(&pf, &GUID_WICPixelFormat32bppBGRA)) {
            const UINT stride = w * 4u;
            const UINT buf_size = stride * h;
            if (SUCCEEDED(IWICBitmapFrameEncode_WritePixels(
                    frame, h, stride, buf_size, (BYTE*)bgra)) &&
                SUCCEEDED(IWICBitmapFrameEncode_Commit(frame)) &&
                SUCCEEDED(IWICBitmapEncoder_Commit(encoder))) {
              ok = true;
            }
          } else if (IsEqualGUID(&pf, &GUID_WICPixelFormat24bppBGR)) {
            const UINT stride = w * 3u;
            const size_t total = (size_t)stride * (size_t)h;
            uint8_t* bgr24 = (uint8_t*)malloc(total);
            if (bgr24 != NULL &&
                nve_camera_win_bgra_to_bgr24(bgra, w, h, w * 4u, bgr24, total) &&
                SUCCEEDED(IWICBitmapFrameEncode_WritePixels(
                    frame, h, stride, (UINT)total, (BYTE*)bgr24)) &&
                SUCCEEDED(IWICBitmapFrameEncode_Commit(frame)) &&
                SUCCEEDED(IWICBitmapEncoder_Commit(encoder))) {
              ok = true;
            }
            free(bgr24);
          }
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

static void nve_win_ensure_parent_dirs_w(const wchar_t* file_path_w) {
  if (file_path_w == NULL || file_path_w[0] == L'\0') return;
  wchar_t buf[512];
  nve_win_cam_wcs_copy(buf, 512u, file_path_w);
  const size_t len = wcslen(buf);
  size_t start = 1u;
  if (len >= 3u && buf[1] == L':' && (buf[2] == L'\\' || buf[2] == L'/')) {
    start = 3u;
  } else if (len >= 2u && (buf[0] == L'\\' || buf[0] == L'/') &&
             (buf[1] == L'\\' || buf[1] == L'/')) {
    /* UNC path \\server\share\...: skip server and share components. */
    size_t slashes = 0u;
    start = 2u;
    while (start < len && slashes < 2u) {
      if (buf[start] == L'\\' || buf[start] == L'/') slashes += 1u;
      start += 1u;
    }
  }
  for (size_t i = start; i < len; ++i) {
    if (buf[i] == L'\\' || buf[i] == L'/') {
      const wchar_t saved = buf[i];
      buf[i] = L'\0';
      if (buf[0] != L'\0') (void)CreateDirectoryW(buf, NULL);
      buf[i] = saved;
    }
  }
}

static void nve_win_complete_capture_err(
    bool is_snapshot, NveAsyncBytesDone on_done, void* done_ctx, uint64_t request_id, int32_t err) {
  if (is_snapshot) {
    nve_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, err);
  } else {
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, err);
  }
}

static int32_t nve_win_cam_capture_jpeg_common(
    NveCameraWinCore* core,
    NveSurfaceToken surface,
    uint64_t request_id,
    uint32_t session_id,
    NveHybridPhotoCaptureFormat format,
    uint8_t quality,
    bool preserve_exif,
    bool has_output_path,
    NveC11StrView output_path,
    bool is_snapshot,
    NveAsyncBytesDone on_done,
    void* done_ctx) {
  if (nve_win_cam_cancel_is_recorded(core, request_id)) {
    nve_win_complete_capture_err(is_snapshot, on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  if (!is_snapshot && quality > 100u) {
    nve_win_complete_capture_err(is_snapshot, on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
    return NVE_MOD_OK;
  }
  /* Windows MF/WIC core supports JPEG capture; RAW/ProRAW/RAW+JPEG/HEIF are unsupported. */
  if (format != NVE_HYBRID_PHOTO_CAPTURE_FORMAT_JPEG) {
    nve_win_complete_capture_err(is_snapshot, on_done, done_ctx, request_id, NVE_MOD_UNSUPPORTED);
    return NVE_MOD_OK;
  }

  char req_path[1024];
  req_path[0] = '\0';
  if (has_output_path && output_path.ptr != NULL && output_path.len > 0u) {
    if (output_path.len >= sizeof(req_path) ||
        memchr(output_path.ptr, '\0', output_path.len) != NULL) {
      nve_win_complete_capture_err(is_snapshot, on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
      return NVE_MOD_OK;
    }
    memcpy(req_path, output_path.ptr, output_path.len);
    req_path[output_path.len] = '\0';
  }

  NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
  if (s == NULL) {
    nve_win_complete_capture_err(is_snapshot, on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }

  bool com_inited = false;
  if (!nve_win_cam_thread_com_enter(&com_inited)) {
    nve_win_cam_session_release(s);
    nve_win_complete_capture_err(is_snapshot, on_done, done_ctx, request_id, NVE_MOD_INTERNAL_ERROR);
    return NVE_MOD_OK;
  }

  wchar_t tmp_w[260];
  char tmp_utf8[512];
  tmp_utf8[0] = '\0';
  if (GetTempPathW(260u, tmp_w) > 0u) {
    (void)nve_win_cam_wide_to_utf8(tmp_w, tmp_utf8, sizeof(tmp_utf8));
  }
  char stem[80];
  (void)snprintf(
      stem, sizeof(stem), "%s-%llu-%llu",
      is_snapshot ? "nve-snapshot" : "nve-photo",
      (unsigned long long)GetTickCount64(),
      (unsigned long long)nve_win_cam_next_photo_seq(core));
  char out_main[1024];
  char out_raw[16];
  nve_camera_win_resolve_photo_paths(
      req_path, tmp_utf8, stem, format, out_main, sizeof(out_main), out_raw, sizeof(out_raw));

  wchar_t out_w[512];
  if (!nve_win_cam_utf8_to_wide(out_main, strlen(out_main), out_w, 512u)) {
    nve_win_cam_thread_com_leave(com_inited);
    nve_win_cam_session_release(s);
    nve_win_complete_capture_err(is_snapshot, on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
    return NVE_MOD_OK;
  }

  AcquireSRWLockShared(&s->state_lock);
  const bool is_active = s->active;
  const bool is_front = s->is_front;
  const uint16_t exif_tag = s->sensor_orientation_exif;
  ReleaseSRWLockShared(&s->state_lock);

  if (is_snapshot && !is_active) {
    nve_win_cam_thread_com_leave(com_inited);
    nve_win_cam_session_release(s);
    nve_win_complete_capture_err(true, on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }

  uint8_t* pixels = NULL;
  uint32_t pw = 0u, ph = 0u;
  const bool has_frame = nve_win_cam_session_copy_latest_bgra(s, &pixels, &pw, &ph) && pixels != NULL;
  bool captured = false;
  bool file_created = false;
  if (has_frame) {
    nve_win_ensure_parent_dirs_w(out_w);
    captured = nve_win_encode_bgra_jpeg_wic(
        out_w, pixels, pw, ph, quality, preserve_exif, exif_tag, &file_created);
    free(pixels);
  }

  nve_win_cam_thread_com_leave(com_inited);
  nve_win_cam_session_release(s);

  if (!has_frame) {
    nve_win_complete_capture_err(
        is_snapshot, on_done, done_ctx, request_id,
        is_snapshot ? NVE_MOD_NOT_FOUND : NVE_MOD_IO_ERROR);
    return NVE_MOD_OK;
  }
  if (!captured) {
    /* Only remove the destination file if WIC actually opened/created it! */
    if (file_created) DeleteFileW(out_w);
    nve_win_complete_capture_err(is_snapshot, on_done, done_ctx, request_id, NVE_MOD_IO_ERROR);
    return NVE_MOD_OK;
  }

  NveHybridCapturedPhotoView view;
  memset(&view, 0, sizeof(view));
  view.file_path = nve_c11_str_view(out_main);
  view.width = pw;
  view.height = ph;
  view.orientation_deg = nve_camera_win_exif_orientation_deg(exif_tag);
  view.is_mirrored = is_front;
  view.timestamp_ns = (uint64_t)GetTickCount64() * 1000000ULL;
  view.has_raw_file_path = false;
  view.raw_file_path = nve_c11_str_view("");
  if (is_snapshot) {
    nve_mod_camera_take_snapshot_complete_ok(on_done, done_ctx, request_id, &view);
  } else {
    nve_mod_camera_take_photo_complete_ok(on_done, done_ctx, request_id, &view);
  }
  return NVE_MOD_OK;
}

int32_t nve_win_cam_take_photo_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridPhotoCaptureOptionsView opts;
  if (!nve_hybrid_camera_decode_photo_capture_options_exact(opts_ptr, opts_len, &opts)) {
    return NVE_MOD_CODEC;
  }
  return nve_win_cam_capture_jpeg_common(
      core, surface, request_id, session_id, opts.format, opts.quality, opts.preserve_exif,
      opts.has_output_path, opts.output_path, false, on_done, done_ctx);
}

int32_t nve_win_cam_take_snapshot_impl(
    NveCameraWinCore* core, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridSnapshotOptionsView opts;
  if (!nve_hybrid_camera_decode_snapshot_options_exact(opts_ptr, opts_len, &opts)) {
    return NVE_MOD_CODEC;
  }
  const uint8_t quality = nve_camera_win_normalize_snapshot_quality(opts.quality);
  return nve_win_cam_capture_jpeg_common(
      core, surface, request_id, session_id, opts.format, quality, false,
      opts.has_output_path, opts.output_path, true, on_done, done_ctx);
}

#endif /* _WIN32 */
