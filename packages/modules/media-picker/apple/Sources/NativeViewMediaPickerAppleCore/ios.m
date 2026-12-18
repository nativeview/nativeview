#import "internal.h"

#ifdef NV_MEDIA_PICKER_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct in Cargo-compiled builds (`[INV:os-module-single-source]`). */
#define NvIosModalPickerDelegate NvIosRustModalPickerDelegate
#define NvIosCameraCaptureDelegate NvIosRustCameraCaptureDelegate
#define NvIosEmbeddedSession NvIosRustEmbeddedSession
#endif

#if TARGET_OS_IOS
#import <PhotosUI/PhotosUI.h>
#import <UIKit/UIKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

static NSString* nv_mp_temp_dir(void) {
  NSString* dir = [NSTemporaryDirectory() stringByAppendingPathComponent:@"nv_media_picker"];
  [[NSFileManager defaultManager] createDirectoryAtPath:dir
                            withIntermediateDirectories:YES
                                             attributes:nil
                                                  error:nil];
  return dir;
}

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
  while (vc.presentedViewController) vc = vc.presentedViewController;
  return vc;
}

static UIViewController* nv_mp_parent_vc_for_view(UIView* view) {
  UIResponder* r = view.nextResponder;
  while (r) {
    if ([r isKindOfClass:[UIViewController class]]) return (UIViewController*)r;
    r = r.nextResponder;
  }
  return nv_mp_top_view_controller();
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
  for (NSUInteger i = 0; i < results.count; i++) [slots addObject:[NSNull null]];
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
        if ([[NSFileManager defaultManager] copyItemAtURL:url toURL:destUrl error:&copyErr] && !copyErr) {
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

static NSMutableSet<id>* g_active_delegates = nil;

@interface NvIosModalPickerDelegate : NSObject <PHPickerViewControllerDelegate>
@property(nonatomic, assign) NvMediaPickerPickCallback cb;
@property(nonatomic, assign) void* userData;
@end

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
  BOOL wrote = NO;

  NSURL* videoUrl = info[UIImagePickerControllerMediaURL];
  UIImage* image = info[UIImagePickerControllerOriginalImage];
  if (videoUrl) {
    kind = 2;
    mime = @"video/quicktime";
    NSString* name = [NSString stringWithFormat:@"cap_%@.mov", [[NSUUID UUID] UUIDString]];
    outUrl = [NSURL fileURLWithPath:[tempDir stringByAppendingPathComponent:name]];
    NSError* copyErr = nil;
    wrote = [[NSFileManager defaultManager] copyItemAtURL:videoUrl toURL:outUrl error:&copyErr] && !copyErr;
  } else if (image) {
    NSData* jpeg = UIImageJPEGRepresentation(image, 0.92);
    if (jpeg) {
      NSString* name = [NSString stringWithFormat:@"cap_%@.jpg", [[NSUUID UUID] UUIDString]];
      outUrl = [NSURL fileURLWithPath:[tempDir stringByAppendingPathComponent:name]];
      wrote = [jpeg writeToURL:outUrl atomically:YES];
    }
  }

  if (cb && wrote && outUrl) {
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
    cb(ud, (videoUrl || image) ? NV_MP_STATUS_INTERNAL : NV_MP_STATUS_OK, NULL);
  }
  [g_active_delegates removeObject:self];
}
@end

@interface NvIosEmbeddedSession : NSObject <PHPickerViewControllerDelegate>
@property(nonatomic, assign) uint32_t pickerId;
@property(nonatomic, strong) PHPickerViewController* controller;
@property(nonatomic, assign) uintptr_t attachedViewAddr;
@end

@implementation NvIosEmbeddedSession
- (void)picker:(PHPickerViewController*)picker didFinishPicking:(NSArray<PHPickerResult*>*)results {
  (void)picker;
  uint32_t pid = self.pickerId;
  nv_mp_export_results(results, ^(NSArray<NSDictionary*>* exported) {
    NvMediaPickerEventCallbacksSnapshot cbs = nv_mp_snapshot_callbacks();
    if (cbs.on_selection) {
      nv_mp_invoke_c_items(exported, ^(const NvPickedMediaC* items, size_t count) {
        cbs.on_selection(cbs.user_data, pid, items, count);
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
  if (!cb) return;
  if (!opts) {
    cb(user_data, NV_MP_STATUS_INVALID_ARG, NULL, 0);
    return;
  }
  uint8_t filter = opts->filter;
  uint32_t maxSel = opts->max_selection;
  BOOL ordered = opts->ordered_selection != 0;
  NSArray<NSString*>* preselected = nv_mp_copy_c_strings(opts->preselected_asset_ids, opts->preselected_count);
  dispatch_async(dispatch_get_main_queue(), ^{
    if (!g_active_delegates) g_active_delegates = [NSMutableSet set];
    PHPickerConfiguration* cfg = [[PHPickerConfiguration alloc] init];
    cfg.filter = nv_mp_filter_from_u8(filter);
    cfg.selectionLimit = (NSInteger)nv_mp_selection_cap(maxSel);
    cfg.selection = ordered ? PHPickerConfigurationSelectionOrdered : PHPickerConfigurationSelectionDefault;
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
  if (!cb) return;
  if (!opts) {
    cb(user_data, NV_MP_STATUS_INVALID_ARG, NULL);
    return;
  }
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
    NSArray<NSString*>* preselected = nv_mp_copy_c_strings(opts->preselected_asset_ids, opts->preselected_count);
    __block uint32_t newId = 0u;
    void (^createBlock)(void) = ^{
      if (!g_embedded_sessions) g_embedded_sessions = [NSMutableDictionary dictionary];
      PHPickerConfiguration* cfg = [[PHPickerConfiguration alloc] init];
      cfg.filter = nv_mp_filter_from_u8(opts->filter);
      cfg.selectionLimit = (NSInteger)nv_mp_selection_cap(opts->max_selection);
      if (opts->continuous_selection) {
        cfg.selection = opts->ordered_selection
                            ? PHPickerConfigurationSelectionContinuousAndOrdered
                            : PHPickerConfigurationSelectionContinuous;
      } else {
        cfg.selection = opts->ordered_selection
                            ? PHPickerConfigurationSelectionOrdered
                            : PHPickerConfigurationSelectionDefault;
      }
      if (preselected.count > 0) cfg.preselectedAssetIdentifiers = preselected;
      cfg.edgesWithoutContentMargins = NSDirectionalRectEdgeAll;
      PHPickerCapabilities disabled = PHPickerCapabilitiesStagingArea;
      if (!opts->show_search_bar) disabled |= PHPickerCapabilitiesSearch;
      if (!opts->show_albums) disabled |= PHPickerCapabilitiesCollectionNavigation;
      cfg.disabledCapabilities = disabled;

      PHPickerViewController* vc = [[PHPickerViewController alloc] initWithConfiguration:cfg];
      if (opts->accent_color_rgba != 0u) {
        CGFloat r = ((opts->accent_color_rgba >> 24) & 0xFF) / 255.0;
        CGFloat g = ((opts->accent_color_rgba >> 16) & 0xFF) / 255.0;
        CGFloat b = ((opts->accent_color_rgba >> 8) & 0xFF) / 255.0;
        CGFloat a = (opts->accent_color_rgba & 0xFF) / 255.0;
        vc.view.tintColor = [UIColor colorWithRed:r green:g blue:b alpha:a];
      }
      NvIosEmbeddedSession* session = [[NvIosEmbeddedSession alloc] init];
      do {
        newId = g_next_embedded_id++;
        if (g_next_embedded_id == 0u) g_next_embedded_id = 1u;
      } while (g_embedded_sessions[@(newId)] != nil);
      session.pickerId = newId;
      session.controller = vc;
      vc.delegate = session;
      g_embedded_sessions[@(newId)] = session;
    };
    if ([NSThread isMainThread]) createBlock(); else dispatch_sync(dispatch_get_main_queue(), createBlock);
    if (out_status) *out_status = NV_MP_STATUS_OK;
    return newId;
  }
  if (out_status) *out_status = NV_MP_STATUS_UNSUPPORTED;
  return 0u;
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
      upd.selectionLimit = (NSInteger)nv_mp_selection_cap(opts->max_selection);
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
    NSArray<NSString*>* ids = nv_mp_copy_c_strings(asset_ids, count);
    if (ids.count == 0) return NV_MP_STATUS_INVALID_ARG;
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
    session.attachedViewAddr = 0;
    [g_embedded_sessions removeObjectForKey:@(picker_id)];
    st = NV_MP_STATUS_OK;
  };
  if ([NSThread isMainThread]) block(); else dispatch_sync(dispatch_get_main_queue(), block);
  if (st == NV_MP_STATUS_OK) {
    NvMediaPickerEventCallbacksSnapshot cbs = nv_mp_snapshot_callbacks();
    if (cbs.on_closed) {
      dispatch_async(dispatch_get_main_queue(), ^{
        cbs.on_closed(cbs.user_data, picker_id, 0u /* Programmatic */);
      });
    }
  }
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
      [session.controller willMoveToParentViewController:nil];
      [pickerView removeFromSuperview];
      [session.controller removeFromParentViewController];
      UIViewController* parentVc = nv_mp_parent_vc_for_view(container);
      if (parentVc) [parentVc addChildViewController:session.controller];
      pickerView.frame = container.bounds;
      pickerView.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
      [container addSubview:pickerView];
      if (parentVc) [session.controller didMoveToParentViewController:parentVc];
    }
    container.layer.cornerRadius = (CGFloat)(border_radius_dp > 0.0f ? border_radius_dp : 0.0f);
    container.clipsToBounds = YES;
    container.userInteractionEnabled = interactive ? YES : NO;
    session.attachedViewAddr = (uintptr_t)host_view;
    ok = YES;
  };
  if ([NSThread isMainThread]) block(); else dispatch_sync(dispatch_get_main_queue(), block);
  return ok ? true : false;
}

void nv_media_picker_apple_detach_view(uint32_t picker_id, uintptr_t host_view_addr) {
  if (picker_id == 0u || host_view_addr == 0) return;
  void (^block)(void) = ^{
    NvIosEmbeddedSession* session = g_embedded_sessions[@(picker_id)];
    if (!session || session.attachedViewAddr != host_view_addr) return;
    [session.controller willMoveToParentViewController:nil];
    [session.controller.view removeFromSuperview];
    [session.controller removeFromParentViewController];
    session.attachedViewAddr = 0;
  };
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_async(dispatch_get_main_queue(), block);
  }
}
#endif
