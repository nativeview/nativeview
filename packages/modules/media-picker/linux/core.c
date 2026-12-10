#include "nv/media_picker/linux/core.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef __linux__
#include <strings.h>
#include <sys/stat.h>
#include <unistd.h>
#endif

enum {
  NV_MP_LINUX_OK = 0,
  NV_MP_LINUX_INTERNAL = 1,
  NV_MP_LINUX_INVALID_ARG = 2,
  NV_MP_LINUX_UNSUPPORTED = 4,
};

NvMediaPickerLinuxCapabilities nv_media_picker_linux_capabilities(void) {
  NvMediaPickerLinuxCapabilities caps;
  memset(&caps, 0, sizeof(caps));
#ifdef __linux__
  int has_zenity = (access("/usr/bin/zenity", X_OK) == 0 || access("/usr/local/bin/zenity", X_OK) == 0);
  caps.supports_photo_picker = has_zenity ? 1u : 0u;
  caps.supports_embedded_picker = 0u;
  caps.supports_system_camera = 0u;
  caps.supports_video = has_zenity ? 1u : 0u;
  caps.supports_multi_select = has_zenity ? 1u : 0u;
  caps.supports_ordered_selection = 0u;
#endif
  return caps;
}

void nv_media_picker_linux_free_result(NvMediaPickerLinuxResult* result) {
  if (!result) return;
  for (size_t i = 0; i < result->count; i++) {
    free(result->items[i].asset_id);
    free(result->items[i].uri_or_path);
    free(result->items[i].mime_type);
  }
  free(result->items);
  result->items = NULL;
  result->count = 0;
}

#ifdef __linux__
static char* nv_mp_linux_strdup(const char* s) {
  size_t n = strlen(s);
  char* out = (char*)malloc(n + 1);
  if (out) memcpy(out, s, n + 1);
  return out;
}

static uint8_t nv_mp_linux_kind_from_path(const char* path, const char** out_mime) {
  const char* dot = strrchr(path, '.');
  if (dot) {
    if (strcasecmp(dot, ".mp4") == 0) { *out_mime = "video/mp4"; return 2u; }
    if (strcasecmp(dot, ".mov") == 0) { *out_mime = "video/quicktime"; return 2u; }
    if (strcasecmp(dot, ".webm") == 0) { *out_mime = "video/webm"; return 2u; }
    if (strcasecmp(dot, ".mkv") == 0) { *out_mime = "video/x-matroska"; return 2u; }
    if (strcasecmp(dot, ".avi") == 0) { *out_mime = "video/x-msvideo"; return 2u; }
    if (strcasecmp(dot, ".png") == 0) { *out_mime = "image/png"; return 1u; }
    if (strcasecmp(dot, ".webp") == 0) { *out_mime = "image/webp"; return 1u; }
    if (strcasecmp(dot, ".gif") == 0) { *out_mime = "image/gif"; return 1u; }
    if (strcasecmp(dot, ".heic") == 0) { *out_mime = "image/heic"; return 1u; }
    if (strcasecmp(dot, ".bmp") == 0) { *out_mime = "image/bmp"; return 1u; }
  }
  *out_mime = "image/jpeg";
  return 1u;
}
#endif

int32_t nv_media_picker_linux_pick_media(
    uint8_t filter,
    uint32_t max_selection,
    NvMediaPickerLinuxResult* out_result) {
  if (!out_result) return NV_MP_LINUX_INVALID_ARG;
  out_result->items = NULL;
  out_result->count = 0;

#ifndef __linux__
  (void)filter;
  (void)max_selection;
  return NV_MP_LINUX_UNSUPPORTED;
#else
  const char* filter_arg =
      (filter == 2u)
          ? "--file-filter=Videos | *.mp4 *.mov *.webm *.mkv"
          : ((filter == 1u || filter == 4u)
                 ? "--file-filter=Images | *.jpg *.jpeg *.png *.webp *.gif *.heic"
                 : "--file-filter=Media | *.jpg *.jpeg *.png *.webp *.gif *.heic *.mp4 *.mov *.webm");
  char cmd[512];
  snprintf(
      cmd,
      sizeof(cmd),
      "zenity --file-selection --separator='\\n' %s '%s' 2>/dev/null",
      (max_selection != 1u) ? "--multiple" : "",
      filter_arg);

  FILE* pipe = popen(cmd, "r");
  if (!pipe) return NV_MP_LINUX_INTERNAL;

  size_t cap = 8;
  size_t count = 0;
  NvMediaPickerLinuxItem* items =
      (NvMediaPickerLinuxItem*)calloc(cap, sizeof(NvMediaPickerLinuxItem));
  char line[4096];
  while (items && fgets(line, sizeof(line), pipe)) {
    size_t len = strlen(line);
    while (len > 0 && (line[len - 1] == '\n' || line[len - 1] == '\r')) line[--len] = '\0';
    if (len == 0) continue;
    if (max_selection > 0u && count >= (size_t)max_selection) break;
    if (count == cap) {
      cap *= 2;
      NvMediaPickerLinuxItem* grown =
          (NvMediaPickerLinuxItem*)realloc(items, cap * sizeof(NvMediaPickerLinuxItem));
      if (!grown) break;
      items = grown;
    }
    const char* mime = "image/jpeg";
    uint8_t kind = nv_mp_linux_kind_from_path(line, &mime);
    struct stat st;
    uint64_t sz = (stat(line, &st) == 0) ? (uint64_t)st.st_size : 0ULL;
    items[count].asset_id = nv_mp_linux_strdup(line);
    items[count].uri_or_path = nv_mp_linux_strdup(line);
    items[count].mime_type = nv_mp_linux_strdup(mime);
    items[count].kind = kind;
    items[count].file_size_bytes = sz;
    count++;
  }
  int exit_status = pclose(pipe);
  if (exit_status != 0 && count == 0) {
    free(items);
    /* zenity returns exit code 1 on user cancel; 127 means missing binary. */
    if ((exit_status >> 8) == 127) return NV_MP_LINUX_UNSUPPORTED;
    return NV_MP_LINUX_OK;
  }
  out_result->items = items;
  out_result->count = count;
  return NV_MP_LINUX_OK;
#endif
}
