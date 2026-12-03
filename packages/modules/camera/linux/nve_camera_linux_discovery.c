/* Linux camera backend selection, cached capabilities, permissions, device/format discovery,
 * and soft-constraint device/format resolution. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_internal.h"

#include <stdlib.h>
#include <string.h>

static void update_cached_caps(
    NveCameraLinuxCore* core,
    const NveCamLinuxBackendVtable* backend,
    bool use_portal,
    const NveCamLinuxDeviceList* list) {
  if (core == NULL || list == NULL) return;
  const bool has_cam = list->count > 0u;
  bool has_torch = false;
  bool has_hdr = false;
  NveCamLinuxFormatList* fmts = NULL;
  if (has_cam && backend != NULL && backend->list_formats != NULL) {
    fmts = (NveCamLinuxFormatList*)calloc(1u, sizeof(*fmts));
  }
  for (size_t i = 0u; i < list->count; ++i) {
    if (list->items[i].has_torch) has_torch = true;
    if (!has_hdr && fmts != NULL) {
      fmts->count = 0u;
      if (backend->list_formats(use_portal, &list->items[i], fmts) == NVE_MOD_OK) {
        for (size_t j = 0u; j < fmts->count; ++j) {
          if (fmts->items[j].supports_hdr) {
            has_hdr = true;
            break;
          }
        }
      }
    }
  }
  free(fmts);
  NveHybridCameraCapabilities caps = {
      has_cam, has_cam, has_cam, has_torch, has_hdr, false, false, has_cam ? 1u : 0u};
  pthread_mutex_lock(&core->lock);
  core->cached_caps = caps;
  core->caps_valid = true;
  pthread_mutex_unlock(&core->lock);
}

const NveCamLinuxBackendVtable* nve_cam_linux_select_active_backend(NveCameraLinuxCore* core) {
  (void)core;
  const bool use_portal = nve_cam_linux_portal_is_sandboxed();
  const NveCamLinuxBackendVtable* pw = nve_cam_linux_pw_backend();
  if (pw != NULL && pw->is_available != NULL && pw->is_available(use_portal)) return pw;
  return nve_cam_linux_v4l2_backend();
}

bool nve_cam_linux_select_device_and_format(
    NveCameraLinuxCore* core, const NveCamLinuxBackendVtable* backend,
    const NveHybridCameraSessionConfigDecodeView* cfg,
    NveCamLinuxDeviceInfo* out_dev, NveCamLinuxFormatCandidate* out_fmt) {
  (void)core;
  const bool use_portal = nve_cam_linux_portal_is_sandboxed();
  NveCamLinuxDeviceList* devs = (NveCamLinuxDeviceList*)calloc(1u, sizeof(*devs));
  if (devs == NULL) return false;
  if (backend != NULL && backend->list_devices != NULL) {
    (void)backend->list_devices(use_portal, devs);
  }
  if (devs->count == 0u) {
    free(devs);
    return false;
  }
  size_t dev_idx = 0u;
  bool found = false;
  if (cfg->device_id.len > 0u) {
    for (size_t i = 0u; i < devs->count; ++i) {
      if (strlen(devs->items[i].id) == cfg->device_id.len &&
          memcmp(devs->items[i].id, cfg->device_id.ptr, cfg->device_id.len) == 0) {
        dev_idx = i;
        found = true;
        break;
      }
    }
  }
  if (!found) {
    for (size_t i = 0u; i < devs->count; ++i) {
      if (devs->items[i].position == cfg->position) {
        dev_idx = i;
        break;
      }
    }
  }
  *out_dev = devs->items[dev_idx];
  free(devs);

  NveCamLinuxFormatList* fmts = (NveCamLinuxFormatList*)calloc(1u, sizeof(*fmts));
  if (fmts == NULL) return false;
  if (backend != NULL && backend->list_formats != NULL) {
    (void)backend->list_formats(use_portal, out_dev, fmts);
  }

  NveHybridCameraConstraintView constraints[16];
  size_t c_len = 0u;
  NveC11WireReader cr;
  uint32_t c_total = 0u;
  if (nve_hybrid_camera_camera_session_config_constraints_iter_init(cfg, &cr, &c_total)) {
    for (uint32_t i = 0u; i < c_total && c_len < 16u; ++i) {
      if (nve_hybrid_camera_camera_session_config_constraints_iter_next(&cr, &constraints[c_len])) {
        c_len += 1u;
      }
    }
  }

  if (fmts->count > 0u) {
    size_t chosen = SIZE_MAX;
    if (cfg->has_format_id) {
      for (size_t i = 0u; i < fmts->count; ++i) {
        if (fmts->items[i].format_id == cfg->format_id) {
          chosen = i;
          break;
        }
      }
      if (chosen == SIZE_MAX) {
        free(fmts);
        return false;
      }
    } else {
      const uint32_t max_pw = cfg->has_max_photo_dimensions ? cfg->max_photo_dimensions.width : 0u;
      const uint32_t max_ph = cfg->has_max_photo_dimensions ? cfg->max_photo_dimensions.height : 0u;
      chosen = nve_cam_linux_select_best_format_ex(
          fmts->items, fmts->count, constraints, c_len, cfg->target_fps, cfg->enable_hdr,
          max_pw, max_ph);
    }
    *out_fmt = fmts->items[chosen < fmts->count ? chosen : 0u];
  } else {
    if (cfg->has_format_id) {
      free(fmts);
      return false;
    }
    memset(out_fmt, 0, sizeof(*out_fmt));
    out_fmt->format_id = 1u;
    out_fmt->native_code = NVE_CAM_FOURCC_NV12;
    out_fmt->width = 1280u;
    out_fmt->height = 720u;
    out_fmt->min_fps = 30.0f;
    out_fmt->max_fps = 30.0f;
    out_fmt->pixel_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12;
  }
  free(fmts);
  return true;
}

int32_t nve_cam_linux_op_capabilities(
    void* host_ctx, NveSurfaceToken surface, NveHybridCameraCapabilities* out_ok) {
  (void)surface;
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || out_ok == NULL) return NVE_MOD_INVALID_ARG;

  pthread_mutex_lock(&core->lock);
  const bool valid = core->caps_valid;
  if (valid) *out_ok = core->cached_caps;
  pthread_mutex_unlock(&core->lock);
  if (valid) return NVE_MOD_OK;

  const bool use_portal = nve_cam_linux_portal_is_sandboxed();
  const NveCamLinuxBackendVtable* backend = nve_cam_linux_select_active_backend(core);
  NveCamLinuxDeviceList* list = (NveCamLinuxDeviceList*)calloc(1u, sizeof(*list));
  if (list == NULL) return NVE_MOD_INTERNAL_ERROR;
  if (backend != NULL && backend->list_devices != NULL) {
    (void)backend->list_devices(use_portal, list);
  }
  update_cached_caps(core, backend, use_portal, list);
  free(list);

  pthread_mutex_lock(&core->lock);
  *out_ok = core->cached_caps;
  pthread_mutex_unlock(&core->lock);
  return NVE_MOD_OK;
}

int32_t nve_cam_linux_op_check_permission(
    void* host_ctx, NveSurfaceToken surface, uint8_t include_audio,
    NveHybridCameraPermissionState* out_ok) {
  (void)surface; (void)include_audio;
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || out_ok == NULL) return NVE_MOD_INVALID_ARG;
  if (nve_cam_linux_portal_is_sandboxed()) {
    pthread_mutex_lock(&core->lock);
    const NveHybridCameraPermissionState cached = core->cached_permission;
    pthread_mutex_unlock(&core->lock);
    *out_ok = cached != NVE_HYBRID_CAMERA_PERMISSION_STATE_NOT_DETERMINED
                  ? cached
                  : nve_cam_linux_portal_check_permission();
    return NVE_MOD_OK;
  }
  *out_ok = NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED;
  return NVE_MOD_OK;
}

int32_t nve_cam_linux_op_request_permission(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint8_t include_audio,
    NveAsyncBytesDone on_done, void* done_ctx) {
  (void)surface; (void)include_audio;
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  if (nve_cam_linux_core_cancel_is_recorded(core, request_id)) {
    nve_mod_camera_request_permission_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  if (nve_cam_linux_portal_is_sandboxed()) {
    return nve_cam_linux_portal_request_permission_async(core, request_id, on_done, done_ctx);
  }
  nve_mod_camera_request_permission_complete_ok(
      on_done, done_ctx, request_id, NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED);
  return NVE_MOD_OK;
}

int32_t nve_cam_linux_op_list_devices(
    void* host_ctx, NveSurfaceToken surface, NveBytesSink on_ok, void* ok_ctx) {
  (void)surface;
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || on_ok == NULL) return NVE_MOD_INVALID_ARG;
  const bool use_portal = nve_cam_linux_portal_is_sandboxed();
  const NveCamLinuxBackendVtable* backend = nve_cam_linux_select_active_backend(core);
  NveCamLinuxDeviceList* list = (NveCamLinuxDeviceList*)calloc(1u, sizeof(*list));
  if (list == NULL) return NVE_MOD_INTERNAL_ERROR;
  if (backend != NULL && backend->list_devices != NULL) {
    (void)backend->list_devices(use_portal, list);
  }
  update_cached_caps(core, backend, use_portal, list);
  NveC11WireWriter w;
  nve_c11_writer_init(&w);
  bool ok = nve_c11_writer_write_len_max(&w, list->count, (size_t)NVE_C11_WIRE_MAX_ITEMS);
  for (size_t i = 0u; ok && i < list->count; ++i) {
    const NveCamLinuxDeviceInfo* d = &list->items[i];
    NveHybridCameraDeviceInfoEncodeView v;
    memset(&v, 0, sizeof(v));
    v.id = nve_c11_str_view(d->id);
    v.name = nve_c11_str_view(d->name);
    v.position = d->position;
    v.lens_kind = d->lens_kind;
    v.has_flash = d->has_flash;
    v.has_torch = d->has_torch;
    v.is_multi_cam = d->is_multi_cam;
    v.min_zoom = d->min_zoom;
    v.max_zoom = d->max_zoom;
    v.neutral_zoom = d->neutral_zoom;
    v.min_exposure_bias = d->min_exposure_bias;
    v.max_exposure_bias = d->max_exposure_bias;
    v.sensor_orientation_deg = d->sensor_orientation_deg;
    v.min_iso = d->min_iso;
    v.max_iso = d->max_iso;
    v.min_exposure_duration_ns = d->min_exposure_duration_ns;
    v.max_exposure_duration_ns = d->max_exposure_duration_ns;
    v.supports_manual_3a = d->supports_manual_3a;
    v.supports_wb_gains = d->supports_wb_gains;
    v.supports_raw = d->supports_raw;
    ok = nve_hybrid_camera_encode_camera_device_info(&w, &v);
  }
  const int32_t rc = ok ? nve_mod_camera_list_devices_reply_writer(on_ok, ok_ctx, &w) : NVE_MOD_CODEC;
  nve_c11_writer_free(&w);
  free(list);
  return rc;
}

int32_t nve_cam_linux_op_list_formats(
    void* host_ctx, NveSurfaceToken surface, const uint8_t* device_id_ptr, size_t device_id_len,
    NveBytesSink on_ok, void* ok_ctx) {
  (void)surface;
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || on_ok == NULL || device_id_len == 0u || device_id_ptr == NULL ||
      !nve_c11_utf8_valid(device_id_ptr, device_id_len)) {
    return NVE_MOD_INVALID_ARG;
  }
  const bool use_portal = nve_cam_linux_portal_is_sandboxed();
  const NveCamLinuxBackendVtable* backend = nve_cam_linux_select_active_backend(core);
  NveCamLinuxDeviceList* devs = (NveCamLinuxDeviceList*)calloc(1u, sizeof(*devs));
  if (devs == NULL) return NVE_MOD_INTERNAL_ERROR;
  if (backend != NULL && backend->list_devices != NULL) {
    (void)backend->list_devices(use_portal, devs);
  }
  const NveCamLinuxDeviceInfo* matched = NULL;
  for (size_t i = 0u; i < devs->count; ++i) {
    if (strlen(devs->items[i].id) == device_id_len &&
        memcmp(devs->items[i].id, device_id_ptr, device_id_len) == 0) {
      matched = &devs->items[i];
      break;
    }
  }
  if (matched == NULL) {
    free(devs);
    return NVE_MOD_NOT_FOUND;
  }
  NveCamLinuxFormatList* fmts = (NveCamLinuxFormatList*)calloc(1u, sizeof(*fmts));
  if (fmts == NULL) {
    free(devs);
    return NVE_MOD_INTERNAL_ERROR;
  }
  if (backend != NULL && backend->list_formats != NULL) {
    (void)backend->list_formats(use_portal, matched, fmts);
  }
  NveC11WireWriter w;
  nve_c11_writer_init(&w);
  const NveHybridCameraStabilizationMode stab_off[1] = {NVE_HYBRID_CAMERA_STABILIZATION_MODE_OFF};
  bool ok = nve_c11_writer_write_len_max(&w, fmts->count, (size_t)NVE_C11_WIRE_MAX_ITEMS);
  for (size_t i = 0u; ok && i < fmts->count; ++i) {
    const NveCamLinuxFormatCandidate* f = &fmts->items[i];
    const NveHybridCameraDimensionsView photo_dim = {f->width, f->height};
    NveHybridCameraFormatInfoEncodeView fv;
    memset(&fv, 0, sizeof(fv));
    fv.format_id = f->format_id;
    fv.video_width = f->width;
    fv.video_height = f->height;
    fv.photo_width = f->width;
    fv.photo_height = f->height;
    fv.supported_photo_dimensions_ptr = &photo_dim;
    fv.supported_photo_dimensions_len = 1u;
    fv.min_fps = f->min_fps;
    fv.max_fps = f->max_fps;
    fv.supports_video_hdr = f->supports_hdr;
    fv.supports_photo_hdr = f->supports_hdr;
    fv.supports_low_light_boost = false;
    fv.pixel_format = f->pixel_format;
    fv.supported_stabilization_ptr = stab_off;
    fv.supported_stabilization_len = 1u;
    ok = nve_hybrid_camera_encode_camera_format_info(&w, &fv);
  }
  const int32_t rc = ok ? nve_mod_camera_list_formats_reply_writer(on_ok, ok_ctx, &w) : NVE_MOD_CODEC;
  nve_c11_writer_free(&w);
  free(fmts);
  free(devs);
  return rc;
}
