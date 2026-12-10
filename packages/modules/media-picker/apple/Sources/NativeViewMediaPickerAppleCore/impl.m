#import "nv/media_picker/apple/impl.h"

#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
#import <TargetConditionals.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

#if TARGET_OS_IOS
#import <PhotosUI/PhotosUI.h>
#import <UIKit/UIKit.h>
#elif TARGET_OS_OSX
#import <AppKit/AppKit.h>
#endif

/* NvModStatus codes matching nativeview-abi. */
enum {
  NV_MP_STATUS_OK = 0,
  NV_MP_STATUS_INVALID_ARG = 2,
  NV_MP_STATUS_UNSUPPORTED = 4,
  NV_MP_STATUS_NOT_FOUND = 5,
  NV_MP_STATUS_INTERNAL = 1,
};

#if TARGET_OS_IOS
static NvMediaPickerSelectionCallback g_on_selection = NULL;
static NvMediaPickerClosedCallback g_on_closed = NULL;
static NvMediaPickerErrorCallback g_on_error = NULL;
static void* g_event_user_data = NULL;
#endif

void nv_media_picker_apple_set_event_callbacks(
    NvMediaPickerSelectionCallback on_selection,
    NvMediaPickerClosedCallback on_closed,
    NvMediaPickerErrorCallback on_error,
    void* user_data) {
#if TARGET_OS_IOS
  g_on_selection = on_selection;
  g_on_closed = on_closed;
  g_on_error = on_error;
  g_event_user_data = user_data;
#else
  (void)on_selection;
  (void)on_closed;
  (void)on_error;
  (void)user_data;
#endif
}

#if TARGET_OS_IOS
static NSString* nv_mp_temp_dir(void) {
  NSString* dir = [NSTemporaryDirectory() stringByAppendingPathComponent:@"nv_media_picker"];
  [[NSFileManager defaultManager] createDirectoryAtPath:dir
                            withIntermediateDirectories:YES
                                             attributes:nil
                                                  error:nil];
  return dir;
}
#endif

static void nv_mp_probe_image_dims(NSURL* url, uint32_t* out_w, uint32_t* out_h) {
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

static uint64_t nv_mp_file_size(NSURL* url) {
  NSDictionary* attrs = [[NSFileManager defaultManager] attributesOfItemAtPath:url.path error:nil];
  NSNumber* sz = attrs[NSFileSize];
  return sz ? [sz unsignedLongLongValue] : 0ULL;
}

static NSString* nv_mp_mime_for_url(NSURL* url, uint8_t* out_kind) {
  UTType* ut = [UTType typeWithFilenameExtension:url.pathExtension ?: @""];
  if (ut && [ut conformsToType:UTTypeMovie]) {
    *out_kind = 2; /* Video */
    return ut.preferredMIMEType ?: @"video/mp4";
  }
  *out_kind = 1; /* Image */
  return ut.preferredMIMEType ?: @"image/jpeg";
}

NvMediaPickerCapabilitiesC nv_media_picker_apple_capabilities(void) {
  NvMediaPickerCapabilitiesC caps = {0};
#if TARGET_OS_IOS
  caps.supports_photo_picker = 1u;
  if (@available(iOS 17.0, *)) {
    caps.supports_embedded_picker = 1u;
  } else {
    caps.supports_embedded_picker = 0u;
  }
  caps.supports_system_camera =
      [UIImagePickerController isSourceTypeAvailable:UIImagePickerControllerSourceTypeCamera] ? 1u : 0u;
  caps.supports_video = 1u;
  caps.supports_multi_select = 1u;
  caps.supports_ordered_selection = 1u;
#elif TARGET_OS_OSX
  caps.supports_photo_picker = 1u;
  caps.supports_embedded_picker = 0u;
  caps.supports_system_camera = 0u;
  caps.supports_video = 1u;
  caps.supports_multi_select = 1u;
  caps.supports_ordered_selection = 0u;
#endif
  return caps;
}

uint8_t nv_media_picker_apple_is_supported(void) {
  return nv_media_picker_apple_capabilities().supports_photo_picker;
}

#if TARGET_OS_IOS

static UIViewController* nv_mp_top_view_controller(void) {
  UIWindow* keyWindow = nil;
  for (UIScene* scene in UIApplication.sharedApplication.connectedScenes) {
    if ([scene isKindOfClass:[UIWindowScene class]] &&
        scene.activationState == UISceneActivationStateForegroundActive) {
      UIWindowScene* ws = (UIWindowScene*)scene;
      for (UIWindow* w in ws.windows) {
        if (w.isKeyWindow) {
          keyWindow = w;
          break;
        }
      }
      if (!keyWindow) keyWindow = ws.windows.firstObject;
      if (keyWindow) break;
    }
  }
  UIViewController* vc = keyWindow.rootViewController;
  while (vc.presentedViewController) {
    vc = vc.presentedViewController;
  }
  return vc;
}

static PHPickerFilter* nv_mp_filter_from_u8(uint8_t f) {
  switch (f) {
    case 1: return [PHPickerFilter imagesFilter];
    case 2: return [PHPickerFilter videosFilter];
    case 4: return [PHPickerFilter livePhotosFilter];
    case 3:
    default:
      return [PHPickerFilter anyFilterMatchingSubfilters:@[
        [PHPickerFilter imagesFilter],
        [PHPickerFilter videosFilter]
      ]];
  }
}

static void nv_mp_export_results(
    NSArray<PHPickerResult*>* results,
    void (^completion)(NSArray<NSDictionary*>* exported)) {
  if (results.count == 0) {
    completion(@[]);
    return;
  }
  NSMutableArray* slots = [NSMutableArray arrayWithCapacity:results.count];
  for (NSUInteger i = 0; i < results.count; i++) {
    [slots addObject:[NSNull null]];
  }
  dispatch_group_t group = dispatch_group_create();
  NSString* tempDir = nv_mp_temp_dir();

  [results enumerateObjectsUsingBlock:^(PHPickerResult* r, NSUInteger idx, BOOL* stop) {
    (void)stop;
    NSItemProvider* provider = r.itemProvider;
    NSString* assetId = r.assetIdentifier ?: [[NSUUID UUID] UUIDString];
    NSString* typeId = [provider hasItemConformingToTypeIdentifier:UTTypeMovie.identifier]
                           ? UTTypeMovie.identifier
                           : UTTypeImage.identifier;
    dispatch_group_enter(group);
    [provider loadFileRepresentationForTypeIdentifier:typeId
                                    completionHandler:^(NSURL* _Nullable url, NSError* _Nullable err) {
      if (url && !err) {
        NSString* ext = url.pathExtension.length > 0 ? url.pathExtension : @"bin";
        NSString* destName = [NSString stringWithFormat:@"%@.%@", [[NSUUID UUID] UUIDString], ext];
        NSURL* destUrl = [NSURL fileURLWithPath:[tempDir stringByAppendingPathComponent:destName]];
        NSError* copyErr = nil;
        [[NSFileManager defaultManager] copyItemAtURL:url toURL:destUrl error:&copyErr];
        if (!copyErr) {
          uint8_t kind = 1;
          NSString* mime = nv_mp_mime_for_url(destUrl, &kind);
          uint32_t w = 0, h = 0;
          if (kind == 1) nv_mp_probe_image_dims(destUrl, &w, &h);
          uint64_t sz = nv_mp_file_size(destUrl);
          @synchronized(slots) {
            slots[idx] = @{
              @"asset_id": assetId,
              @"uri_or_path": destUrl.path ?: @"",
              @"mime_type": mime,
              @"kind": @(kind),
              @"width": @(w),
              @"height": @(h),
              @"duration_ms": @(0ULL),
              @"file_size_bytes": @(sz),
            };
          }
        }
      }
      dispatch_group_leave(group);
    }];
  }];

  dispatch_group_notify(group, dispatch_get_main_queue(), ^{
    NSMutableArray<NSDictionary*>* out = [NSMutableArray arrayWithCapacity:slots.count];
    for (id item in slots) {
      if ([item isKindOfClass:[NSDictionary class]]) [out addObject:item];
    }
    completion(out);
  });
}

static void nv_mp_invoke_c_items(
    NSArray<NSDictionary*>* dicts,
    void (^fn)(const NvPickedMediaC* items, size_t count)) {
  size_t n = dicts.count;
  NvPickedMediaC* arr = n > 0 ? (NvPickedMediaC*)calloc(n, sizeof(NvPickedMediaC)) : NULL;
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
  fn(arr, n);
  free(arr);
}

@interface NvIosModalPickerDelegate : NSObject <PHPickerViewControllerDelegate>
@property(nonatomic, assign) NvMediaPickerPickCallback cb;
@property(nonatomic, assign) void* userData;
@end

static NSMutableSet<id>* g_active_delegates = nil;

@implementation NvIosModalPickerDelegate
- (void)picker:(PHPickerViewController*)picker didFinishPicking:(NSArray<PHPickerResult*>*)results {
  [picker dismissViewControllerAnimated:YES completion:nil];
  NvMediaPickerPickCallback cb = self.cb;
  void* ud = self.userData;
  self.cb = NULL;
  nv_mp_export_results(results, ^(NSArray<NSDictionary*>* exported) {
    if (cb) {
      nv_mp_invoke_c_items(exported, ^(const NvPickedMediaC* items, size_t count) {
        cb(ud, NV_MP_STATUS_OK, items, count);
      });
    }
    [g_active_delegates removeObject:self];
  });
}
@end

@interface NvIosCameraCaptureDelegate : NSObject <UIImagePickerControllerDelegate, UINavigationControllerDelegate>
@property(nonatomic, assign) NvMediaPickerCaptureCallback cb;
@property(nonatomic, assign) void* userData;
@end

@implementation NvIosCameraCaptureDelegate
- (void)imagePickerControllerDidCancel:(UIImagePickerController*)picker {
  [picker dismissViewControllerAnimated:YES completion:nil];
  if (self.cb) {
    self.cb(self.userData, NV_MP_STATUS_OK, NULL);
    self.cb = NULL;
  }
  [g_active_delegates removeObject:self];
}

- (void)imagePickerController:(UIImagePickerController*)picker
    didFinishPickingMediaWithInfo:(NSDictionary<UIImagePickerControllerInfoKey, id>*)info {
  [picker dismissViewControllerAnimated:YES completion:nil];
  NvMediaPickerCaptureCallback cb = self.cb;
  void* ud = self.userData;
  self.cb = NULL;

  NSString* tempDir = nv_mp_temp_dir();
  NSURL* outUrl = nil;
  uint8_t kind = 1;
  NSString* mime = @"image/jpeg";

  NSURL* videoUrl = info[UIImagePickerControllerMediaURL];
  UIImage* image = info[UIImagePickerControllerOriginalImage];
  if (videoUrl) {
    kind = 2;
    mime = @"video/quicktime";
    NSString* name = [NSString stringWithFormat:@"cap_%@.mov", [[NSUUID UUID] UUIDString]];
    outUrl = [NSURL fileURLWithPath:[tempDir stringByAppendingPathComponent:name]];
    [[NSFileManager defaultManager] copyItemAtURL:videoUrl toURL:outUrl error:nil];
  } else if (image) {
    NSData* jpeg = UIImageJPEGRepresentation(image, 0.92);
    NSString* name = [NSString stringWithFormat:@"cap_%@.jpg", [[NSUUID UUID] UUIDString]];
    outUrl = [NSURL fileURLWithPath:[tempDir stringByAppendingPathComponent:name]];
    [jpeg writeToURL:outUrl atomically:YES];
  }

  if (cb && outUrl) {
    uint32_t w = 0, h = 0;
    if (kind == 1) nv_mp_probe_image_dims(outUrl, &w, &h);
    uint64_t sz = nv_mp_file_size(outUrl);
    NSString* aid = [[NSUUID UUID] UUIDString];
    NvPickedMediaC item = {0};
    item.asset_id = aid.UTF8String;
    item.uri_or_path = outUrl.path.UTF8String;
    item.mime_type = mime.UTF8String;
    item.kind = kind;
    item.width = w;
    item.height = h;
    item.file_size_bytes = sz;
    cb(ud, NV_MP_STATUS_OK, &item);
  } else if (cb) {
    cb(ud, NV_MP_STATUS_OK, NULL);
  }
  [g_active_delegates removeObject:self];
}
@end

/* Tier 2 embedded inline PHPickerViewController sessions (iOS 17+). */
@interface NvIosEmbeddedSession : NSObject <PHPickerViewControllerDelegate>
@property(nonatomic, assign) uint32_t pickerId;
@property(nonatomic, strong) PHPickerViewController* controller;
@property(nonatomic, weak) UIView* attachedHostView;
@end

@implementation NvIosEmbeddedSession
- (void)picker:(PHPickerViewController*)picker didFinishPicking:(NSArray<PHPickerResult*>*)results {
  (void)picker;
  uint32_t pid = self.pickerId;
  nv_mp_export_results(results, ^(NSArray<NSDictionary*>* exported) {
    if (g_on_selection) {
      nv_mp_invoke_c_items(exported, ^(const NvPickedMediaC* items, size_t count) {
        g_on_selection(g_event_user_data, pid, items, count);
      });
    }
  });
}
@end

static NSMutableDictionary<NSNumber*, NvIosEmbeddedSession*>* g_embedded_sessions = nil;
static uint32_t g_next_embedded_id = 1;

void nv_media_picker_apple_pick_media(
    const NvMediaPickerOptionsC* opts,
    NvMediaPickerPickCallback cb,
    void* user_data) {
  if (!opts || !cb) return;
  uint8_t filter = opts->filter;
  uint32_t maxSel = opts->max_selection;
  BOOL ordered = opts->ordered_selection != 0;
  NSMutableArray<NSString*>* preselected = [NSMutableArray arrayWithCapacity:opts->preselected_count];
  for (size_t i = 0; i < opts->preselected_count; i++) {
    if (opts->preselected_asset_ids && opts->preselected_asset_ids[i]) {
      [preselected addObject:[NSString stringWithUTF8String:opts->preselected_asset_ids[i]]];
    }
  }
  dispatch_async(dispatch_get_main_queue(), ^{
    if (!g_active_delegates) g_active_delegates = [NSMutableSet set];
    PHPickerConfiguration* cfg = [[PHPickerConfiguration alloc] init];
    cfg.filter = nv_mp_filter_from_u8(filter);
    cfg.selectionLimit = (NSInteger)maxSel;
    cfg.selection = ordered ? PHPickerConfigurationSelectionOrdered
                            : PHPickerConfigurationSelectionDefault;
    if (preselected.count > 0) cfg.preselectedAssetIdentifiers = preselected;

    PHPickerViewController* vc = [[PHPickerViewController alloc] initWithConfiguration:cfg];
    NvIosModalPickerDelegate* del = [[NvIosModalPickerDelegate alloc] init];
    del.cb = cb;
    del.userData = user_data;
    vc.delegate = del;
    [g_active_delegates addObject:del];

    UIViewController* presenter = nv_mp_top_view_controller();
    if (!presenter) {
      [g_active_delegates removeObject:del];
      cb(user_data, NV_MP_STATUS_INTERNAL, NULL, 0);
      return;
    }
    [presenter presentViewController:vc animated:YES completion:nil];
  });
}

void nv_media_picker_apple_capture_media(
    const NvSystemCaptureOptionsC* opts,
    NvMediaPickerCaptureCallback cb,
    void* user_data) {
  if (!opts || !cb) return;
  uint8_t mode = opts->mode;
  uint8_t facing = opts->facing;
  uint32_t maxDur = opts->max_video_duration_secs;
  dispatch_async(dispatch_get_main_queue(), ^{
    if (![UIImagePickerController isSourceTypeAvailable:UIImagePickerControllerSourceTypeCamera]) {
      cb(user_data, NV_MP_STATUS_UNSUPPORTED, NULL);
      return;
    }
    if (!g_active_delegates) g_active_delegates = [NSMutableSet set];
    UIImagePickerController* vc = [[UIImagePickerController alloc] init];
    vc.sourceType = UIImagePickerControllerSourceTypeCamera;
    if (mode == 2) {
      vc.mediaTypes = @[ UTTypeMovie.identifier ];
      vc.cameraCaptureMode = UIImagePickerControllerCameraCaptureModeVideo;
      if (maxDur > 0) vc.videoMaximumDuration = (NSTimeInterval)maxDur;
    } else {
      vc.mediaTypes = @[ UTTypeImage.identifier ];
      vc.cameraCaptureMode = UIImagePickerControllerCameraCaptureModePhoto;
    }
    if (facing == 2 && [UIImagePickerController isCameraDeviceAvailable:UIImagePickerControllerCameraDeviceFront]) {
      vc.cameraDevice = UIImagePickerControllerCameraDeviceFront;
    } else if (facing == 1 && [UIImagePickerController isCameraDeviceAvailable:UIImagePickerControllerCameraDeviceRear]) {
      vc.cameraDevice = UIImagePickerControllerCameraDeviceRear;
    }
    NvIosCameraCaptureDelegate* del = [[NvIosCameraCaptureDelegate alloc] init];
    del.cb = cb;
    del.userData = user_data;
    vc.delegate = del;
    [g_active_delegates addObject:del];

    UIViewController* presenter = nv_mp_top_view_controller();
    if (!presenter) {
      [g_active_delegates removeObject:del];
      cb(user_data, NV_MP_STATUS_INTERNAL, NULL);
      return;
    }
    [presenter presentViewController:vc animated:YES completion:nil];
  });
}

uint32_t nv_media_picker_apple_open_embedded(
    const NvEmbeddedPickerOptionsC* opts,
    int32_t* out_status) {
  if (!opts) {
    if (out_status) *out_status = NV_MP_STATUS_INVALID_ARG;
    return 0u;
  }
  if (@available(iOS 17.0, *)) {
    __block uint32_t newId = 0u;
    void (^createBlock)(void) = ^{
      if (!g_embedded_sessions) g_embedded_sessions = [NSMutableDictionary dictionary];
      PHPickerConfiguration* cfg = [[PHPickerConfiguration alloc] init];
      cfg.filter = nv_mp_filter_from_u8(opts->filter);
      cfg.selectionLimit = (NSInteger)opts->max_selection;
      if (opts->continuous_selection) {
        cfg.selection = opts->ordered_selection
                            ? PHPickerConfigurationSelectionContinuousAndOrdered
                            : PHPickerConfigurationSelectionContinuous;
      } else {
        cfg.selection = opts->ordered_selection
                            ? PHPickerConfigurationSelectionOrdered
                            : PHPickerConfigurationSelectionDefault;
      }
      cfg.edgesWithoutContentMargins = NSDirectionalRectEdgeAll;
      PHPickerCapabilities disabled = PHPickerCapabilitiesStagingArea;
      if (!opts->show_search_bar) disabled |= PHPickerCapabilitiesSearch;
      if (!opts->show_albums) disabled |= PHPickerCapabilitiesCollectionNavigation;
      cfg.disabledCapabilities = disabled;

      PHPickerViewController* vc = [[PHPickerViewController alloc] initWithConfiguration:cfg];
      NvIosEmbeddedSession* session = [[NvIosEmbeddedSession alloc] init];
      newId = g_next_embedded_id++;
      if (g_next_embedded_id == 0u) g_next_embedded_id = 1u;
      session.pickerId = newId;
      session.controller = vc;
      vc.delegate = session;
      g_embedded_sessions[@(newId)] = session;
    };
    if ([NSThread isMainThread]) {
      createBlock();
    } else {
      dispatch_sync(dispatch_get_main_queue(), createBlock);
    }
    if (out_status) *out_status = NV_MP_STATUS_OK;
    return newId;
  } else {
    if (out_status) *out_status = NV_MP_STATUS_UNSUPPORTED;
    return 0u;
  }
}

int32_t nv_media_picker_apple_update_embedded(
    uint32_t picker_id,
    const NvEmbeddedPickerOptionsC* opts) {
  if (picker_id == 0u || !opts) return NV_MP_STATUS_INVALID_ARG;
  if (@available(iOS 17.0, *)) {
    __block int32_t st = NV_MP_STATUS_NOT_FOUND;
    void (^block)(void) = ^{
      NvIosEmbeddedSession* session = g_embedded_sessions[@(picker_id)];
      if (!session) return;
      PHPickerUpdateConfiguration* upd = [[PHPickerUpdateConfiguration alloc] init];
      upd.selectionLimit = (NSInteger)opts->max_selection;
      upd.edgesWithoutContentMargins = NSDirectionalRectEdgeAll;
      [session.controller updatePickerUsingConfiguration:upd];
      st = NV_MP_STATUS_OK;
    };
    if ([NSThread isMainThread]) block(); else dispatch_sync(dispatch_get_main_queue(), block);
    return st;
  }
  return NV_MP_STATUS_UNSUPPORTED;
}

int32_t nv_media_picker_apple_deselect_items(
    uint32_t picker_id,
    const char* const* asset_ids,
    size_t count) {
  if (picker_id == 0u || !asset_ids || count == 0) return NV_MP_STATUS_INVALID_ARG;
  if (@available(iOS 17.0, *)) {
    NSMutableArray<NSString*>* ids = [NSMutableArray arrayWithCapacity:count];
    for (size_t i = 0; i < count; i++) {
      if (asset_ids[i]) [ids addObject:[NSString stringWithUTF8String:asset_ids[i]]];
    }
    __block int32_t st = NV_MP_STATUS_NOT_FOUND;
    void (^block)(void) = ^{
      NvIosEmbeddedSession* session = g_embedded_sessions[@(picker_id)];
      if (!session) return;
      [session.controller deselectAssetsWithIdentifiers:ids];
      st = NV_MP_STATUS_OK;
    };
    if ([NSThread isMainThread]) block(); else dispatch_sync(dispatch_get_main_queue(), block);
    return st;
  }
  return NV_MP_STATUS_UNSUPPORTED;
}

int32_t nv_media_picker_apple_close_embedded(uint32_t picker_id) {
  if (picker_id == 0u) return NV_MP_STATUS_INVALID_ARG;
  __block int32_t st = NV_MP_STATUS_NOT_FOUND;
  void (^block)(void) = ^{
    NvIosEmbeddedSession* session = g_embedded_sessions[@(picker_id)];
    if (!session) return;
    [session.controller willMoveToParentViewController:nil];
    [session.controller.view removeFromSuperview];
    [session.controller removeFromParentViewController];
    [g_embedded_sessions removeObjectForKey:@(picker_id)];
    st = NV_MP_STATUS_OK;
    if (g_on_closed) g_on_closed(g_event_user_data, picker_id, 0u /* Programmatic */);
  };
  if ([NSThread isMainThread]) block(); else dispatch_sync(dispatch_get_main_queue(), block);
  return st;
}

bool nv_media_picker_apple_attach_view(
    uint32_t picker_id,
    void* host_view,
    float border_radius_dp,
    bool interactive) {
  if (picker_id == 0u || !host_view) return false;
  __block BOOL ok = NO;
  void (^block)(void) = ^{
    NvIosEmbeddedSession* session = g_embedded_sessions[@(picker_id)];
    if (!session) return;
    UIView* container = (__bridge UIView*)host_view;
    UIView* pickerView = session.controller.view;
    if (pickerView.superview != container) {
      [pickerView removeFromSuperview];
      pickerView.frame = container.bounds;
      pickerView.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
      [container addSubview:pickerView];
    }
    container.layer.cornerRadius = (CGFloat)(border_radius_dp > 0.0f ? border_radius_dp : 0.0f);
    container.clipsToBounds = YES;
    container.userInteractionEnabled = interactive ? YES : NO;
    session.attachedHostView = container;
    ok = YES;
  };
  if ([NSThread isMainThread]) block(); else dispatch_sync(dispatch_get_main_queue(), block);
  return ok ? true : false;
}

void nv_media_picker_apple_detach_view(uint32_t picker_id, void* host_view) {
  if (picker_id == 0u || !host_view) return;
  void (^block)(void) = ^{
    NvIosEmbeddedSession* session = g_embedded_sessions[@(picker_id)];
    if (!session) return;
    UIView* container = (__bridge UIView*)host_view;
    if (session.controller.view.superview == container) {
      [session.controller.view removeFromSuperview];
    }
    if (session.attachedHostView == container) session.attachedHostView = nil;
  };
  if ([NSThread isMainThread]) block(); else dispatch_sync(dispatch_get_main_queue(), block);
}

#elif TARGET_OS_OSX

void nv_media_picker_apple_pick_media(
    const NvMediaPickerOptionsC* opts,
    NvMediaPickerPickCallback cb,
    void* user_data) {
  if (!opts || !cb) return;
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
      NvPickedMediaC* arr = limit > 0 ? (NvPickedMediaC*)calloc(limit, sizeof(NvPickedMediaC)) : NULL;
      NSMutableArray<NSString*>* keepAlive = [NSMutableArray arrayWithCapacity:limit * 3];
      for (size_t i = 0; i < limit; i++) {
        NSURL* u = urls[i];
        uint8_t kind = 1;
        NSString* mime = nv_mp_mime_for_url(u, &kind);
        uint32_t w = 0, h = 0;
        if (kind == 1) nv_mp_probe_image_dims(u, &w, &h);
        uint64_t sz = nv_mp_file_size(u);
        NSString* path = u.path ?: @"";
        NSString* aid = path;
        [keepAlive addObject:aid];
        [keepAlive addObject:path];
        [keepAlive addObject:mime];
        arr[i].asset_id = aid.UTF8String;
        arr[i].uri_or_path = path.UTF8String;
        arr[i].mime_type = mime.UTF8String;
        arr[i].kind = kind;
        arr[i].width = w;
        arr[i].height = h;
        arr[i].file_size_bytes = sz;
      }
      cb(user_data, NV_MP_STATUS_OK, arr, limit);
      free(arr);
    };
    if (parent) {
      [panel beginSheetModalForWindow:parent completionHandler:handleResponse];
    } else {
      handleResponse([panel runModal]);
    }
  });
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

void nv_media_picker_apple_detach_view(uint32_t picker_id, void* host_view) {
  (void)picker_id;
  (void)host_view;
}

#else

void nv_media_picker_apple_pick_media(
    const NvMediaPickerOptionsC* opts,
    NvMediaPickerPickCallback cb,
    void* user_data) {
  (void)opts;
  if (cb) cb(user_data, NV_MP_STATUS_UNSUPPORTED, NULL, 0);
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

void nv_media_picker_apple_detach_view(uint32_t picker_id, void* host_view) {
  (void)picker_id;
  (void)host_view;
}

#endif
