#import "internal.h"

#if !TARGET_OS_OSX && !TARGET_OS_WATCH && !TARGET_OS_TV

#import <math.h>

static bool nv_uikit_valid_size(float w, float h) {
  return isfinite(w) && isfinite(h) && w > 0.0f && h > 0.0f;
}

static bool nv_uikit_valid_anchor(NvAppSceneUiKitRect r) {
  return isfinite(r.x) && isfinite(r.y) && isfinite(r.width) && isfinite(r.height) &&
         r.width >= 0.0f && r.height >= 0.0f;
}

static UIPopoverArrowDirection nv_uikit_arrow_direction(uint8_t edge) {
  switch (edge) {
    case NV_APP_SCENE_EDGE_TOP:
      return UIPopoverArrowDirectionDown;
    case NV_APP_SCENE_EDGE_BOTTOM:
      return UIPopoverArrowDirectionUp;
    case NV_APP_SCENE_EDGE_LEFT:
      return UIPopoverArrowDirectionRight;
    case NV_APP_SCENE_EDGE_RIGHT:
      return UIPopoverArrowDirectionLeft;
    case NV_APP_SCENE_EDGE_AUTO:
    default:
      return UIPopoverArrowDirectionAny;
  }
}

int32_t nv_app_scene_uikit_present_popover(
    NvAppSceneUiKitHost* host,
    uint32_t surface_id,
    NvAppSceneUiKitRect anchor_rect,
    float width,
    float height,
    uint8_t preferred_edge,
    bool transient_dismiss,
    nv_app_scene_uikit_dismiss_cb on_dismiss,
    void* dismiss_ctx) {
  if (host == NULL || surface_id == 0u || !nv_uikit_valid_size(width, height) ||
      !nv_uikit_valid_anchor(anchor_rect)) {
    return NV_APP_SCENE_UIKIT_INVALID_ARG;
  }
  NvUiKitHostBox* box = (__bridge NvUiKitHostBox*)host;
  __block int32_t rc = NV_APP_SCENE_UIKIT_OK;
  nv_uikit_run_on_main_sync(^{
    @autoreleasepool {
      if (!nv_uikit_supports_anchored_flyout()) {
        rc = NV_APP_SCENE_UIKIT_UNSUPPORTED;
        return;
      }
      UIViewController* presenter = nv_uikit_top_view_controller();
      if (presenter == nil || presenter.view == nil) {
        rc = NV_APP_SCENE_UIKIT_NOT_FOUND;
        return;
      }
      UIViewController* content = [[UIViewController alloc] init];
      content.modalPresentationStyle = UIModalPresentationPopover;
      content.modalInPresentation = !transient_dismiss;
      content.preferredContentSize = CGSizeMake(width, height);
      content.view.backgroundColor = [UIColor systemBackgroundColor];

      NvUiKitPresentationDelegate* delegate = [[NvUiKitPresentationDelegate alloc] init];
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
        pop.permittedArrowDirections = nv_uikit_arrow_direction(preferred_edge);
      } else {
        content.presentationController.delegate = delegate;
      }

      os_unfair_lock_lock(&box->lock);
      if (box->destroyed) {
        os_unfair_lock_unlock(&box->lock);
        rc = NV_APP_SCENE_UIKIT_UNSUPPORTED;
        return;
      }
      box->presentations[@(surface_id)] = delegate;
      os_unfair_lock_unlock(&box->lock);
      [presenter presentViewController:content animated:YES completion:nil];
    }
  });
  return rc;
}

int32_t nv_app_scene_uikit_reanchor_popover(
    NvAppSceneUiKitHost* host,
    uint32_t surface_id,
    NvAppSceneUiKitRect anchor_rect,
    uint8_t preferred_edge) {
  if (host == NULL || surface_id == 0u || !nv_uikit_valid_anchor(anchor_rect)) {
    return NV_APP_SCENE_UIKIT_INVALID_ARG;
  }
  NvUiKitHostBox* box = (__bridge NvUiKitHostBox*)host;
  __block int32_t rc = NV_APP_SCENE_UIKIT_OK;
  nv_uikit_run_on_main_sync(^{
    @autoreleasepool {
      os_unfair_lock_lock(&box->lock);
      NvUiKitPresentationDelegate* delegate = box->destroyed ? nil : box->presentations[@(surface_id)];
      os_unfair_lock_unlock(&box->lock);
      UIViewController* vc = delegate.presentedController;
      UIPopoverPresentationController* pop = vc.popoverPresentationController;
      if (pop == nil) {
        rc = NV_APP_SCENE_UIKIT_NOT_FOUND;
        return;
      }
      pop.sourceRect =
          CGRectMake(anchor_rect.x, anchor_rect.y, anchor_rect.width, anchor_rect.height);
      pop.permittedArrowDirections = nv_uikit_arrow_direction(preferred_edge);
    }
  });
  return rc;
}

int32_t nv_app_scene_uikit_present_sheet(
    NvAppSceneUiKitHost* host,
    uint32_t surface_id,
    const char* title_utf8,
    size_t title_len,
    float width,
    float height,
    bool transient_dismiss,
    nv_app_scene_uikit_dismiss_cb on_dismiss,
    void* dismiss_ctx) {
  if (host == NULL || surface_id == 0u || !nv_uikit_valid_size(width, height)) {
    return NV_APP_SCENE_UIKIT_INVALID_ARG;
  }
  NSString* title = (title_utf8 != NULL && title_len > 0u)
                        ? [[NSString alloc] initWithBytes:title_utf8
                                                   length:title_len
                                                 encoding:NSUTF8StringEncoding]
                        : @"";
  NvUiKitHostBox* box = (__bridge NvUiKitHostBox*)host;
  __block int32_t rc = NV_APP_SCENE_UIKIT_OK;
  nv_uikit_run_on_main_sync(^{
    @autoreleasepool {
      UIViewController* presenter = nv_uikit_top_view_controller();
      if (presenter == nil) {
        rc = NV_APP_SCENE_UIKIT_NOT_FOUND;
        return;
      }
      UIViewController* content = [[UIViewController alloc] init];
      content.title = title;
      content.modalPresentationStyle = UIModalPresentationPageSheet;
      content.modalInPresentation = !transient_dismiss;
      content.preferredContentSize = CGSizeMake(width, height);
      content.view.backgroundColor = [UIColor systemBackgroundColor];

      NvUiKitPresentationDelegate* delegate = [[NvUiKitPresentationDelegate alloc] init];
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
        rc = NV_APP_SCENE_UIKIT_UNSUPPORTED;
        return;
      }
      box->presentations[@(surface_id)] = delegate;
      os_unfair_lock_unlock(&box->lock);
      [presenter presentViewController:content animated:YES completion:nil];
    }
  });
  return rc;
}

int32_t nv_app_scene_uikit_dismiss_presented(NvAppSceneUiKitHost* host, uint32_t surface_id) {
  if (host == NULL || surface_id == 0u) return NV_APP_SCENE_UIKIT_INVALID_ARG;
  NvUiKitHostBox* box = (__bridge NvUiKitHostBox*)host;
  UIViewController* vc = nil;
  os_unfair_lock_lock(&box->lock);
  NvUiKitPresentationDelegate* delegate = box->presentations[@(surface_id)];
  if (delegate != nil) {
    delegate.onDismiss = NULL;
    delegate.dismissCtx = NULL;
    vc = delegate.presentedController;
    [box->presentations removeObjectForKey:@(surface_id)];
  }
  os_unfair_lock_unlock(&box->lock);
  if (vc != nil) {
    nv_uikit_run_on_main_async(^{
      @autoreleasepool {
        vc.presentationController.delegate = nil;
        if (!vc.isBeingDismissed) {
          [vc dismissViewControllerAnimated:YES completion:nil];
        }
      }
    });
  }
  return NV_APP_SCENE_UIKIT_OK;
}

int32_t nv_app_scene_uikit_focus_surface(uint32_t surface_id) {
  if (surface_id == 0u) return NV_APP_SCENE_UIKIT_INVALID_ARG;
  nv_uikit_run_on_main_async(^{
    @autoreleasepool {
      UIWindowScene* ws = nv_uikit_active_window_scene();
      for (UIWindow* w in ws.windows) {
        if (!w.hidden) {
          [w makeKeyAndVisible];
          break;
        }
      }
    }
  });
  return NV_APP_SCENE_UIKIT_OK;
}

#else /* TARGET_OS_OSX || TARGET_OS_WATCH || TARGET_OS_TV */

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunused-parameter"

int32_t nv_app_scene_uikit_present_popover(
    NvAppSceneUiKitHost* host, uint32_t surface_id, NvAppSceneUiKitRect anchor_rect,
    float width, float height, uint8_t preferred_edge, bool transient_dismiss,
    nv_app_scene_uikit_dismiss_cb on_dismiss, void* dismiss_ctx) {
  return NV_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nv_app_scene_uikit_reanchor_popover(
    NvAppSceneUiKitHost* host, uint32_t surface_id, NvAppSceneUiKitRect anchor_rect,
    uint8_t preferred_edge) {
  return NV_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nv_app_scene_uikit_present_sheet(
    NvAppSceneUiKitHost* host, uint32_t surface_id, const char* title_utf8, size_t title_len,
    float width, float height, bool transient_dismiss, nv_app_scene_uikit_dismiss_cb on_dismiss,
    void* dismiss_ctx) {
  return NV_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nv_app_scene_uikit_dismiss_presented(NvAppSceneUiKitHost* host, uint32_t surface_id) {
  return NV_APP_SCENE_UIKIT_UNSUPPORTED;
}
int32_t nv_app_scene_uikit_focus_surface(uint32_t surface_id) {
  return NV_APP_SCENE_UIKIT_UNSUPPORTED;
}

#pragma clang diagnostic pop

#endif /* !TARGET_OS_OSX && !TARGET_OS_WATCH && !TARGET_OS_TV */
