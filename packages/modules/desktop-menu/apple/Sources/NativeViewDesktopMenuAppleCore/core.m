#import "internal.h"

_Static_assert(sizeof(NvDmAppleCapabilities) == sizeof(NvDmCCapabilities),
               "NvDmAppleCapabilities must match NvDmCCapabilities");
_Static_assert(sizeof(NvDmAppleTrayAnchorRect) == sizeof(NvDmCTrayAnchorRect),
               "NvDmAppleTrayAnchorRect must match NvDmCTrayAnchorRect");
_Static_assert(sizeof(NvDmAppleTrayFrame) == sizeof(NvDmCTrayFrameView),
               "NvDmAppleTrayFrame must match NvDmCTrayFrameView");
_Static_assert(sizeof(NvDmAppleTrayPatch) == sizeof(NvDmCTrayPatchView),
               "NvDmAppleTrayPatch must match NvDmCTrayPatchView");
_Static_assert(sizeof(NvDmAppleItem) == sizeof(NvDmCItemView),
               "NvDmAppleItem must match NvDmCItemView");
_Static_assert(offsetof(NvDmAppleItem, id) == offsetof(NvDmCItemView, id), "id offset");
_Static_assert(offsetof(NvDmAppleItem, parent_id) == offsetof(NvDmCItemView, parent_id),
               "parent_id offset");
_Static_assert(offsetof(NvDmAppleItem, label) == offsetof(NvDmCItemView, label), "label offset");
_Static_assert(offsetof(NvDmAppleItem, accelerator_len) ==
                   offsetof(NvDmCItemView, accelerator_len),
               "accelerator_len offset");

void nv_dm_apple_flip_screen_rect(
    double origin_x,
    double origin_y,
    double width,
    double height,
    double primary_height,
    float* out_x,
    float* out_y,
    float* out_w,
    float* out_h) {
  if (out_x != NULL) *out_x = (float)origin_x;
  if (out_y != NULL) *out_y = (float)(primary_height - (origin_y + height));
  if (out_w != NULL) *out_w = (float)width;
  if (out_h != NULL) *out_h = (float)height;
}

void nv_dm_apple_capabilities(NvDmAppleCapabilities* out) {
  if (out == NULL) return;
  memset(out, 0, sizeof(*out));
#if TARGET_OS_OSX
  out->has_app_menu_bar = 1u;
  out->has_window_menu_bar = 0u;
  out->has_native_context_menu = 1u;
  out->has_system_tray = 1u;
  out->has_tray_title = 1u;
  out->has_tray_anchor_rect = 1u;
  out->has_tray_split_clicks = 1u;
#endif
}

#if TARGET_OS_OSX

NSString* nv_dm_nsstring(const uint8_t* ptr, size_t len) {
  if (ptr == NULL || len == 0u) return @"";
  NSString* s = [[NSString alloc] initWithBytes:ptr length:len encoding:NSUTF8StringEncoding];
  return s != nil ? s : @"";
}

void nv_dm_emit_nsstring(NSString* s, nv_dm_apple_str_cb cb, void* ctx) {
  if (cb == NULL) return;
  if (s == nil || s.length == 0u) {
    static const uint8_t kEmpty[1] = {0u};
    cb(ctx, kEmpty, 0u);
    return;
  }
  NSData* utf8 = [s dataUsingEncoding:NSUTF8StringEncoding];
  if (utf8 == nil || utf8.length == 0u) {
    static const uint8_t kEmpty[1] = {0u};
    cb(ctx, kEmpty, 0u);
    return;
  }
  cb(ctx, (const uint8_t*)utf8.bytes, (size_t)utf8.length);
}

void nv_dm_run_on_main_sync(void (^block)(void)) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_sync(dispatch_get_main_queue(), block);
  }
}

CGFloat nv_dm_primary_screen_height(void) {
  NSArray<NSScreen*>* screens = [NSScreen screens];
  if (screens != nil && screens.count > 0u) {
    return screens.firstObject.frame.size.height;
  }
  NSScreen* main = [NSScreen mainScreen];
  return main != nil ? main.frame.size.height : 0.0;
}

static uint64_t nv_dm_apple_current_tid(void) {
  return (uint64_t)(uintptr_t)pthread_self();
}

@implementation NvDmAppleHostState

- (instancetype)initWithApplyToNsApp:(BOOL)apply callbacks:(NvDmAppleCallbacks)cbs {
  if ((self = [super init])) {
    pthread_mutex_init(&mu, NULL);
    pthread_cond_init(&cv, NULL);
    alive = YES;
    applyToNsApp = apply;
    memset(&cbTracker, 0, sizeof(cbTracker));
    callbacks = cbs;
    target = [[NvDmAppleTarget alloc] initWithHostState:self];
    appMenu = [[NvDmAppleOwnedMenu alloc] init];
    trays = [NSMutableDictionary dictionary];
    boundWindows = [NSMapTable strongToWeakObjectsMapTable];
    activePopups = [NSPointerArray weakObjectsPointerArray];
  }
  return self;
}

- (void)dealloc {
  nv_dm_c_cb_tracker_destroy(&cbTracker);
  pthread_cond_destroy(&cv);
  pthread_mutex_destroy(&mu);
}

- (BOOL)isAlive {
  pthread_mutex_lock(&mu);
  BOOL a = alive;
  pthread_mutex_unlock(&mu);
  return a;
}

- (void)emitMenuActionSurfaceId:(uint32_t)sid
                      reloadGen:(uint32_t)gen
                         source:(uint8_t)source
                targetSurfaceId:(uint32_t)targetSid
                         itemId:(uint32_t)iid {
  uint64_t tid = nv_dm_apple_current_tid();
  pthread_mutex_lock(&mu);
  if (!alive || callbacks.on_menu_action == NULL) {
    pthread_mutex_unlock(&mu);
    return;
  }
  nv_dm_apple_menu_action_cb fn = callbacks.on_menu_action;
  void* ctx = callbacks.ctx;
  nv_dm_c_cb_enter(&cbTracker, tid);
  pthread_mutex_unlock(&mu);

  fn(ctx, sid, gen, source, targetSid, iid);

  pthread_mutex_lock(&mu);
  nv_dm_c_cb_leave(&cbTracker, tid);
  pthread_cond_broadcast(&cv);
  pthread_mutex_unlock(&mu);
}

- (void)emitContextMenuClosedSurfaceId:(uint32_t)sid
                             reloadGen:(uint32_t)gen
                             requestId:(uint64_t)rid {
  uint64_t tid = nv_dm_apple_current_tid();
  pthread_mutex_lock(&mu);
  if (!alive || callbacks.on_context_menu_closed == NULL) {
    pthread_mutex_unlock(&mu);
    return;
  }
  nv_dm_apple_ctx_closed_cb fn = callbacks.on_context_menu_closed;
  void* ctx = callbacks.ctx;
  nv_dm_c_cb_enter(&cbTracker, tid);
  pthread_mutex_unlock(&mu);

  fn(ctx, sid, gen, rid);

  pthread_mutex_lock(&mu);
  nv_dm_c_cb_leave(&cbTracker, tid);
  pthread_cond_broadcast(&cv);
  pthread_mutex_unlock(&mu);
}

- (void)emitTrayActivatedSurfaceId:(uint32_t)sid
                         reloadGen:(uint32_t)gen
                            trayId:(uint32_t)tid
                           trigger:(uint8_t)trigger
                            anchor:(NvDmAppleTrayAnchorRect)anchor {
  uint64_t selfTid = nv_dm_apple_current_tid();
  pthread_mutex_lock(&mu);
  if (!alive || callbacks.on_tray_activated == NULL) {
    pthread_mutex_unlock(&mu);
    return;
  }
  nv_dm_apple_tray_activated_cb fn = callbacks.on_tray_activated;
  void* ctx = callbacks.ctx;
  nv_dm_c_cb_enter(&cbTracker, selfTid);
  pthread_mutex_unlock(&mu);

  fn(ctx, sid, gen, tid, trigger, &anchor);

  pthread_mutex_lock(&mu);
  nv_dm_c_cb_leave(&cbTracker, selfTid);
  pthread_cond_broadcast(&cv);
  pthread_mutex_unlock(&mu);
}

- (void)emitTrayAvailability:(uint8_t)available {
  uint64_t tid = nv_dm_apple_current_tid();
  pthread_mutex_lock(&mu);
  if (!alive || callbacks.on_tray_availability_changed == NULL) {
    pthread_mutex_unlock(&mu);
    return;
  }
  nv_dm_apple_tray_availability_cb fn = callbacks.on_tray_availability_changed;
  void* ctx = callbacks.ctx;
  nv_dm_c_cb_enter(&cbTracker, tid);
  pthread_mutex_unlock(&mu);

  fn(ctx, available);

  pthread_mutex_lock(&mu);
  nv_dm_c_cb_leave(&cbTracker, tid);
  pthread_cond_broadcast(&cv);
  pthread_mutex_unlock(&mu);
}

- (void)popTrayMenuOnMain:(NSMenu*)menu fromButton:(NSStatusBarButton*)btn {
  if (menu == nil || btn == nil) return;
  pthread_mutex_lock(&mu);
  if (!alive) {
    pthread_mutex_unlock(&mu);
    return;
  }
  [activePopups addPointer:(__bridge void*)menu];
  pthread_mutex_unlock(&mu);

  [btn highlight:YES];
  NSPoint loc = NSMakePoint(0.0, [btn isFlipped] ? btn.bounds.size.height : 0.0);
  (void)[menu popUpMenuPositioningItem:nil atLocation:loc inView:btn];
  [btn highlight:NO];

  pthread_mutex_lock(&mu);
  for (NSUInteger i = activePopups.count; i > 0u; --i) {
    void* p = [activePopups pointerAtIndex:i - 1u];
    if (p == NULL || p == (__bridge void*)menu) {
      [activePopups removePointerAtIndex:i - 1u];
    }
  }
  pthread_mutex_unlock(&mu);
}

- (void)shutdown {
  NvDmAppleOwnedMenu* oldAppMenu = nil;
  NSArray<NvDmAppleOwnedTray*>* oldTrays = nil;
  NSMutableArray<NSMenu*>* oldPopups = [NSMutableArray array];
  NvDmAppleTarget* oldTarget = nil;
  BOOL detachNsApp = NO;
  uint64_t selfTid = nv_dm_apple_current_tid();

  pthread_mutex_lock(&mu);
  alive = NO;
  memset(&callbacks, 0, sizeof(callbacks));
  while (cbTracker.in_flight > nv_dm_c_cb_self_depth(&cbTracker, selfTid)) {
    pthread_cond_wait(&cv, &mu);
  }
  detachNsApp = applyToNsApp;
  oldAppMenu = appMenu;
  appMenu = [[NvDmAppleOwnedMenu alloc] init];
  oldTrays = [trays allValues];
  [trays removeAllObjects];
  [boundWindows removeAllObjects];
  oldTarget = target;
  [activePopups compact];
  for (NSUInteger i = 0u; i < activePopups.count; ++i) {
    NSMenu* m = (__bridge NSMenu*)[activePopups pointerAtIndex:i];
    if (m != nil) [oldPopups addObject:m];
  }
  while (activePopups.count > 0u) {
    [activePopups removePointerAtIndex:activePopups.count - 1u];
  }
  pthread_mutex_unlock(&mu);

  BOOL hasWork = (oldAppMenu.root != nil) || (oldTrays.count > 0u) || (oldPopups.count > 0u);
  if (!hasWork) return;

  void (^cleanup)(void) = ^{
    @autoreleasepool {
      for (NSMenu* popup in oldPopups) {
        [popup cancelTrackingWithoutAnimation];
      }
      if (detachNsApp && NSApp != nil && oldAppMenu.root != nil &&
          [NSApp mainMenu] == oldAppMenu.root) {
        [NSApp setMainMenu:nil];
      }
      [oldAppMenu clearWithTarget:oldTarget];
      NSStatusBar* bar = [NSStatusBar systemStatusBar];
      for (NvDmAppleOwnedTray* tray in oldTrays) {
        [tray.menu clearWithTarget:oldTarget];
        if (tray.statusItem != nil) {
          NSStatusBarButton* btn = tray.statusItem.button;
          if (btn != nil) {
            btn.target = nil;
            btn.action = nil;
          }
          tray.statusItem.menu = nil;
          [bar removeStatusItem:tray.statusItem];
          tray.statusItem = nil;
        }
      }
    }
  };

  if ([NSThread isMainThread]) {
    cleanup();
  } else {
    CFRunLoopRef main_rl = CFRunLoopGetMain();
    if (main_rl != NULL) {
      CFRunLoopPerformBlock(main_rl, kCFRunLoopCommonModes, cleanup);
      CFRunLoopWakeUp(main_rl);
    } else {
      dispatch_async(dispatch_get_main_queue(), cleanup);
    }
  }
}

@end

NvDmAppleHostState* nv_dm_state(const NvDmAppleHost* host) {
  if (host == NULL || host->retained_state == NULL) return nil;
  return (__bridge NvDmAppleHostState*)host->retained_state;
}

NvDmAppleHost* nv_dm_apple_host_create(uint8_t apply_to_nsapp, NvDmAppleCallbacks callbacks) {
  @autoreleasepool {
    NvDmAppleHostState* st =
        [[NvDmAppleHostState alloc] initWithApplyToNsApp:(apply_to_nsapp != 0u)
                                                callbacks:callbacks];
    if (st == nil) return NULL;
    NvDmAppleHost* host = (NvDmAppleHost*)calloc(1u, sizeof(NvDmAppleHost));
    if (host == NULL) return NULL;
    host->retained_state = (void*)CFBridgingRetain(st);
    [st emitTrayAvailability:1u];
    return host;
  }
}

void nv_dm_apple_host_set_callbacks(NvDmAppleHost* host, NvDmAppleCallbacks callbacks) {
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return;
  pthread_mutex_lock(&st->mu);
  BOOL should_emit = NO;
  if (st->alive) {
    st->callbacks = callbacks;
    should_emit = (callbacks.on_tray_availability_changed != NULL);
  }
  pthread_mutex_unlock(&st->mu);
  if (should_emit) {
    [st emitTrayAvailability:1u];
  }
}

void nv_dm_apple_host_shutdown(NvDmAppleHost* host) {
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return;
  @autoreleasepool {
    [st shutdown];
  }
}

void nv_dm_apple_host_destroy(NvDmAppleHost* host) {
  if (host == NULL) return;
  @autoreleasepool {
    NvDmAppleHostState* st = (NvDmAppleHostState*)CFBridgingRelease(host->retained_state);
    host->retained_state = NULL;
    free(host);
    [st shutdown];
  }
}

void nv_dm_apple_bind_window(NvDmAppleHost* host, uint32_t surface_id, void* ns_window) {
  if (surface_id == 0u) return;
  NvDmAppleHostState* st = nv_dm_state(host);
  if (st == nil) return;
  @autoreleasepool {
    pthread_mutex_lock(&st->mu);
    if (st->alive) {
      if (ns_window != NULL) {
        [st->boundWindows setObject:(__bridge NSWindow*)ns_window forKey:@(surface_id)];
      } else {
        [st->boundWindows removeObjectForKey:@(surface_id)];
      }
    }
    pthread_mutex_unlock(&st->mu);
  }
}

void nv_dm_apple_unbind_window(NvDmAppleHost* host, uint32_t surface_id) {
  nv_dm_apple_bind_window(host, surface_id, NULL);
}

#else /* !TARGET_OS_OSX (iOS / tvOS / watchOS / visionOS) */

struct NvDmAppleHost {
  uint8_t dummy;
};

NvDmAppleHost* nv_dm_apple_host_create(uint8_t apply_to_nsapp, NvDmAppleCallbacks callbacks) {
  (void)apply_to_nsapp;
  if (callbacks.on_tray_availability_changed != NULL) {
    callbacks.on_tray_availability_changed(callbacks.ctx, 0u);
  }
  return (NvDmAppleHost*)calloc(1u, sizeof(NvDmAppleHost));
}

void nv_dm_apple_host_set_callbacks(NvDmAppleHost* host, NvDmAppleCallbacks callbacks) {
  (void)host;
  if (callbacks.on_tray_availability_changed != NULL) {
    callbacks.on_tray_availability_changed(callbacks.ctx, 0u);
  }
}

void nv_dm_apple_host_shutdown(NvDmAppleHost* host) {
  (void)host;
}

void nv_dm_apple_host_destroy(NvDmAppleHost* host) {
  free(host);
}

void nv_dm_apple_bind_window(NvDmAppleHost* host, uint32_t surface_id, void* ns_window) {
  (void)host;
  (void)surface_id;
  (void)ns_window;
}

void nv_dm_apple_unbind_window(NvDmAppleHost* host, uint32_t surface_id) {
  (void)host;
  (void)surface_id;
}

#endif /* TARGET_OS_OSX */
