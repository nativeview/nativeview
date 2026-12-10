/* Canonical Windows Win32 COM IFileOpenDialog C11 media-picker core. */

#ifndef NV_MEDIA_PICKER_WINDOWS_CORE_H
#define NV_MEDIA_PICKER_WINDOWS_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvMediaPickerWinCapabilities {
  uint8_t supports_photo_picker;
  uint8_t supports_embedded_picker;
  uint8_t supports_system_camera;
  uint8_t supports_video;
  uint8_t supports_multi_select;
  uint8_t supports_ordered_selection;
  uint8_t reserved0;
  uint8_t reserved1;
} NvMediaPickerWinCapabilities;

typedef struct NvMediaPickerWinItem {
  char* asset_id;
  char* uri_or_path;
  char* mime_type;
  uint8_t kind; /* 1=Image, 2=Video */
  uint64_t file_size_bytes;
} NvMediaPickerWinItem;

typedef struct NvMediaPickerWinResult {
  NvMediaPickerWinItem* items;
  size_t count;
} NvMediaPickerWinResult;

NvMediaPickerWinCapabilities nv_media_picker_win_capabilities(void);
uint8_t nv_media_picker_win_is_supported(void);

/* Presents a Win32 IFileOpenDialog filtered to media types (zero permissions).
 * Returns 0 on success (including user cancel with count==0), or an NvModStatus code. */
int32_t nv_media_picker_win_pick_media(
    uint8_t filter,
    uint32_t max_selection,
    NvMediaPickerWinResult* out_result);

void nv_media_picker_win_free_result(NvMediaPickerWinResult* result);

#ifdef __cplusplus
}
#endif

#endif /* NV_MEDIA_PICKER_WINDOWS_CORE_H */
