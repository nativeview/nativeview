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
#endif

#if !__has_feature(objc_arc)
#error "core.m requires ARC (-fobjc-arc)"
#endif

#ifdef NV_LINKING_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct when a host loads both a Rust
 * cdylib (compiled via build.rs) and libnv_os_modules / native Apple targets. */
#define NvLinkingAppleGetUrlHandler NvLinkingAppleRustGetUrlHandler
#endif

typedef struct NvRuntimeLinkingFns {
  void* (*create)(void);
  void (*destroy)(void*);
  uint8_t (*enqueue)(void*, uint32_t, const uint8_t*, size_t, uint8_t);
  uint8_t (*take)(void*, uint32_t, uint8_t*, size_t, size_t*);
  void (*discard_surface)(void*, uint32_t);
  size_t (*len)(const void*);
  void (*clear)(void*);
  uint8_t (*validate_url)(const uint8_t*, size_t, size_t*, size_t*);
} NvRuntimeLinkingFns;

static const NvRuntimeLinkingFns* nv_runtime_linking_fns(void) {
  static dispatch_once_t once;
  static NvRuntimeLinkingFns fns;
  static int available = 0;
  dispatch_once(&once, ^{
    fns.create = (void* (*)(void))dlsym(RTLD_DEFAULT, "nv_linking_queue_create");
    fns.destroy = (void (*)(void*))dlsym(RTLD_DEFAULT, "nv_linking_queue_destroy");
    fns.enqueue = (uint8_t (*)(void*, uint32_t, const uint8_t*, size_t, uint8_t))dlsym(
        RTLD_DEFAULT, "nv_linking_queue_enqueue");
    fns.take = (uint8_t (*)(void*, uint32_t, uint8_t*, size_t, size_t*))dlsym(
        RTLD_DEFAULT, "nv_linking_queue_take");
    fns.discard_surface = (void (*)(void*, uint32_t))dlsym(
        RTLD_DEFAULT, "nv_linking_queue_discard_surface");
    fns.len = (size_t (*)(const void*))dlsym(RTLD_DEFAULT, "nv_linking_queue_len");
    fns.clear = (void (*)(void*))dlsym(RTLD_DEFAULT, "nv_linking_queue_clear");
    fns.validate_url = (uint8_t (*)(const uint8_t*, size_t, size_t*, size_t*))dlsym(
        RTLD_DEFAULT, "nv_linking_validate_url");
    if (fns.create && fns.destroy && fns.enqueue && fns.take &&
        fns.discard_surface && fns.len && fns.clear && fns.validate_url) {
      available = 1;
    }
  });
  return available ? &fns : NULL;
}

uint8_t nv_linking_apple_validate_url(
    const uint8_t* url,
    size_t url_len,
    size_t max_url_bytes,
    size_t* out_start,
    size_t* out_len) {
  const NvRuntimeLinkingFns* rt = nv_runtime_linking_fns();
  if (rt != NULL && (max_url_bytes == 0u || max_url_bytes == (size_t)NV_MAX_URL_BYTES)) {
    return rt->validate_url(url, url_len, out_start, out_len);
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

typedef struct NvLinkingQueueEntry {
  uint32_t target;
  uint8_t* bytes;
  size_t len;
} NvLinkingQueueEntry;

struct NvLinkingAppleQueue {
  void* runtime_queue;
  pthread_mutex_t mu;
  size_t cap;
  size_t max_url_bytes;
  size_t count;
  NvLinkingQueueEntry* entries;
};

NvLinkingAppleQueue* nv_linking_apple_queue_create(
    size_t max_pending_urls,
    size_t max_url_bytes) {
  size_t cap = max_pending_urls > 0u ? max_pending_urls : (size_t)NV_MAX_PENDING_URLS;
  size_t url_cap = max_url_bytes > 0u ? max_url_bytes : (size_t)NV_MAX_URL_BYTES;
  NvLinkingAppleQueue* q = (NvLinkingAppleQueue*)calloc(1u, sizeof(NvLinkingAppleQueue));
  if (q == NULL) return NULL;
  const NvRuntimeLinkingFns* rt = nv_runtime_linking_fns();
  if (rt != NULL && cap == (size_t)NV_MAX_PENDING_URLS && url_cap == (size_t)NV_MAX_URL_BYTES) {
    q->runtime_queue = rt->create();
    if (q->runtime_queue != NULL) {
      q->cap = cap;
      q->max_url_bytes = url_cap;
      return q;
    }
  }
  q->entries = (NvLinkingQueueEntry*)calloc(cap, sizeof(NvLinkingQueueEntry));
  if (q->entries == NULL) {
    free(q);
    return NULL;
  }
  if (pthread_mutex_init(&q->mu, NULL) != 0) {
    free(q->entries);
    free(q);
    return NULL;
  }
  q->cap = cap;
  q->max_url_bytes = url_cap;
  q->count = 0u;
  return q;
}

void nv_linking_apple_queue_destroy(NvLinkingAppleQueue* queue) {
  if (queue == NULL) return;
  if (queue->runtime_queue != NULL) {
    const NvRuntimeLinkingFns* rt = nv_runtime_linking_fns();
    if (rt != NULL) rt->destroy(queue->runtime_queue);
    free(queue);
    return;
  }
  nv_linking_apple_queue_clear(queue);
  pthread_mutex_destroy(&queue->mu);
  free(queue->entries);
  free(queue);
}

uint8_t nv_linking_apple_queue_enqueue(
    NvLinkingAppleQueue* queue,
    uint32_t target_surface_id,
    const uint8_t* url,
    size_t url_len,
    uint8_t is_launch) {
  if (queue == NULL) return 0u;
  if (queue->runtime_queue != NULL) {
    const NvRuntimeLinkingFns* rt = nv_runtime_linking_fns();
    return rt != NULL ? rt->enqueue(queue->runtime_queue, target_surface_id, url, url_len, is_launch) : 0u;
  }
  size_t start = 0u;
  size_t len = 0u;
  if (!nv_linking_apple_validate_url(url, url_len, queue->max_url_bytes, &start, &len)) {
    return 0u;
  }
  const uint8_t* trimmed = url + start;

  pthread_mutex_lock(&queue->mu);
  if (is_launch != 0u) {
    for (size_t i = 0u; i < queue->count; ++i) {
      if (queue->entries[i].target == target_surface_id &&
          queue->entries[i].len == len &&
          memcmp(queue->entries[i].bytes, trimmed, len) == 0) {
        pthread_mutex_unlock(&queue->mu);
        return 1u;
      }
    }
  }
  uint8_t* copy = (uint8_t*)malloc(len);
  if (copy == NULL) {
    pthread_mutex_unlock(&queue->mu);
    return 0u;
  }
  memcpy(copy, trimmed, len);
  if (queue->count >= queue->cap) {
    free(queue->entries[0].bytes);
    if (queue->cap > 1u) {
      memmove(&queue->entries[0], &queue->entries[1],
              (queue->cap - 1u) * sizeof(NvLinkingQueueEntry));
    }
    queue->count = queue->cap - 1u;
  }
  queue->entries[queue->count].target = target_surface_id;
  queue->entries[queue->count].bytes = copy;
  queue->entries[queue->count].len = len;
  queue->count += 1u;
  pthread_mutex_unlock(&queue->mu);
  return 1u;
}

uint8_t nv_linking_apple_queue_take(
    NvLinkingAppleQueue* queue,
    uint32_t surface_id,
    nv_linking_apple_bytes_cb on_bytes,
    void* ctx) {
  if (queue == NULL) return 0u;
  if (queue->runtime_queue != NULL) {
    const NvRuntimeLinkingFns* rt = nv_runtime_linking_fns();
    if (rt == NULL) return 0u;
    uint8_t buf[NV_MAX_URL_BYTES];
    size_t len = 0u;
    if (rt->take(queue->runtime_queue, surface_id, buf, sizeof(buf), &len) == 0u) {
      return 0u;
    }
    if (on_bytes != NULL) on_bytes(ctx, buf, len);
    return 1u;
  }
  uint8_t* popped_bytes = NULL;
  size_t popped_len = 0u;

  pthread_mutex_lock(&queue->mu);
  size_t found = queue->count;
  for (size_t i = 0u; i < queue->count; ++i) {
    if (queue->entries[i].target == 0u || queue->entries[i].target == surface_id) {
      found = i;
      break;
    }
  }
  if (found < queue->count) {
    popped_bytes = queue->entries[found].bytes;
    popped_len = queue->entries[found].len;
    if (found + 1u < queue->count) {
      memmove(&queue->entries[found], &queue->entries[found + 1u],
              (queue->count - found - 1u) * sizeof(NvLinkingQueueEntry));
    }
    queue->count -= 1u;
  }
  pthread_mutex_unlock(&queue->mu);

  if (popped_bytes == NULL) return 0u;
  if (on_bytes != NULL) on_bytes(ctx, popped_bytes, popped_len);
  free(popped_bytes);
  return 1u;
}

void nv_linking_apple_queue_discard_surface(
    NvLinkingAppleQueue* queue,
    uint32_t surface_id) {
  if (queue == NULL || surface_id == 0u) return;
  if (queue->runtime_queue != NULL) {
    const NvRuntimeLinkingFns* rt = nv_runtime_linking_fns();
    if (rt != NULL) rt->discard_surface(queue->runtime_queue, surface_id);
    return;
  }
  pthread_mutex_lock(&queue->mu);
  size_t write_idx = 0u;
  for (size_t i = 0u; i < queue->count; ++i) {
    if (queue->entries[i].target == surface_id) {
      free(queue->entries[i].bytes);
    } else {
      if (write_idx != i) queue->entries[write_idx] = queue->entries[i];
      write_idx += 1u;
    }
  }
  queue->count = write_idx;
  pthread_mutex_unlock(&queue->mu);
}

size_t nv_linking_apple_queue_len(const NvLinkingAppleQueue* queue) {
  if (queue == NULL) return 0u;
  if (queue->runtime_queue != NULL) {
    const NvRuntimeLinkingFns* rt = nv_runtime_linking_fns();
    return rt != NULL ? rt->len(queue->runtime_queue) : 0u;
  }
  NvLinkingAppleQueue* mutable_q = (NvLinkingAppleQueue*)queue;
  pthread_mutex_lock(&mutable_q->mu);
  size_t len = mutable_q->count;
  pthread_mutex_unlock(&mutable_q->mu);
  return len;
}

void nv_linking_apple_queue_clear(NvLinkingAppleQueue* queue) {
  if (queue == NULL) return;
  if (queue->runtime_queue != NULL) {
    const NvRuntimeLinkingFns* rt = nv_runtime_linking_fns();
    if (rt != NULL) rt->clear(queue->runtime_queue);
    return;
  }
  pthread_mutex_lock(&queue->mu);
  for (size_t i = 0u; i < queue->count; ++i) {
    free(queue->entries[i].bytes);
  }
  queue->count = 0u;
  pthread_mutex_unlock(&queue->mu);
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
