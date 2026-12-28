#import "internal.h"

#import <math.h>
#import <stdlib.h>
#import <string.h>

#ifdef NV_APP_SCENE_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct in Cargo-compiled builds (`[INV:os-module-single-source]`). */
#define NvAsAppleDisplayObserver NvAsAppleRustDisplayObserver
#define NvAsAppleCoreState NvAsAppleRustCoreState
#endif

_Static_assert(sizeof(NvAsAppleCapabilities) == 12u, "AppSceneCapabilities must be 12 bytes");
_Static_assert(sizeof(NvAsAppleDisplayInfo) == 44u, "DisplayInfo must be 44 bytes");

void nv_as_apple_capabilities(NvAsAppleCapabilities* out) {
  if (out == NULL) return;
  memset(out, 0, sizeof(*out));
#if TARGET_OS_OSX
  out->supports_multi_surface = 1u;
  out->supports_accessory_mode = 1u;
  out->supports_anchored_flyout = 1u;
  out->supports_status_item_anchor = 1u;
  out->supports_global_positioning = 1u;
  out->supports_sheet = 1u;
  out->supports_pip = 1u;
  out->supports_backdrop_material = 1u;
  out->supports_app_badge = 1u;
#else
  out->supports_sheet = 1u;
  out->supports_app_badge = 1u;
#endif
}

void nv_as_apple_top_left_to_cocoa_rect(
    float x,
    float y,
    float width,
    float height,
    double primary_height,
    double* out_x,
    double* out_y,
    double* out_w,
    double* out_h) {
  if (out_x != NULL) *out_x = (double)x;
  if (out_y != NULL) *out_y = primary_height - ((double)y + (double)height);
  if (out_w != NULL) *out_w = (double)width;
  if (out_h != NULL) *out_h = (double)height;
}

#if TARGET_OS_OSX

BOOL nv_as_run_on_main_sync(void (^block)(void)) {
  if ([NSThread isMainThread]) {
    block();
    return YES;
  }
  if (NSApp != nil && NSApp.isRunning) {
    dispatch_sync(dispatch_get_main_queue(), block);
    return YES;
  }
  return NO;
}

double nv_as_primary_height_main(void) {
  NSArray<NSScreen*>* screens = [NSScreen screens];
  if (screens.count == 0u) return 0.0;
  return (double)screens[0].frame.size.height;
}

NSVisualEffectMaterial nv_as_vfx_material(uint8_t material) {
  switch (material) {
    case NV_AS_MATERIAL_WINDOW_BACKDROP:
      return NSVisualEffectMaterialSidebar;
    case NV_AS_MATERIAL_POPOVER_VIBRANCY:
    default:
      return NSVisualEffectMaterialPopover;
  }
}

void nv_as_apply_window_behavior(
    NSWindow* win,
    uint8_t follow_active_space,
    uint8_t is_floating_panel) {
  if (win == nil) return;
  NSWindowCollectionBehavior behavior = NSWindowCollectionBehaviorTransient;
  if (follow_active_space != 0u) {
    behavior |= NSWindowCollectionBehaviorCanJoinAllSpaces |
                NSWindowCollectionBehaviorFullScreenAuxiliary;
  } else {
    behavior |= NSWindowCollectionBehaviorMoveToActiveSpace;
  }
  win.collectionBehavior = behavior;
  win.hidesOnDeactivate = NO;
  win.level = is_floating_panel != 0u ? NSPopUpMenuWindowLevel : NSFloatingWindowLevel;
}

NvAsAppleCoreState* nv_as_state(const NativeViewAsAppleCore* core) {
  return core != NULL ? (__bridge NvAsAppleCoreState*)core : nil;
}

static float nv_as_cg_display_scale(CGDirectDisplayID did) {
  CGDisplayModeRef mode = CGDisplayCopyDisplayMode(did);
  if (mode == NULL) return 1.0f;
  const size_t pt_w = CGDisplayModeGetWidth(mode);
  const size_t px_w = CGDisplayModeGetPixelWidth(mode);
  CGDisplayModeRelease(mode);
  if (pt_w > 0u && px_w > 0u) {
    const float ratio = (float)px_w / (float)pt_w;
    if (isfinite(ratio) && ratio >= 0.5f && ratio <= 8.0f) return ratio;
  }
  return 1.0f;
}

static size_t nv_as_collect_displays_cg(NvAsAppleDisplayInfo* out_buf, size_t cap) {
  uint32_t count = 0u;
  if (CGGetActiveDisplayList(0u, NULL, &count) != kCGErrorSuccess || count == 0u) return 0u;
  if (out_buf == NULL || cap == 0u) return (size_t)count;
  const uint32_t stack_cap = 16u;
  CGDirectDisplayID stack_ids[16];
  CGDirectDisplayID* ids = stack_ids;
  if (count > stack_cap) {
    ids = (CGDirectDisplayID*)calloc(count, sizeof(CGDirectDisplayID));
    if (ids == NULL) {
      ids = stack_ids;
      count = stack_cap;
    }
  }
  uint32_t actual = 0u;
  if (CGGetActiveDisplayList(count, ids, &actual) != kCGErrorSuccess) {
    if (ids != stack_ids) free(ids);
    return 0u;
  }
  const size_t n = (size_t)actual < cap ? (size_t)actual : cap;
  for (size_t i = 0u; i < n; ++i) {
    const CGRect b = CGDisplayBounds(ids[i]);
    NvAsAppleDisplayInfo info;
    memset(&info, 0, sizeof(info));
    info.display_id = (uint32_t)ids[i];
    info.bounds_x = (float)b.origin.x;
    info.bounds_y = (float)b.origin.y;
    info.bounds_width = (float)b.size.width;
    info.bounds_height = (float)b.size.height;
    info.work_x = info.bounds_x;
    info.work_y = info.bounds_y;
    info.work_width = info.bounds_width;
    info.work_height = info.bounds_height;
    info.scale_factor = nv_as_cg_display_scale(ids[i]);
    info.is_primary = CGDisplayIsMain(ids[i]) ? 1u : 0u;
    out_buf[i] = info;
  }
  if (ids != stack_ids) free(ids);
  return (size_t)actual;
}

static size_t nv_as_collect_displays_main(NvAsAppleDisplayInfo* out_buf, size_t cap) {
  NSArray<NSScreen*>* screens = [NSScreen screens];
  const size_t total = (size_t)screens.count;
  if (total == 0u || out_buf == NULL || cap == 0u) return total;
  const double primary_h = (double)screens[0].frame.size.height;
  const size_t n = total < cap ? total : cap;
  for (size_t i = 0u; i < n; ++i) {
    NSScreen* scr = screens[i];
    const NSRect frame = scr.frame;
    const NSRect visible = scr.visibleFrame;
    NSNumber* screen_num = scr.deviceDescription[@"NSScreenNumber"];
    NvAsAppleDisplayInfo info;
    memset(&info, 0, sizeof(info));
    info.display_id = screen_num != nil ? screen_num.unsignedIntValue : (uint32_t)(i + 1u);
    info.bounds_x = (float)frame.origin.x;
    info.bounds_y = (float)(primary_h - (frame.origin.y + frame.size.height));
    info.bounds_width = (float)frame.size.width;
    info.bounds_height = (float)frame.size.height;
    info.work_x = (float)visible.origin.x;
    info.work_y = (float)(primary_h - (visible.origin.y + visible.size.height));
    info.work_width = (float)visible.size.width;
    info.work_height = (float)visible.size.height;
    const CGFloat scale = scr.backingScaleFactor;
    info.scale_factor = (scale > 0.0) ? (float)scale : 1.0f;
    info.is_primary = (i == 0u) ? 1u : 0u;
    out_buf[i] = info;
  }
  return total;
}

@interface NvAsAppleDisplayObserver : NSObject
@property(nonatomic, weak) NvAsAppleCoreState* owner;
- (void)onScreenParametersChanged:(NSNotification*)note;
@end

@implementation NvAsAppleDisplayObserver
- (void)onScreenParametersChanged:(NSNotification*)note {
  (void)note;
  NvAsAppleCoreState* st = self.owner;
  if (st != nil) {
    [st emitDisplaysSnapshot];
  }
}
@end

@implementation NvAsAppleCoreState
- (instancetype)init {
  if ((self = [super init])) {
    pthread_mutex_init(&mu, NULL);
    pthread_cond_init(&in_flight_cond, NULL);
    alive = YES;
    in_flight = 0u;
    has_cb_thread = NO;
    presence_gen = 0u;
    badge_gen = 0u;
    memset(&callbacks, 0, sizeof(callbacks));
  }
  return self;
}

- (void)dealloc {
  pthread_cond_destroy(&in_flight_cond);
  pthread_mutex_destroy(&mu);
}

- (BOOL)beginCallback:(NvAsAppleCallbacks*)outCb {
  pthread_mutex_lock(&mu);
  if (!alive) {
    pthread_mutex_unlock(&mu);
    return NO;
  }
  *outCb = callbacks;
  in_flight += 1u;
  cb_thread = pthread_self();
  has_cb_thread = YES;
  pthread_mutex_unlock(&mu);
  return YES;
}

- (void)endCallback {
  pthread_mutex_lock(&mu);
  if (in_flight > 0u) {
    in_flight -= 1u;
  }
  if (in_flight == 0u) {
    has_cb_thread = NO;
    pthread_cond_broadcast(&in_flight_cond);
  }
  pthread_mutex_unlock(&mu);
}

- (void)emitDisplaysSnapshot {
  NvAsAppleCallbacks cb;
  if (![self beginCallback:&cb]) return;
  if (cb.on_displays_changed != NULL) {
    NvAsAppleDisplayInfo stack_buf[16];
    NvAsAppleDisplayInfo* heap_buf = NULL;
    size_t count = nv_as_apple_list_displays(stack_buf, 16u);
    if (count > 16u) {
      heap_buf = (NvAsAppleDisplayInfo*)calloc(count, sizeof(NvAsAppleDisplayInfo));
      if (heap_buf != NULL) {
        const size_t n = nv_as_apple_list_displays(heap_buf, count);
        if (n < count) count = n;
      } else {
        count = 16u;
      }
    }
    const NvAsAppleDisplayInfo* ptr = heap_buf != NULL ? heap_buf : stack_buf;
    cb.on_displays_changed(cb.ctx, ptr, count);
    if (heap_buf != NULL) free(heap_buf);
  }
  [self endCallback];
}

- (void)emitFlyoutDismissed:(uint32_t)surfaceId
                   hasPoint:(BOOL)hasPoint
                          x:(float)x
                          y:(float)y {
  NvAsAppleCallbacks cb;
  if (![self beginCallback:&cb]) return;
  if (cb.on_flyout_dismissed != NULL) {
    cb.on_flyout_dismissed(cb.ctx, surfaceId, hasPoint ? 1u : 0u, x, y);
  }
  [self endCallback];
}
@end

static void nv_as_apply_presence_main(BOOL want_regular) {
  NSApplication* app = [NSApplication sharedApplication];
  const NSApplicationActivationPolicy target =
      want_regular ? NSApplicationActivationPolicyRegular
                   : NSApplicationActivationPolicyAccessory;
  if (app.activationPolicy != target) {
    [app setActivationPolicy:target];
  }
  if (want_regular) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    [app activateIgnoringOtherApps:YES];
#pragma clang diagnostic pop
  }
}

NativeViewAsAppleCore* nv_as_apple_core_create(NvAsAppleCallbacks callbacks) {
  NvAsAppleCoreState* st = [[NvAsAppleCoreState alloc] init];
  st->callbacks = callbacks;
  NvAsAppleDisplayObserver* obs = [[NvAsAppleDisplayObserver alloc] init];
  obs.owner = st;
  st->displayObserver = obs;
  [[NSNotificationCenter defaultCenter]
      addObserver:obs
         selector:@selector(onScreenParametersChanged:)
             name:NSApplicationDidChangeScreenParametersNotification
           object:nil];
  if (callbacks.on_displays_changed != NULL) {
    [st emitDisplaysSnapshot];
  }
  return (NativeViewAsAppleCore*)CFBridgingRetain(st);
}

void nv_as_apple_core_set_callbacks(NativeViewAsAppleCore* core, NvAsAppleCallbacks callbacks) {
  NvAsAppleCoreState* st = nv_as_state(core);
  if (st == nil) return;
  BOOL should_emit = NO;
  pthread_mutex_lock(&st->mu);
  if (st->alive) {
    st->callbacks = callbacks;
    should_emit = (callbacks.on_displays_changed != NULL);
  }
  pthread_mutex_unlock(&st->mu);
  if (should_emit) {
    [st emitDisplaysSnapshot];
  }
}

void nv_as_apple_core_shutdown(NativeViewAsAppleCore* core) {
  NvAsAppleCoreState* st = nv_as_state(core);
  if (st == nil) return;
  NvAsAppleDisplayObserver* obs = nil;
  pthread_mutex_lock(&st->mu);
  st->alive = NO;
  memset(&st->callbacks, 0, sizeof(st->callbacks));
  obs = st->displayObserver;
  st->displayObserver = nil;
  pthread_mutex_unlock(&st->mu);
  nv_as_apple_clear_overlay(st);
  if (obs != nil) {
    [[NSNotificationCenter defaultCenter] removeObserver:obs];
    obs.owner = nil;
  }
  /* Wait for any in-flight callback on another thread to finish before caller frees `ctx`. */
  pthread_mutex_lock(&st->mu);
  while (st->in_flight > 0u &&
         (!st->has_cb_thread || !pthread_equal(st->cb_thread, pthread_self()))) {
    pthread_cond_wait(&st->in_flight_cond, &st->mu);
  }
  pthread_mutex_unlock(&st->mu);
}

void nv_as_apple_core_destroy(NativeViewAsAppleCore* core) {
  if (core == NULL) return;
  nv_as_apple_core_shutdown(core);
  CFBridgingRelease((CFTypeRef)core);
}

int32_t nv_as_apple_set_presence(
    NativeViewAsAppleCore* core,
    uint8_t presence,
    uint8_t has_promoting_window) {
  if (presence != NV_AS_PRESENCE_STANDARD &&
      presence != NV_AS_PRESENCE_ACCESSORY &&
      presence != NV_AS_PRESENCE_ADAPTIVE) {
    return NV_AS_APPLE_INVALID_ARG;
  }
  const BOOL want_regular =
      (presence == NV_AS_PRESENCE_STANDARD) ||
      (presence == NV_AS_PRESENCE_ADAPTIVE && has_promoting_window != 0u);
  NvAsAppleCoreState* st = nv_as_state(core);
  uint64_t gen = 0u;
  if (st != nil) {
    pthread_mutex_lock(&st->mu);
    gen = ++st->presence_gen;
    pthread_mutex_unlock(&st->mu);
  }
  if ([NSThread isMainThread]) {
    nv_as_apply_presence_main(want_regular);
    return NV_AS_APPLE_OK;
  }
  if (NSApp == nil || !NSApp.isRunning) {
    return NV_AS_APPLE_UNSUPPORTED;
  }
  dispatch_async(dispatch_get_main_queue(), ^{
    if (st != nil) {
      pthread_mutex_lock(&st->mu);
      const BOOL current = st->alive && st->presence_gen == gen;
      pthread_mutex_unlock(&st->mu);
      if (!current) return;
    }
    nv_as_apply_presence_main(want_regular);
  });
  return NV_AS_APPLE_OK;
}

uint8_t nv_as_apple_activation_policy(void) {
  __block uint8_t out = 255u;
  (void)nv_as_run_on_main_sync(^{
    NSApplication* app = [NSApplication sharedApplication];
    switch (app.activationPolicy) {
      case NSApplicationActivationPolicyRegular: out = 0u; break;
      case NSApplicationActivationPolicyAccessory: out = 1u; break;
      case NSApplicationActivationPolicyProhibited: out = 2u; break;
      default: out = 255u; break;
    }
  });
  return out;
}

int32_t nv_as_apple_set_badge(
    NativeViewAsAppleCore* core,
    uint8_t has_label,
    const uint8_t* label,
    size_t label_len) {
  if (has_label != 0u && label_len > 0u && label == NULL) return NV_AS_APPLE_INVALID_ARG;
  if (has_label != 0u && label_len > 0u && memchr(label, '\0', label_len) != NULL) {
    return NV_AS_APPLE_INVALID_ARG;
  }
  NSString* text = nil;
  if (has_label != 0u && label_len > 0u) {
    text = [[NSString alloc] initWithBytes:label length:label_len encoding:NSUTF8StringEncoding];
    if (text == nil) return NV_AS_APPLE_INVALID_ARG;
  }
  NvAsAppleCoreState* st = nv_as_state(core);
  uint64_t gen = 0u;
  if (st != nil) {
    pthread_mutex_lock(&st->mu);
    gen = ++st->badge_gen;
    pthread_mutex_unlock(&st->mu);
  }
  if ([NSThread isMainThread]) {
    [NSApplication sharedApplication].dockTile.badgeLabel = text;
    return NV_AS_APPLE_OK;
  }
  if (NSApp == nil || !NSApp.isRunning) {
    return NV_AS_APPLE_UNSUPPORTED;
  }
  dispatch_async(dispatch_get_main_queue(), ^{
    if (st != nil) {
      pthread_mutex_lock(&st->mu);
      const BOOL current = st->alive && st->badge_gen == gen;
      pthread_mutex_unlock(&st->mu);
      if (!current) return;
    }
    [NSApplication sharedApplication].dockTile.badgeLabel = text;
  });
  return NV_AS_APPLE_OK;
}

uint8_t nv_as_apple_get_badge(nv_as_apple_str_cb cb, void* ctx) {
  __block NSString* badge = nil;
  if (!nv_as_run_on_main_sync(^{
        badge = [NSApplication sharedApplication].dockTile.badgeLabel;
      })) {
    return 0u;
  }
  if (badge == nil || badge.length == 0u) return 0u;
  if (cb != NULL) {
    NSData* utf8 = [badge dataUsingEncoding:NSUTF8StringEncoding];
    if (utf8 != nil && utf8.length > 0u) {
      cb(ctx, (const uint8_t*)utf8.bytes, (size_t)utf8.length);
    }
  }
  return 1u;
}

size_t nv_as_apple_list_displays(NvAsAppleDisplayInfo* out_buf, size_t cap) {
  __block size_t total = 0u;
  if (!nv_as_run_on_main_sync(^{
        total = nv_as_collect_displays_main(out_buf, cap);
      })) {
    total = nv_as_collect_displays_cg(out_buf, cap);
  }
  return total;
}

double nv_as_apple_primary_screen_height(void) {
  __block double h = 0.0;
  if (!nv_as_run_on_main_sync(^{
        h = nv_as_primary_height_main();
      })) {
    const CGRect b = CGDisplayBounds(CGMainDisplayID());
    h = (double)b.size.height;
  }
  return h;
}

void nv_as_apple_notify_screen_parameters_changed_for_test(NativeViewAsAppleCore* core) {
  NvAsAppleCoreState* st = nv_as_state(core);
  if (st != nil) {
    [st emitDisplaysSnapshot];
  }
}

void* nv_as_apple_status_item_button_window(void* ns_anchor_obj) {
  if (ns_anchor_obj == NULL) return NULL;
  __block void* win = NULL;
  (void)nv_as_run_on_main_sync(^{
    id obj = (__bridge id)ns_anchor_obj;
    if ([obj isKindOfClass:[NSStatusItem class]]) {
      win = (__bridge void*)((NSStatusItem*)obj).button.window;
    } else if ([obj isKindOfClass:[NSView class]]) {
      win = (__bridge void*)((NSView*)obj).window;
    } else if ([obj isKindOfClass:[NSWindow class]]) {
      win = ns_anchor_obj;
    }
  });
  return win;
}

void* nv_as_apple_status_item_button_view(void* ns_anchor_obj) {
  if (ns_anchor_obj == NULL) return NULL;
  __block void* view = NULL;
  (void)nv_as_run_on_main_sync(^{
    id obj = (__bridge id)ns_anchor_obj;
    if ([obj isKindOfClass:[NSStatusItem class]]) {
      view = (__bridge void*)((NSStatusItem*)obj).button;
    } else if ([obj isKindOfClass:[NSView class]]) {
      view = ns_anchor_obj;
    } else if ([obj isKindOfClass:[NSWindow class]]) {
      view = (__bridge void*)((NSWindow*)obj).contentView;
    }
  });
  return view;
}

#else /* !TARGET_OS_OSX */

struct NativeViewAsAppleCore { uint8_t dummy; };

NativeViewAsAppleCore* nv_as_apple_core_create(NvAsAppleCallbacks callbacks) {
  (void)callbacks;
  return (NativeViewAsAppleCore*)calloc(1u, sizeof(NativeViewAsAppleCore));
}
void nv_as_apple_core_set_callbacks(NativeViewAsAppleCore* core, NvAsAppleCallbacks callbacks) {
  (void)core; (void)callbacks;
}
void nv_as_apple_core_shutdown(NativeViewAsAppleCore* core) { (void)core; }
void nv_as_apple_core_destroy(NativeViewAsAppleCore* core) { free(core); }
int32_t nv_as_apple_set_presence(NativeViewAsAppleCore* c, uint8_t p, uint8_t pr) {
  (void)c; (void)p; (void)pr;
  return NV_AS_APPLE_UNSUPPORTED;
}
uint8_t nv_as_apple_activation_policy(void) { return 255u; }
int32_t nv_as_apple_set_badge(NativeViewAsAppleCore* c, uint8_t h, const uint8_t* l, size_t n) {
  (void)c; (void)h; (void)l; (void)n;
  return NV_AS_APPLE_UNSUPPORTED;
}
uint8_t nv_as_apple_get_badge(nv_as_apple_str_cb cb, void* ctx) {
  (void)cb; (void)ctx;
  return 0u;
}
size_t nv_as_apple_list_displays(NvAsAppleDisplayInfo* b, size_t cap) {
  (void)b; (void)cap;
  return 0u;
}
double nv_as_apple_primary_screen_height(void) { return 0.0; }
void nv_as_apple_notify_screen_parameters_changed_for_test(NativeViewAsAppleCore* c) { (void)c; }
void* nv_as_apple_status_item_button_window(void* s) { (void)s; return NULL; }
void* nv_as_apple_status_item_button_view(void* s) { (void)s; return NULL; }
#endif
