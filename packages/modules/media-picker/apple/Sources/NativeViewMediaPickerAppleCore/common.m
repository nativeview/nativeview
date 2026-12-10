#import "internal.h"

#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <os/lock.h>

#if TARGET_OS_IOS
#import <UIKit/UIKit.h>
#endif

static os_unfair_lock g_cb_lock = OS_UNFAIR_LOCK_INIT;
static NvMediaPickerEventCallbacksSnapshot g_cbs = {NULL, NULL, NULL, NULL};

void nv_media_picker_apple_set_event_callbacks(
    NvMediaPickerSelectionCallback on_selection,
    NvMediaPickerClosedCallback on_closed,
    NvMediaPickerErrorCallback on_error,
    void* user_data) {
  os_unfair_lock_lock(&g_cb_lock);
  g_cbs.on_selection = on_selection;
  g_cbs.on_closed = on_closed;
  g_cbs.on_error = on_error;
  g_cbs.user_data = user_data;
  os_unfair_lock_unlock(&g_cb_lock);
}

NvMediaPickerEventCallbacksSnapshot nv_mp_snapshot_callbacks(void) {
  os_unfair_lock_lock(&g_cb_lock);
  NvMediaPickerEventCallbacksSnapshot snap = g_cbs;
  os_unfair_lock_unlock(&g_cb_lock);
  return snap;
}

void nv_mp_probe_image_dims(NSURL* url, uint32_t* out_w, uint32_t* out_h) {
  *out_w = 0;
  *out_h = 0;
  CGImageSourceRef src = CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL);
  if (!src) return;
  CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(src, 0, NULL);
  if (props) {
    NSNumber* w = (__bridge NSNumber*)CFDictionaryGetValue(props, kCGImagePropertyPixelWidth);
    NSNumber* h = (__bridge NSNumber*)CFDictionaryGetValue(props, kCGImagePropertyPixelHeight);
    if (w) *out_w = (uint32_t)[w unsignedIntValue];
    if (h) *out_h = (uint32_t)[h unsignedIntValue];
    CFRelease(props);
  }
  CFRelease(src);
}

uint64_t nv_mp_file_size(NSURL* url) {
  NSDictionary* attrs = [[NSFileManager defaultManager] attributesOfItemAtPath:url.path error:nil];
  NSNumber* sz = attrs[NSFileSize];
  return sz ? [sz unsignedLongLongValue] : 0ULL;
}

NSString* nv_mp_mime_for_url(NSURL* url, uint8_t* out_kind) {
  UTType* ut = [UTType typeWithFilenameExtension:url.pathExtension ?: @""];
  if (ut && [ut conformsToType:UTTypeMovie]) {
    *out_kind = 2; /* Video */
    return ut.preferredMIMEType ?: @"video/mp4";
  }
  *out_kind = 1; /* Image */
  return ut.preferredMIMEType ?: @"image/jpeg";
}

NSArray<NSString*>* nv_mp_copy_c_strings(const char* const* arr, size_t count) {
  if (!arr || count == 0) return @[];
  NSMutableArray<NSString*>* out = [NSMutableArray arrayWithCapacity:count];
  for (size_t i = 0; i < count; i++) {
    if (!arr[i]) continue;
    NSString* s = [NSString stringWithUTF8String:arr[i]];
    if (s) [out addObject:s];
  }
  return out;
}

void nv_mp_invoke_c_items(
    NSArray<NSDictionary*>* dicts,
    void (^fn)(const NvPickedMediaC* items, size_t count)) {
  size_t n = dicts.count;
  NvPickedMediaC* arr = NULL;
  if (n > 0) {
    arr = (NvPickedMediaC*)calloc(n, sizeof(NvPickedMediaC));
    if (!arr) {
      fn(NULL, 0);
      return;
    }
    for (size_t i = 0; i < n; i++) {
      NSDictionary* d = dicts[i];
      arr[i].asset_id = [d[@"asset_id"] UTF8String];
      arr[i].uri_or_path = [d[@"uri_or_path"] UTF8String];
      arr[i].mime_type = [d[@"mime_type"] UTF8String];
      arr[i].kind = (uint8_t)[d[@"kind"] unsignedCharValue];
      arr[i].width = [d[@"width"] unsignedIntValue];
      arr[i].height = [d[@"height"] unsignedIntValue];
      arr[i].duration_ms = [d[@"duration_ms"] unsignedLongLongValue];
      arr[i].file_size_bytes = [d[@"file_size_bytes"] unsignedLongLongValue];
      arr[i].thumbnail_uri = NULL;
    }
  }
  fn(arr, n);
  free(arr);
}

NvMediaPickerCapabilitiesC nv_media_picker_apple_capabilities(void) {
  NvMediaPickerCapabilitiesC caps = {0};
#if TARGET_OS_IOS
  caps.supports_photo_picker = 1u;
  if (@available(iOS 17.0, *)) {
    caps.supports_embedded_picker = 1u;
  }
  caps.supports_system_camera =
      [UIImagePickerController isSourceTypeAvailable:UIImagePickerControllerSourceTypeCamera] ? 1u : 0u;
  caps.supports_video = 1u;
  caps.supports_multi_select = 1u;
  caps.supports_ordered_selection = 1u;
#elif TARGET_OS_OSX
  caps.supports_photo_picker = 1u;
  caps.supports_video = 1u;
  caps.supports_multi_select = 1u;
#endif
  return caps;
}
