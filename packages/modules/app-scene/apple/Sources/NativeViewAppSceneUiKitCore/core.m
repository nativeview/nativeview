#import "internal.h"

#if !TARGET_OS_OSX && !TARGET_OS_WATCH && !TARGET_OS_TV

#import <UserNotifications/UserNotifications.h>
#import <stdlib.h>
#import <string.h>

@implementation NvUiKitHostBox
- (instancetype)init {
  self = [super init];
  if (self != nil) {
    lock = OS_UNFAIR_LOCK_INIT;
    destroyed = NO;
    inFlightCallbacks = 0u;
    presentations = [[NSMutableDictionary alloc] init];
  }
  return self;
}
@end

@implementation NvUiKitPresentationDelegate

- (UIModalPresentationStyle)adaptivePresentationStyleForPresentationController:
    (UIPresentationController*)controller {
  (void)controller;
  return UIModalPresentationNone;
}

- (void)presentationControllerDidDismiss:(UIPresentationController*)presentationController {
  (void)presentationController;
  NvUiKitHostBox* box = self.hostBox;
  if (box == nil) return;
  uint32_t sid = self.surfaceId;
  nv_app_scene_uikit_dismiss_cb cb = NULL;
  void* ctx = NULL;
  os_unfair_lock_lock(&box->lock);
  if (!box->destroyed && box->presentations[@(sid)] == self) {
    [box->presentations removeObjectForKey:@(sid)];
    cb = self.onDismiss;
    ctx = self.dismissCtx;
    self.onDismiss = NULL;
    self.dismissCtx = NULL;
    if (cb != NULL) box->inFlightCallbacks += 1u;
  }
  os_unfair_lock_unlock(&box->lock);
  if (cb != NULL) {
    cb(ctx, sid);
    os_unfair_lock_lock(&box->lock);
    if (box->inFlightCallbacks > 0u) box->inFlightCallbacks -= 1u;
    os_unfair_lock_unlock(&box->lock);
  }
}

@end

void nv_uikit_run_on_main_sync(dispatch_block_t block) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_sync(dispatch_get_main_queue(), block);
  }
}

void nv_uikit_run_on_main_async(dispatch_block_t block) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    CFRunLoopRef main_rl = CFRunLoopGetMain();
    if (main_rl != NULL) {
      CFRunLoopPerformBlock(main_rl, kCFRunLoopCommonModes, block);
      CFRunLoopWakeUp(main_rl);
    } else {
      dispatch_async(dispatch_get_main_queue(), block);
    }
  }
}

UIWindowScene* nv_uikit_active_window_scene(void) {
  UIApplication* app = [UIApplication sharedApplication];
  if (app == nil) return nil;
  UIWindowScene* fallback = nil;
  for (UIScene* scene in app.connectedScenes) {
    if (![scene isKindOfClass:[UIWindowScene class]]) continue;
    UIWindowScene* ws = (UIWindowScene*)scene;
    if (ws.activationState == UISceneActivationStateForegroundActive) {
      return ws;
    }
    if (fallback == nil) fallback = ws;
  }
  return fallback;
}

UIViewController* nv_uikit_top_view_controller(void) {
  UIWindowScene* ws = nv_uikit_active_window_scene();
  if (ws == nil) return nil;
  UIWindow* targetWindow = nil;
  for (UIWindow* w in ws.windows) {
    if (w.isKeyWindow) {
      targetWindow = w;
      break;
    }
    if (targetWindow == nil && !w.hidden) {
      targetWindow = w;
    }
  }
  UIViewController* vc = targetWindow.rootViewController;
  while (vc.presentedViewController != nil && !vc.presentedViewController.isBeingDismissed) {
    vc = vc.presentedViewController;
  }
  if (vc.presentedViewController != nil) {
    /* A sibling VC is still mid-dismissal; UIKit refuses nested presentations until complete. */
    return nil;
  }
  return vc;
}

bool nv_uikit_supports_anchored_flyout(void) {
#if defined(TARGET_OS_VISION) && TARGET_OS_VISION
  return true;
#else
  UIUserInterfaceIdiom idiom = [UIDevice currentDevice].userInterfaceIdiom;
  if (idiom == UIUserInterfaceIdiomPad) return true;
#if defined(__IPHONE_14_0) && __IPHONE_OS_VERSION_MAX_ALLOWED >= __IPHONE_14_0
  if (idiom == UIUserInterfaceIdiomMac) return true;
#endif
#if defined(__IPHONE_17_0) && __IPHONE_OS_VERSION_MAX_ALLOWED >= __IPHONE_17_0
  if (@available(iOS 17.0, *)) {
    if (idiom == UIUserInterfaceIdiomVision) return true;
  }
#endif
  return false;
#endif
}

static NSInteger nv_uikit_parse_badge_count(const char* label_utf8, size_t label_len) {
  if (label_utf8 == NULL || label_len == 0u) return 0;
  size_t start = 0u;
  size_t end = label_len;
  while (start < end && (label_utf8[start] == ' ' || label_utf8[start] == '\t')) start += 1u;
  while (end > start && (label_utf8[end - 1u] == ' ' || label_utf8[end - 1u] == '\t')) end -= 1u;
  if (start == end) return 0;
  uint64_t acc = 0u;
  for (size_t i = start; i < end; ++i) {
    unsigned char ch = (unsigned char)label_utf8[i];
    if (ch < '0' || ch > '9') return 1;
    uint64_t digit = (uint64_t)(ch - '0');
    if (acc > (uint64_t)(INT32_MAX - 9) / 10u) {
      acc = (uint64_t)INT32_MAX;
    } else {
      acc = acc * 10u + digit;
    }
  }
  return (NSInteger)acc;
}

NvAppSceneUiKitHost* nv_app_scene_uikit_host_create(void) {
  NvUiKitHostBox* box = [[NvUiKitHostBox alloc] init];
  return (NvAppSceneUiKitHost*)CFBridgingRetain(box);
}

void nv_app_scene_uikit_host_destroy(NvAppSceneUiKitHost* host) {
  if (host == NULL) return;
  NvUiKitHostBox* box = CFBridgingRelease(host);
  NSMutableArray<UIViewController*>* toDismiss = [NSMutableArray array];
  os_unfair_lock_lock(&box->lock);
  box->destroyed = YES;
  for (NvUiKitPresentationDelegate* d in box->presentations.allValues) {
    d.onDismiss = NULL;
    d.dismissCtx = NULL;
    UIViewController* vc = d.presentedController;
    if (vc != nil) [toDismiss addObject:vc];
  }
  [box->presentations removeAllObjects];
  os_unfair_lock_unlock(&box->lock);

  /* Spin-yield only if a dismiss callback on another thread is still executing (never on main). */
  if (![NSThread isMainThread]) {
    for (;;) {
      os_unfair_lock_lock(&box->lock);
      uint32_t live = box->inFlightCallbacks;
      os_unfair_lock_unlock(&box->lock);
      if (live == 0u) break;
      [NSThread sleepForTimeInterval:0.001];
    }
  }

  if (toDismiss.count > 0u) {
    nv_uikit_run_on_main_async(^{
      @autoreleasepool {
        for (UIViewController* vc in toDismiss) {
          vc.presentationController.delegate = nil;
          if (!vc.isBeingDismissed) {
            [vc dismissViewControllerAnimated:NO completion:nil];
          }
        }
      }
    });
  }
}

void nv_app_scene_uikit_capabilities(NvAppSceneUiKitCapabilities* out_caps) {
  if (out_caps == NULL) return;
  memset(out_caps, 0, sizeof(*out_caps));
  __block NvAppSceneUiKitCapabilities caps;
  memset(&caps, 0, sizeof(caps));
  nv_uikit_run_on_main_sync(^{
    @autoreleasepool {
      UIApplication* app = [UIApplication sharedApplication];
      caps.supports_multi_surface = (app != nil && app.supportsMultipleScenes);
      caps.supports_accessory_mode = false;
      caps.supports_anchored_flyout = nv_uikit_supports_anchored_flyout();
      caps.supports_status_item_anchor = false;
      caps.supports_global_positioning = false;
      caps.supports_sheet = true;
      /* Honest: SurfaceRole::PictureInPicture is not hosted on UIKit yet. */
      caps.supports_pip = false;
      caps.supports_backdrop_material = true;
      caps.supports_app_badge = true;
    }
  });
  *out_caps = caps;
}

int32_t nv_app_scene_uikit_set_badge(const char* label_utf8, size_t label_len) {
  NSInteger count = nv_uikit_parse_badge_count(label_utf8, label_len);
  nv_uikit_run_on_main_async(^{
    @autoreleasepool {
      if (@available(iOS 16.0, visionOS 1.0, *)) {
        [[UNUserNotificationCenter currentNotificationCenter]
                setBadgeCount:count
            withCompletionHandler:^(NSError* _Nullable error) {
              (void)error;
            }];
      } else {
#if !(defined(TARGET_OS_VISION) && TARGET_OS_VISION)
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        [UIApplication sharedApplication].applicationIconBadgeNumber = count;
#pragma clang diagnostic pop
#endif
      }
    }
  });
  return NV_APP_SCENE_UIKIT_OK;
}

static CGRect nv_uikit_scene_bounds(UIWindowScene* ws) {
#if (defined(__IPHONE_26_0) && __IPHONE_OS_VERSION_MAX_ALLOWED >= __IPHONE_26_0) || \
    (defined(__VISIONOS_26_0) && __VISION_OS_VERSION_MAX_ALLOWED >= __VISIONOS_26_0)
  if (@available(iOS 26.0, visionOS 26.0, *)) {
    return ws.effectiveGeometry.coordinateSpace.bounds;
  }
#endif
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
  return ws.coordinateSpace.bounds;
#pragma clang diagnostic pop
}

int32_t nv_app_scene_uikit_list_displays(
    NvAppSceneUiKitDisplayInfo* out_buf, size_t cap, size_t* out_count) {
  if (out_count == NULL) return NV_APP_SCENE_UIKIT_INVALID_ARG;
  *out_count = 0u;
  if (cap > 0u && out_buf == NULL) return NV_APP_SCENE_UIKIT_INVALID_ARG;

  __block size_t written = 0u;
  nv_uikit_run_on_main_sync(^{
    @autoreleasepool {
      UIApplication* app = [UIApplication sharedApplication];
      NSMutableSet<NSValue*>* seenScreens = [NSMutableSet set];
      uint32_t next_id = 1u;
      if (app != nil) {
        for (UIScene* scene in app.connectedScenes) {
          if (written >= cap) break;
          if (![scene isKindOfClass:[UIWindowScene class]]) continue;
          UIWindowScene* ws = (UIWindowScene*)scene;
#if !(defined(TARGET_OS_VISION) && TARGET_OS_VISION)
          if (ws.screen != nil) {
            NSValue* key = [NSValue valueWithPointer:(__bridge const void*)ws.screen];
            if ([seenScreens containsObject:key]) continue;
            [seenScreens addObject:key];
          }
#else
          (void)seenScreens;
#endif
          CGRect bounds = nv_uikit_scene_bounds(ws);
          CGFloat scale = 2.0;
          UIEdgeInsets safe = UIEdgeInsetsZero;
#if !(defined(TARGET_OS_VISION) && TARGET_OS_VISION)
          if (ws.screen != nil) {
            if (CGRectIsEmpty(bounds)) bounds = ws.screen.bounds;
            if (ws.screen.scale > 0.0) scale = ws.screen.scale;
          }
#endif
          for (UIWindow* w in ws.windows) {
            if (w.isKeyWindow || !w.hidden) {
              safe = w.safeAreaInsets;
              if (w.traitCollection.displayScale > 0.0) scale = w.traitCollection.displayScale;
              if (w.isKeyWindow) break;
            }
          }
          NvAppSceneUiKitDisplayInfo info;
          memset(&info, 0, sizeof(info));
          info.display_id = next_id;
          info.bounds_x = (float)bounds.origin.x;
          info.bounds_y = (float)bounds.origin.y;
          info.bounds_width = (float)bounds.size.width;
          info.bounds_height = (float)bounds.size.height;
          info.work_x = (float)(bounds.origin.x + safe.left);
          info.work_y = (float)(bounds.origin.y + safe.top);
          CGFloat workW = bounds.size.width - safe.left - safe.right;
          CGFloat workH = bounds.size.height - safe.top - safe.bottom;
          info.work_width = (float)(workW > 0.0 ? workW : bounds.size.width);
          info.work_height = (float)(workH > 0.0 ? workH : bounds.size.height);
          info.scale_factor = (float)scale;
          info.is_primary = (next_id == 1u);
          if (out_buf != NULL) out_buf[written] = info;
          written += 1u;
          next_id += 1u;
        }
      }
#if !(defined(TARGET_OS_VISION) && TARGET_OS_VISION)
      if (written == 0u && cap > 0u) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        UIScreen* mainScreen = [UIScreen mainScreen];
#pragma clang diagnostic pop
        if (mainScreen != nil) {
          CGRect b = mainScreen.bounds;
          NvAppSceneUiKitDisplayInfo info;
          memset(&info, 0, sizeof(info));
          info.display_id = 1u;
          info.bounds_x = (float)b.origin.x;
          info.bounds_y = (float)b.origin.y;
          info.bounds_width = (float)b.size.width;
          info.bounds_height = (float)b.size.height;
          info.work_x = info.bounds_x;
          info.work_y = info.bounds_y;
          info.work_width = info.bounds_width;
          info.work_height = info.bounds_height;
          info.scale_factor = mainScreen.scale > 0.0 ? (float)mainScreen.scale : 2.0f;
          info.is_primary = true;
          if (out_buf != NULL) out_buf[0] = info;
          written = 1u;
        }
      }
#endif
    }
  });
  *out_count = written;
  return NV_APP_SCENE_UIKIT_OK;
}

int32_t nv_app_scene_uikit_request_secondary_scene(
    const char* surface_key_utf8, size_t surface_key_len, uint32_t surface_id) {
  if (surface_key_utf8 == NULL || surface_key_len == 0u || surface_id == 0u) {
    return NV_APP_SCENE_UIKIT_INVALID_ARG;
  }
  NSString* key = [[NSString alloc] initWithBytes:surface_key_utf8
                                           length:surface_key_len
                                         encoding:NSUTF8StringEncoding];
  if (key == nil) return NV_APP_SCENE_UIKIT_INVALID_ARG;

  __block int32_t rc = NV_APP_SCENE_UIKIT_OK;
  nv_uikit_run_on_main_sync(^{
    @autoreleasepool {
      UIApplication* app = [UIApplication sharedApplication];
      if (app == nil || !app.supportsMultipleScenes) {
        rc = NV_APP_SCENE_UIKIT_UNSUPPORTED;
        return;
      }
      NSUserActivity* activity = [[NSUserActivity alloc] initWithActivityType:@"io.github.nativeview.scene"];
      activity.userInfo = @{
        @"nv_surface_key" : key,
        @"nv_surface_id" : @(surface_id),
      };
      UISceneActivationRequestOptions* opts = [[UISceneActivationRequestOptions alloc] init];
      opts.requestingScene = nv_uikit_active_window_scene();
      if (@available(iOS 17.0, visionOS 1.0, *)) {
        UISceneSessionActivationRequest* req =
            [UISceneSessionActivationRequest requestWithRole:UIWindowSceneSessionRoleApplication];
        req.userActivity = activity;
        req.options = opts;
        [app activateSceneSessionForRequest:req
                               errorHandler:^(NSError* _Nonnull error) {
                                 (void)error;
                               }];
      } else {
#if !(defined(TARGET_OS_VISION) && TARGET_OS_VISION)
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        [app requestSceneSessionActivation:nil
                              userActivity:activity
                                   options:opts
                              errorHandler:^(NSError* _Nonnull error) {
                                (void)error;
                              }];
#pragma clang diagnostic pop
#endif
      }
    }
  });
  return rc;
}

#else /* TARGET_OS_OSX || TARGET_OS_WATCH || TARGET_OS_TV */

#include <string.h>

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunused-parameter"

NvAppSceneUiKitHost* nv_app_scene_uikit_host_create(void) { return NULL; }
void nv_app_scene_uikit_host_destroy(NvAppSceneUiKitHost* host) {}
void nv_app_scene_uikit_capabilities(NvAppSceneUiKitCapabilities* out_caps) {
  if (out_caps != NULL) memset(out_caps, 0, sizeof(*out_caps));
}
int32_t nv_app_scene_uikit_set_badge(const char* label_utf8, size_t label_len) {
  return NV_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nv_app_scene_uikit_list_displays(
    NvAppSceneUiKitDisplayInfo* out_buf, size_t cap, size_t* out_count) {
  if (out_count != NULL) *out_count = 0u;
  return NV_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nv_app_scene_uikit_request_secondary_scene(
    const char* surface_key_utf8, size_t surface_key_len, uint32_t surface_id) {
  return NV_APP_SCENE_UIKIT_UNSUPPORTED;
}

#pragma clang diagnostic pop

#endif /* !TARGET_OS_OSX && !TARGET_OS_WATCH && !TARGET_OS_TV */
