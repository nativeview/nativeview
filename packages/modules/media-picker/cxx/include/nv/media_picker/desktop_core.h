/* Result and capability types shared by the desktop C11 media-picker cores (Linux portal /
 * zenity, Windows `IFileOpenDialog`): each core fills an `NvMediaPickerCoreResult` with
 * heap-owned items that `nv_media_picker_core_free_result` releases. */

#ifndef NV_MEDIA_PICKER_DESKTOP_CORE_H
#define NV_MEDIA_PICKER_DESKTOP_CORE_H

#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvMediaPickerCoreCapabilities {
  uint8_t supports_photo_picker;
  uint8_t supports_embedded_picker;
  uint8_t supports_system_camera;
  uint8_t supports_video;
  uint8_t supports_multi_select;
  uint8_t supports_ordered_selection;
  uint8_t reserved0;
  uint8_t reserved1;
} NvMediaPickerCoreCapabilities;

typedef struct NvMediaPickerCoreItem {
  char* asset_id;
  char* uri_or_path;
  char* mime_type;
  uint8_t kind; /* 1=Image, 2=Video */
  uint64_t file_size_bytes;
} NvMediaPickerCoreItem;

typedef struct NvMediaPickerCoreResult {
  NvMediaPickerCoreItem* items;
  size_t count;
} NvMediaPickerCoreResult;

/* Frees every item string and the item array, leaving an empty result (NULL is a no-op). */
static inline void nv_media_picker_core_free_result(NvMediaPickerCoreResult* result) {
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

#ifdef __cplusplus
}
#endif

#endif /* NV_MEDIA_PICKER_DESKTOP_CORE_H */
