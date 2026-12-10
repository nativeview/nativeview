/* Canonical Linux xdg-desktop-portal / zenity C11 media-picker core. */

#ifndef NV_MEDIA_PICKER_LINUX_CORE_H
#define NV_MEDIA_PICKER_LINUX_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvMediaPickerLinuxCapabilities {
  uint8_t supports_photo_picker;
  uint8_t supports_embedded_picker;
  uint8_t supports_system_camera;
  uint8_t supports_video;
  uint8_t supports_multi_select;
  uint8_t supports_ordered_selection;
  uint8_t reserved0;
  uint8_t reserved1;
} NvMediaPickerLinuxCapabilities;

typedef struct NvMediaPickerLinuxItem {
  char* asset_id;
  char* uri_or_path;
  char* mime_type;
  uint8_t kind; /* 1=Image, 2=Video */
  uint64_t file_size_bytes;
} NvMediaPickerLinuxItem;

typedef struct NvMediaPickerLinuxResult {
  NvMediaPickerLinuxItem* items;
  size_t count;
} NvMediaPickerLinuxResult;

NvMediaPickerLinuxCapabilities nv_media_picker_linux_capabilities(void);
uint8_t nv_media_picker_linux_is_supported(void);

int32_t nv_media_picker_linux_pick_media(
    uint8_t filter,
    uint32_t max_selection,
    NvMediaPickerLinuxResult* out_result);

void nv_media_picker_linux_free_result(NvMediaPickerLinuxResult* result);

#ifdef __cplusplus
}
#endif

#endif /* NV_MEDIA_PICKER_LINUX_CORE_H */
