#pragma once

#include "validation.h"
#include <string.h>

// Single portable filename + concrete MIME validator aligned with `is_windows_device_name`.
static inline int nv_share_valid_attachment(const uint8_t* name, size_t len,
                                            const uint8_t* mime, size_t mime_len) {
  if (!name || !len || len > NV_MAX_SHARE_FILE_NAME_BYTES || !nv_share_validate_file_path(name, len) ||
      name[len - 1] == '.' || name[len - 1] == ' ' || !mime) return 0;
  size_t stem = len;
  for (size_t i = 0; i < len; ++i) {
    if (strchr("<>:\"/\\|?*", name[i])) return 0;
    if (name[i] == '.' && stem == len) stem = i;
  }
  while (stem && name[stem - 1] == ' ') --stem;
  if (stem == 3 && (nv_share_ascii_eq_ci(name, "con", 3) || nv_share_ascii_eq_ci(name, "aux", 3) ||
                    nv_share_ascii_eq_ci(name, "nul", 3) || nv_share_ascii_eq_ci(name, "prn", 3))) return 0;
  if (stem >= 4 && (nv_share_ascii_eq_ci(name, "com", 3) || nv_share_ascii_eq_ci(name, "lpt", 3)) &&
      ((stem == 4 && name[3] >= '0' && name[3] <= '9') ||
       (stem == 5 && name[3] == 0xC2u && (name[4] == 0xB9u || name[4] == 0xB2u || name[4] == 0xB3u)))) return 0;
  int slash = 0;
  size_t token = 0;
  for (size_t i = 0; i < mime_len; ++i) {
    uint8_t c = mime[i];
    if (c == '/') { if (slash || !token) return 0; slash = 1; token = 0; }
    else if (++token > 127 || !c || !((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
                                      (c >= '0' && c <= '9') || strchr("!#$&^_.+-", c))) return 0;
  }
  return slash && token;
}

#if defined(__APPLE__) || defined(__linux__)
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

static inline void nv_share_unstage(char* path) {
  if (!path) return;
  unlink(path);
  char* slash = strrchr(path, '/');
  if (slash) { *slash = 0; rmdir(path); }
  free(path);
}

static inline char* nv_share_stage_in(const char* base, const uint8_t* name, size_t len,
                                      const uint8_t* mime, size_t mime_len,
                                      const uint8_t* data, size_t size) {
  if (!nv_share_valid_attachment(name, len, mime, mime_len) || (size && !data)) return NULL;
  if (!base || base[0] != '/') base = "/tmp";
  const size_t capacity = strlen(base) + len + sizeof("/nv-share-XXXXXX/");
  char* path = (char*)malloc(capacity);
  if (!path) return NULL;
  snprintf(path, capacity, "%s/nv-share-XXXXXX", base);
  if (!mkdtemp(path)) { free(path); return NULL; }
  size_t offset = strlen(path);
  path[offset++] = '/';
  memcpy(path + offset, name, len);
  path[offset + len] = 0;
  FILE* file = fopen(path, "wbx");
  if (!file) { nv_share_unstage(path); return NULL; }
  const int ok = !size || fwrite(data, 1, size, file) == size;
  if (fclose(file) != 0 || !ok) { nv_share_unstage(path); return NULL; }
  return path;
}

static inline char* nv_share_stage(const uint8_t* name, size_t len, const uint8_t* mime,
                                   size_t mime_len, const uint8_t* data, size_t size) {
  return nv_share_stage_in(getenv("TMPDIR"), name, len, mime, mime_len, data, size);
}
#endif
