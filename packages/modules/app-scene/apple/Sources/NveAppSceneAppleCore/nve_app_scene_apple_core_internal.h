/* Private header shared between `nve_app_scene_apple_core.m` and `nve_app_scene_apple_flyout.m`. */
#ifndef NVE_APP_SCENE_APPLE_CORE_INTERNAL_H
#define NVE_APP_SCENE_APPLE_CORE_INTERNAL_H

#import "nve_app_scene_apple_core.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <pthread.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#endif

#if !__has_feature(objc_arc)
#error "NveAppSceneAppleCore requires ARC (-fobjc-arc)"
#endif

#ifdef NVE_APP_SCENE_APPLE_RUST_BUILD
#define NveAsAppleDisplayObserver NveAsAppleRustDisplayObserver
#define NveAsAppleCoreState NveAsAppleRustCoreState
#define NveAsAppleFlyoutPanel NveAsAppleRustFlyoutPanel
#define NveAsAppleFlyoutState NveAsAppleRustFlyoutState
#define nve_as_run_on_main_sync nve_as_rs_run_on_main_sync
#define nve_as_primary_height_main nve_as_rs_primary_height_main
#define nve_as_vfx_material nve_as_rs_vfx_material
#define nve_as_apply_window_behavior nve_as_rs_apply_window_behavior
#define nve_as_state nve_as_rs_state
#endif

#if TARGET_OS_OSX

@class NveAsAppleCoreState;
@class NveAsAppleDisplayObserver;

@interface NveAsAppleCoreState : NSObject {
 @public
  pthread_mutex_t mu;
  pthread_cond_t in_flight_cond;
  BOOL alive;
  size_t in_flight;
  BOOL has_cb_thread;
  pthread_t cb_thread;
  uint64_t presence_gen;
  uint64_t badge_gen;
  NveAsAppleCallbacks callbacks;
  NveAsAppleDisplayObserver* displayObserver;
}
- (BOOL)beginCallback:(NveAsAppleCallbacks*)outCb;
- (void)endCallback;
- (void)emitDisplaysSnapshot;
- (void)emitFlyoutDismissed:(uint32_t)surfaceId
                   hasPoint:(BOOL)hasPoint
                          x:(float)x
                          y:(float)y;
@end

BOOL nve_as_run_on_main_sync(void (^block)(void));
double nve_as_primary_height_main(void);
NSVisualEffectMaterial nve_as_vfx_material(uint8_t material);
void nve_as_apply_window_behavior(NSWindow* win, uint8_t follow_active_space, uint8_t is_floating_panel);
NveAsAppleCoreState* nve_as_state(const NveAsAppleCore* core);

#endif

#endif /* NVE_APP_SCENE_APPLE_CORE_INTERNAL_H */
