/* Optional PipeWire (`libpipewire-0.3`) connection helper, availability probe, `Video/Source`
 * registry discovery, and format listing (`NVE_CAMERA_LINUX_HAS_PIPEWIRE`). */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_internal.h"

#if defined(__linux__) && defined(NVE_CAMERA_LINUX_HAS_PIPEWIRE)

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wpedantic"
#pragma GCC diagnostic ignored "-Wconversion"
#pragma GCC diagnostic ignored "-Wsign-conversion"
#pragma GCC diagnostic ignored "-Wunused-parameter"
#pragma GCC diagnostic ignored "-Wshadow"
#endif
#include <pipewire/pipewire.h>
#include <spa/param/video/format-utils.h>
#include <spa/pod/builder.h>
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic pop
#endif

static pthread_once_t g_pw_init_once = PTHREAD_ONCE_INIT;
static void pw_init_once_cb(void) { pw_init(NULL, NULL); }

void nve_cam_linux_pw_init_once(void) {
  pthread_once(&g_pw_init_once, &pw_init_once_cb);
}

void* nve_cam_linux_pw_connect_core(void* pw_ctx_ptr, bool use_portal) {
  struct pw_context* ctx = (struct pw_context*)pw_ctx_ptr;
  if (use_portal) {
    const int fd = nve_cam_linux_portal_open_pipewire_fd();
    if (fd >= 0) {
      /* PipeWire takes sole ownership of `fd` and closes it on disconnect OR error. */
      struct pw_core* core = pw_context_connect_fd(ctx, fd, NULL, 0);
      if (core != NULL) return core;
    }
  }
  return pw_context_connect(ctx, NULL, 0);
}

typedef struct PwDiscoveryState {
  struct pw_thread_loop* loop;
  NveCamLinuxDeviceList* out_list;
  int pending_sync;
  bool done;
} PwDiscoveryState;

static void on_discovery_global(
    void* data, uint32_t id, uint32_t permissions, const char* type, uint32_t version,
    const struct spa_dict* props) {
  (void)permissions; (void)version;
  PwDiscoveryState* st = (PwDiscoveryState*)data;
  if (st == NULL || st->out_list == NULL || type == NULL || props == NULL) return;
  if (strcmp(type, PW_TYPE_INTERFACE_Node) != 0) return;
  const char* mclass = spa_dict_lookup(props, PW_KEY_MEDIA_CLASS);
  if (mclass == NULL || strncmp(mclass, "Video/Source", 12u) != 0) return;
  if (st->out_list->count >= NVE_CAM_LINUX_MAX_DEVICES) return;

  NveCamLinuxDeviceInfo* d = &st->out_list->items[st->out_list->count++];
  memset(d, 0, sizeof(*d));
  d->pw_node_id = id;
  (void)snprintf(d->id, sizeof(d->id), "pw:%u", id);
  const char* desc = spa_dict_lookup(props, PW_KEY_NODE_DESCRIPTION);
  const char* nick = spa_dict_lookup(props, PW_KEY_NODE_NICK);
  const char* name = desc != NULL ? desc : (nick != NULL ? nick : "PipeWire Camera");
  (void)snprintf(d->name, sizeof(d->name), "%s", name);
  const char* v4l2_path = spa_dict_lookup(props, "api.v4l2.path");
  if (v4l2_path != NULL) (void)snprintf(d->dev_path, sizeof(d->dev_path), "%s", v4l2_path);
  const char* role = spa_dict_lookup(props, PW_KEY_DEVICE_BUS);
  d->position = (role != NULL && strcmp(role, "usb") == 0)
                    ? NVE_HYBRID_CAMERA_POSITION_EXTERNAL : NVE_HYBRID_CAMERA_POSITION_FRONT;
  d->lens_kind = d->position == NVE_HYBRID_CAMERA_POSITION_EXTERNAL
                     ? NVE_HYBRID_CAMERA_LENS_KIND_EXTERNAL : NVE_HYBRID_CAMERA_LENS_KIND_WIDE;
  d->min_zoom = 1.0f; d->max_zoom = 1.0f; d->neutral_zoom = 1.0f;
}

static void on_discovery_done(void* data, uint32_t id, int seq) {
  PwDiscoveryState* st = (PwDiscoveryState*)data;
  if (st != NULL && id == PW_ID_CORE && seq == st->pending_sync) {
    st->done = true;
    pw_thread_loop_signal(st->loop, false);
  }
}

static const struct pw_registry_events kDiscoveryRegistryEvents = {
    PW_VERSION_REGISTRY_EVENTS, .global = &on_discovery_global,
};
static const struct pw_core_events kDiscoveryCoreEvents = {
    PW_VERSION_CORE_EVENTS, .done = &on_discovery_done,
};

bool nve_cam_linux_pw_is_available(bool use_portal) {
  nve_cam_linux_pw_init_once();
  struct pw_main_loop* loop = pw_main_loop_new(NULL);
  if (loop == NULL) return false;
  struct pw_context* ctx = pw_context_new(pw_main_loop_get_loop(loop), NULL, 0);
  if (ctx == NULL) { pw_main_loop_destroy(loop); return false; }
  struct pw_core* core = (struct pw_core*)nve_cam_linux_pw_connect_core(ctx, use_portal);
  const bool ok = (core != NULL);
  if (core != NULL) (void)pw_core_disconnect(core);
  pw_context_destroy(ctx);
  pw_main_loop_destroy(loop);
  return ok;
}

int32_t nve_cam_linux_pw_list_devices(bool use_portal, NveCamLinuxDeviceList* out_list) {
  if (out_list == NULL) return NVE_MOD_INVALID_ARG;
  out_list->count = 0u;
  nve_cam_linux_pw_init_once();

  struct pw_thread_loop* loop = pw_thread_loop_new("nve-cam-pw-disc", NULL);
  if (loop == NULL) return NVE_MOD_IO_ERROR;
  struct pw_context* ctx = pw_context_new(pw_thread_loop_get_loop(loop), NULL, 0);
  if (ctx == NULL || pw_thread_loop_start(loop) != 0) {
    if (ctx != NULL) pw_context_destroy(ctx);
    pw_thread_loop_destroy(loop);
    return NVE_MOD_IO_ERROR;
  }

  pw_thread_loop_lock(loop);
  struct pw_core* core = (struct pw_core*)nve_cam_linux_pw_connect_core(ctx, use_portal);
  if (core != NULL) {
    PwDiscoveryState st = {loop, out_list, 0, false};
    struct spa_hook core_hook, reg_hook;
    memset(&core_hook, 0, sizeof(core_hook));
    memset(&reg_hook, 0, sizeof(reg_hook));
    pw_core_add_listener(core, &core_hook, &kDiscoveryCoreEvents, &st);
    struct pw_registry* reg = pw_core_get_registry(core, PW_VERSION_REGISTRY, 0);
    if (reg != NULL) {
      pw_registry_add_listener(reg, &reg_hook, &kDiscoveryRegistryEvents, &st);
      st.pending_sync = pw_core_sync(core, PW_ID_CORE, 0);
      while (!st.done && pw_thread_loop_timed_wait(loop, 2) == 0) {}
      spa_hook_remove(&reg_hook);
      pw_proxy_destroy((struct pw_proxy*)reg);
    }
    spa_hook_remove(&core_hook);
    (void)pw_core_disconnect(core);
  }
  pw_thread_loop_unlock(loop);
  pw_thread_loop_stop(loop);
  pw_context_destroy(ctx);
  pw_thread_loop_destroy(loop);
  return NVE_MOD_OK;
}

int32_t nve_cam_linux_pw_list_formats(
    bool use_portal, const NveCamLinuxDeviceInfo* device, NveCamLinuxFormatList* out_list) {
  if (device == NULL || out_list == NULL) return NVE_MOD_INVALID_ARG;
  if (device->dev_path[0] != '\0') {
    const NveCamLinuxBackendVtable* v4l2 = nve_cam_linux_v4l2_backend();
    if (v4l2 != NULL && v4l2->list_formats != NULL &&
        v4l2->list_formats(use_portal, device, out_list) == NVE_MOD_OK && out_list->count > 0u) {
      return NVE_MOD_OK;
    }
  }
  static const uint32_t kRes[3][2] = {{1920u, 1080u}, {1280u, 720u}, {640u, 480u}};
  static const uint32_t kFmts[3] = {
      NVE_CAM_SPA_VIDEO_FORMAT_NV12, NVE_CAM_SPA_VIDEO_FORMAT_BGRA, NVE_CAM_SPA_VIDEO_FORMAT_RGBA};
  out_list->count = 0u;
  uint32_t fid = 1u;
  for (size_t r = 0u; r < 3u; ++r) {
    for (size_t f = 0u; f < 3u && out_list->count < NVE_CAM_LINUX_MAX_FORMATS; ++f) {
      NveCamLinuxFourccInfo fi;
      if (!nve_cam_linux_spa_format_info(kFmts[f], &fi)) continue;
      out_list->items[out_list->count++] = (NveCamLinuxFormatCandidate){
          fid++, kFmts[f], kRes[r][0], kRes[r][1], 15.0f, 60.0f,
          fi.hybrid_format, fi.zero_copy_tier, fi.is_hdr};
    }
  }
  return NVE_MOD_OK;
}

uint32_t nve_cam_linux_pw_spa_format_to_portable(uint32_t spa_video_format) {
  switch ((enum spa_video_format)spa_video_format) {
    case SPA_VIDEO_FORMAT_NV12: return NVE_CAM_SPA_VIDEO_FORMAT_NV12;
    case SPA_VIDEO_FORMAT_P010_10LE: return NVE_CAM_SPA_VIDEO_FORMAT_P010_10LE;
    case SPA_VIDEO_FORMAT_BGRA: return NVE_CAM_SPA_VIDEO_FORMAT_BGRA;
    case SPA_VIDEO_FORMAT_RGBA: return NVE_CAM_SPA_VIDEO_FORMAT_RGBA;
    case SPA_VIDEO_FORMAT_BGRx: return NVE_CAM_SPA_VIDEO_FORMAT_BGRx;
    case SPA_VIDEO_FORMAT_RGBx: return NVE_CAM_SPA_VIDEO_FORMAT_RGBx;
    case SPA_VIDEO_FORMAT_YUY2: return NVE_CAM_SPA_VIDEO_FORMAT_YUY2;
    case SPA_VIDEO_FORMAT_I420: return NVE_CAM_SPA_VIDEO_FORMAT_I420;
    default: return 0u;
  }
}

static enum spa_video_format pw_preferred_spa_format(uint32_t native_code) {
  switch (native_code) {
    case NVE_CAM_SPA_VIDEO_FORMAT_P010_10LE:
    case NVE_CAM_FOURCC_P010: return SPA_VIDEO_FORMAT_P010_10LE;
    case NVE_CAM_SPA_VIDEO_FORMAT_BGRA:
    case NVE_CAM_FOURCC_BA24:
    case NVE_CAM_FOURCC_XR24: return SPA_VIDEO_FORMAT_BGRA;
    case NVE_CAM_SPA_VIDEO_FORMAT_RGBA:
    case NVE_CAM_FOURCC_AB24:
    case NVE_CAM_FOURCC_XB24: return SPA_VIDEO_FORMAT_RGBA;
    case NVE_CAM_SPA_VIDEO_FORMAT_YUY2:
    case NVE_CAM_FOURCC_YUYV: return SPA_VIDEO_FORMAT_YUY2;
    case NVE_CAM_SPA_VIDEO_FORMAT_I420:
    case NVE_CAM_FOURCC_YU12: return SPA_VIDEO_FORMAT_I420;
    default: return SPA_VIDEO_FORMAT_NV12;
  }
}

const void* nve_cam_linux_pw_build_format_pod(
    void* spa_pod_builder_ptr, const NveCamLinuxFormatCandidate* format, float target_fps,
    bool with_modifier) {
  struct spa_pod_builder* b = (struct spa_pod_builder*)spa_pod_builder_ptr;
  struct spa_rectangle def_rect = SPA_RECTANGLE(format->width, format->height);
  struct spa_rectangle min_rect = SPA_RECTANGLE(160u, 120u);
  struct spa_rectangle max_rect = SPA_RECTANGLE(7680u, 4320u);
  const float cfps = target_fps < 1.0f ? 30.0f : (target_fps > 240.0f ? 240.0f : target_fps);
  struct spa_fraction def_fps = SPA_FRACTION((uint32_t)cfps, 1u);
  struct spa_fraction min_fps = SPA_FRACTION(1u, 1u);
  struct spa_fraction max_fps = SPA_FRACTION(240u, 1u);
  const enum spa_video_format pref = pw_preferred_spa_format(format->native_code);

  struct spa_pod_frame obj_f, mod_f;
  spa_pod_builder_push_object(b, &obj_f, SPA_TYPE_OBJECT_Format, SPA_PARAM_EnumFormat);
  spa_pod_builder_add(
      b, SPA_FORMAT_mediaType, SPA_POD_Id(SPA_MEDIA_TYPE_video),
      SPA_FORMAT_mediaSubtype, SPA_POD_Id(SPA_MEDIA_SUBTYPE_raw),
      SPA_FORMAT_VIDEO_format,
      SPA_POD_CHOICE_ENUM_Id(7, pref, SPA_VIDEO_FORMAT_NV12, SPA_VIDEO_FORMAT_P010_10LE,
                             SPA_VIDEO_FORMAT_BGRA, SPA_VIDEO_FORMAT_RGBA,
                             SPA_VIDEO_FORMAT_YUY2, SPA_VIDEO_FORMAT_I420),
      SPA_FORMAT_VIDEO_size, SPA_POD_CHOICE_RANGE_Rectangle(&def_rect, &min_rect, &max_rect),
      SPA_FORMAT_VIDEO_framerate, SPA_POD_CHOICE_RANGE_Fraction(&def_fps, &min_fps, &max_fps), 0);
  if (with_modifier) {
    spa_pod_builder_prop(b, SPA_FORMAT_VIDEO_modifier, SPA_POD_PROP_FLAG_MANDATORY);
    spa_pod_builder_push_choice(b, &mod_f, SPA_CHOICE_Enum, 0);
    spa_pod_builder_long(b, (int64_t)NVE_CAM_LINUX_DRM_MOD_LINEAR);
    spa_pod_builder_long(b, (int64_t)NVE_CAM_LINUX_DRM_MOD_LINEAR);
    spa_pod_builder_long(b, (int64_t)NVE_CAM_LINUX_DRM_MOD_INVALID);
    spa_pod_builder_pop(b, &mod_f);
  }
  return spa_pod_builder_pop(b, &obj_f);
}

#else

void nve_cam_linux_pw_init_once(void) {}
void* nve_cam_linux_pw_connect_core(void* pw_ctx_ptr, bool use_portal) {
  (void)pw_ctx_ptr; (void)use_portal; return NULL;
}
bool nve_cam_linux_pw_is_available(bool use_portal) { (void)use_portal; return false; }
int32_t nve_cam_linux_pw_list_devices(bool use_portal, NveCamLinuxDeviceList* out_list) {
  (void)use_portal; (void)out_list; return NVE_MOD_UNSUPPORTED;
}
int32_t nve_cam_linux_pw_list_formats(
    bool use_portal, const NveCamLinuxDeviceInfo* device, NveCamLinuxFormatList* out_list) {
  (void)use_portal; (void)device; (void)out_list; return NVE_MOD_UNSUPPORTED;
}
uint32_t nve_cam_linux_pw_spa_format_to_portable(uint32_t f) { (void)f; return 0u; }
const void* nve_cam_linux_pw_build_format_pod(
    void* b, const NveCamLinuxFormatCandidate* fmt, float fps, bool mod) {
  (void)b; (void)fmt; (void)fps; (void)mod; return NULL;
}

#endif /* __linux__ && NVE_CAMERA_LINUX_HAS_PIPEWIRE */
