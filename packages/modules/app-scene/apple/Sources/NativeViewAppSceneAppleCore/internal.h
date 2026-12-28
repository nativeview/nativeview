/* Private header shared between `core.m` and `flyout.m`. */
#ifndef NV_APP_SCENE_APPLE_CORE_INTERNAL_H
#define NV_APP_SCENE_APPLE_CORE_INTERNAL_H

#import "nv/app_scene/apple/core.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <pthread.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#endif

#if !__has_feature(objc_arc)
#error "NativeViewAppSceneAppleCore requires ARC (-fobjc-arc)"
#endif

#ifdef NV_APP_SCENE_APPLE_RUST_BUILD
#define NvAsDockIndicator NvAsRustDockIndicator
#define NvAsDockOverlay NvAsRustDockOverlay
#define nv_as_apple_clear_overlay nv_as_apple_rs_clear_overlay
#define NvAsAppleDisplayObserver NvAsAppleRustDisplayObserver
#define NvAsAppleCoreState NvAsAppleRustCoreState
#define NvAsAppleFlyoutPanel NvAsAppleRustFlyoutPanel
#define NvAsAppleFlyoutState NvAsAppleRustFlyoutState
#define nv_as_run_on_main_sync nv_as_rs_run_on_main_sync
#define nv_as_primary_height_main nv_as_rs_primary_height_main
#define nv_as_vfx_material nv_as_rs_vfx_material
#define nv_as_apply_window_behavior nv_as_rs_apply_window_behavior
#define nv_as_state nv_as_rs_state
#endif

#if TARGET_OS_OSX

@class NvAsDockOverlay;
@class NvAsAppleCoreState;
@class NvAsAppleDisplayObserver;

@interface NvAsAppleCoreState : NSObject {
 @public
  pthread_mutex_t mu;
  pthread_cond_t in_flight_cond;
  BOOL alive;
  size_t in_flight;
  BOOL has_cb_thread;
  pthread_t cb_thread;
  uint64_t presence_gen;
  uint64_t badge_gen;
  BOOL progressScheduled, progressDirty;
  uint8_t progressVisible, progressBusy, progressFailed, progressPaused, progressPercent;
  NvAsDockOverlay* progressOverlay;
  NvAsAppleCallbacks callbacks;
  NvAsAppleDisplayObserver* displayObserver;
}
- (BOOL)beginCallback:(NvAsAppleCallbacks*)outCb;
- (void)endCallback;
- (void)emitDisplaysSnapshot;
- (void)emitFlyoutDismissed:(uint32_t)surfaceId
                   hasPoint:(BOOL)hasPoint
                          x:(float)x
                          y:(float)y;
@end

void nv_as_apple_clear_overlay(NvAsAppleCoreState* state);
BOOL nv_as_run_on_main_sync(void (^block)(void));
double nv_as_primary_height_main(void);
NSVisualEffectMaterial nv_as_vfx_material(uint8_t material);
void nv_as_apply_window_behavior(NSWindow* win, uint8_t follow_active_space, uint8_t is_floating_panel);
NvAsAppleCoreState* nv_as_state(const NativeViewAsAppleCore* core);

#endif

#endif /* NV_APP_SCENE_APPLE_CORE_INTERNAL_H */
