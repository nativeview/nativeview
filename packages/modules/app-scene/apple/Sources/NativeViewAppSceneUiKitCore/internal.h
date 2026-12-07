#ifndef NV_APP_SCENE_APPLE_UIKIT_INTERNAL_H
#define NV_APP_SCENE_APPLE_UIKIT_INTERNAL_H

#import "nv/app_scene/apple/uikit_core.h"

#if !__has_feature(objc_arc)
#error "NativeViewAppSceneUiKitCore requires Objective-C ARC (-fobjc-arc)"
#endif

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if !TARGET_OS_OSX && !TARGET_OS_WATCH && !TARGET_OS_TV

#import <CoreFoundation/CoreFoundation.h>
#import <UIKit/UIKit.h>
#import <dispatch/dispatch.h>
#import <os/lock.h>

#ifdef NV_APP_SCENE_UIKIT_RUST_BUILD
#define NvUiKitHostBox NvUiKitRustHostBox
#define NvUiKitPresentationDelegate NvUiKitRustPresentationDelegate
#define nv_uikit_run_on_main_sync nv_uikit_rust_run_on_main_sync
#define nv_uikit_run_on_main_async nv_uikit_rust_run_on_main_async
#define nv_uikit_active_window_scene nv_uikit_rust_active_window_scene
#define nv_uikit_top_view_controller nv_uikit_rust_top_view_controller
#define nv_uikit_supports_anchored_flyout nv_uikit_rust_supports_anchored_flyout
#endif

@class NvUiKitPresentationDelegate;

@interface NvUiKitHostBox : NSObject {
 @public
  os_unfair_lock lock;
  BOOL destroyed;
  uint32_t inFlightCallbacks;
  NSMutableDictionary<NSNumber*, NvUiKitPresentationDelegate*>* presentations;
}
@end

@interface NvUiKitPresentationDelegate
    : NSObject <UIPopoverPresentationControllerDelegate, UISheetPresentationControllerDelegate>
@property(nonatomic, weak) NvUiKitHostBox* hostBox;
@property(nonatomic, assign) uint32_t surfaceId;
@property(nonatomic, assign) nv_app_scene_uikit_dismiss_cb onDismiss;
@property(nonatomic, assign) void* dismissCtx;
@property(nonatomic, weak) UIViewController* presentedController;
@end

void nv_uikit_run_on_main_sync(dispatch_block_t block);
void nv_uikit_run_on_main_async(dispatch_block_t block);
UIWindowScene* nv_uikit_active_window_scene(void);
UIViewController* nv_uikit_top_view_controller(void);
bool nv_uikit_supports_anchored_flyout(void);

#endif /* !TARGET_OS_OSX && !TARGET_OS_WATCH && !TARGET_OS_TV */

#endif /* NV_APP_SCENE_APPLE_UIKIT_INTERNAL_H */
