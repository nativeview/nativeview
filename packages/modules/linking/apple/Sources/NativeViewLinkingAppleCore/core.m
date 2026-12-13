#import "nv/linking/apple/core.h"
#include "../../../cxx/include/nv/linking/url_validate_c.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <dlfcn.h>
#import <pthread.h>
#import <stdlib.h>
#import <string.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH
#import <UIKit/UIKit.h>
#if TARGET_OS_IOS
#import <StoreKit/StoreKit.h>
#endif
#endif

#if !__has_feature(objc_arc)
#error "core.m requires ARC (-fobjc-arc)"
#endif

#ifdef NV_LINKING_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct when a host loads both a Rust
 * cdylib (compiled via build.rs) and libnv_os_modules / native Apple targets. */
#define NvLinkingAppleGetUrlHandler NvLinkingAppleRustGetUrlHandler
#endif

static pthread_mutex_t g_rt_mu = PTHREAD_MUTEX_INITIALIZER;
static NvLinkingAppleRuntimeFns g_rt_fns;
static uint8_t g_rt_bound = 0u;
static void* g_env_dl_handle = NULL;

static int nv_linking_fns_complete(const NvLinkingAppleRuntimeFns* fns) {
  return fns != NULL && fns->create != NULL && fns->destroy != NULL && fns->enqueue != NULL &&
         fns->take != NULL && fns->discard_surface != NULL && fns->len != NULL &&
         fns->clear != NULL && fns->validate_url != NULL;
}

static int nv_linking_load_from_handle(void* handle, NvLinkingAppleRuntimeFns* out) {
  NvLinkingAppleRuntimeFns loaded;
  memset(&loaded, 0, sizeof(loaded));
  loaded.create = (void* (*)(void))dlsym(handle, "nv_linking_queue_create");
  loaded.destroy = (void (*)(void*))dlsym(handle, "nv_linking_queue_destroy");
  loaded.enqueue = (uint8_t (*)(void*, uint32_t, const uint8_t*, size_t, uint8_t))dlsym(
      handle, "nv_linking_queue_enqueue");
  loaded.take = (uint8_t (*)(void*, uint32_t, uint8_t*, size_t, size_t*))dlsym(
      handle, "nv_linking_queue_take");
  loaded.discard_surface = (void (*)(void*, uint32_t))dlsym(
      handle, "nv_linking_queue_discard_surface");
  loaded.len = (size_t (*)(const void*))dlsym(handle, "nv_linking_queue_len");
  loaded.clear = (void (*)(void*))dlsym(handle, "nv_linking_queue_clear");
  loaded.validate_url = (uint8_t (*)(const uint8_t*, size_t, size_t*, size_t*))dlsym(
      handle, "nv_linking_validate_url");
  if (!nv_linking_fns_complete(&loaded)) return 0;
  *out = loaded;
  return 1;
}

static int nv_linking_probe_default_locked(NvLinkingAppleRuntimeFns* out) {
  if (nv_linking_load_from_handle(RTLD_DEFAULT, out)) return 1;
  const char* env_path = getenv("NV_RUNTIME_LIB");
  if (env_path != NULL && env_path[0] != '\0') {
    if (g_env_dl_handle != NULL && nv_linking_load_from_handle(g_env_dl_handle, out)) {
      return 1;
    }
    void* dl = dlopen(env_path, RTLD_NOW | RTLD_LOCAL);
    if (dl != NULL) {
      if (nv_linking_load_from_handle(dl, out)) {
        if (g_env_dl_handle != NULL && g_env_dl_handle != dl) dlclose(g_env_dl_handle);
        g_env_dl_handle = dl;
        return 1;
      }
      dlclose(dl);
    }
  }
  return 0;
}

static int nv_runtime_linking_resolve(NvLinkingAppleRuntimeFns* out) {
  pthread_mutex_lock(&g_rt_mu);
  if (g_rt_bound != 0u) {
    *out = g_rt_fns;
    pthread_mutex_unlock(&g_rt_mu);
    return 1;
  }
  NvLinkingAppleRuntimeFns probed;
  if (nv_linking_probe_default_locked(&probed)) {
    g_rt_fns = probed;
    g_rt_bound = 1u;
    *out = probed;
    pthread_mutex_unlock(&g_rt_mu);
    return 1;
  }
  pthread_mutex_unlock(&g_rt_mu);
  return 0;
}

uint8_t nv_linking_apple_bind_runtime_handle(void* dl_handle) {
  NvLinkingAppleRuntimeFns loaded;
  pthread_mutex_lock(&g_rt_mu);
  int ok = (dl_handle != NULL)
               ? nv_linking_load_from_handle(dl_handle, &loaded)
               : nv_linking_probe_default_locked(&loaded);
  if (ok) {
    g_rt_fns = loaded;
    g_rt_bound = 1u;
  }
  pthread_mutex_unlock(&g_rt_mu);
  return ok ? 1u : 0u;
}

uint8_t nv_linking_apple_bind_runtime_symbol(const void* addr_in_runtime) {
  if (addr_in_runtime == NULL) return nv_linking_apple_bind_runtime_handle(NULL);
  Dl_info info;
  memset(&info, 0, sizeof(info));
  if (dladdr(addr_in_runtime, &info) != 0 && info.dli_fname != NULL && info.dli_fname[0] != '\0') {
    void* h = dlopen(info.dli_fname, RTLD_NOW | RTLD_NOLOAD | RTLD_LOCAL);
    if (h != NULL) {
      uint8_t ok = nv_linking_apple_bind_runtime_handle(h);
      dlclose(h);
      if (ok != 0u) return 1u;
    }
  }
  return nv_linking_apple_bind_runtime_handle(NULL);
}

void nv_linking_apple_bind_runtime_fns(const NvLinkingAppleRuntimeFns* fns) {
  pthread_mutex_lock(&g_rt_mu);
  if (nv_linking_fns_complete(fns)) {
    g_rt_fns = *fns;
    g_rt_bound = 1u;
  } else {
    memset(&g_rt_fns, 0, sizeof(g_rt_fns));
    g_rt_bound = 0u;
  }
  pthread_mutex_unlock(&g_rt_mu);
}

uint8_t nv_linking_apple_has_runtime(void) {
  NvLinkingAppleRuntimeFns rt;
  return nv_runtime_linking_resolve(&rt) ? 1u : 0u;
}

uint8_t nv_linking_apple_validate_url(
    const uint8_t* url,
    size_t url_len,
    size_t max_url_bytes,
    size_t* out_start,
    size_t* out_len) {
  NvLinkingAppleRuntimeFns rt;
  if ((max_url_bytes == 0u || max_url_bytes == (size_t)NV_MAX_URL_BYTES) &&
      nv_runtime_linking_resolve(&rt)) {
    return rt.validate_url(url, url_len, out_start, out_len);
  }
  return nv_linking_c_validate_url(url, url_len, max_url_bytes, out_start, out_len, NULL);
}

uint8_t nv_linking_apple_validate_outgoing_url(
    const uint8_t* url,
    size_t url_len,
    size_t max_url_bytes,
    uint8_t deny_blocked_schemes,
    size_t* out_start,
    size_t* out_len,
    size_t* out_colon) {
  return nv_linking_c_validate_outgoing_url(
      url, url_len, max_url_bytes, deny_blocked_schemes, out_start, out_len, out_colon);
}

static NSURL* nv_nsurl_from_validated_utf8(const uint8_t* ptr, size_t len) {
  NSString* s = [[NSString alloc] initWithBytes:ptr length:len encoding:NSUTF8StringEncoding];
  if (s == nil) return nil;
  return [NSURL URLWithString:s];
}

int32_t nv_linking_apple_open_url(const uint8_t* url, size_t url_len) {
  size_t start = 0u;
  size_t len = 0u;
  if (nv_linking_apple_validate_outgoing_url(url, url_len, 0u, 1u, &start, &len, NULL) !=
      NV_LINKING_APPLE_URL_OK) {
    return NV_LINKING_APPLE_INVALID_ARG;
  }
  @try {
    @autoreleasepool {
      NSURL* ns_url = nv_nsurl_from_validated_utf8(url + start, len);
      if (ns_url == nil) return NV_LINKING_APPLE_INVALID_ARG;
#if TARGET_OS_OSX
      NSWorkspace* ws = [NSWorkspace sharedWorkspace];
      if (ws == nil) return NV_LINKING_APPLE_UNSUPPORTED;
      // Pre-check LaunchServices before `openURL:` so unregistered custom schemes return
      // `IO_ERROR` cleanly instead of popping a modal Finder "Choose Application / App Store" alert.
      if ([ws URLForApplicationToOpenURL:ns_url] == nil) return NV_LINKING_APPLE_IO_ERROR;
      return [ws openURL:ns_url] ? NV_LINKING_APPLE_OK : NV_LINKING_APPLE_IO_ERROR;
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH
      void (^open_block)(void) = ^{
        [UIApplication.sharedApplication openURL:ns_url options:@{} completionHandler:nil];
      };
      if ([NSThread isMainThread]) {
        open_block();
      } else {
        dispatch_async(dispatch_get_main_queue(), open_block);
      }
      return NV_LINKING_APPLE_OK;
#else
      return NV_LINKING_APPLE_UNSUPPORTED;
#endif
    }
  } @catch (NSException* ex) {
    (void)ex;
    return NV_LINKING_APPLE_INTERNAL_ERROR;
  }
}

int32_t nv_linking_apple_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can) {
  if (out_can == NULL) return NV_LINKING_APPLE_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u;
  size_t len = 0u;
  if (nv_linking_apple_validate_outgoing_url(url, url_len, 0u, 0u, &start, &len, NULL) !=
      NV_LINKING_APPLE_URL_OK) {
    return NV_LINKING_APPLE_INVALID_ARG;
  }
  if (nv_linking_apple_validate_outgoing_url(url, url_len, 0u, 1u, &start, &len, NULL) !=
      NV_LINKING_APPLE_URL_OK) {
    *out_can = 0u;
    return NV_LINKING_APPLE_OK;
  }
  @try {
    @autoreleasepool {
      NSURL* ns_url = nv_nsurl_from_validated_utf8(url + start, len);
      if (ns_url == nil) return NV_LINKING_APPLE_INVALID_ARG;
#if TARGET_OS_OSX
      NSWorkspace* ws = [NSWorkspace sharedWorkspace];
      if (ws == nil) return NV_LINKING_APPLE_OK;
      *out_can = ([ws URLForApplicationToOpenURL:ns_url] != nil) ? 1u : 0u;
      return NV_LINKING_APPLE_OK;
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH
      __block BOOL can = NO;
      void (^probe_block)(void) = ^{
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        can = [UIApplication.sharedApplication canOpenURL:ns_url];
#pragma clang diagnostic pop
      };
      if ([NSThread isMainThread]) {
        probe_block();
      } else {
        dispatch_sync(dispatch_get_main_queue(), probe_block);
      }
      *out_can = can ? 1u : 0u;
      return NV_LINKING_APPLE_OK;
#else
      return NV_LINKING_APPLE_OK;
#endif
    }
  } @catch (NSException* ex) {
    (void)ex;
    return NV_LINKING_APPLE_INTERNAL_ERROR;
  }
}

uint8_t nv_linking_apple_is_app_clip(void) {
#if TARGET_OS_IOS
  @autoreleasepool {
    return ([[NSBundle mainBundle] objectForInfoDictionaryKey:@"NSAppClip"] != nil) ? 1u : 0u;
  }
#else
  return 0u;
#endif
}

#if TARGET_OS_IOS
static UIWindowScene* nv_linking_find_window_scene(void) {
  UIWindowScene* fallback = nil;
  for (UIScene* scene in [UIApplication.sharedApplication connectedScenes]) {
    if (![scene isKindOfClass:[UIWindowScene class]]) continue;
    UIWindowScene* ws = (UIWindowScene*)scene;
    if (ws.activationState == UISceneActivationStateForegroundActive) {
      return ws;
    }
    if (fallback == nil) {
      fallback = ws;
    }
  }
  return fallback;
}
#endif

int32_t nv_linking_apple_present_app_clip_overlay(uint8_t position) {
  if (position != NV_LINKING_APPLE_OVERLAY_POSITION_BOTTOM &&
      position != NV_LINKING_APPLE_OVERLAY_POSITION_BOTTOM_RAISED) {
    return NV_LINKING_APPLE_INVALID_ARG;
  }
#if TARGET_OS_IOS
  if (nv_linking_apple_is_app_clip() == 0u) {
    return NV_LINKING_APPLE_UNSUPPORTED;
  }
  if (@available(iOS 14.0, *)) {
    @try {
      @autoreleasepool {
        __block int32_t result = NV_LINKING_APPLE_OK;
        void (^present_block)(void) = ^{
          UIWindowScene* scene = nv_linking_find_window_scene();
          if (scene == nil) {
            result = NV_LINKING_APPLE_UNSUPPORTED;
            return;
          }
          SKOverlayPosition sk_pos =
              (position == NV_LINKING_APPLE_OVERLAY_POSITION_BOTTOM_RAISED)
                  ? SKOverlayPositionBottomRaised
                  : SKOverlayPositionBottom;
          SKOverlayAppClipConfiguration* cfg =
              [[SKOverlayAppClipConfiguration alloc] initWithPosition:sk_pos];
          SKOverlay* overlay = [[SKOverlay alloc] initWithConfiguration:cfg];
          [overlay presentInScene:scene];
        };
        if ([NSThread isMainThread]) {
          present_block();
        } else {
          dispatch_sync(dispatch_get_main_queue(), present_block);
        }
        return result;
      }
    } @catch (NSException* ex) {
      (void)ex;
      return NV_LINKING_APPLE_INTERNAL_ERROR;
    }
  } else {
    return NV_LINKING_APPLE_UNSUPPORTED;
  }
#else
  return NV_LINKING_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_linking_apple_dismiss_app_clip_overlay(void) {
#if TARGET_OS_IOS
  if (nv_linking_apple_is_app_clip() == 0u) {
    return NV_LINKING_APPLE_UNSUPPORTED;
  }
  if (@available(iOS 14.0, *)) {
    @try {
      @autoreleasepool {
        __block int32_t result = NV_LINKING_APPLE_OK;
        void (^dismiss_block)(void) = ^{
          UIWindowScene* scene = nv_linking_find_window_scene();
          if (scene == nil) {
            result = NV_LINKING_APPLE_UNSUPPORTED;
            return;
          }
          [SKOverlay dismissOverlayInScene:scene];
        };
        if ([NSThread isMainThread]) {
          dismiss_block();
        } else {
          dispatch_sync(dispatch_get_main_queue(), dismiss_block);
        }
        return result;
      }
    } @catch (NSException* ex) {
      (void)ex;
      return NV_LINKING_APPLE_INTERNAL_ERROR;
    }
  } else {
    return NV_LINKING_APPLE_UNSUPPORTED;
  }
#else
  return NV_LINKING_APPLE_UNSUPPORTED;
#endif
}

NvLinkingAppleQueue* nv_linking_apple_queue_create(void) {
  NvLinkingAppleRuntimeFns rt;
  if (!nv_runtime_linking_resolve(&rt)) return NULL;
  return (NvLinkingAppleQueue*)rt.create();
}

void nv_linking_apple_queue_destroy(NvLinkingAppleQueue* queue) {
  if (queue == NULL) return;
  NvLinkingAppleRuntimeFns rt;
  if (nv_runtime_linking_resolve(&rt)) rt.destroy(queue);
}

uint8_t nv_linking_apple_queue_enqueue(
    NvLinkingAppleQueue* queue,
    uint32_t target_surface_id,
    const uint8_t* url,
    size_t url_len,
    uint8_t is_launch) {
  if (queue == NULL) return 0u;
  NvLinkingAppleRuntimeFns rt;
  if (!nv_runtime_linking_resolve(&rt)) return 0u;
  return rt.enqueue(queue, target_surface_id, url, url_len, is_launch);
}

uint8_t nv_linking_apple_queue_take(
    NvLinkingAppleQueue* queue,
    uint32_t surface_id,
    nv_linking_apple_bytes_cb on_bytes,
    void* ctx) {
  if (queue == NULL) return 0u;
  NvLinkingAppleRuntimeFns rt;
  if (!nv_runtime_linking_resolve(&rt)) return 0u;
  uint8_t buf[NV_MAX_URL_BYTES];
  size_t len = 0u;
  if (rt.take(queue, surface_id, buf, sizeof(buf), &len) == 0u) return 0u;
  if (on_bytes != NULL) on_bytes(ctx, buf, len);
  return 1u;
}

void nv_linking_apple_queue_discard_surface(
    NvLinkingAppleQueue* queue,
    uint32_t surface_id) {
  if (queue == NULL || surface_id == 0u) return;
  NvLinkingAppleRuntimeFns rt;
  if (nv_runtime_linking_resolve(&rt)) rt.discard_surface(queue, surface_id);
}

size_t nv_linking_apple_queue_len(const NvLinkingAppleQueue* queue) {
  if (queue == NULL) return 0u;
  NvLinkingAppleRuntimeFns rt;
  return nv_runtime_linking_resolve(&rt) ? rt.len(queue) : 0u;
}

void nv_linking_apple_queue_clear(NvLinkingAppleQueue* queue) {
  if (queue == NULL) return;
  NvLinkingAppleRuntimeFns rt;
  if (nv_runtime_linking_resolve(&rt)) rt.clear(queue);
}

#if TARGET_OS_OSX

enum {
  NV_AE_INTERNET_EVENT_CLASS = 0x4755524Cu, /* kInternetEventClass ('GURL') */
  NV_AE_GET_URL_EVENT_ID = 0x4755524Cu,     /* kAEGetURL ('GURL') */
  NV_AE_KEY_DIRECT_OBJECT = 0x2D2D2D2Du,    /* keyDirectObject ('----') */
};

@interface NvLinkingAppleGetUrlHandler : NSObject
- (instancetype)initWithCallback:(nv_linking_apple_bytes_cb)cb ctx:(void*)ctx;
- (void)detach;
- (void)handleGetURLEvent:(NSAppleEventDescriptor*)event
           withReplyEvent:(NSAppleEventDescriptor*)replyEvent;
@end

@implementation NvLinkingAppleGetUrlHandler {
  pthread_mutex_t _mu;
  nv_linking_apple_bytes_cb _cb;
  void* _ctx;
}

- (instancetype)initWithCallback:(nv_linking_apple_bytes_cb)cb ctx:(void*)ctx {
  if ((self = [super init])) {
    pthread_mutex_init(&_mu, NULL);
    _cb = cb;
    _ctx = ctx;
  }
  return self;
}

- (void)dealloc {
  pthread_mutex_destroy(&_mu);
}

- (void)detach {
  pthread_mutex_lock(&_mu);
  _cb = NULL;
  _ctx = NULL;
  pthread_mutex_unlock(&_mu);
}

- (void)handleGetURLEvent:(NSAppleEventDescriptor*)event
           withReplyEvent:(NSAppleEventDescriptor*)replyEvent {
  (void)replyEvent;
  @autoreleasepool {
    NSString* url = [[event paramDescriptorForKeyword:NV_AE_KEY_DIRECT_OBJECT] stringValue];
    if (url == nil || url.length == 0u) return;
    NSData* utf8 = [url dataUsingEncoding:NSUTF8StringEncoding];
    if (utf8 == nil || utf8.length == 0u) return;

    pthread_mutex_lock(&_mu);
    nv_linking_apple_bytes_cb cb = _cb;
    void* ctx = _ctx;
    pthread_mutex_unlock(&_mu);

    if (cb != NULL) {
      cb(ctx, (const uint8_t*)utf8.bytes, (size_t)utf8.length);
    }
  }
}

@end

static pthread_mutex_t g_get_url_hook_mu = PTHREAD_MUTEX_INITIALIZER;
static __weak NvLinkingAppleGetUrlHandler* g_active_get_url_handler = nil;

struct NvLinkingAppleUrlHook {
  void* retained_handler;
};

NvLinkingAppleUrlHook* nv_linking_apple_install_get_url_hook(
    nv_linking_apple_bytes_cb on_url,
    void* ctx) {
  if (on_url == NULL) return NULL;
  @autoreleasepool {
    NvLinkingAppleGetUrlHandler* handler =
        [[NvLinkingAppleGetUrlHandler alloc] initWithCallback:on_url ctx:ctx];
    if (handler == nil) return NULL;
    NvLinkingAppleUrlHook* hook =
        (NvLinkingAppleUrlHook*)calloc(1u, sizeof(NvLinkingAppleUrlHook));
    if (hook == NULL) return NULL;
    hook->retained_handler = (void*)CFBridgingRetain(handler);

    pthread_mutex_lock(&g_get_url_hook_mu);
    g_active_get_url_handler = handler;
    [[NSAppleEventManager sharedAppleEventManager]
        setEventHandler:handler
            andSelector:@selector(handleGetURLEvent:withReplyEvent:)
          forEventClass:NV_AE_INTERNET_EVENT_CLASS
             andEventID:NV_AE_GET_URL_EVENT_ID];
    pthread_mutex_unlock(&g_get_url_hook_mu);
    return hook;
  }
}

void nv_linking_apple_uninstall_get_url_hook(NvLinkingAppleUrlHook* hook) {
  if (hook == NULL) return;
  @autoreleasepool {
    NvLinkingAppleGetUrlHandler* handler =
        (NvLinkingAppleGetUrlHandler*)CFBridgingRelease(hook->retained_handler);
    hook->retained_handler = NULL;
    free(hook);
    if (handler == nil) return;
    [handler detach];

    pthread_mutex_lock(&g_get_url_hook_mu);
    if (g_active_get_url_handler == handler) {
      g_active_get_url_handler = nil;
      [[NSAppleEventManager sharedAppleEventManager]
          removeEventHandlerForEventClass:NV_AE_INTERNET_EVENT_CLASS
                               andEventID:NV_AE_GET_URL_EVENT_ID];
    }
    pthread_mutex_unlock(&g_get_url_hook_mu);
  }
}

#else

NvLinkingAppleUrlHook* nv_linking_apple_install_get_url_hook(
    nv_linking_apple_bytes_cb on_url,
    void* ctx) {
  (void)on_url;
  (void)ctx;
  return NULL;
}

void nv_linking_apple_uninstall_get_url_hook(NvLinkingAppleUrlHook* hook) {
  (void)hook;
}

#endif
