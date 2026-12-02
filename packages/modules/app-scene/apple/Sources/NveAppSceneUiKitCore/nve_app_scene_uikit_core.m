#import "nve_app_scene_uikit_core.h"

#if !__has_feature(objc_arc)
#error "nve_app_scene_uikit_core.m requires Objective-C ARC (-fobjc-arc)"
#endif

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if !TARGET_OS_OSX && !TARGET_OS_WATCH && !TARGET_OS_TV

#import <CoreFoundation/CoreFoundation.h>
#import <UIKit/UIKit.h>
#import <UserNotifications/UserNotifications.h>
#import <dispatch/dispatch.h>
#import <math.h>
#import <os/lock.h>
#import <stdlib.h>
#import <string.h>

#ifdef NVE_APP_SCENE_UIKIT_RUST_BUILD
#define NveUiKitHostBox NveUiKitRustHostBox
#define NveUiKitPresentationDelegate NveUiKitRustPresentationDelegate
#endif

@class NveUiKitPresentationDelegate;

@interface NveUiKitHostBox : NSObject {
 @public
  os_unfair_lock lock;
  BOOL destroyed;
  uint32_t inFlightCallbacks;
  NSMutableDictionary<NSNumber*, NveUiKitPresentationDelegate*>* presentations;
}
@end

@implementation NveUiKitHostBox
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

@interface NveUiKitPresentationDelegate
    : NSObject <UIPopoverPresentationControllerDelegate, UISheetPresentationControllerDelegate>
@property(nonatomic, weak) NveUiKitHostBox* hostBox;
@property(nonatomic, assign) uint32_t surfaceId;
@property(nonatomic, assign) nve_app_scene_uikit_dismiss_cb onDismiss;
@property(nonatomic, assign) void* dismissCtx;
@property(nonatomic, weak) UIViewController* presentedController;
@end

@implementation NveUiKitPresentationDelegate

- (UIModalPresentationStyle)adaptivePresentationStyleForPresentationController:
    (UIPresentationController*)controller {
  (void)controller;
  return UIModalPresentationNone;
}

- (void)presentationControllerDidDismiss:(UIPresentationController*)presentationController {
  (void)presentationController;
  NveUiKitHostBox* box = self.hostBox;
  if (box == nil) return;
  uint32_t sid = self.surfaceId;
  nve_app_scene_uikit_dismiss_cb cb = NULL;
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

static void nve_uikit_run_on_main_sync(dispatch_block_t block) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_sync(dispatch_get_main_queue(), block);
  }
}

static void nve_uikit_run_on_main_async(dispatch_block_t block) {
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

static bool nve_uikit_valid_size(float w, float h) {
  return isfinite(w) && isfinite(h) && w > 0.0f && h > 0.0f;
}

static bool nve_uikit_valid_anchor(NveAppSceneUiKitRect r) {
  return isfinite(r.x) && isfinite(r.y) && isfinite(r.width) && isfinite(r.height) &&
         r.width >= 0.0f && r.height >= 0.0f;
}

static UIWindowScene* nve_uikit_active_window_scene(void) {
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

static UIViewController* nve_uikit_top_view_controller(void) {
  UIWindowScene* ws = nve_uikit_active_window_scene();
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

static UIPopoverArrowDirection nve_uikit_arrow_direction(uint8_t edge) {
  switch (edge) {
    case NVE_APP_SCENE_EDGE_TOP:
      return UIPopoverArrowDirectionDown;
    case NVE_APP_SCENE_EDGE_BOTTOM:
      return UIPopoverArrowDirectionUp;
    case NVE_APP_SCENE_EDGE_LEFT:
      return UIPopoverArrowDirectionRight;
    case NVE_APP_SCENE_EDGE_RIGHT:
      return UIPopoverArrowDirectionLeft;
    case NVE_APP_SCENE_EDGE_AUTO:
    default:
      return UIPopoverArrowDirectionAny;
  }
}

static bool nve_uikit_supports_anchored_flyout(void) {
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

static NSInteger nve_uikit_parse_badge_count(const char* label_utf8, size_t label_len) {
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

NveAppSceneUiKitHost* nve_app_scene_uikit_host_create(void) {
  NveUiKitHostBox* box = [[NveUiKitHostBox alloc] init];
  return (NveAppSceneUiKitHost*)CFBridgingRetain(box);
}

void nve_app_scene_uikit_host_destroy(NveAppSceneUiKitHost* host) {
  if (host == NULL) return;
  NveUiKitHostBox* box = CFBridgingRelease(host);
  NSMutableArray<UIViewController*>* toDismiss = [NSMutableArray array];
  os_unfair_lock_lock(&box->lock);
  box->destroyed = YES;
  for (NveUiKitPresentationDelegate* d in box->presentations.allValues) {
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
    nve_uikit_run_on_main_async(^{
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

void nve_app_scene_uikit_capabilities(NveAppSceneUiKitCapabilities* out_caps) {
  if (out_caps == NULL) return;
  memset(out_caps, 0, sizeof(*out_caps));
  __block NveAppSceneUiKitCapabilities caps;
  memset(&caps, 0, sizeof(caps));
  nve_uikit_run_on_main_sync(^{
    @autoreleasepool {
      UIApplication* app = [UIApplication sharedApplication];
      caps.supports_multi_surface = (app != nil && app.supportsMultipleScenes);
      caps.supports_accessory_mode = false;
      caps.supports_anchored_flyout = nve_uikit_supports_anchored_flyout();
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

int32_t nve_app_scene_uikit_set_badge(const char* label_utf8, size_t label_len) {
  NSInteger count = nve_uikit_parse_badge_count(label_utf8, label_len);
  nve_uikit_run_on_main_async(^{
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
  return NVE_APP_SCENE_UIKIT_OK;
}

static CGRect nve_uikit_scene_bounds(UIWindowScene* ws) {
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

int32_t nve_app_scene_uikit_list_displays(
    NveAppSceneUiKitDisplayInfo* out_buf, size_t cap, size_t* out_count) {
  if (out_count == NULL) return NVE_APP_SCENE_UIKIT_INVALID_ARG;
  *out_count = 0u;
  if (cap > 0u && out_buf == NULL) return NVE_APP_SCENE_UIKIT_INVALID_ARG;

  __block size_t written = 0u;
  nve_uikit_run_on_main_sync(^{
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
          CGRect bounds = nve_uikit_scene_bounds(ws);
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
          NveAppSceneUiKitDisplayInfo info;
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
          NveAppSceneUiKitDisplayInfo info;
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
  return NVE_APP_SCENE_UIKIT_OK;
}

int32_t nve_app_scene_uikit_request_secondary_scene(
    const char* surface_key_utf8, size_t surface_key_len, uint32_t surface_id) {
  if (surface_key_utf8 == NULL || surface_key_len == 0u || surface_id == 0u) {
    return NVE_APP_SCENE_UIKIT_INVALID_ARG;
  }
  NSString* key = [[NSString alloc] initWithBytes:surface_key_utf8
                                           length:surface_key_len
                                         encoding:NSUTF8StringEncoding];
  if (key == nil) return NVE_APP_SCENE_UIKIT_INVALID_ARG;

  __block int32_t rc = NVE_APP_SCENE_UIKIT_OK;
  nve_uikit_run_on_main_sync(^{
    @autoreleasepool {
      UIApplication* app = [UIApplication sharedApplication];
      if (app == nil || !app.supportsMultipleScenes) {
        rc = NVE_APP_SCENE_UIKIT_UNSUPPORTED;
        return;
      }
      NSUserActivity* activity = [[NSUserActivity alloc] initWithActivityType:@"dev.nve.scene"];
      activity.userInfo = @{
        @"nve_surface_key" : key,
        @"nve_surface_id" : @(surface_id),
      };
      UISceneActivationRequestOptions* opts = [[UISceneActivationRequestOptions alloc] init];
      opts.requestingScene = nve_uikit_active_window_scene();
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

int32_t nve_app_scene_uikit_present_popover(
    NveAppSceneUiKitHost* host,
    uint32_t surface_id,
    NveAppSceneUiKitRect anchor_rect,
    float width,
    float height,
    uint8_t preferred_edge,
    bool transient_dismiss,
    nve_app_scene_uikit_dismiss_cb on_dismiss,
    void* dismiss_ctx) {
  if (host == NULL || surface_id == 0u || !nve_uikit_valid_size(width, height) ||
      !nve_uikit_valid_anchor(anchor_rect)) {
    return NVE_APP_SCENE_UIKIT_INVALID_ARG;
  }
  NveUiKitHostBox* box = (__bridge NveUiKitHostBox*)host;
  __block int32_t rc = NVE_APP_SCENE_UIKIT_OK;
  nve_uikit_run_on_main_sync(^{
    @autoreleasepool {
      if (!nve_uikit_supports_anchored_flyout()) {
        rc = NVE_APP_SCENE_UIKIT_UNSUPPORTED;
        return;
      }
      UIViewController* presenter = nve_uikit_top_view_controller();
      if (presenter == nil || presenter.view == nil) {
        rc = NVE_APP_SCENE_UIKIT_NOT_FOUND;
        return;
      }
      UIViewController* content = [[UIViewController alloc] init];
      content.modalPresentationStyle = UIModalPresentationPopover;
      content.modalInPresentation = !transient_dismiss;
      content.preferredContentSize = CGSizeMake(width, height);
      content.view.backgroundColor = [UIColor systemBackgroundColor];

      NveUiKitPresentationDelegate* delegate = [[NveUiKitPresentationDelegate alloc] init];
      delegate.hostBox = box;
      delegate.surfaceId = surface_id;
      delegate.onDismiss = on_dismiss;
      delegate.dismissCtx = dismiss_ctx;
      delegate.presentedController = content;

      UIPopoverPresentationController* pop = content.popoverPresentationController;
      if (pop != nil) {
        pop.delegate = delegate;
        pop.sourceView = presenter.view;
        pop.sourceRect =
            CGRectMake(anchor_rect.x, anchor_rect.y, anchor_rect.width, anchor_rect.height);
        pop.permittedArrowDirections = nve_uikit_arrow_direction(preferred_edge);
      } else {
        content.presentationController.delegate = delegate;
      }

      os_unfair_lock_lock(&box->lock);
      if (box->destroyed) {
        os_unfair_lock_unlock(&box->lock);
        rc = NVE_APP_SCENE_UIKIT_UNSUPPORTED;
        return;
      }
      box->presentations[@(surface_id)] = delegate;
      os_unfair_lock_unlock(&box->lock);
      [presenter presentViewController:content animated:YES completion:nil];
    }
  });
  return rc;
}

int32_t nve_app_scene_uikit_reanchor_popover(
    NveAppSceneUiKitHost* host,
    uint32_t surface_id,
    NveAppSceneUiKitRect anchor_rect,
    uint8_t preferred_edge) {
  if (host == NULL || surface_id == 0u || !nve_uikit_valid_anchor(anchor_rect)) {
    return NVE_APP_SCENE_UIKIT_INVALID_ARG;
  }
  NveUiKitHostBox* box = (__bridge NveUiKitHostBox*)host;
  __block int32_t rc = NVE_APP_SCENE_UIKIT_OK;
  nve_uikit_run_on_main_sync(^{
    @autoreleasepool {
      os_unfair_lock_lock(&box->lock);
      NveUiKitPresentationDelegate* delegate = box->destroyed ? nil : box->presentations[@(surface_id)];
      os_unfair_lock_unlock(&box->lock);
      UIViewController* vc = delegate.presentedController;
      UIPopoverPresentationController* pop = vc.popoverPresentationController;
      if (pop == nil) {
        rc = NVE_APP_SCENE_UIKIT_NOT_FOUND;
        return;
      }
      pop.sourceRect =
          CGRectMake(anchor_rect.x, anchor_rect.y, anchor_rect.width, anchor_rect.height);
      pop.permittedArrowDirections = nve_uikit_arrow_direction(preferred_edge);
    }
  });
  return rc;
}

int32_t nve_app_scene_uikit_present_sheet(
    NveAppSceneUiKitHost* host,
    uint32_t surface_id,
    const char* title_utf8,
    size_t title_len,
    float width,
    float height,
    bool transient_dismiss,
    nve_app_scene_uikit_dismiss_cb on_dismiss,
    void* dismiss_ctx) {
  if (host == NULL || surface_id == 0u || !nve_uikit_valid_size(width, height)) {
    return NVE_APP_SCENE_UIKIT_INVALID_ARG;
  }
  NSString* title = (title_utf8 != NULL && title_len > 0u)
                        ? [[NSString alloc] initWithBytes:title_utf8
                                                   length:title_len
                                                 encoding:NSUTF8StringEncoding]
                        : @"";
  NveUiKitHostBox* box = (__bridge NveUiKitHostBox*)host;
  __block int32_t rc = NVE_APP_SCENE_UIKIT_OK;
  nve_uikit_run_on_main_sync(^{
    @autoreleasepool {
      UIViewController* presenter = nve_uikit_top_view_controller();
      if (presenter == nil) {
        rc = NVE_APP_SCENE_UIKIT_NOT_FOUND;
        return;
      }
      UIViewController* content = [[UIViewController alloc] init];
      content.title = title;
      content.modalPresentationStyle = UIModalPresentationPageSheet;
      content.modalInPresentation = !transient_dismiss;
      content.preferredContentSize = CGSizeMake(width, height);
      content.view.backgroundColor = [UIColor systemBackgroundColor];

      NveUiKitPresentationDelegate* delegate = [[NveUiKitPresentationDelegate alloc] init];
      delegate.hostBox = box;
      delegate.surfaceId = surface_id;
      delegate.onDismiss = on_dismiss;
      delegate.dismissCtx = dismiss_ctx;
      delegate.presentedController = content;

      content.presentationController.delegate = delegate;
#if !(defined(TARGET_OS_VISION) && TARGET_OS_VISION)
      if (@available(iOS 15.0, *)) {
        UISheetPresentationController* sheet = content.sheetPresentationController;
        if (sheet != nil) {
          sheet.delegate = delegate;
          sheet.detents = @[
            [UISheetPresentationControllerDetent mediumDetent],
            [UISheetPresentationControllerDetent largeDetent],
          ];
          sheet.prefersGrabberVisible = YES;
        }
      }
#endif

      os_unfair_lock_lock(&box->lock);
      if (box->destroyed) {
        os_unfair_lock_unlock(&box->lock);
        rc = NVE_APP_SCENE_UIKIT_UNSUPPORTED;
        return;
      }
      box->presentations[@(surface_id)] = delegate;
      os_unfair_lock_unlock(&box->lock);
      [presenter presentViewController:content animated:YES completion:nil];
    }
  });
  return rc;
}

int32_t nve_app_scene_uikit_dismiss_presented(NveAppSceneUiKitHost* host, uint32_t surface_id) {
  if (host == NULL || surface_id == 0u) return NVE_APP_SCENE_UIKIT_INVALID_ARG;
  NveUiKitHostBox* box = (__bridge NveUiKitHostBox*)host;
  UIViewController* vc = nil;
  os_unfair_lock_lock(&box->lock);
  NveUiKitPresentationDelegate* delegate = box->presentations[@(surface_id)];
  if (delegate != nil) {
    delegate.onDismiss = NULL;
    delegate.dismissCtx = NULL;
    vc = delegate.presentedController;
    [box->presentations removeObjectForKey:@(surface_id)];
  }
  os_unfair_lock_unlock(&box->lock);
  if (vc != nil) {
    nve_uikit_run_on_main_async(^{
      @autoreleasepool {
        vc.presentationController.delegate = nil;
        if (!vc.isBeingDismissed) {
          [vc dismissViewControllerAnimated:YES completion:nil];
        }
      }
    });
  }
  return NVE_APP_SCENE_UIKIT_OK;
}

int32_t nve_app_scene_uikit_focus_surface(uint32_t surface_id) {
  if (surface_id == 0u) return NVE_APP_SCENE_UIKIT_INVALID_ARG;
  nve_uikit_run_on_main_async(^{
    @autoreleasepool {
      UIWindowScene* ws = nve_uikit_active_window_scene();
      for (UIWindow* w in ws.windows) {
        if (!w.hidden) {
          [w makeKeyAndVisible];
          break;
        }
      }
    }
  });
  return NVE_APP_SCENE_UIKIT_OK;
}

#else /* TARGET_OS_OSX || TARGET_OS_WATCH || TARGET_OS_TV */

#include <string.h>

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunused-parameter"

NveAppSceneUiKitHost* nve_app_scene_uikit_host_create(void) { return NULL; }
void nve_app_scene_uikit_host_destroy(NveAppSceneUiKitHost* host) {}
void nve_app_scene_uikit_capabilities(NveAppSceneUiKitCapabilities* out_caps) {
  if (out_caps != NULL) memset(out_caps, 0, sizeof(*out_caps));
}
int32_t nve_app_scene_uikit_set_badge(const char* label_utf8, size_t label_len) {
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_list_displays(
    NveAppSceneUiKitDisplayInfo* out_buf, size_t cap, size_t* out_count) {
  if (out_count != NULL) *out_count = 0u;
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_request_secondary_scene(
    const char* surface_key_utf8, size_t surface_key_len, uint32_t surface_id) {
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_present_popover(
    NveAppSceneUiKitHost* host, uint32_t surface_id, NveAppSceneUiKitRect anchor_rect,
    float width, float height, uint8_t preferred_edge, bool transient_dismiss,
    nve_app_scene_uikit_dismiss_cb on_dismiss, void* dismiss_ctx) {
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_reanchor_popover(
    NveAppSceneUiKitHost* host, uint32_t surface_id, NveAppSceneUiKitRect anchor_rect,
    uint8_t preferred_edge) {
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_present_sheet(
    NveAppSceneUiKitHost* host, uint32_t surface_id, const char* title_utf8, size_t title_len,
    float width, float height, bool transient_dismiss, nve_app_scene_uikit_dismiss_cb on_dismiss,
    void* dismiss_ctx) {
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_dismiss_presented(NveAppSceneUiKitHost* host, uint32_t surface_id) {
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_focus_surface(uint32_t surface_id) {
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}

#pragma clang diagnostic pop

#endif /* !TARGET_OS_OSX && !TARGET_OS_WATCH && !TARGET_OS_TV */
