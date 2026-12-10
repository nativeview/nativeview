#import "internal.h"

#if !TARGET_OS_IOS
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#endif

void nv_media_picker_apple_pick_media(
    const NvMediaPickerOptionsC* opts,
    NvMediaPickerPickCallback cb,
    void* user_data) {
  if (!cb) return;
  if (!opts) {
    cb(user_data, NV_MP_STATUS_INVALID_ARG, NULL, 0);
    return;
  }
#if TARGET_OS_OSX
  uint8_t filter = opts->filter;
  uint32_t maxSel = opts->max_selection;
  dispatch_async(dispatch_get_main_queue(), ^{
    NSOpenPanel* panel = [NSOpenPanel openPanel];
    panel.canChooseFiles = YES;
    panel.canChooseDirectories = NO;
    panel.allowsMultipleSelection = (maxSel != 1u);
    switch (filter) {
      case 1:
      case 4:
        panel.allowedContentTypes = @[ UTTypeImage ];
        break;
      case 2:
        panel.allowedContentTypes = @[ UTTypeMovie ];
        break;
      case 3:
      default:
        panel.allowedContentTypes = @[ UTTypeImage, UTTypeMovie ];
        break;
    }
    NSWindow* parent = NSApp.keyWindow ?: NSApp.mainWindow;
    void (^handleResponse)(NSModalResponse) = ^(NSModalResponse resp) {
      if (resp != NSModalResponseOK) {
        cb(user_data, NV_MP_STATUS_OK, NULL, 0);
        return;
      }
      NSArray<NSURL*>* urls = panel.URLs;
      size_t limit = (maxSel > 0u && maxSel < urls.count) ? (size_t)maxSel : (size_t)urls.count;
      if (limit == 0) {
        cb(user_data, NV_MP_STATUS_OK, NULL, 0);
        return;
      }
      NvPickedMediaC* arr = (NvPickedMediaC*)calloc(limit, sizeof(NvPickedMediaC));
      if (!arr) {
        cb(user_data, NV_MP_STATUS_INTERNAL, NULL, 0);
        return;
      }
      NS_VALID_UNTIL_END_OF_SCOPE NSMutableArray<NSString*>* keepAlive =
          [NSMutableArray arrayWithCapacity:limit * 3];
      for (size_t i = 0; i < limit; i++) {
        NSURL* u = urls[i];
        uint8_t kind = 1;
        NSString* mime = nv_mp_mime_for_url(u, &kind);
        uint32_t w = 0, h = 0;
        if (kind == 1) nv_mp_probe_image_dims(u, &w, &h);
        uint64_t sz = nv_mp_file_size(u);
        NSString* path = u.path ?: @"";
        [keepAlive addObject:path];
        [keepAlive addObject:mime];
        arr[i].asset_id = path.UTF8String;
        arr[i].uri_or_path = path.UTF8String;
        arr[i].mime_type = mime.UTF8String;
        arr[i].kind = kind;
        arr[i].width = w;
        arr[i].height = h;
        arr[i].file_size_bytes = sz;
      }
      cb(user_data, NV_MP_STATUS_OK, arr, limit);
      (void)keepAlive.count;
      free(arr);
    };
    if (parent) {
      [panel beginSheetModalForWindow:parent completionHandler:handleResponse];
    } else {
      handleResponse([panel runModal]);
    }
  });
#else
  cb(user_data, NV_MP_STATUS_UNSUPPORTED, NULL, 0);
#endif
}

void nv_media_picker_apple_capture_media(
    const NvSystemCaptureOptionsC* opts,
    NvMediaPickerCaptureCallback cb,
    void* user_data) {
  (void)opts;
  if (cb) cb(user_data, NV_MP_STATUS_UNSUPPORTED, NULL);
}

uint32_t nv_media_picker_apple_open_embedded(
    const NvEmbeddedPickerOptionsC* opts,
    int32_t* out_status) {
  (void)opts;
  if (out_status) *out_status = NV_MP_STATUS_UNSUPPORTED;
  return 0u;
}

int32_t nv_media_picker_apple_update_embedded(
    uint32_t picker_id,
    const NvEmbeddedPickerOptionsC* opts) {
  (void)picker_id;
  (void)opts;
  return NV_MP_STATUS_UNSUPPORTED;
}

int32_t nv_media_picker_apple_deselect_items(
    uint32_t picker_id,
    const char* const* asset_ids,
    size_t count) {
  (void)picker_id;
  (void)asset_ids;
  (void)count;
  return NV_MP_STATUS_UNSUPPORTED;
}

int32_t nv_media_picker_apple_close_embedded(uint32_t picker_id) {
  (void)picker_id;
  return NV_MP_STATUS_UNSUPPORTED;
}

bool nv_media_picker_apple_attach_view(
    uint32_t picker_id,
    void* host_view,
    float border_radius_dp,
    bool interactive) {
  (void)picker_id;
  (void)host_view;
  (void)border_radius_dp;
  (void)interactive;
  return false;
}

void nv_media_picker_apple_detach_view(uint32_t picker_id, uintptr_t host_view_addr) {
  (void)picker_id;
  (void)host_view_addr;
}

#endif
