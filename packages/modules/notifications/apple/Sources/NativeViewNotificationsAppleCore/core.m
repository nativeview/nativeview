/* Process-wide `UNUserNotificationCenterDelegate`, host registry, cold-launch buffering,
 * authorization, and foreground presentation policy. */
#import "shared.h"

#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#import <stdatomic.h>
#import <stdlib.h>
#import <string.h>

@implementation NvnEvent
@end

@implementation NvnPushMessage
@end

struct NvNotificationsAppleHost {
  NvNotificationsAppleCallbacks cbs;
  struct NvNotificationsAppleHost* next;
  size_t in_flight;
};

static pthread_mutex_t g_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t g_cond = PTHREAD_COND_INITIALIZER;
static NvNotificationsAppleHost* g_hosts = NULL;
static NSMutableArray<NvnEvent*>* g_cold_events = nil;
static NSMutableArray<NvnPushMessage*>* g_cold_push = nil;
static NSString* g_token = nil;
static uint8_t g_token_sandbox = 0u;
static id<UNUserNotificationCenterDelegate> g_delegate = nil;
static atomic_uint_fast8_t g_fg_flags = NV_NOTIFICATIONS_FG_BANNER | NV_NOTIFICATIONS_FG_SOUND |
                                       NV_NOTIFICATIONS_FG_BADGE | NV_NOTIFICATIONS_FG_LIST;
static atomic_uint_fast8_t g_cached_perm = NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
static atomic_uint_fast8_t g_perm_valid = 0u;
/* Re-entrancy guard: `destroy` from inside a callback must not wait on its own frame. */
static _Thread_local NvNotificationsAppleHost* g_active_host = NULL;
static _Thread_local size_t g_active_depth = 0u;

/* ---- shared helpers ---------------------------------------------------------------------- */

uint8_t nv_notifications_apple_is_bundled(void) {
  @autoreleasepool {
    NSBundle* bundle = [NSBundle mainBundle];
    NSString* bundle_id = bundle != nil ? bundle.bundleIdentifier : nil;
    NSString* path = (bundle != nil && bundle.bundleURL != nil) ? bundle.bundleURL.path : nil;
    if (bundle_id == nil || bundle_id.length == 0u || path == nil || path.length == 0u) return 0u;
#if TARGET_OS_OSX
    if (![path hasSuffix:@".app"] && ![path hasSuffix:@".appex"]) return 0u;
#endif
    return 1u;
  }
}

void nv_notifications_apple_capabilities(NvNotificationsAppleCapabilities* out) {
  if (out == NULL) return;
#if TARGET_OS_TV || TARGET_OS_WATCH
  const uint8_t remote_push = 0u;
#else
  const uint8_t remote_push = 1u;
#endif
  memset(out, 0, sizeof(*out));
  out->supports_scheduling = 1u;
  out->supports_repeating_schedule = 1u;
  out->supports_action_buttons = 1u;
  out->supports_inline_reply = 1u;
  out->supports_attachments = 1u;
  out->supports_app_badge = 1u;
  out->supports_remote_push = remote_push;
  out->supports_silent_push = remote_push;
  out->supports_foreground_policy = 1u;
  out->max_actions = (uint8_t)NV_MAX_NOTIFICATION_ACTIONS;
  out->max_attachments = (uint8_t)NV_MAX_NOTIFICATION_ATTACHMENTS;
  out->push_transport = remote_push ? (uint8_t)NV_NOTIFICATIONS_PUSH_TRANSPORT_APNS : 0u;
}

/* ARC-exception-safe thin `@try` wrappers: zero strong locals inside `@try`. */
UNUserNotificationCenter* nvn_center(void) {
  if (!nv_notifications_apple_is_bundled()) return nil;
  @try { return [UNUserNotificationCenter currentNotificationCenter]; }
  @catch (NSException* ex) { (void)ex; return nil; }
}

int nvn_try(void (^op)(void)) {
  @try { op(); return 1; }
  @catch (NSException* ex) { (void)ex; return 0; }
}

NSString* nvn_string(NvNotificationsAppleStr s) {
  if (s.ptr == NULL || s.len == 0u) return nil;
  NSString* out = [[NSString alloc] initWithBytes:s.ptr length:s.len encoding:NSUTF8StringEncoding];
  return out.length > 0u ? out : nil;
}

NvNotificationsAppleStr nvn_slice(NSString* s) {
  NvNotificationsAppleStr out = {NULL, 0u};
  if (s == nil) return out;
  const char* c = s.UTF8String;
  if (c == NULL) return out;
  out.ptr = (const uint8_t*)c;
  out.len = (size_t)[s lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
  return out;
}

void nvn_with_entries(
    NSArray<NSArray<NSString*>*>* pairs,
    void (^body)(const NvNotificationsAppleDataEntry* entries, size_t count)) {
  NvNotificationsAppleDataEntry entries[NV_MAX_NOTIFICATION_DATA_ENTRIES];
  size_t count = 0u;
  for (NSArray<NSString*>* pair in pairs) {
    if (count >= (size_t)NV_MAX_NOTIFICATION_DATA_ENTRIES || pair.count != 2u) break;
    entries[count].key = nvn_slice(pair[0]);
    entries[count].value = nvn_slice(pair[1]);
    count += 1u;
  }
  body(count > 0u ? entries : NULL, count);
}

dispatch_queue_t nvn_work_queue(void) {
  static dispatch_queue_t q;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    q = dispatch_queue_create("io.nativeview.notifications.apple", DISPATCH_QUEUE_SERIAL);
  });
  return q;
}

static uint8_t nvn_map_auth_status(UNAuthorizationStatus status) {
  switch (status) {
    case UNAuthorizationStatusNotDetermined: return NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
    case UNAuthorizationStatusDenied: return NV_NOTIFICATIONS_PERM_DENIED;
    case UNAuthorizationStatusAuthorized: return NV_NOTIFICATIONS_PERM_GRANTED;
    case UNAuthorizationStatusProvisional: return NV_NOTIFICATIONS_PERM_PROVISIONAL;
    default:
#if TARGET_OS_IPHONE && !TARGET_OS_TV
      if (@available(iOS 14.0, *)) {
        if (status == UNAuthorizationStatusEphemeral) return NV_NOTIFICATIONS_PERM_PROVISIONAL;
      }
#endif
      return NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
  }
}

static void nvn_cache_perm(uint8_t perm) {
  atomic_store_explicit(&g_cached_perm, perm, memory_order_release);
  atomic_store_explicit(&g_perm_valid, 1u, memory_order_release);
}

static void nvn_refresh_perm_async(UNUserNotificationCenter* center) {
  if (center == nil) return;
  void (^handler)(UNNotificationSettings*) = ^(UNNotificationSettings* settings) {
    if (settings != nil) nvn_cache_perm(nvn_map_auth_status(settings.authorizationStatus));
  };
  (void)nvn_try(^{ [center getNotificationSettingsWithCompletionHandler:handler]; });
}

/* ---- fan-out ----------------------------------------------------------------------------- */

typedef void (^NvnInvoke)(const NvNotificationsAppleCallbacks* cbs);

static void nvn_invoke_host(NvNotificationsAppleHost* host, NvnInvoke invoke) {
  NvNotificationsAppleHost* prev_host = g_active_host;
  size_t prev_depth = g_active_depth;
  g_active_host = host;
  g_active_depth = (prev_host == host) ? prev_depth + 1u : 1u;
  invoke(&host->cbs);
  g_active_host = prev_host;
  g_active_depth = prev_depth;
}

static void nvn_release_hosts(NvNotificationsAppleHost* const* hosts, size_t count) {
  pthread_mutex_lock(&g_mu);
  for (size_t i = 0u; i < count; ++i) hosts[i]->in_flight -= 1u;
  pthread_cond_broadcast(&g_cond);
  pthread_mutex_unlock(&g_mu);
}

/* Invokes `invoke` on every live host; when none exists, appends `item` to `*buffer` (bounded). */
static void nvn_fan_out(NvnInvoke invoke, id item, NSMutableArray* __strong* buffer) {
  pthread_mutex_lock(&g_mu);
  size_t count = 0u;
  for (NvNotificationsAppleHost* h = g_hosts; h != NULL; h = h->next) count += 1u;
  if (count == 0u) {
    if (buffer != NULL && item != nil) {
      if (*buffer == nil) *buffer = [NSMutableArray array];
      if ((*buffer).count >= (NSUInteger)NV_MAX_NOTIFICATION_PENDING_EVENTS) {
        [*buffer removeObjectAtIndex:0];
      }
      [*buffer addObject:item];
    }
    pthread_mutex_unlock(&g_mu);
    return;
  }
  NvNotificationsAppleHost** hosts =
      (NvNotificationsAppleHost**)calloc(count, sizeof(NvNotificationsAppleHost*));
  if (hosts == NULL) {
    pthread_mutex_unlock(&g_mu);
    return;
  }
  size_t i = 0u;
  for (NvNotificationsAppleHost* h = g_hosts; h != NULL; h = h->next) hosts[i++] = h;
  pthread_mutex_unlock(&g_mu);
  /* Pin one host at a time: a callback may destroy a sibling host that has not run yet. */
  for (i = 0u; i < count; ++i) {
    pthread_mutex_lock(&g_mu);
    NvNotificationsAppleHost* live = g_hosts;
    while (live != NULL && live != hosts[i]) live = live->next;
    if (live != NULL) live->in_flight += 1u;
    pthread_mutex_unlock(&g_mu);
    if (live == NULL) continue;
    nvn_invoke_host(live, invoke);
    nvn_release_hosts(&live, 1u);
  }
  free(hosts);
}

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

static void nvn_emit_token(const NvNotificationsAppleCallbacks* cbs, NSString* hex, uint8_t sandbox) {
  if (cbs->on_push_token == NULL || hex == nil) return;
  @autoreleasepool { cbs->on_push_token(cbs->ctx, nvn_slice(hex), sandbox); }
}

void nvn_dispatch_event(NvnEvent* event) {
  nvn_fan_out(^(const NvNotificationsAppleCallbacks* cbs) { nvn_emit_event(cbs, event); },
              event, &g_cold_events);
}

void nvn_dispatch_push(NvnPushMessage* message) {
  nvn_fan_out(^(const NvNotificationsAppleCallbacks* cbs) { nvn_emit_push(cbs, message); },
              message, &g_cold_push);
}

void nvn_dispatch_token(NSString* token_hex, uint8_t sandbox) {
  pthread_mutex_lock(&g_mu);
  BOOL changed = token_hex != nil &&
                 (g_token == nil || ![g_token isEqualToString:token_hex] || g_token_sandbox != sandbox);
  g_token = [token_hex copy];
  g_token_sandbox = sandbox;
  pthread_mutex_unlock(&g_mu);
  if (!changed) return;
  nvn_fan_out(^(const NvNotificationsAppleCallbacks* cbs) { nvn_emit_token(cbs, token_hex, sandbox); },
              nil, NULL);
}

/* ---- delegate ---------------------------------------------------------------------------- */

static BOOL nvn_is_content_available(NSDictionary* user_info) {
  id aps = user_info[@"aps"];
  if (![aps isKindOfClass:[NSDictionary class]]) return NO;
  id flag = ((NSDictionary*)aps)[@"content-available"];
  return [flag isKindOfClass:[NSNumber class]] && [(NSNumber*)flag integerValue] == 1;
}

static NvnEvent* nvn_event_from_response(UNNotificationResponse* response) {
  UNNotificationRequest* request = response.notification.request;
  NSString* notif_id = request.identifier;
  NSData* id_utf8 = [notif_id dataUsingEncoding:NSUTF8StringEncoding];
  if (id_utf8 == nil || !nv_notif_validate_id((const uint8_t*)id_utf8.bytes, (size_t)id_utf8.length)) {
    return nil;
  }
  NSDictionary* user_info = request.content.userInfo;
  NvnEvent* ev = [[NvnEvent alloc] init];
  ev.notificationId = notif_id;
  ev.kind = NV_NOTIFICATIONS_EVENT_CLICKED;
  ev.actionIndex = NV_NOTIFICATIONS_NO_ACTION_INDEX;
  ev.isRemote = [request.trigger isKindOfClass:[UNPushNotificationTrigger class]];
  ev.url = nvn_payload_url(user_info);
  ev.data = nvn_payload_data(user_info);

  NSString* action = response.actionIdentifier;
  if ([action isEqualToString:UNNotificationDismissActionIdentifier]) {
    ev.kind = NV_NOTIFICATIONS_EVENT_DISMISSED;
    ev.url = nil;
    ev.data = @[];
    return ev;
  }
  if (![action isEqualToString:UNNotificationDefaultActionIdentifier]) {
    NvNotificationsAppleStr a = nvn_slice(action);
    if (nv_notif_validate_action_id(a.ptr, a.len)) {
      ev.actionId = action;
    }
    id ids = user_info[NVN_KEY_ACTION_IDS];
    if ([ids isKindOfClass:[NSArray class]]) {
      NSUInteger idx = [(NSArray*)ids indexOfObject:action];
      if (idx != NSNotFound && idx < (NSUInteger)NV_MAX_NOTIFICATION_ACTIONS) {
        ev.actionIndex = (uint32_t)idx;
      }
    }
  }
  if ([response isKindOfClass:[UNTextInputNotificationResponse class]]) {
    ev.kind = NV_NOTIFICATIONS_EVENT_REPLIED;
    NSData* reply = [((UNTextInputNotificationResponse*)response).userText
        dataUsingEncoding:NSUTF8StringEncoding];
    const uint8_t* bytes = (const uint8_t*)reply.bytes;
    size_t len = nv_notif_utf8_floor(bytes, (size_t)reply.length, (size_t)NV_MAX_NOTIFICATION_REPLY_BYTES);
    const uint8_t* nul = len > 0u ? (const uint8_t*)memchr(bytes, 0, len) : NULL;
    if (nul != NULL) len = (size_t)(nul - bytes);
    ev.replyText = nvn_string((NvNotificationsAppleStr){bytes, len}) ?: @"";
  }
  return ev;
}

@interface NvnCenterDelegate : NSObject <UNUserNotificationCenterDelegate>
@property(nonatomic, weak) id<UNUserNotificationCenterDelegate> previousDelegate;
@end

@implementation NvnCenterDelegate

- (void)userNotificationCenter:(UNUserNotificationCenter*)center
       willPresentNotification:(UNNotification*)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))completionHandler {
  @autoreleasepool {
    UNNotificationRequest* request = notification.request;
    NSDictionary* user_info = request.content.userInfo;
    /* `content-available` payloads already reached `push_did_receive`; avoid a duplicate. */
    if ([request.trigger isKindOfClass:[UNPushNotificationTrigger class]] &&
        !nvn_is_content_available(user_info)) {
      NvnPushMessage* msg = nvn_push_message_from_payload(user_info, request.identifier, NO);
      if (msg != nil) {
        if (request.content.title.length > 0u) msg.title = request.content.title;
        if (request.content.body.length > 0u) msg.body = request.content.body;
        nvn_dispatch_push(msg);
      }
    }
  }
  id<UNUserNotificationCenterDelegate> prev = self.previousDelegate;
  if (prev != nil && [prev respondsToSelector:_cmd]) {
    [prev userNotificationCenter:center
         willPresentNotification:notification
           withCompletionHandler:completionHandler];
    return;
  }
  uint8_t flags = (uint8_t)atomic_load_explicit(&g_fg_flags, memory_order_acquire);
  UNNotificationPresentationOptions opts = UNNotificationPresentationOptionNone;
  if ((flags & NV_NOTIFICATIONS_FG_SOUND) != 0u && notification.request.content.sound != nil) {
    opts |= UNNotificationPresentationOptionSound;
  }
  if ((flags & NV_NOTIFICATIONS_FG_BADGE) != 0u) opts |= UNNotificationPresentationOptionBadge;
  if (@available(macOS 11.0, iOS 14.0, tvOS 14.0, watchOS 7.0, *)) {
    if ((flags & NV_NOTIFICATIONS_FG_BANNER) != 0u) opts |= UNNotificationPresentationOptionBanner;
    if ((flags & NV_NOTIFICATIONS_FG_LIST) != 0u) opts |= UNNotificationPresentationOptionList;
  } else if ((flags & (NV_NOTIFICATIONS_FG_BANNER | NV_NOTIFICATIONS_FG_LIST)) != 0u) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    opts |= UNNotificationPresentationOptionAlert;
#pragma clang diagnostic pop
  }
  completionHandler(opts);
}

- (void)userNotificationCenter:(UNUserNotificationCenter*)center
    didReceiveNotificationResponse:(UNNotificationResponse*)response
             withCompletionHandler:(void (^)(void))completionHandler {
  @autoreleasepool {
    NvnEvent* ev = nvn_event_from_response(response);
    if (ev != nil) {
      nvn_dispatch_event(ev);
      if (!ev.isRemote) {
        NSString* notif_id = ev.notificationId;
        dispatch_async(nvn_work_queue(), ^{ nvn_prune_category(center, notif_id); });
      }
    }
  }
  id<UNUserNotificationCenterDelegate> prev = self.previousDelegate;
  if (prev != nil && [prev respondsToSelector:_cmd]) {
    [prev userNotificationCenter:center
        didReceiveNotificationResponse:response
                 withCompletionHandler:completionHandler];
    return;
  }
  completionHandler();
}

@end

void nv_notifications_apple_install(void) {
  @autoreleasepool {
    UNUserNotificationCenter* center = nvn_center();
    if (center == nil) return;
    pthread_mutex_lock(&g_mu);
    if (g_delegate != nil) {
      pthread_mutex_unlock(&g_mu);
      return;
    }
    NvnCenterDelegate* del = [[NvnCenterDelegate alloc] init];
    id<UNUserNotificationCenterDelegate> prev = center.delegate;
    if (prev != nil && ![prev isKindOfClass:[NvnCenterDelegate class]]) del.previousDelegate = prev;
    g_delegate = del;
    pthread_mutex_unlock(&g_mu);
    (void)nvn_try(^{ center.delegate = del; });
    nvn_refresh_perm_async(center);
  }
}

/* ---- host lifecycle ---------------------------------------------------------------------- */

NvNotificationsAppleHost* nv_notifications_apple_create(const NvNotificationsAppleCallbacks* cbs) {
  NvNotificationsAppleHost* host =
      (NvNotificationsAppleHost*)calloc(1u, sizeof(NvNotificationsAppleHost));
  if (host == NULL) return NULL;
  if (cbs != NULL) host->cbs = *cbs;
  nv_notifications_apple_install();
  @autoreleasepool {
    pthread_mutex_lock(&g_mu);
    host->next = g_hosts;
    g_hosts = host;
    NSArray<NvnEvent*>* events = g_cold_events;
    NSArray<NvnPushMessage*>* pushes = g_cold_push;
    g_cold_events = nil;
    g_cold_push = nil;
    NSString* token = g_token;
    uint8_t sandbox = g_token_sandbox;
    host->in_flight += 1u;
    pthread_mutex_unlock(&g_mu);
    nvn_invoke_host(host, ^(const NvNotificationsAppleCallbacks* c) {
      nvn_emit_token(c, token, sandbox);
      for (NvnEvent* ev in events) nvn_emit_event(c, ev);
      for (NvnPushMessage* msg in pushes) nvn_emit_push(c, msg);
    });
    nvn_release_hosts(&host, 1u);
  }
  return host;
}

void nv_notifications_apple_destroy(NvNotificationsAppleHost* host) {
  if (host == NULL) return;
  nvn_fail_registers_for_host(host);
  size_t self_depth = (g_active_host == host) ? g_active_depth : 0u;
  pthread_mutex_lock(&g_mu);
  for (NvNotificationsAppleHost** link = &g_hosts; *link != NULL; link = &(*link)->next) {
    if (*link == host) {
      *link = host->next;
      break;
    }
  }
  while (host->in_flight > self_depth) pthread_cond_wait(&g_cond, &g_mu);
  pthread_mutex_unlock(&g_mu);
  free(host);
}

/* ---- authorization ----------------------------------------------------------------------- */

int32_t nv_notifications_apple_check_permission(NvNotificationsAppleHost* host, uint8_t* out_perm) {
  if (host == NULL || out_perm == NULL) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  *out_perm = NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
  @autoreleasepool {
    UNUserNotificationCenter* center = nvn_center();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_OK;
    /* Never block the UI main thread: answer from cache and refresh in the background. */
    if ([NSThread isMainThread]) {
      if (atomic_load_explicit(&g_perm_valid, memory_order_acquire) != 0u) {
        *out_perm = (uint8_t)atomic_load_explicit(&g_cached_perm, memory_order_acquire);
      }
      nvn_refresh_perm_async(center);
      return NV_NOTIFICATIONS_APPLE_OK;
    }
    __block uint8_t perm = NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    void (^handler)(UNNotificationSettings*) = ^(UNNotificationSettings* settings) {
      if (settings != nil) {
        perm = nvn_map_auth_status(settings.authorizationStatus);
        nvn_cache_perm(perm);
      }
      dispatch_semaphore_signal(sem);
    };
    if (!nvn_try(^{ [center getNotificationSettingsWithCompletionHandler:handler]; })) {
      return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    }
    if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(2 * NSEC_PER_SEC))) != 0) {
      return NV_NOTIFICATIONS_APPLE_IO_ERROR;
    }
    *out_perm = perm;
    return NV_NOTIFICATIONS_APPLE_OK;
  }
}

void nvn_request_authorization(BOOL provisional, void (^done)(int32_t status, uint8_t perm)) {
  UNUserNotificationCenter* center = nvn_center();
  if (center == nil) {
    done(NV_NOTIFICATIONS_APPLE_UNSUPPORTED, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
    return;
  }
  UNAuthorizationOptions opts =
      UNAuthorizationOptionAlert | UNAuthorizationOptionSound | UNAuthorizationOptionBadge;
  if (provisional) {
    if (@available(macOS 10.14, iOS 12.0, tvOS 12.0, watchOS 5.0, *)) {
      opts |= UNAuthorizationOptionProvisional;
    }
  }
  void (^handler)(BOOL, NSError*) = ^(BOOL granted, NSError* error) {
    if (error != nil) {
      done(NV_NOTIFICATIONS_APPLE_IO_ERROR, NV_NOTIFICATIONS_PERM_DENIED);
      return;
    }
    uint8_t perm = granted ? (provisional ? NV_NOTIFICATIONS_PERM_PROVISIONAL : NV_NOTIFICATIONS_PERM_GRANTED)
                           : NV_NOTIFICATIONS_PERM_DENIED;
    nvn_cache_perm(perm);
    nvn_refresh_perm_async(center);
    done(NV_NOTIFICATIONS_APPLE_OK, perm);
  };
  if (!nvn_try(^{ [center requestAuthorizationWithOptions:opts completionHandler:handler]; })) {
    done(NV_NOTIFICATIONS_APPLE_UNSUPPORTED, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
  }
}

void nv_notifications_apple_request_permission(
    NvNotificationsAppleHost* host,
    nv_notifications_apple_perm_cb on_done,
    void* ctx) {
  if (on_done == NULL) return;
  if (host == NULL) {
    on_done(ctx, NV_NOTIFICATIONS_APPLE_INVALID_ARG, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
    return;
  }
  @autoreleasepool {
    nvn_request_authorization(NO, ^(int32_t status, uint8_t perm) { on_done(ctx, status, perm); });
  }
}

int32_t nv_notifications_apple_set_foreground_presentation(NvNotificationsAppleHost* host, uint8_t flags) {
  if (host == NULL || (flags & ~(uint8_t)0x0Fu) != 0u) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  if (nvn_center() == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
  atomic_store_explicit(&g_fg_flags, flags, memory_order_release);
  return NV_NOTIFICATIONS_APPLE_OK;
}
