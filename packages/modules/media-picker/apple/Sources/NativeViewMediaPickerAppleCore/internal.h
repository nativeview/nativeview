#ifndef NV_MEDIA_PICKER_APPLE_INTERNAL_H
#define NV_MEDIA_PICKER_APPLE_INTERNAL_H

#import "nv/media_picker/apple/impl.h"

#include <nv/media_picker/nv_media_picker_policy.generated.h>

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

enum {
  NV_MP_STATUS_OK = 0,
  NV_MP_STATUS_INTERNAL = 1,
  NV_MP_STATUS_INVALID_ARG = 2,
  NV_MP_STATUS_UNSUPPORTED = 4,
  NV_MP_STATUS_NOT_FOUND = 5,
};

typedef struct NvMediaPickerEventCallbacksSnapshot {
  NvMediaPickerSelectionCallback on_selection;
  NvMediaPickerClosedCallback on_closed;
  NvMediaPickerErrorCallback on_error;
  void* user_data;
} NvMediaPickerEventCallbacksSnapshot;

/* The effective selection cap: `max_selection`, or `NV_MEDIA_PICKER_MAX_SELECTION` for `0`
 * ("up to the policy cap"), so no native picker is ever left unbounded. */
static inline uint32_t nv_mp_selection_cap(uint32_t max_selection) {
  return max_selection > 0u ? max_selection : (uint32_t)NV_MEDIA_PICKER_MAX_SELECTION;
}

NvMediaPickerEventCallbacksSnapshot nv_mp_snapshot_callbacks(void);
void nv_mp_probe_image_dims(NSURL* url, uint32_t* out_w, uint32_t* out_h);
uint64_t nv_mp_file_size(NSURL* url);
NSString* nv_mp_mime_for_url(NSURL* url, uint8_t* out_kind);
NSArray<NSString*>* nv_mp_copy_c_strings(const char* const* arr, size_t count);
void nv_mp_invoke_c_items(
    NSArray<NSDictionary*>* dicts,
    void (^fn)(const NvPickedMediaC* items, size_t count));

#endif /* NV_MEDIA_PICKER_APPLE_INTERNAL_H */
