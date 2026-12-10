/* Canonical Apple (iOS PHPickerViewController / UIImagePickerController / iOS 17+ inline
 * embedded PHPickerViewController & macOS NSOpenPanel) C-ABI media-picker core. */

#ifndef NV_MEDIA_PICKER_APPLE_IMPL_H
#define NV_MEDIA_PICKER_APPLE_IMPL_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NvMediaPickerCapabilitiesC {
  uint8_t supports_photo_picker;
  uint8_t supports_embedded_picker;
  uint8_t supports_system_camera;
  uint8_t supports_video;
  uint8_t supports_multi_select;
  uint8_t supports_ordered_selection;
  uint8_t reserved0;
  uint8_t reserved1;
} NvMediaPickerCapabilitiesC;

typedef struct NvPickedMediaC {
  const char* asset_id;
  const char* uri_or_path;
  const char* mime_type;
  uint8_t kind; /* 1=Image, 2=Video, 3=LivePhoto */
  uint32_t width;
  uint32_t height;
  uint64_t duration_ms;
  uint64_t file_size_bytes;
  const char* thumbnail_uri; /* nullable */
} NvPickedMediaC;

typedef struct NvMediaPickerOptionsC {
  uint8_t filter; /* 1=Images, 2=Videos, 3=ImagesAndVideos, 4=LivePhotos */
  uint32_t max_selection;
  uint8_t ordered_selection;
  uint8_t include_thumbnails;
  const char* const* preselected_asset_ids;
  size_t preselected_count;
} NvMediaPickerOptionsC;

typedef struct NvSystemCaptureOptionsC {
  uint8_t mode;   /* 1=Photo, 2=Video */
  uint8_t facing; /* 0=Unspecified, 1=Back, 2=Front */
  uint32_t max_video_duration_secs;
} NvSystemCaptureOptionsC;

typedef struct NvEmbeddedPickerOptionsC {
  uint8_t filter;
  uint32_t max_selection;
  uint8_t ordered_selection;
  uint8_t continuous_selection;
  uint8_t show_search_bar;
  uint8_t show_albums;
  uint32_t accent_color_rgba;
  const char* const* preselected_asset_ids;
  size_t preselected_count;
} NvEmbeddedPickerOptionsC;

typedef void (*NvMediaPickerPickCallback)(
    void* user_data,
    int32_t status,
    const NvPickedMediaC* items,
    size_t count);

typedef void (*NvMediaPickerCaptureCallback)(
    void* user_data,
    int32_t status,
    const NvPickedMediaC* item /* nullable when cancelled */);

typedef void (*NvMediaPickerSelectionCallback)(
    void* user_data,
    uint32_t picker_id,
    const NvPickedMediaC* items,
    size_t count);

typedef void (*NvMediaPickerClosedCallback)(
    void* user_data,
    uint32_t picker_id,
    uint8_t reason);

typedef void (*NvMediaPickerErrorCallback)(
    void* user_data,
    uint32_t picker_id,
    int32_t code,
    const char* message);

/* Queries native Apple media-picker capabilities (zero-alloc). */
NvMediaPickerCapabilitiesC nv_media_picker_apple_capabilities(void);

/* Legacy smoke helper kept for scaffolded CMake tests. */
uint8_t nv_media_picker_apple_is_supported(void);

/* Tier 1 modal zero-permission photo/video selection (iOS PHPicker / macOS NSOpenPanel). */
void nv_media_picker_apple_pick_media(
    const NvMediaPickerOptionsC* opts,
    NvMediaPickerPickCallback cb,
    void* user_data);

/* Tier 1 OS system camera sheet (iOS UIImagePickerController; macOS returns Unsupported). */
void nv_media_picker_apple_capture_media(
    const NvSystemCaptureOptionsC* opts,
    NvMediaPickerCaptureCallback cb,
    void* user_data);

/* Installs event callbacks for Tier 2 embedded inline picker sessions. */
void nv_media_picker_apple_set_event_callbacks(
    NvMediaPickerSelectionCallback on_selection,
    NvMediaPickerClosedCallback on_closed,
    NvMediaPickerErrorCallback on_error,
    void* user_data);

/* Tier 2 embedded inline photo picker lifecycle (iOS 17+ PHPickerViewController). */
uint32_t nv_media_picker_apple_open_embedded(
    const NvEmbeddedPickerOptionsC* opts,
    int32_t* out_status);

int32_t nv_media_picker_apple_update_embedded(
    uint32_t picker_id,
    const NvEmbeddedPickerOptionsC* opts);

int32_t nv_media_picker_apple_deselect_items(
    uint32_t picker_id,
    const char* const* asset_ids,
    size_t count);

int32_t nv_media_picker_apple_close_embedded(uint32_t picker_id);

/* Attaches/detaches an open Tier 2 embedded picker into a host UIView container (iOS 17+). */
bool nv_media_picker_apple_attach_view(
    uint32_t picker_id,
    void* host_view,
    float border_radius_dp,
    bool interactive);

void nv_media_picker_apple_detach_view(uint32_t picker_id, void* host_view);

#ifdef __cplusplus
}
#endif

#endif /* NV_MEDIA_PICKER_APPLE_IMPL_H */
