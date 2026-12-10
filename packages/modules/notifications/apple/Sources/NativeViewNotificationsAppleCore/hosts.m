/* Host registry, event fan-out, cold-launch replay, and per-host pending operations. */
#import "shared.h"

#import <pthread.h>
#import <stdatomic.h>
#import <stdlib.h>
#import <string.h>

@implementation NvnEvent
@end

@implementation NvnPushMessage
@end

@implementation NvnToken
@end

struct NvNotificationsAppleHost {
  NvNotificationsAppleCallbacks cbs;
  struct NvNotificationsAppleHost* next;
  uint64_t id;
  size_t in_flight;
  atomic_uchar destroyed;
  /* Set when `destroy` itself frees the host (it had no frame on its own thread to defer to). */
  uint8_t destroy_frees;
  uint8_t ready;
  /* Items fanned out while the host was still replaying the cold buffer (owned, CF-retained). */
  void* queued;
};

typedef struct NvnOp {
  NvNotificationsAppleHost* host;
  uint64_t seq;
  uint8_t kind;
  void* cb;
  void* ctx;
  struct NvnOp* next;
} NvnOp;

static pthread_mutex_t g_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t g_cond = PTHREAD_COND_INITIALIZER;
static NvNotificationsAppleHost* g_hosts = NULL;
static uint64_t g_next_host_id = 0u;
static uint64_t g_next_seq = 0u;
static NvnOp* g_ops = NULL;
static NSMutableArray* g_cold = nil;
static NvnToken* g_token = nil;

/* Hosts whose callbacks are on this thread's stack (innermost last). Re-entrancy deeper than the
 * cap is refused rather than tracked, so `destroy` never miscounts its own frames. */
#define NVN_MAX_STACK 64u
static _Thread_local NvNotificationsAppleHost* g_stack[NVN_MAX_STACK];
static _Thread_local size_t g_stack_len = 0u;

static size_t nvn_frames_on_this_thread(NvNotificationsAppleHost* host) {
  size_t n = 0u;
  for (size_t i = 0u; i < g_stack_len; ++i) n += (g_stack[i] == host) ? 1u : 0u;
  return n;
}

/* Releases one pin; frees the host when it was destroyed and this was the last frame. */
static void nvn_unpin(NvNotificationsAppleHost* host) {
  pthread_mutex_lock(&g_mu);
  host->in_flight -= 1u;
  BOOL free_now = atomic_load(&host->destroyed) != 0u && host->in_flight == 0u && !host->destroy_frees;
  pthread_cond_broadcast(&g_cond);
  pthread_mutex_unlock(&g_mu);
  if (free_now) free(host);
}

/* Runs `body` with `host` pinned and on this thread's stack. Caller holds one pin already. */
static void nvn_run_pinned(NvNotificationsAppleHost* host, void (^body)(void)) {
  if (g_stack_len < NVN_MAX_STACK) {
    g_stack[g_stack_len++] = host;
    body();
    g_stack_len -= 1u;
  }
  nvn_unpin(host);
}

static BOOL nvn_live(NvNotificationsAppleHost* host) {
  return host != NULL && atomic_load(&host->destroyed) == 0u;
}

/* ---- emission ---------------------------------------------------------------------------- */

static void nvn_emit_event(const NvNotificationsAppleCallbacks* cbs, NvnEvent* ev) {
  if (cbs->on_event == NULL) return;
  @autoreleasepool {
    nvn_with_entries(ev.data, ^(const NvNotificationsAppleDataEntry* entries, size_t count) {
      NvNotificationsAppleEvent raw;
      memset(&raw, 0, sizeof(raw));
      raw.id = nvn_slice(ev.notificationId);
      raw.action_id = nvn_slice(ev.actionId);
      raw.reply_text = nvn_slice(ev.replyText);
      raw.url = nvn_slice(ev.url);
      raw.data = entries;
      raw.data_count = count;
      raw.action_index = ev.actionIndex;
      raw.kind = ev.kind;
      raw.is_remote = ev.isRemote ? 1u : 0u;
      raw.foreground = ev.foreground ? 1u : 0u;
      cbs->on_event(cbs->ctx, &raw);
    });
  }
}

static void nvn_emit_push(const NvNotificationsAppleCallbacks* cbs, NvnPushMessage* msg) {
  if (cbs->on_push_message == NULL) return;
  @autoreleasepool {
    nvn_with_entries(msg.data, ^(const NvNotificationsAppleDataEntry* entries, size_t count) {
      NvNotificationsApplePushMessage raw;
      memset(&raw, 0, sizeof(raw));
      raw.id = nvn_slice(msg.messageId);
      raw.title = nvn_slice(msg.title);
      raw.body = nvn_slice(msg.body);
      raw.url = nvn_slice(msg.url);
      raw.data = entries;
      raw.data_count = count;
      raw.received_unix_ms = msg.receivedUnixMs;
      raw.silent = msg.silent ? 1u : 0u;
      cbs->on_push_message(cbs->ctx, &raw);
    });
  }
}

/* Delivers one queued item unless `host` was destroyed by an earlier callback in this frame. */
static void nvn_emit_item(NvNotificationsAppleHost* host, id item) {
  if (!nvn_live(host)) return;
  const NvNotificationsAppleCallbacks* cbs = &host->cbs;
  if ([item isKindOfClass:[NvnEvent class]]) {
    nvn_emit_event(cbs, item);
  } else if ([item isKindOfClass:[NvnPushMessage class]]) {
    nvn_emit_push(cbs, item);
  } else if ([item isKindOfClass:[NvnToken class]] && cbs->on_push_token != NULL) {
    NvnToken* token = item;
    @autoreleasepool { cbs->on_push_token(cbs->ctx, nvn_slice(token.hex), token.sandbox); }
  }
}

/* ---- fan-out ----------------------------------------------------------------------------- */

typedef struct {
  NvNotificationsAppleHost* host;
  uint64_t id;
} NvnRef;

/* Fans `item` out to every live host. `mutate` (optional) runs under the registry lock first and
 * may veto. With no host, `item` goes to the cold buffer when `buffer` is set. Hosts still
 * replaying the cold buffer queue the item, so replay order is preserved. */
static void nvn_fan_out(id item, BOOL buffer, BOOL (^mutate)(void)) {
  pthread_mutex_lock(&g_mu);
  if (mutate != nil && !mutate()) {
    pthread_mutex_unlock(&g_mu);
    return;
  }
  size_t count = 0u;
  for (NvNotificationsAppleHost* h = g_hosts; h != NULL; h = h->next) count += 1u;
  if (count == 0u) {
    if (buffer) {
      if (g_cold == nil) g_cold = [NSMutableArray array];
      if (g_cold.count >= (NSUInteger)NV_MAX_NOTIFICATION_PENDING_EVENTS) [g_cold removeObjectAtIndex:0];
      [g_cold addObject:item];
    }
    pthread_mutex_unlock(&g_mu);
    return;
  }
  NvnRef* refs = (NvnRef*)calloc(count, sizeof(NvnRef));
  size_t n = 0u;
  for (NvNotificationsAppleHost* h = g_hosts; h != NULL && refs != NULL; h = h->next) {
    if (!h->ready) {
      [(__bridge NSMutableArray*)h->queued addObject:item];
      continue;
    }
    refs[n++] = (NvnRef){h, h->id};
  }
  pthread_mutex_unlock(&g_mu);
  /* Pin one host at a time (matched by pointer AND id): a callback may destroy a sibling. */
  for (size_t i = 0u; i < n; ++i) {
    pthread_mutex_lock(&g_mu);
    NvNotificationsAppleHost* live = g_hosts;
    while (live != NULL && !(live == refs[i].host && live->id == refs[i].id)) live = live->next;
    if (live != NULL) live->in_flight += 1u;
    pthread_mutex_unlock(&g_mu);
    if (live != NULL) nvn_run_pinned(live, ^{ nvn_emit_item(live, item); });
  }
  free(refs);
}

void nvn_dispatch_event(NvnEvent* event) {
  nvn_fan_out(event, YES, nil);
}

void nvn_dispatch_push(NvnPushMessage* message) {
  nvn_fan_out(message, YES, nil);
}

void nvn_dispatch_token(NSString* token_hex, uint8_t sandbox) {
  NvnToken* token = nil;
  if (token_hex != nil) {
    token = [[NvnToken alloc] init];
    token.hex = token_hex;
    token.sandbox = sandbox;
  }
  /* Cache update and host snapshot share one critical section: a host created concurrently gets
   * the token exactly once (either from its create snapshot or from its replay queue). */
  nvn_fan_out(token ?: [NSNull null], NO, ^BOOL {
    BOOL changed = token != nil && (g_token == nil || ![g_token.hex isEqualToString:token_hex] ||
                                    g_token.sandbox != sandbox);
    g_token = token;
    return changed;
  });
}

/* ---- lifecycle ----------------------------------------------------------------------------- */

NvNotificationsAppleHost* nv_notifications_apple_create(const NvNotificationsAppleCallbacks* cbs) {
  NvNotificationsAppleHost* host =
      (NvNotificationsAppleHost*)calloc(1u, sizeof(NvNotificationsAppleHost));
  if (host == NULL) return NULL;
  if (cbs != NULL) host->cbs = *cbs;
  atomic_init(&host->destroyed, 0u);
  host->queued = (void*)CFBridgingRetain([NSMutableArray array]);
  nv_notifications_apple_install();
  @autoreleasepool {
    pthread_mutex_lock(&g_mu);
    host->id = ++g_next_host_id;
    host->next = g_hosts;
    g_hosts = host;
    NSMutableArray* replay = [NSMutableArray array];
    if (g_token != nil) [replay addObject:g_token];
    if (g_cold != nil) [replay addObjectsFromArray:g_cold];
    g_cold = nil;
    host->in_flight += 1u;
    pthread_mutex_unlock(&g_mu);
    nvn_run_pinned(host, ^{
      NSArray* batch = replay;
      for (;;) {
        for (id item in batch) nvn_emit_item(host, item);
        pthread_mutex_lock(&g_mu);
        NSMutableArray* queued = (__bridge NSMutableArray*)host->queued;
        batch = queued != nil ? [queued copy] : @[];
        [queued removeAllObjects];
        if (batch.count == 0u) host->ready = 1u; /* later fan-outs deliver directly */
        pthread_mutex_unlock(&g_mu);
        if (batch.count == 0u) break;
      }
    });
  }
  return host;
}

void nv_notifications_apple_destroy(NvNotificationsAppleHost* host) {
  if (host == NULL) return;
  nvn_fail_ops_for_host(host);
  size_t own = nvn_frames_on_this_thread(host);
  pthread_mutex_lock(&g_mu);
  for (NvNotificationsAppleHost** link = &g_hosts; *link != NULL; link = &(*link)->next) {
    if (*link == host) {
      *link = host->next;
      break;
    }
  }
  atomic_store(&host->destroyed, 1u);
  /* Exactly one side frees: `destroy` when none of its own frames remain to unwind, otherwise
   * the last `nvn_unpin` of this thread's frames (destroyed from inside its own callback). */
  BOOL free_now = own == 0u;
  host->destroy_frees = free_now ? 1u : 0u;
  void* queued = host->queued;
  host->queued = NULL;
  while (host->in_flight > own) pthread_cond_wait(&g_cond, &g_mu);
  pthread_mutex_unlock(&g_mu);
  if (queued != NULL) CFBridgingRelease(queued);
  /* Destroyed from inside its own callback: the outermost frame frees it in `nvn_unpin`. */
  if (free_now) free(host);
}

/* ---- pending operations (permission / push registration) ----------------------------------- */

uint64_t nvn_op_add(NvNotificationsAppleHost* host, uint8_t kind, void* cb, void* ctx) {
  NvnOp* op = (NvnOp*)calloc(1u, sizeof(NvnOp));
  if (op == NULL) return 0u;
  op->host = host;
  op->kind = kind;
  op->cb = cb;
  op->ctx = ctx;
  pthread_mutex_lock(&g_mu);
  op->seq = ++g_next_seq;
  op->next = g_ops;
  g_ops = op;
  pthread_mutex_unlock(&g_mu);
  return op->seq;
}

BOOL nvn_op_live(uint64_t seq) {
  pthread_mutex_lock(&g_mu);
  NvnOp* op = g_ops;
  while (op != NULL && op->seq != seq) op = op->next;
  pthread_mutex_unlock(&g_mu);
  return op != NULL;
}

void nvn_op_complete(NvNotificationsAppleHost* host, uint64_t seq, uint8_t kind, NvnOpFinish finish) {
  NvnOp* taken = NULL;
  pthread_mutex_lock(&g_mu);
  for (NvnOp** link = &g_ops; *link != NULL;) {
    NvnOp* op = *link;
    BOOL match = (host == NULL || op->host == host) && (seq == 0u || op->seq == seq) &&
                 (kind == NVN_OP_ANY || op->kind == kind);
    if (match) {
      *link = op->next;
      op->next = taken;
      taken = op;
      op->host->in_flight += 1u; /* The op's host is live: destroy drains its ops first. */
    } else {
      link = &op->next;
    }
  }
  pthread_mutex_unlock(&g_mu);
  while (taken != NULL) {
    NvnOp* next = taken->next;
    NvnOp* op = taken;
    nvn_run_pinned(op->host, ^{ finish(op->kind, op->cb, op->ctx); });
    free(op);
    taken = next;
  }
}

NvnOpFinish nvn_op_status(int32_t status) {
  return ^(uint8_t kind, void* cb, void* ctx) {
    if (kind == NVN_OP_PERMISSION) {
      ((nv_notifications_apple_perm_cb)cb)(ctx, status, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
    } else {
      ((nv_notifications_apple_register_cb)cb)(ctx, status, (NvNotificationsAppleStr){NULL, 0u}, 0u);
    }
  };
}

void nvn_fail_ops_for_host(NvNotificationsAppleHost* host) {
  nvn_op_complete(host, 0u, NVN_OP_ANY, nvn_op_status(NV_NOTIFICATIONS_APPLE_UNSUPPORTED));
}

void nv_notifications_apple_cancel_request(NvNotificationsAppleHost* host, uint64_t seq) {
  if (host == NULL || seq == 0u) return;
  nvn_op_complete(host, seq, NVN_OP_ANY, nvn_op_status(NV_NOTIFICATIONS_APPLE_CANCELLED));
}
