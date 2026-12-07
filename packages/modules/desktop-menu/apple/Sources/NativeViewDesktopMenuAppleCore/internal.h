/* Private header shared across `NativeViewDesktopMenuAppleCore` translation units. */
#ifndef NV_DESKTOP_MENU_APPLE_CORE_INTERNAL_H
#define NV_DESKTOP_MENU_APPLE_CORE_INTERNAL_H

#import "nv/desktop_menu/apple/core.h"
#include "../../../cxx/include/nv/desktop_menu/helpers_c.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#import <stdlib.h>
#import <string.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#import <CoreFoundation/CoreFoundation.h>
#endif

#if !__has_feature(objc_arc)
#error "NativeViewDesktopMenuAppleCore requires ARC (-fobjc-arc)"
#endif

#ifdef NV_DESKTOP_MENU_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names and internal C symbols distinct when a host loads
 * both a Rust cdylib (compiled via build.rs) and native Apple host targets in one process. */
#define NvDmAppleItemMeta NvDmAppleRustItemMeta
#define NvDmAppleTarget NvDmAppleRustTarget
#define NvDmAppleOwnedMenu NvDmAppleRustOwnedMenu
#define NvDmAppleOwnedTray NvDmAppleRustOwnedTray
#define NvDmAppleHostState NvDmAppleRustHostState
#define nv_dm_nsstring nv_dm_rs_nsstring
#define nv_dm_emit_nsstring nv_dm_rs_emit_nsstring
#define nv_dm_run_on_main_sync nv_dm_rs_run_on_main_sync
#define nv_dm_primary_screen_height nv_dm_rs_primary_screen_height
#define nv_dm_compute_tray_anchor_on_main nv_dm_rs_compute_tray_anchor_on_main
#define nv_dm_build_menu_on_main nv_dm_rs_build_menu_on_main
#define nv_dm_find_first_item_locked nv_dm_rs_find_first_item_locked
#define nv_dm_state nv_dm_rs_state
#endif

#if TARGET_OS_OSX

@class NvDmAppleHostState;

@interface NvDmAppleItemMeta : NSObject
@property(nonatomic, assign) uint8_t source;
@property(nonatomic, assign) uint32_t targetSurfaceId;
@property(nonatomic, assign) uint32_t itemId;
@property(nonatomic, assign) uint8_t kind;
@property(nonatomic, assign) uint16_t radioGroup;
@property(nonatomic, weak) NSMenu* parentMenu;
@end

@interface NvDmAppleTarget : NSObject
@property(nonatomic, weak) NvDmAppleHostState* hostState;
@property(nonatomic, assign) uint32_t surfaceId;
@property(nonatomic, assign) uint32_t reloadGen;
@property(nonatomic, strong) NSMapTable<NSMenuItem*, NvDmAppleItemMeta*>* itemMeta;
- (instancetype)initWithHostState:(NvDmAppleHostState*)state;
- (void)onMenuItem:(NSMenuItem*)sender;
- (void)onTrayButton:(NSStatusBarButton*)sender;
- (BOOL)dispatchTrayButton:(NSStatusBarButton*)sender
                     event:(NSEvent*)ev
                allowPopup:(BOOL)allowPopup
              wouldPopMenu:(BOOL*)outWouldPopMenu;
@end

@interface NvDmAppleOwnedMenu : NSObject
@property(nonatomic, strong) NSMenu* root;
@property(nonatomic, strong) NSMutableDictionary<NSNumber*, NSMenuItem*>* byId;
@property(nonatomic, strong) NSMutableArray<NSMenuItem*>* registeredItems;
- (void)clearWithTarget:(NvDmAppleTarget*)tgt;
@end

@interface NvDmAppleOwnedTray : NSObject
@property(nonatomic, strong) NSStatusItem* statusItem;
@property(nonatomic, strong) NvDmAppleOwnedMenu* menu;
@property(nonatomic, assign) BOOL menuOnLeftClick;
@property(nonatomic, assign) BOOL hasCustomA11y;
@end

@interface NvDmAppleHostState : NSObject {
 @public
  pthread_mutex_t mu;
  pthread_cond_t cv;
  BOOL alive;
  BOOL applyToNsApp;
  NvDmCCbTracker cbTracker;
  NvDmAppleCallbacks callbacks;
  NvDmAppleTarget* target;
  NvDmAppleOwnedMenu* appMenu;
  NSMutableDictionary<NSNumber*, NvDmAppleOwnedTray*>* trays;
  NSMapTable<NSNumber*, NSWindow*>* boundWindows;
  NSPointerArray* activePopups;
}
- (instancetype)initWithApplyToNsApp:(BOOL)apply callbacks:(NvDmAppleCallbacks)cbs;
- (BOOL)isAlive;
- (void)emitMenuActionSurfaceId:(uint32_t)sid
                      reloadGen:(uint32_t)gen
                         source:(uint8_t)source
                targetSurfaceId:(uint32_t)targetSid
                         itemId:(uint32_t)iid;
- (void)emitContextMenuClosedSurfaceId:(uint32_t)sid
                             reloadGen:(uint32_t)gen
                             requestId:(uint64_t)rid;
- (void)emitTrayActivatedSurfaceId:(uint32_t)sid
                         reloadGen:(uint32_t)gen
                            trayId:(uint32_t)tid
                           trigger:(uint8_t)trigger
                            anchor:(NvDmAppleTrayAnchorRect)anchor;
- (void)emitTrayAvailability:(uint8_t)available;
- (void)popTrayMenuOnMain:(NSMenu*)menu fromButton:(NSStatusBarButton*)btn;
- (void)shutdown;
@end

struct NvDmAppleHost {
  void* retained_state;
};

NSString* nv_dm_nsstring(const uint8_t* ptr, size_t len);
void nv_dm_emit_nsstring(NSString* s, nv_dm_apple_str_cb cb, void* ctx);
void nv_dm_run_on_main_sync(void (^block)(void));
CGFloat nv_dm_primary_screen_height(void);
NvDmAppleTrayAnchorRect nv_dm_compute_tray_anchor_on_main(NSStatusBarButton* btn);
NvDmAppleOwnedMenu* nv_dm_build_menu_on_main(
    const NvDmAppleItem* items,
    size_t count,
    uint8_t source,
    uint32_t target_surface_id,
    NvDmAppleTarget* tgt,
    int32_t* out_status);
NSMenuItem* nv_dm_find_first_item_locked(NvDmAppleHostState* st, uint32_t item_id);
NvDmAppleHostState* nv_dm_state(const NvDmAppleHost* host);

#endif /* TARGET_OS_OSX */

#endif /* NV_DESKTOP_MENU_APPLE_CORE_INTERNAL_H */
