#import <nv/host/platform/macos_fast_launch.h>
#include <nv/host/private_api.h>
#import "fast_launch_snapshot.h"

#import <AppKit/AppKit.h>
#import <CoreFoundation/CoreFoundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <QuartzCore/QuartzCore.h>
#import <dispatch/dispatch.h>
#import <objc/runtime.h>
#import <os/lock.h>

#include <ctype.h>
#include <dlfcn.h>
#include <errno.h>
#include <math.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

typedef uint32_t NvCgsConn;
typedef uint32_t NvCgsWin;
typedef void* NvCgsRegion;

enum {
  kNvCgsBackingBuffered = 2,
  kNvCgsOrderOut = 0,
  kNvCgsOrderAbove = 1,
};

typedef struct NvSkyLightApi {
  void* handle;
  NvCgsConn (*main_connection_id)(void);
  int32_t (*new_region_with_rect)(const CGRect*, NvCgsRegion*);
  int32_t (*release_region)(NvCgsRegion);
  int32_t (*new_window)(NvCgsConn, int32_t, float, float, NvCgsRegion, NvCgsWin*);
  int32_t (*set_window_opacity)(NvCgsConn, NvCgsWin, bool);
  int32_t (*set_window_shape)(NvCgsConn, NvCgsWin, float, float, NvCgsRegion);
  int32_t (*order_window)(NvCgsConn, NvCgsWin, int32_t, NvCgsWin);
  int32_t (*disable_update)(NvCgsConn);
  int32_t (*reenable_update)(NvCgsConn);
  int32_t (*release_window)(NvCgsConn, NvCgsWin);
  CGContextRef (*window_context_create)(NvCgsConn, NvCgsWin, CFDictionaryRef);
  int32_t (*flush_content_region)(NvCgsConn, NvCgsWin, NvCgsRegion);
  int32_t (*set_window_resolution)(NvCgsConn, NvCgsWin, double);
  int32_t (*get_window_bounds)(NvCgsConn, NvCgsWin, CGRect*);
  bool loaded;
} NvSkyLightApi;

struct NvMacosFastLaunchState {
  uint64_t start_ns;
  bool trace_enabled;
  bool enabled;
  bool disable_initial_anim;
  bool swizzles_installed;
  NvMacosFastLaunchRect planned;
  NvCgsConn cid;
  NvCgsWin wid;
};

static os_unfair_lock g_lock = OS_UNFAIR_LOCK_INIT;
static NvSkyLightApi g_sl = {0};
static NvMacosFastLaunchState* g_active_handle = NULL;
static NvCgsConn g_orphan_cid = 0u;
static NvCgsWin g_orphan_wid = 0u;
static bool g_atexit_registered = false;

static bool nv_sl_ready(const NvSkyLightApi* sl) {
  return sl->main_connection_id && sl->new_region_with_rect && sl->release_region &&
         sl->new_window && sl->set_window_opacity && sl->order_window && sl->disable_update &&
         sl->reenable_update && sl->release_window && sl->window_context_create &&
         sl->flush_content_region;
}

static bool nv_sl_load_locked(void) {
#if !NV_ALLOW_PRIVATE_APIS
  return false;
#else
  if (!nv_private_apis_allowed()) return false;
  if (g_sl.loaded) return nv_sl_ready(&g_sl);
  g_sl.loaded = true;
  g_sl.handle = dlopen("/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight",
                       RTLD_LAZY | RTLD_LOCAL);
  if (!g_sl.handle) return false;
#define NV_SL_SYM(field, sym) *(void**)(&g_sl.field) = dlsym(g_sl.handle, sym)
  NV_SL_SYM(main_connection_id, "SLSMainConnectionID");
  NV_SL_SYM(new_region_with_rect, "CGSNewRegionWithRect");
  NV_SL_SYM(release_region, "CGSReleaseRegion");
  NV_SL_SYM(new_window, "SLSNewWindow");
  if (!g_sl.new_window) NV_SL_SYM(new_window, "CGSNewWindow");
  NV_SL_SYM(set_window_opacity, "SLSSetWindowOpacity");
  NV_SL_SYM(set_window_shape, "SLSSetWindowShape");
  NV_SL_SYM(order_window, "SLSOrderWindow");
  NV_SL_SYM(disable_update, "SLSDisableUpdate");
  NV_SL_SYM(reenable_update, "SLSReenableUpdate");
  NV_SL_SYM(release_window, "SLSReleaseWindow");
  NV_SL_SYM(window_context_create, "SLWindowContextCreate");
  if (!g_sl.window_context_create) NV_SL_SYM(window_context_create, "CGWindowContextCreate");
  NV_SL_SYM(flush_content_region, "SLSFlushWindowContentRegion");
  NV_SL_SYM(set_window_resolution, "SLSSetWindowResolution");
  NV_SL_SYM(get_window_bounds, "SLSGetWindowBounds");
#undef NV_SL_SYM
  return nv_sl_ready(&g_sl);
#endif
}

static void nv_sl_teardown_window(NvCgsConn cid, NvCgsWin wid) {
  if (cid != 0u && wid != 0u && nv_sl_ready(&g_sl)) {
    (void)g_sl.order_window(cid, wid, kNvCgsOrderOut, 0u);
    (void)g_sl.release_window(cid, wid);
  }
}

static bool nv_env_in(const char* name, const char* a, const char* b, const char* c, const char* d) {
  const char* raw = getenv(name);
  if (!raw || !raw[0]) return false;
  char buf[16];
  size_t n = 0u;
  while (raw[n] != '\0' && n + 1u < sizeof(buf)) { buf[n] = (char)tolower((unsigned char)raw[n]); ++n; }
  if (raw[n] != '\0') return false;
  buf[n] = '\0';
  return strcmp(buf, a) == 0 || strcmp(buf, b) == 0 || strcmp(buf, c) == 0 || strcmp(buf, d) == 0;
}

static bool nv_env_truthy(const char* name) { return nv_env_in(name, "1", "true", "yes", "on"); }
static bool nv_env_falsy(const char* name) { return nv_env_in(name, "0", "false", "no", "off"); }

static void nv_atexit_cleanup(void) {
  os_unfair_lock_lock(&g_lock);
  const NvCgsConn cid = g_orphan_cid;
  const NvCgsWin wid = g_orphan_wid;
  g_orphan_cid = 0u;
  g_orphan_wid = 0u;
  os_unfair_lock_unlock(&g_lock);
  nv_sl_teardown_window(cid, wid);
}

static void nv_trace_line(const NvMacosFastLaunchState* s, const char* label, const char* extra) {
  if (!s || !s->trace_enabled || !label) return;
  const uint64_t now = nv_macos_fast_launch_now_ns();
  const double ms = (double)(now - (s->start_ns ? s->start_ns : now)) / 1000000.0;
  if (extra && extra[0]) fprintf(stderr, "[nv-startup] %s=%.3fms %s\n", label, ms, extra);
  else fprintf(stderr, "[nv-startup] %s=%.3fms\n", label, ms);
}

static _Atomic uint64_t g_snap_tmp_seq = 0u;

/* Phase 2: Guarded AppKit init-deferral swizzles. */
#if NV_ALLOW_PRIVATE_APIS
typedef void (*NvVoidMsgSend)(id, SEL);
typedef BOOL (*NvBoolClassMsgSend)(id, SEL);

static _Atomic bool g_defer_appkit_init = false;
static _Atomic bool g_ui_intelligence_deferred = false;
static _Atomic(IMP) g_orig_ui_intelligence = NULL;
static _Atomic(IMP) g_orig_writing_tools = NULL;
static bool g_swizzles_hooked = false;

static void nv_swizzled_ui_intelligence(id self, SEL _cmd) {
  if (atomic_load_explicit(&g_defer_appkit_init, memory_order_acquire)) {
    atomic_store_explicit(&g_ui_intelligence_deferred, true, memory_order_release);
    return;
  }
  IMP imp = atomic_load_explicit(&g_orig_ui_intelligence, memory_order_acquire);
  if (imp) ((NvVoidMsgSend)imp)(self, _cmd);
}

static BOOL nv_swizzled_writing_tools_available(id self, SEL _cmd) {
  if (atomic_load_explicit(&g_defer_appkit_init, memory_order_acquire)) return NO;
  IMP imp = atomic_load_explicit(&g_orig_writing_tools, memory_order_acquire);
  return imp ? ((NvBoolClassMsgSend)imp)(self, _cmd) : NO;
}
#endif

static bool nv_install_appkit_swizzles(void) {
#if !NV_ALLOW_PRIVATE_APIS
  return false;
#else
  if (!nv_private_apis_allowed()) return false;
  os_unfair_lock_lock(&g_lock);
  atomic_store_explicit(&g_defer_appkit_init, true, memory_order_release);
  if (g_swizzles_hooked) {
    os_unfair_lock_unlock(&g_lock);
    return true;
  }
  bool any = false;
  Method m1 = class_getInstanceMethod([NSApplication class],
                                      sel_registerName("_registerApplicationWithUIIntelligence"));
  if (m1 && method_getNumberOfArguments(m1) == 2u) {
    const char* enc = method_getTypeEncoding(m1);
    if (enc && enc[0] == 'v') {
      IMP orig1 = method_getImplementation(m1);
      if (orig1 && orig1 != (IMP)&nv_swizzled_ui_intelligence) {
        atomic_store_explicit(&g_orig_ui_intelligence, orig1, memory_order_release);
        (void)method_setImplementation(m1, (IMP)&nv_swizzled_ui_intelligence);
        any = true;
      }
    }
  }
  Class wtCls = NSClassFromString(@"NSWritingToolsCoordinator");
  if (wtCls != Nil) {
    Method m2 = class_getClassMethod(wtCls, sel_registerName("isWritingToolsAvailable"));
    if (m2 && method_getNumberOfArguments(m2) == 2u) {
      const char* enc = method_getTypeEncoding(m2);
      if (enc && (enc[0] == 'B' || enc[0] == 'c')) {
        IMP orig2 = method_getImplementation(m2);
        if (orig2 && orig2 != (IMP)&nv_swizzled_writing_tools_available) {
          atomic_store_explicit(&g_orig_writing_tools, orig2, memory_order_release);
          (void)method_setImplementation(m2, (IMP)&nv_swizzled_writing_tools_available);
          any = true;
        }
      }
    }
  }
  g_swizzles_hooked = any;
  os_unfair_lock_unlock(&g_lock);
  return any;
#endif
}

static void nv_activate_app(void) {
  if (@available(macOS 14.0, *)) {
    [NSApp activate];
  } else {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    [NSApp activateIgnoringOtherApps:YES];
#pragma clang diagnostic pop
  }
}

/* Phase 0: Parallel display-mode + Metal prewarm (never touches CFPreferences off-main). */
static void nv_spawn_phase0_prewarm(void) {
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    dispatch_queue_t q = dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0);
    dispatch_async(q, ^{
      CGDirectDisplayID displays[16];
      uint32_t count = 0u;
      if (CGGetOnlineDisplayList(16u, displays, &count) == kCGErrorSuccess) {
        for (uint32_t i = 0u; i < count; ++i) {
          CFArrayRef modes = CGDisplayCopyAllDisplayModes(displays[i], NULL);
          if (modes) CFRelease(modes);
        }
      }
    });
    dispatch_async(q, ^{
      void* mtl = dlopen("/System/Library/Frameworks/Metal.framework/Metal", RTLD_LAZY | RTLD_LOCAL);
      if (!mtl) return;
      typedef void* (*NvMtlCreateDevFn)(void);
      NvMtlCreateDevFn fn = (NvMtlCreateDevFn)dlsym(mtl, "MTLCreateSystemDefaultDevice");
      if (fn) {
        void* raw = fn();
        if (raw) { id dev = (__bridge_transfer id)raw; (void)dev; }
      }
    });
  });
}

uint64_t nv_macos_fast_launch_now_ns(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW); }

double nv_macos_fast_launch_primary_scale(void) {
  CGDisplayModeRef mode = CGDisplayCopyDisplayMode(CGMainDisplayID());
  if (!mode) return 2.0;
  const size_t pt_w = CGDisplayModeGetWidth(mode);
  const size_t px_w = CGDisplayModeGetPixelWidth(mode);
  CGDisplayModeRelease(mode);
  if (!pt_w || !px_w) return 2.0;
  const double scale = (double)px_w / (double)pt_w;
  return (isfinite(scale) && scale >= 0.5 && scale <= 8.0) ? scale : 2.0;
}

bool nv_macos_fast_launch_resolve_dark(uint8_t theme) {
  if (theme == NV_MACOS_FAST_LAUNCH_THEME_DARK) return true;
  if (theme == NV_MACOS_FAST_LAUNCH_THEME_LIGHT) return false;
  const char* env = getenv("NV_COLOR_SCHEME");
  if (env && env[0]) {
    if (strcasecmp(env, "dark") == 0) return true;
    if (strcasecmp(env, "light") == 0) return false;
  }
  bool dark = false;
  CFPropertyListRef val =
      CFPreferencesCopyAppValue(CFSTR("AppleInterfaceStyle"), kCFPreferencesAnyApplication);
  if (val) {
    if (CFGetTypeID(val) == CFStringGetTypeID()) {
      dark = CFStringCompare((CFStringRef)val, CFSTR("Dark"), kCFCompareCaseInsensitive) ==
             kCFCompareEqualTo;
    }
    CFRelease(val);
  }
  return dark;
}

NvMacosFastLaunchHandle nv_macos_fast_launch_begin(const NvMacosFastLaunchConfig* config) {
  NvMacosFastLaunchState* s = (NvMacosFastLaunchState*)calloc(1u, sizeof(NvMacosFastLaunchState));
  if (!s) return NULL;
  s->start_ns = (config && config->process_start_ns) ? config->process_start_ns
                                                     : nv_macos_fast_launch_now_ns();
  s->trace_enabled = nv_env_truthy("NV_TRACE_STARTUP");
  const bool disabled = nv_env_truthy("NV_DISABLE_FAST_LAUNCH") || nv_env_falsy("NV_FAST_LAUNCH") ||
                        !config || config->disable_fast_launch != 0u || config->headless != 0u;
  s->enabled = !disabled;
  s->disable_initial_anim = s->enabled;

  os_unfair_lock_lock(&g_lock);
  g_active_handle = s;
  if (!g_atexit_registered) { atexit(nv_atexit_cleanup); g_atexit_registered = true; }
  os_unfair_lock_unlock(&g_lock);

  if (!s->enabled) { nv_trace_line(s, "fast_launch_disabled", NULL); return s; }
  nv_spawn_phase0_prewarm();
  if (nv_private_apis_allowed()) s->swizzles_installed = nv_install_appkit_swizzles();

  const double scale = nv_macos_fast_launch_primary_scale();
  const bool dark = nv_macos_fast_launch_resolve_dark(config->theme);
  const uint8_t* pixels = NULL;
  uint32_t px_w = 0u, px_h = 0u, bpr = 0u;
  uint8_t pix_fmt = NV_MACOS_FAST_LAUNCH_PIXELS_BGRA8_PREMUL;
  NvMappedSnapshot disk_snap = {0};
  bool snap_hit = false;
  double titlebar_h = nv_default_titlebar_height();

  if (config->initial_pixels && config->initial_pixels_w > 0u &&
      config->initial_pixels_w <= kNvSnapMaxDim && config->initial_pixels_h > 0u &&
      config->initial_pixels_h <= kNvSnapMaxDim &&
      (uint64_t)config->initial_pixels_bpr >= (uint64_t)config->initial_pixels_w * 4ULL &&
      (uint64_t)config->initial_pixels_bpr * (uint64_t)config->initial_pixels_h <=
          kNvSnapMaxPixelsBytes) {
    pixels = config->initial_pixels;
    px_w = config->initial_pixels_w;
    px_h = config->initial_pixels_h;
    bpr = config->initial_pixels_bpr;
    if (config->initial_pixel_format != NV_MACOS_FAST_LAUNCH_PIXELS_NONE) pix_fmt = config->initial_pixel_format;
    snap_hit = true;
  } else if (nv_load_snapshot((const char*)config->frame0_path, config, scale, dark, &disk_snap)) {
    pixels = (const uint8_t*)disk_snap.mapping + sizeof(NvSnapshotHeader);
    px_w = disk_snap.header.px_w;
    px_h = disk_snap.header.px_h;
    bpr = disk_snap.header.bytes_per_row;
    if (disk_snap.header.pixel_format != NV_MACOS_FAST_LAUNCH_PIXELS_NONE) pix_fmt = disk_snap.header.pixel_format;
    if (disk_snap.header.titlebar_h >= 16.0f && disk_snap.header.titlebar_h <= 64.0f) {
      titlebar_h = (double)disk_snap.header.titlebar_h;
    }
    snap_hit = true;
  }

  const CGRect disp = CGDisplayBounds(CGMainDisplayID());
  const double content_w = (double)(config->content_width > 0 ? config->content_width : 640);
  const double content_h = (double)(config->content_height > 0 ? config->content_height : 420);
  const double frame_w = content_w, frame_h = content_h + titlebar_h;
  const double disp_w = disp.size.width > 0.0 ? disp.size.width : 1440.0;
  const double disp_h = disp.size.height > 0.0 ? disp.size.height : 900.0;
  const double frame_x = floor(fmax(0.0, (disp_w - frame_w) * 0.5));
  const double frame_y_top = floor(fmax(38.0, (disp_h - frame_h) * 0.5));
  const double cocoa_y = disp_h - (frame_y_top + frame_h);

  s->planned = (NvMacosFastLaunchRect){
      .content_x = frame_x, .content_y = cocoa_y, .content_w = content_w, .content_h = content_h,
      .frame_x = frame_x, .frame_y = cocoa_y, .frame_w = frame_w, .frame_h = frame_h,
      .skylight_x = frame_x, .skylight_y = frame_y_top, .titlebar_h = titlebar_h,
      .display_scale = scale, .valid = 1u, .skylight_active = 0u,
      .snapshot_hit = snap_hit ? 1u : 0u, .dark_mode = dark ? 1u : 0u,
  };

  if (!nv_private_apis_allowed()) {
    nv_unmap_snapshot(&disk_snap);
    nv_trace_line(s, "skylight_disabled", NULL);
    return s;
  }
  os_unfair_lock_lock(&g_lock);
  const bool sl_ok = nv_sl_load_locked();
  os_unfair_lock_unlock(&g_lock);
  if (!sl_ok) { nv_unmap_snapshot(&disk_snap); nv_trace_line(s, "skylight_unavailable", NULL); return s; }

  const NvCgsConn cid = g_sl.main_connection_id();
  if (!cid) { nv_unmap_snapshot(&disk_snap); nv_trace_line(s, "skylight_no_connection", NULL); return s; }

  const CGRect sl_rect = CGRectMake(frame_x, frame_y_top, frame_w, frame_h);
  NvCgsRegion region = NULL;
  if (g_sl.new_region_with_rect(&sl_rect, &region) != 0 || !region) {
    nv_unmap_snapshot(&disk_snap);
    return s;
  }
  NvCgsWin wid = 0u;
  const int32_t werr = g_sl.new_window(cid, kNvCgsBackingBuffered, 0.0f, 0.0f, region, &wid);
  (void)g_sl.release_region(region);
  if (werr != 0 || !wid) { nv_unmap_snapshot(&disk_snap); return s; }

  (void)g_sl.set_window_opacity(cid, wid, false);
  if (g_sl.set_window_resolution && scale > 1.0) (void)g_sl.set_window_resolution(cid, wid, scale);
  CGContextRef ctx = g_sl.window_context_create(cid, wid, NULL);
  if (!ctx) { (void)g_sl.release_window(cid, wid); nv_unmap_snapshot(&disk_snap); return s; }

  nv_paint_skylight_surface(ctx, frame_w, frame_h, content_h, titlebar_h, dark, pixels, px_w,
                            px_h, bpr, pix_fmt);
  CGContextFlush(ctx);

  const CGRect local_rect = CGRectMake(0.0, 0.0, frame_w, frame_h);
  NvCgsRegion local_reg = NULL;
  if (g_sl.new_region_with_rect(&local_rect, &local_reg) == 0 && local_reg) {
    (void)g_sl.flush_content_region(cid, wid, local_reg);
    (void)g_sl.release_region(local_reg);
  }
  CGContextRelease(ctx);
  nv_unmap_snapshot(&disk_snap);

  (void)g_sl.order_window(cid, wid, kNvCgsOrderAbove, 0u);
  os_unfair_lock_lock(&g_lock);
  s->cid = cid;
  s->wid = wid;
  s->planned.skylight_active = 1u;
  g_orphan_cid = cid;
  g_orphan_wid = wid;
  os_unfair_lock_unlock(&g_lock);

  if (s->trace_enabled) {
    CGRect actual = sl_rect;
    if (g_sl.get_window_bounds) (void)g_sl.get_window_bounds(cid, wid, &actual);
    char extra[192];
    snprintf(extra, sizeof(extra),
             "snapshot_hit=%d skylight_frame=(%.1f,%.1f,%.1f,%.1f) scale=%.2f",
             snap_hit ? 1 : 0, actual.origin.x, actual.origin.y, actual.size.width,
             actual.size.height, scale);
    nv_trace_line(s, "skylight_first_pixel", extra);
  }
  return s;
}

bool nv_macos_fast_launch_is_enabled(NvMacosFastLaunchHandle h) { return h && h->enabled; }

NvMacosFastLaunchRect nv_macos_fast_launch_planned_rect(NvMacosFastLaunchHandle h) {
  NvMacosFastLaunchRect empty = {0};
  return h ? h->planned : empty;
}

void nv_macos_fast_launch_prepare_window(NvMacosFastLaunchHandle handle, void* ns_window) {
  if (!ns_window) return;
  os_unfair_lock_lock(&g_lock);
  NvMacosFastLaunchState* s = handle ? handle : g_active_handle;
  const bool suppress = s && s->disable_initial_anim;
  os_unfair_lock_unlock(&g_lock);
  if (!suppress) return;
  NSWindow* win = (__bridge NSWindow*)ns_window;
  win.animationBehavior = NSWindowAnimationBehaviorNone;
}

void nv_macos_fast_launch_handoff(NvMacosFastLaunchHandle handle, void* ns_window, bool activate) {
  NvCgsConn cid = 0u;
  NvCgsWin wid = 0u;
  bool can_atomic = false, suppress = false;

  os_unfair_lock_lock(&g_lock);
  NvMacosFastLaunchState* s = handle ? handle : g_active_handle;
  if (s) {
    cid = s->cid; wid = s->wid;
    s->cid = 0u; s->wid = 0u;
    s->planned.skylight_active = 0u;
    if (g_orphan_wid == wid) { g_orphan_cid = 0u; g_orphan_wid = 0u; }
    suppress = s->disable_initial_anim;
    s->disable_initial_anim = false;
    can_atomic = (cid != 0u && wid != 0u && nv_sl_ready(&g_sl));
  }
  os_unfair_lock_unlock(&g_lock);

  NSWindow* win = ns_window ? (__bridge NSWindow*)ns_window : nil;
  if (win == nil) { nv_sl_teardown_window(cid, wid); return; }
  if (suppress) win.animationBehavior = NSWindowAnimationBehaviorNone;

  if (can_atomic) {
    (void)g_sl.disable_update(cid);
    [win makeKeyAndOrderFront:nil];
    if (activate) nv_activate_app();
    (void)g_sl.order_window(cid, wid, kNvCgsOrderOut, 0u);
    (void)g_sl.reenable_update(cid);
    (void)g_sl.release_window(cid, wid);
  } else {
    [win makeKeyAndOrderFront:nil];
    if (activate) nv_activate_app();
  }

  if (suppress) {
    __weak NSWindow* weakWin = win;
    dispatch_async(dispatch_get_main_queue(), ^{
      NSWindow* w = weakWin;
      if (w != nil) w.animationBehavior = NSWindowAnimationBehaviorDefault;
    });
  }
  if (s && s->trace_enabled) {
    const NSRect wf = win.frame;
    const CGRect disp = CGDisplayBounds(CGMainDisplayID());
    const CGFloat top_y = (disp.size.height > 0.0 ? disp.size.height : 900.0) -
                          (wf.origin.y + wf.size.height);
    char extra[192];
    snprintf(extra, sizeof(extra),
             "appkit_cocoa=(%.1f,%.1f,%.1f,%.1f) appkit_top=(%.1f,%.1f,%.1f,%.1f)",
             wf.origin.x, wf.origin.y, wf.size.width, wf.size.height,
             wf.origin.x, top_y, wf.size.width, wf.size.height);
    nv_trace_line(s, "appkit_first_pixel", extra);
    nv_trace_line(s, "handoff_complete", NULL);
  }
}

void nv_macos_fast_launch_complete_deferred_init(NvMacosFastLaunchHandle handle) {
  (void)handle;
#if NV_ALLOW_PRIVATE_APIS
  atomic_store_explicit(&g_defer_appkit_init, false, memory_order_release);
  IMP orig_imp = atomic_load_explicit(&g_orig_ui_intelligence, memory_order_acquire);
  if (atomic_exchange_explicit(&g_ui_intelligence_deferred, false, memory_order_acq_rel) &&
      orig_imp) {
    NvVoidMsgSend orig = (NvVoidMsgSend)orig_imp;
    dispatch_async(dispatch_get_main_queue(), ^{
      if (NSApp != nil) orig(NSApp, sel_registerName("_registerApplicationWithUIIntelligence"));
    });
  }
#endif
}

bool nv_macos_fast_launch_save_snapshot(const char* frame0_path, const uint8_t* pixels,
                                        uint32_t px_w, uint32_t px_h, uint32_t bytes_per_row,
                                        uint8_t pixel_format, int32_t content_w_dips,
                                        int32_t content_h_dips, float scale, float titlebar_h,
                                        uint64_t app_build_id, uint64_t env_hash, bool dark_mode,
                                        void* ns_window) {
  if (!frame0_path || !frame0_path[0] || !pixels || !px_w || !px_h ||
      px_w > kNvSnapMaxDim || px_h > kNvSnapMaxDim ||
      (uint64_t)bytes_per_row < (uint64_t)px_w * 4ULL ||
      (uint64_t)bytes_per_row * (uint64_t)px_h > kNvSnapMaxPixelsBytes ||
      content_w_dips < 1 || content_h_dips < 1) {
    return false;
  }
  float tb = titlebar_h;
  if (!(tb >= 16.0f && tb <= 64.0f)) {
    tb = (float)nv_default_titlebar_height();
    if (ns_window) {
      NSWindow* win = (__bridge NSWindow*)ns_window;
      const CGFloat diff = win.frame.size.height - win.contentLayoutRect.size.height;
      if (diff >= 16.0 && diff <= 64.0) tb = (float)diff;
    }
  }
  NvSnapshotHeader hdr = {
      .magic = kNvSnapMagic, .version = kNvSnapVersion,
      .app_build_id = app_build_id, .env_hash = env_hash,
      .content_w_dips = (uint32_t)content_w_dips, .content_h_dips = (uint32_t)content_h_dips,
      .px_w = px_w, .px_h = px_h, .bytes_per_row = bytes_per_row,
      .scale = (isfinite(scale) && scale >= 0.25f && scale <= 8.0f)
                   ? scale : (float)nv_macos_fast_launch_primary_scale(),
      .titlebar_h = tb, .dark_mode = dark_mode ? 1u : 0u,
      .pixel_format = pixel_format != NV_MACOS_FAST_LAUNCH_PIXELS_NONE
                          ? pixel_format : NV_MACOS_FAST_LAUNCH_PIXELS_BGRA8_PREMUL,
  };
  hdr.header_xxh64 = nv_hash_snapshot_header(&hdr);

  const size_t n = strlen(frame0_path);
  char* snap_path = (char*)malloc(n + 6u);
  char* tmp_path = (char*)malloc(n + 64u);
  if (!snap_path || !tmp_path) { free(snap_path); free(tmp_path); return false; }
  const uint64_t seq = atomic_fetch_add_explicit(&g_snap_tmp_seq, 1u, memory_order_relaxed);
  snprintf(snap_path, n + 6u, "%s.snap", frame0_path);
  snprintf(tmp_path, n + 64u, "%s.snap.tmp.%ld.%llu", frame0_path, (long)getpid(),
           (unsigned long long)seq);
  const int fd = open(tmp_path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0600);
  if (fd < 0) { free(snap_path); free(tmp_path); return false; }

  const uint8_t* chunks[2] = {(const uint8_t*)&hdr, pixels};
  const size_t lens[2] = {sizeof(hdr), (size_t)bytes_per_row * (size_t)px_h};
  bool ok = true;
  for (int c = 0; c < 2 && ok; ++c) {
    for (size_t off = 0u; off < lens[c];) {
      const ssize_t w = write(fd, chunks[c] + off, lens[c] - off);
      if (w < 0) {
        if (errno == EINTR) continue;
        ok = false;
        break;
      }
      if (w == 0) { ok = false; break; }
      off += (size_t)w;
    }
  }
  close(fd);
  if (!ok || rename(tmp_path, snap_path) != 0) { (void)unlink(tmp_path); ok = false; }
  free(snap_path);
  free(tmp_path);
  return ok;
}

void nv_macos_fast_launch_trace(NvMacosFastLaunchHandle h, const char* label) {
  nv_trace_line(h, label, NULL);
}

void nv_macos_fast_launch_destroy(NvMacosFastLaunchHandle handle) {
  if (!handle) return;
  os_unfair_lock_lock(&g_lock);
  const NvCgsConn cid = handle->cid;
  const NvCgsWin wid = handle->wid;
  handle->cid = 0u; handle->wid = 0u;
  if (g_orphan_wid == wid) { g_orphan_cid = 0u; g_orphan_wid = 0u; }
  if (g_active_handle == handle) g_active_handle = NULL;
  os_unfair_lock_unlock(&g_lock);
  nv_sl_teardown_window(cid, wid);
  nv_macos_fast_launch_complete_deferred_init(handle);
  free(handle);
}
