#import "nve_linking_apple_core.h"
#include "../../../cxx/include/nve/linking/url_validate_c.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#import <stdlib.h>
#import <string.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH
#import <UIKit/UIKit.h>
#endif

#if !__has_feature(objc_arc)
#error "nve_linking_apple_core.m requires ARC (-fobjc-arc)"
#endif

#ifdef NVE_LINKING_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct when a host loads both a Rust
 * cdylib (compiled via build.rs) and libnve_os_modules / native Apple targets. */
#define NveLinkingAppleGetUrlHandler NveLinkingAppleRustGetUrlHandler
#endif

uint8_t nve_linking_apple_validate_url(
    const uint8_t* url,
    size_t url_len,
    size_t max_url_bytes,
    size_t* out_start,
    size_t* out_len) {
  return nve_linking_c_validate_url(url, url_len, max_url_bytes, out_start, out_len, NULL);
}

static NSURL* nve_nsurl_from_validated_utf8(const uint8_t* ptr, size_t len) {
  NSString* s = [[NSString alloc] initWithBytes:ptr length:len encoding:NSUTF8StringEncoding];
  if (s == nil) return nil;
  return [NSURL URLWithString:s];
}

int32_t nve_linking_apple_open_url(const uint8_t* url, size_t url_len) {
  size_t start = 0u;
  size_t len = 0u;
  if (!nve_linking_apple_validate_url(url, url_len, 0u, &start, &len)) {
    return NVE_LINKING_APPLE_INVALID_ARG;
  }
  @try {
    @autoreleasepool {
      NSURL* ns_url = nve_nsurl_from_validated_utf8(url + start, len);
      if (ns_url == nil) return NVE_LINKING_APPLE_INVALID_ARG;
#if TARGET_OS_OSX
      NSWorkspace* ws = [NSWorkspace sharedWorkspace];
      if (ws == nil) return NVE_LINKING_APPLE_UNSUPPORTED;
      // Pre-check LaunchServices before `openURL:` so unregistered custom schemes return
      // `IO_ERROR` cleanly instead of popping a modal Finder "Choose Application / App Store" alert.
      if ([ws URLForApplicationToOpenURL:ns_url] == nil) return NVE_LINKING_APPLE_IO_ERROR;
      return [ws openURL:ns_url] ? NVE_LINKING_APPLE_OK : NVE_LINKING_APPLE_IO_ERROR;
#elif TARGET_OS_IPHONE && !TARGET_OS_WATCH
      void (^open_block)(void) = ^{
        [UIApplication.sharedApplication openURL:ns_url options:@{} completionHandler:nil];
      };
      if ([NSThread isMainThread]) {
        open_block();
      } else {
        dispatch_async(dispatch_get_main_queue(), open_block);
      }
      return NVE_LINKING_APPLE_OK;
#else
      return NVE_LINKING_APPLE_UNSUPPORTED;
#endif
    }
  } @catch (NSException* ex) {
    (void)ex;
    return NVE_LINKING_APPLE_INTERNAL_ERROR;
  }
}

int32_t nve_linking_apple_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can) {
  if (out_can == NULL) return NVE_LINKING_APPLE_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u;
  size_t len = 0u;
  if (!nve_linking_apple_validate_url(url, url_len, 0u, &start, &len)) {
    return NVE_LINKING_APPLE_INVALID_ARG;
  }
  @try {
    @autoreleasepool {
      NSURL* ns_url = nve_nsurl_from_validated_utf8(url + start, len);
      if (ns_url == nil) return NVE_LINKING_APPLE_OK;
#if TARGET_OS_OSX
      NSWorkspace* ws = [NSWorkspace sharedWorkspace];
      if (ws == nil) return NVE_LINKING_APPLE_OK;
      *out_can = ([ws URLForApplicationToOpenURL:ns_url] != nil) ? 1u : 0u;
      return NVE_LINKING_APPLE_OK;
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
      return NVE_LINKING_APPLE_OK;
#else
      return NVE_LINKING_APPLE_OK;
#endif
    }
  } @catch (NSException* ex) {
    (void)ex;
    return NVE_LINKING_APPLE_INTERNAL_ERROR;
  }
}

typedef struct NveLinkingQueueEntry {
  uint32_t target;
  uint8_t* bytes;
  size_t len;
} NveLinkingQueueEntry;

struct NveLinkingAppleQueue {
  pthread_mutex_t mu;
  size_t cap;
  size_t max_url_bytes;
  size_t count;
  NveLinkingQueueEntry* entries;
};

NveLinkingAppleQueue* nve_linking_apple_queue_create(
    size_t max_pending_urls,
    size_t max_url_bytes) {
  size_t cap = max_pending_urls > 0u ? max_pending_urls : (size_t)NVE_MAX_PENDING_URLS;
  size_t url_cap = max_url_bytes > 0u ? max_url_bytes : (size_t)NVE_MAX_URL_BYTES;
  NveLinkingAppleQueue* q = (NveLinkingAppleQueue*)calloc(1u, sizeof(NveLinkingAppleQueue));
  if (q == NULL) return NULL;
  q->entries = (NveLinkingQueueEntry*)calloc(cap, sizeof(NveLinkingQueueEntry));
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

void nve_linking_apple_queue_destroy(NveLinkingAppleQueue* queue) {
  if (queue == NULL) return;
  nve_linking_apple_queue_clear(queue);
  pthread_mutex_destroy(&queue->mu);
  free(queue->entries);
  free(queue);
}

uint8_t nve_linking_apple_queue_enqueue(
    NveLinkingAppleQueue* queue,
    uint32_t target_surface_id,
    const uint8_t* url,
    size_t url_len,
    uint8_t is_launch) {
  if (queue == NULL) return 0u;
  size_t start = 0u;
  size_t len = 0u;
  if (!nve_linking_apple_validate_url(url, url_len, queue->max_url_bytes, &start, &len)) {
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
              (queue->cap - 1u) * sizeof(NveLinkingQueueEntry));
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

uint8_t nve_linking_apple_queue_take(
    NveLinkingAppleQueue* queue,
    uint32_t surface_id,
    nve_linking_apple_bytes_cb on_bytes,
    void* ctx) {
  if (queue == NULL) return 0u;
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
              (queue->count - found - 1u) * sizeof(NveLinkingQueueEntry));
    }
    queue->count -= 1u;
  }
  pthread_mutex_unlock(&queue->mu);

  if (popped_bytes == NULL) return 0u;
  if (on_bytes != NULL) on_bytes(ctx, popped_bytes, popped_len);
  free(popped_bytes);
  return 1u;
}

void nve_linking_apple_queue_discard_surface(
    NveLinkingAppleQueue* queue,
    uint32_t surface_id) {
  if (queue == NULL || surface_id == 0u) return;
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

size_t nve_linking_apple_queue_len(const NveLinkingAppleQueue* queue) {
  if (queue == NULL) return 0u;
  NveLinkingAppleQueue* mutable_q = (NveLinkingAppleQueue*)queue;
  pthread_mutex_lock(&mutable_q->mu);
  size_t len = mutable_q->count;
  pthread_mutex_unlock(&mutable_q->mu);
  return len;
}

void nve_linking_apple_queue_clear(NveLinkingAppleQueue* queue) {
  if (queue == NULL) return;
  pthread_mutex_lock(&queue->mu);
  for (size_t i = 0u; i < queue->count; ++i) {
    free(queue->entries[i].bytes);
  }
  queue->count = 0u;
  pthread_mutex_unlock(&queue->mu);
}

#if TARGET_OS_OSX

enum {
  NVE_AE_INTERNET_EVENT_CLASS = 0x4755524Cu, /* kInternetEventClass ('GURL') */
  NVE_AE_GET_URL_EVENT_ID = 0x4755524Cu,     /* kAEGetURL ('GURL') */
  NVE_AE_KEY_DIRECT_OBJECT = 0x2D2D2D2Du,    /* keyDirectObject ('----') */
};

@interface NveLinkingAppleGetUrlHandler : NSObject
- (instancetype)initWithCallback:(nve_linking_apple_bytes_cb)cb ctx:(void*)ctx;
- (void)detach;
- (void)handleGetURLEvent:(NSAppleEventDescriptor*)event
           withReplyEvent:(NSAppleEventDescriptor*)replyEvent;
@end

@implementation NveLinkingAppleGetUrlHandler {
  pthread_mutex_t _mu;
  nve_linking_apple_bytes_cb _cb;
  void* _ctx;
}

- (instancetype)initWithCallback:(nve_linking_apple_bytes_cb)cb ctx:(void*)ctx {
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
    NSString* url = [[event paramDescriptorForKeyword:NVE_AE_KEY_DIRECT_OBJECT] stringValue];
    if (url == nil || url.length == 0u) return;
    NSData* utf8 = [url dataUsingEncoding:NSUTF8StringEncoding];
    if (utf8 == nil || utf8.length == 0u) return;

    pthread_mutex_lock(&_mu);
    nve_linking_apple_bytes_cb cb = _cb;
    void* ctx = _ctx;
    pthread_mutex_unlock(&_mu);

    if (cb != NULL) {
      cb(ctx, (const uint8_t*)utf8.bytes, (size_t)utf8.length);
    }
  }
}

@end

static pthread_mutex_t g_get_url_hook_mu = PTHREAD_MUTEX_INITIALIZER;
static __weak NveLinkingAppleGetUrlHandler* g_active_get_url_handler = nil;

struct NveLinkingAppleUrlHook {
  void* retained_handler;
};

NveLinkingAppleUrlHook* nve_linking_apple_install_get_url_hook(
    nve_linking_apple_bytes_cb on_url,
    void* ctx) {
  if (on_url == NULL) return NULL;
  @autoreleasepool {
    NveLinkingAppleGetUrlHandler* handler =
        [[NveLinkingAppleGetUrlHandler alloc] initWithCallback:on_url ctx:ctx];
    if (handler == nil) return NULL;
    NveLinkingAppleUrlHook* hook =
        (NveLinkingAppleUrlHook*)calloc(1u, sizeof(NveLinkingAppleUrlHook));
    if (hook == NULL) return NULL;
    hook->retained_handler = (void*)CFBridgingRetain(handler);

    pthread_mutex_lock(&g_get_url_hook_mu);
    g_active_get_url_handler = handler;
    [[NSAppleEventManager sharedAppleEventManager]
        setEventHandler:handler
            andSelector:@selector(handleGetURLEvent:withReplyEvent:)
          forEventClass:NVE_AE_INTERNET_EVENT_CLASS
             andEventID:NVE_AE_GET_URL_EVENT_ID];
    pthread_mutex_unlock(&g_get_url_hook_mu);
    return hook;
  }
}

void nve_linking_apple_uninstall_get_url_hook(NveLinkingAppleUrlHook* hook) {
  if (hook == NULL) return;
  @autoreleasepool {
    NveLinkingAppleGetUrlHandler* handler =
        (NveLinkingAppleGetUrlHandler*)CFBridgingRelease(hook->retained_handler);
    hook->retained_handler = NULL;
    free(hook);
    if (handler == nil) return;
    [handler detach];

    pthread_mutex_lock(&g_get_url_hook_mu);
    if (g_active_get_url_handler == handler) {
      g_active_get_url_handler = nil;
      [[NSAppleEventManager sharedAppleEventManager]
          removeEventHandlerForEventClass:NVE_AE_INTERNET_EVENT_CLASS
                               andEventID:NVE_AE_GET_URL_EVENT_ID];
    }
    pthread_mutex_unlock(&g_get_url_hook_mu);
  }
}

#else

NveLinkingAppleUrlHook* nve_linking_apple_install_get_url_hook(
    nve_linking_apple_bytes_cb on_url,
    void* ctx) {
  (void)on_url;
  (void)ctx;
  return NULL;
}

void nve_linking_apple_uninstall_get_url_hook(NveLinkingAppleUrlHook* hook) {
  (void)hook;
}

#endif
