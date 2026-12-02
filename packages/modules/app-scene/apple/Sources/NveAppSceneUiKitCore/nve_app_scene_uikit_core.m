#import "nve_app_scene_uikit_core.h"

#if !__has_feature(objc_arc)
#error "nve_app_scene_uikit_core.m requires Objective-C ARC (-fobjc-arc)"
#endif

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if !TARGET_OS_OSX && !TARGET_OS_WATCH && !TARGET_OS_TV

#import <UIKit/UIKit.h>
#import <UserNotifications/UserNotifications.h>
#import <dispatch/dispatch.h>
#import <stdlib.h>
#import <string.h>

#ifdef NVE_APP_SCENE_UIKIT_RUST_BUILD
#define NveUiKitPresentationDelegate NveUiKitRustPresentationDelegate
#endif

@interface NveUiKitPresentationDelegate
    : NSObject <UIPopoverPresentationControllerDelegate, UISheetPresentationControllerDelegate>
@property(nonatomic, assign) uint32_t surfaceId;
@property(nonatomic, assign) nve_app_scene_uikit_dismiss_cb onDismiss;
@property(nonatomic, assign) void* dismissCtx;
@property(nonatomic, weak) UIViewController* presentedController;
@end

static NSMutableDictionary<NSNumber*, NveUiKitPresentationDelegate*>* nve_uikit_presentations(void) {
  static NSMutableDictionary<NSNumber*, NveUiKitPresentationDelegate*>* s_map = nil;
  static dispatch_once_t s_once;
  dispatch_once(&s_once, ^{
    s_map = [[NSMutableDictionary alloc] init];
  });
  return s_map;
}

@implementation NveUiKitPresentationDelegate

- (UIModalPresentationStyle)adaptivePresentationStyleForPresentationController:
    (UIPresentationController*)controller {
  (void)controller;
  return UIModalPresentationNone;
}

- (void)presentationControllerDidDismiss:(UIPresentationController*)presentationController {
  (void)presentationController;
  uint32_t sid = self.surfaceId;
  nve_app_scene_uikit_dismiss_cb cb = self.onDismiss;
  void* ctx = self.dismissCtx;
  [nve_uikit_presentations() removeObjectForKey:@(sid)];
  if (cb != NULL) {
    cb(ctx, sid);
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
    dispatch_async(dispatch_get_main_queue(), block);
  }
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

static bool nve_uikit_is_pip_supported(void) {
  Class pipClass = NSClassFromString(@"AVPictureInPictureController");
  if (pipClass == Nil) return false;
  SEL sel = NSSelectorFromString(@"isPictureInPictureSupported");
  if (![pipClass respondsToSelector:sel]) return false;
  BOOL (*fn)(id, SEL) = (BOOL (*)(id, SEL))[pipClass methodForSelector:sel];
  return fn != NULL && fn(pipClass, sel);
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

static bool nve_uikit_parse_badge_count(const char* label_utf8, size_t label_len, NSInteger* out) {
  if (label_utf8 == NULL || label_len == 0u) {
    *out = 0;
    return true;
  }
  size_t start = 0u;
  size_t end = label_len;
  while (start < end && (label_utf8[start] == ' ' || label_utf8[start] == '\t')) start += 1u;
  while (end > start && (label_utf8[end - 1u] == ' ' || label_utf8[end - 1u] == '\t')) end -= 1u;
  if (start == end) {
    *out = 0;
    return true;
  }
  uint64_t acc = 0u;
  for (size_t i = start; i < end; ++i) {
    unsigned char ch = (unsigned char)label_utf8[i];
    if (ch < '0' || ch > '9') {
      /* Non-numeric badge strings map to a single indicator dot count (1) on UIKit. */
      *out = 1;
      return true;
    }
    uint64_t digit = (uint64_t)(ch - '0');
    if (acc > (uint64_t)(INT32_MAX - 9) / 10u) {
      acc = (uint64_t)INT32_MAX;
    } else {
      acc = acc * 10u + digit;
    }
  }
  *out = (NSInteger)acc;
  return true;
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
      caps.supports_pip = nve_uikit_is_pip_supported();
      caps.supports_backdrop_material = true;
      caps.supports_app_badge = true;
    }
  });
  *out_caps = caps;
}

int32_t nve_app_scene_uikit_set_badge(const char* label_utf8, size_t label_len) {
  NSInteger count = 0;
  if (!nve_uikit_parse_badge_count(label_utf8, label_len, &count)) {
    return NVE_APP_SCENE_UIKIT_INVALID_ARG;
  }
  nve_uikit_run_on_main_async(^{
    @autoreleasepool {
      if (@available(iOS 16.0, *)) {
        [[UNUserNotificationCenter currentNotificationCenter]
                setBadgeCount:count
            withCompletionHandler:^(NSError* _Nullable error) {
              (void)error;
            }];
      } else {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        [UIApplication sharedApplication].applicationIconBadgeNumber = count;
#pragma clang diagnostic pop
      }
    }
  });
  return NVE_APP_SCENE_UIKIT_OK;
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
      uint32_t next_id = 1u;
      if (app != nil) {
        for (UIScene* scene in app.connectedScenes) {
          if (written >= cap) break;
          if (![scene isKindOfClass:[UIWindowScene class]]) continue;
          UIWindowScene* ws = (UIWindowScene*)scene;
          CGRect bounds = CGRectZero;
#if defined(__IPHONE_26_0) && __IPHONE_OS_VERSION_MAX_ALLOWED >= __IPHONE_26_0
          if (@available(iOS 26.0, *)) {
            bounds = ws.effectiveGeometry.coordinateSpace.bounds;
          } else {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
            bounds = ws.coordinateSpace.bounds;
#pragma clang diagnostic pop
          }
#else
          bounds = ws.coordinateSpace.bounds;
#endif
          CGFloat scale = 2.0;
          UIEdgeInsets safe = UIEdgeInsetsZero;
#if !(defined(TARGET_OS_VISION) && TARGET_OS_VISION)
          if (ws.screen != nil) {
            bounds = ws.screen.bounds;
            if (ws.screen.scale > 0.0) scale = ws.screen.scale;
          }
#endif
          for (UIWindow* w in ws.windows) {
            if (w.isKeyWindow || !w.hidden) {
              safe = w.safeAreaInsets;
              if (w.traitCollection.displayScale > 0.0) {
                scale = w.traitCollection.displayScale;
              }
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
      if (@available(iOS 17.0, *)) {
        UISceneSessionActivationRequest* req =
            [UISceneSessionActivationRequest requestWithRole:UIWindowSceneSessionRoleApplication];
        req.userActivity = activity;
        req.options = opts;
        [app activateSceneSessionForRequest:req
                               errorHandler:^(NSError* _Nonnull error) {
                                 (void)error;
                               }];
      } else {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        [app requestSceneSessionActivation:nil
                              userActivity:activity
                                   options:opts
                              errorHandler:^(NSError* _Nonnull error) {
                                (void)error;
                              }];
#pragma clang diagnostic pop
      }
    }
  });
  return rc;
}

int32_t nve_app_scene_uikit_present_popover(
    uint32_t surface_id,
    NveAppSceneUiKitRect anchor_rect,
    float width,
    float height,
    uint8_t preferred_edge,
    bool transient_dismiss,
    nve_app_scene_uikit_dismiss_cb on_dismiss,
    void* dismiss_ctx) {
  if (surface_id == 0u || width <= 0.0f || height <= 0.0f) {
    return NVE_APP_SCENE_UIKIT_INVALID_ARG;
  }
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
      }
      nve_uikit_presentations()[@(surface_id)] = delegate;
      [presenter presentViewController:content animated:YES completion:nil];
    }
  });
  return rc;
}

int32_t nve_app_scene_uikit_reanchor_popover(
    uint32_t surface_id, NveAppSceneUiKitRect anchor_rect, uint8_t preferred_edge) {
  if (surface_id == 0u) return NVE_APP_SCENE_UIKIT_INVALID_ARG;
  __block int32_t rc = NVE_APP_SCENE_UIKIT_OK;
  nve_uikit_run_on_main_sync(^{
    @autoreleasepool {
      NveUiKitPresentationDelegate* delegate = nve_uikit_presentations()[@(surface_id)];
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
    uint32_t surface_id,
    const char* title_utf8,
    size_t title_len,
    float width,
    float height,
    bool transient_dismiss,
    nve_app_scene_uikit_dismiss_cb on_dismiss,
    void* dismiss_ctx) {
  if (surface_id == 0u || width <= 0.0f || height <= 0.0f) {
    return NVE_APP_SCENE_UIKIT_INVALID_ARG;
  }
  NSString* title = (title_utf8 != NULL && title_len > 0u)
                        ? [[NSString alloc] initWithBytes:title_utf8
                                                   length:title_len
                                                 encoding:NSUTF8StringEncoding]
                        : @"";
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
      delegate.surfaceId = surface_id;
      delegate.onDismiss = on_dismiss;
      delegate.dismissCtx = dismiss_ctx;
      delegate.presentedController = content;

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
      nve_uikit_presentations()[@(surface_id)] = delegate;
      [presenter presentViewController:content animated:YES completion:nil];
    }
  });
  return rc;
}

int32_t nve_app_scene_uikit_dismiss_presented(uint32_t surface_id) {
  if (surface_id == 0u) return NVE_APP_SCENE_UIKIT_INVALID_ARG;
  nve_uikit_run_on_main_async(^{
    @autoreleasepool {
      NSMutableDictionary<NSNumber*, NveUiKitPresentationDelegate*>* map =
          nve_uikit_presentations();
      NveUiKitPresentationDelegate* delegate = map[@(surface_id)];
      if (delegate == nil) return;
      UIViewController* vc = delegate.presentedController;
      [map removeObjectForKey:@(surface_id)];
      if (vc != nil && !vc.isBeingDismissed) {
        [vc dismissViewControllerAnimated:YES completion:nil];
      }
    }
  });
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

void nve_app_scene_uikit_capabilities(NveAppSceneUiKitCapabilities* out_caps) {
  if (out_caps != NULL) memset(out_caps, 0, sizeof(*out_caps));
}
int32_t nve_app_scene_uikit_set_badge(const char* label_utf8, size_t label_len) {
  (void)label_utf8;
  (void)label_len;
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_list_displays(
    NveAppSceneUiKitDisplayInfo* out_buf, size_t cap, size_t* out_count) {
  (void)out_buf;
  (void)cap;
  if (out_count != NULL) *out_count = 0u;
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_request_secondary_scene(
    const char* surface_key_utf8, size_t surface_key_len, uint32_t surface_id) {
  (void)surface_key_utf8;
  (void)surface_key_len;
  (void)surface_id;
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_present_popover(
    uint32_t surface_id, NveAppSceneUiKitRect anchor_rect, float width, float height,
    uint8_t preferred_edge, bool transient_dismiss, nve_app_scene_uikit_dismiss_cb on_dismiss,
    void* dismiss_ctx) {
  (void)surface_id; (void)anchor_rect; (void)width; (void)height;
  (void)preferred_edge; (void)transient_dismiss; (void)on_dismiss; (void)dismiss_ctx;
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_reanchor_popover(
    uint32_t surface_id, NveAppSceneUiKitRect anchor_rect, uint8_t preferred_edge) {
  (void)surface_id; (void)anchor_rect; (void)preferred_edge;
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_present_sheet(
    uint32_t surface_id, const char* title_utf8, size_t title_len, float width, float height,
    bool transient_dismiss, nve_app_scene_uikit_dismiss_cb on_dismiss, void* dismiss_ctx) {
  (void)surface_id; (void)title_utf8; (void)title_len; (void)width; (void)height;
  (void)transient_dismiss; (void)on_dismiss; (void)dismiss_ctx;
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_dismiss_presented(uint32_t surface_id) {
  (void)surface_id;
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nve_app_scene_uikit_focus_surface(uint32_t surface_id) {
  (void)surface_id;
  return NVE_APP_SCENE_UIKIT_UNSUPPORTED;
}

#endif /* !TARGET_OS_OSX && !TARGET_OS_WATCH && !TARGET_OS_TV */
