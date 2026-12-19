/* Process-wide `UNUserNotificationCenterDelegate`, host registry, cold-launch buffering,
 * authorization, and foreground presentation policy. */
#import "shared.h"

/* Lets `push.m` detect a single-translation-unit build (see the end of `push.m`). */
#define NVN_TU_HAS_CORE_M 1

#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#import <stdatomic.h>
#import <stdlib.h>
#import <string.h>

static pthread_mutex_t g_install_mu = PTHREAD_MUTEX_INITIALIZER;
static id<UNUserNotificationCenterDelegate> g_delegate = nil;
static atomic_uint_fast8_t g_fg_flags = NV_NOTIFICATIONS_FG_BANNER | NV_NOTIFICATIONS_FG_SOUND |
                                       NV_NOTIFICATIONS_FG_BADGE | NV_NOTIFICATIONS_FG_LIST;
static atomic_uint_fast8_t g_cached_perm = NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
static atomic_uint_fast8_t g_perm_valid = 0u;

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
  /* Remote push only when it can actually work: bundled, and the app delegate receives the APNs
   * token (`nv_notifications_apple_push_capable`, refreshed on the main thread at install). */
#if TARGET_OS_TV || TARGET_OS_WATCH
  const uint8_t remote_push = 0u;
#else
  const uint8_t remote_push = nv_notifications_apple_push_capable();
#endif
  memset(out, 0, sizeof(*out));
  out->supports_scheduling = 1u;
  out->supports_repeating_schedule = 1u;
#if !TARGET_OS_TV
  out->supports_action_buttons = 1u;
  out->supports_inline_reply = 1u;
  out->supports_attachments = 1u;
  out->max_actions = (uint8_t)NV_MAX_NOTIFICATION_ACTIONS;
  out->max_attachments = (uint8_t)NV_MAX_NOTIFICATION_ATTACHMENTS;
#endif
  out->supports_app_badge = 1u;
  out->supports_remote_push = remote_push;
  out->supports_silent_push = remote_push;
  out->supports_foreground_policy = 1u;
  out->push_transport = remote_push ? (uint8_t)NV_NOTIFICATIONS_PUSH_TRANSPORT_APNS : 0u;
#if TARGET_OS_IOS
  if (@available(iOS 16.1, *)) {
    out->live_surface = NV_NOTIFICATIONS_LIVE_SURFACE_ACTIVITY_KIT;
    out->supports_live_promoted = 0u;
    out->supports_live_progress = 1u;
    out->supports_live_timer = 1u;
  } else {
    out->live_surface = NV_NOTIFICATIONS_LIVE_SURFACE_USER_NOTIFICATION;
  }
#elif TARGET_OS_OSX
  out->live_surface = NV_NOTIFICATIONS_LIVE_SURFACE_USER_NOTIFICATION;
  out->supports_live_promoted = 0u;
  out->supports_live_progress = 0u;
  out->supports_live_timer = 0u;
#elif !TARGET_OS_TV
  out->live_surface = NV_NOTIFICATIONS_LIVE_SURFACE_USER_NOTIFICATION;
#else
  out->live_surface = NV_NOTIFICATIONS_LIVE_SURFACE_NONE;
#endif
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
#if TARGET_OS_IOS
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

void nvn_refresh_permission(UNUserNotificationCenter* center) {
  if (center == nil) return;
  void (^handler)(UNNotificationSettings*) = ^(UNNotificationSettings* settings) {
    if (settings != nil) nvn_cache_perm(nvn_map_auth_status(settings.authorizationStatus));
  };
  (void)nvn_try(^{ [center getNotificationSettingsWithCompletionHandler:handler]; });
}

/* ---- delegate ---------------------------------------------------------------------------- */

#if !TARGET_OS_TV
static BOOL nvn_is_content_available(NSDictionary* user_info) {
  id aps = user_info[@"aps"];
  if (![aps isKindOfClass:[NSDictionary class]]) return NO;
  id flag = ((NSDictionary*)aps)[@"content-available"];
  return [flag isKindOfClass:[NSNumber class]] && [(NSNumber*)flag integerValue] == 1;
}
#endif

uint32_t nvn_tracked_action(NSDictionary* user_info, NSString* action, BOOL* foreground) {
  if (![user_info isKindOfClass:[NSDictionary class]] || action == nil) return NV_NOTIFICATIONS_NO_ACTION_INDEX;
  id ids = user_info[NVN_KEY_ACTION_IDS];
  if (![ids isKindOfClass:[NSArray class]]) return NV_NOTIFICATIONS_NO_ACTION_INDEX;
  NSUInteger idx = [(NSArray*)ids indexOfObject:action];
  if (idx == NSNotFound || idx >= (NSUInteger)NV_MAX_NOTIFICATION_ACTIONS) return NV_NOTIFICATIONS_NO_ACTION_INDEX;
  id flags = user_info[NVN_KEY_ACTION_FOREGROUND];
  if ([flags isKindOfClass:[NSArray class]] && idx < [(NSArray*)flags count]) {
    id flag = ((NSArray*)flags)[idx];
    if (foreground != NULL && [flag isKindOfClass:[NSNumber class]]) *foreground = [(NSNumber*)flag boolValue];
  }
  return (uint32_t)idx;
}

uint32_t nvn_tracked_action_for_testing(const char* user_info_json, const char* action, uint8_t* foreground) {
  if (user_info_json == NULL || action == NULL || foreground == NULL) return NV_NOTIFICATIONS_NO_ACTION_INDEX;
  @autoreleasepool {
    /* `NSJSONSerialization` reads synchronously and never retains `json`. */
    NSData* json = [NSData dataWithBytesNoCopy:(void*)user_info_json length:strlen(user_info_json) freeWhenDone:NO];
    id user_info = [NSJSONSerialization JSONObjectWithData:json options:0 error:NULL];
    BOOL fg = *foreground != 0u;
    uint32_t idx = nvn_tracked_action(user_info, [NSString stringWithUTF8String:action], &fg);
    *foreground = fg ? 1u : 0u;
    return idx;
  }
}

#if !TARGET_OS_TV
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
  /* Body taps open the app; untracked (remote-category) actions cannot be told apart. */
  ev.foreground = YES;
  ev.url = nvn_payload_url(user_info);
  ev.data = nvn_payload_data(user_info);

  NSString* action = response.actionIdentifier;
  if ([action isEqualToString:UNNotificationDismissActionIdentifier]) {
    ev.kind = NV_NOTIFICATIONS_EVENT_DISMISSED;
    ev.foreground = NO;
    ev.url = nil;
    ev.data = @[];
    return ev;
  }
  if (![action isEqualToString:UNNotificationDefaultActionIdentifier]) {
    NvNotificationsAppleStr a = nvn_slice(action);
    if (nv_notif_validate_action_id(a.ptr, a.len)) {
      ev.actionId = action;
    }
    BOOL foreground = ev.foreground;
    ev.actionIndex = nvn_tracked_action(user_info, action, &foreground);
    ev.foreground = foreground;
  }
  if ([response isKindOfClass:[UNTextInputNotificationResponse class]]) {
    ev.kind = NV_NOTIFICATIONS_EVENT_REPLIED;
    NSData* reply = [((UNTextInputNotificationResponse*)response).userText
        dataUsingEncoding:NSUTF8StringEncoding];
    /* Strip disallowed controls / Bidi overrides like every other body text, then bound it. */
    NSMutableData* clean = [NSMutableData dataWithLength:reply.length];
    size_t clean_len = 0u;
    if (reply.length > 0u && nv_notif_sanitize_body((const uint8_t*)reply.bytes, (size_t)reply.length,
                                                    (uint8_t*)clean.mutableBytes, clean.length,
                                                    &clean_len) == 0) {
      clean_len = 0u;
    }
    ev.replyText = nvn_bounded(nvn_string((NvNotificationsAppleStr){(const uint8_t*)clean.bytes, clean_len}),
                               (size_t)NV_MAX_NOTIFICATION_REPLY_BYTES) ?: @"";
  }
  return ev;
}
#endif

@interface NvnCenterDelegate : NSObject <UNUserNotificationCenterDelegate>
@property(nonatomic, weak) id<UNUserNotificationCenterDelegate> previousDelegate;
@end

@implementation NvnCenterDelegate

- (void)userNotificationCenter:(UNUserNotificationCenter*)center
       willPresentNotification:(UNNotification*)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))completionHandler {
#if !TARGET_OS_TV
  @autoreleasepool {
    UNNotificationRequest* request = notification.request;
    NSDictionary* user_info = request.content.userInfo;
    /* `content-available` payloads already reached `push_did_receive`; avoid a duplicate. */
    if ([request.trigger isKindOfClass:[UNPushNotificationTrigger class]] &&
        !nvn_is_content_available(user_info)) {
      NvnPushMessage* msg = nvn_push_message_from_payload(user_info, request.identifier, NO);
      if (msg != nil) {
        NSString* title = nvn_bounded(request.content.title, (size_t)NV_MAX_NOTIFICATION_TITLE_BYTES);
        NSString* body = nvn_bounded(request.content.body, (size_t)NV_MAX_NOTIFICATION_BODY_BYTES);
        if (title != nil) msg.title = title;
        if (body != nil) msg.body = body;
        nvn_dispatch_push(msg);
      }
    }
  }
#endif
  id<UNUserNotificationCenterDelegate> prev = self.previousDelegate;
  if (prev != nil && [prev respondsToSelector:_cmd]) {
    [prev userNotificationCenter:center
         willPresentNotification:notification
           withCompletionHandler:completionHandler];
    return;
  }
  uint8_t flags = (uint8_t)atomic_load_explicit(&g_fg_flags, memory_order_acquire);
  UNNotificationPresentationOptions opts = UNNotificationPresentationOptionNone;
#if !TARGET_OS_TV
  if ((flags & NV_NOTIFICATIONS_FG_SOUND) != 0u && notification.request.content.sound != nil) {
    opts |= UNNotificationPresentationOptionSound;
  }
#endif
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

#if !TARGET_OS_TV
- (void)userNotificationCenter:(UNUserNotificationCenter*)center
    didReceiveNotificationResponse:(UNNotificationResponse*)response
             withCompletionHandler:(void (^)(void))completionHandler {
  @autoreleasepool {
    NvnEvent* ev = nvn_event_from_response(response);
    if (ev != nil) {
      nvn_dispatch_event(ev);
      if (!ev.isRemote && [response.notification.request.content.categoryIdentifier hasPrefix:NVN_CATEGORY_PREFIX]) {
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
#endif

@end

void nv_notifications_apple_install(void) {
  nvn_bridge_listen();
  @autoreleasepool {
    UNUserNotificationCenter* center = nvn_center();
    if (center == nil) return;
    nvn_refresh_push_capable();
    pthread_mutex_lock(&g_install_mu);
    if (g_delegate != nil) {
      pthread_mutex_unlock(&g_install_mu);
      return;
    }
    NvnCenterDelegate* del = [[NvnCenterDelegate alloc] init];
    /* Another copy of this core (SwiftPM vs. Cargo) may already be the delegate; chain to it so
     * both copies observe taps and foreground pushes. */
    id<UNUserNotificationCenterDelegate> prev = center.delegate;
    if (prev != nil && ![prev isKindOfClass:[NvnCenterDelegate class]]) del.previousDelegate = prev;
    g_delegate = del;
    pthread_mutex_unlock(&g_install_mu);
    (void)nvn_try(^{ center.delegate = del; });
    nvn_refresh_permission(center);
  }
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
      nvn_refresh_permission(center);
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

static BOOL nvn_is_ephemeral(int64_t status) {
#if TARGET_OS_IOS
  if (@available(iOS 14.0, *)) return status == (int64_t)UNAuthorizationStatusEphemeral;
#endif
  (void)status;
  return NO;
}

uint8_t nvn_authorization_outcome(uint8_t granted, uint8_t provisional, int64_t status) {
  uint8_t recorded = status >= 0 ? nvn_map_auth_status((UNAuthorizationStatus)status) : NV_NOTIFICATIONS_PERM_DENIED;
  if (granted == 0u) return recorded;
  /* A full grant wins; provisional stands only for a provisional request or an App Clip's
   * ephemeral authorization, otherwise the snapshot lags a full grant that still counts. */
  if (recorded == NV_NOTIFICATIONS_PERM_GRANTED) return NV_NOTIFICATIONS_PERM_GRANTED;
  return (provisional != 0u || nvn_is_ephemeral(status)) ? NV_NOTIFICATIONS_PERM_PROVISIONAL
                                                         : NV_NOTIFICATIONS_PERM_GRANTED;
}

/* ---- prompt coalescing ------------------------------------------------------------------- */

/* One authorization prompt runs at a time. Callers with the active prompt's `provisional` flag
 * share its answer; callers with the other flag queue and share the next prompt. */
static pthread_mutex_t g_auth_mu = PTHREAD_MUTEX_INITIALIZER;
static BOOL g_auth_active = NO;
static BOOL g_auth_provisional = NO;
static NSMutableArray<NvnAuthDone>* g_auth_waiters = nil;
/* `@[@(provisional), done, start]` entries waiting for the next prompt. */
static NSMutableArray<NSArray*>* g_auth_queued = nil;

void nvn_auth_request(BOOL provisional, NvnAuthDone done, NvnAuthStart start) {
  BOOL begin = NO;
  pthread_mutex_lock(&g_auth_mu);
  if (!g_auth_active) {
    g_auth_active = YES;
    g_auth_provisional = provisional;
    g_auth_waiters = [NSMutableArray arrayWithObject:[done copy]];
    begin = YES;
  } else if (g_auth_provisional == provisional) {
    [g_auth_waiters addObject:[done copy]];
  } else {
    if (g_auth_queued == nil) g_auth_queued = [NSMutableArray array];
    [g_auth_queued addObject:@[ @(provisional), [done copy], [start copy] ]];
  }
  pthread_mutex_unlock(&g_auth_mu);
  if (begin) start(provisional);
}

void nvn_auth_settle(int32_t status, uint8_t perm) {
  NvnAuthStart next = nil;
  BOOL next_provisional = NO;
  pthread_mutex_lock(&g_auth_mu);
  NSArray<NvnAuthDone>* answered = g_auth_waiters ?: @[];
  g_auth_waiters = nil;
  if (g_auth_queued.count > 0u) {
    NSArray* head = g_auth_queued.firstObject;
    next_provisional = [(NSNumber*)head[0] boolValue];
    next = head[2];
    NSIndexSet* same = [g_auth_queued indexesOfObjectsPassingTest:^BOOL(NSArray* e, NSUInteger i, BOOL* stop) {
      (void)i;
      (void)stop;
      return [(NSNumber*)e[0] boolValue] == next_provisional;
    }];
    g_auth_waiters = [NSMutableArray array];
    for (NSArray* e in [g_auth_queued objectsAtIndexes:same]) [g_auth_waiters addObject:e[1]];
    [g_auth_queued removeObjectsAtIndexes:same];
    g_auth_provisional = next_provisional;
  } else {
    g_auth_active = NO;
  }
  pthread_mutex_unlock(&g_auth_mu);
  for (NvnAuthDone done in answered) done(status, perm);
  if (next != nil) next(next_provisional);
}

void nvn_auth_request_for_testing(uint8_t provisional, nvn_auth_test_start_fn start, nvn_auth_test_done_fn done,
                                  void* ctx) {
  nvn_auth_request(provisional != 0u, ^(int32_t status, uint8_t perm) { done(ctx, status, perm); },
                   ^(BOOL p) { start(ctx, p ? 1u : 0u); });
}

/* Shows the prompt and settles every coalesced caller with the status the OS recorded. */
static void nvn_auth_prompt(BOOL provisional) {
  UNUserNotificationCenter* center = nvn_center();
  if (center == nil) {
    nvn_auth_settle(NV_NOTIFICATIONS_APPLE_UNSUPPORTED, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
    return;
  }
#if TARGET_OS_TV
  UNAuthorizationOptions opts = UNAuthorizationOptionBadge;
#else
  UNAuthorizationOptions opts =
      UNAuthorizationOptionAlert | UNAuthorizationOptionSound | UNAuthorizationOptionBadge;
#endif
  if (provisional) {
    if (@available(macOS 10.14, iOS 12.0, tvOS 12.0, watchOS 5.0, *)) {
      opts |= UNAuthorizationOptionProvisional;
    }
  }
  void (^handler)(BOOL, NSError*) = ^(BOOL granted, NSError* error) {
    if (error != nil) {
      nvn_auth_settle(NV_NOTIFICATIONS_APPLE_IO_ERROR, NV_NOTIFICATIONS_PERM_DENIED);
      return;
    }
    /* A prompt overlapping one from another copy of this core (SwiftPM and Cargo each coalesce
     * their own) may get `granted == NO` without an error on iOS 27 although the user allowed;
     * settle on the status the OS actually recorded. */
    void (^settle)(UNNotificationSettings*) = ^(UNNotificationSettings* settings) {
      uint8_t perm = nvn_authorization_outcome(granted ? 1u : 0u, provisional ? 1u : 0u,
                                               settings != nil ? (int64_t)settings.authorizationStatus : -1);
      nvn_cache_perm(perm);
      nvn_auth_settle(NV_NOTIFICATIONS_APPLE_OK, perm);
    };
    if (!nvn_try(^{ [center getNotificationSettingsWithCompletionHandler:settle]; })) settle(nil);
  };
  if (!nvn_try(^{ [center requestAuthorizationWithOptions:opts completionHandler:handler]; })) {
    nvn_auth_settle(NV_NOTIFICATIONS_APPLE_UNSUPPORTED, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
  }
}

void nvn_request_authorization(BOOL provisional, NvnAuthDone done) {
  if (nvn_center() == nil) {
    done(NV_NOTIFICATIONS_APPLE_UNSUPPORTED, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
    return;
  }
  nvn_auth_request(provisional, done, ^(BOOL p) { nvn_auth_prompt(p); });
}

uint64_t nv_notifications_apple_request_permission(
    NvNotificationsAppleHost* host,
    nv_notifications_apple_perm_cb on_done,
    void* ctx) {
  if (on_done == NULL) return 0u;
  if (host == NULL) {
    on_done(ctx, NV_NOTIFICATIONS_APPLE_INVALID_ARG, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
    return 0u;
  }
  uint64_t seq = nvn_op_add(host, NVN_OP_PERMISSION, (void*)on_done, ctx);
  if (seq == 0u) {
    on_done(ctx, NV_NOTIFICATIONS_APPLE_INTERNAL_ERROR, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
    return 0u;
  }
  @autoreleasepool {
    nvn_request_authorization(NO, ^(int32_t status, uint8_t perm) {
      nvn_op_complete(host, seq, NVN_OP_PERMISSION, ^(uint8_t kind, void* cb, void* op_ctx) {
        (void)kind;
        ((nv_notifications_apple_perm_cb)cb)(op_ctx, status, perm);
      });
    });
  }
  return nvn_op_live(seq) ? seq : 0u;
}

int32_t nv_notifications_apple_set_foreground_presentation(NvNotificationsAppleHost* host, uint8_t flags) {
  if (host == NULL || (flags & ~(uint8_t)0x0Fu) != 0u) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  if (nvn_center() == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
  atomic_store_explicit(&g_fg_flags, flags, memory_order_release);
  return NV_NOTIFICATIONS_APPLE_OK;
}
