#import "nv/notifications/apple/core.h"

#include <nv/notifications/validation.h>

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <UserNotifications/UserNotifications.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#import <stdatomic.h>
#import <stdlib.h>
#import <string.h>

#if !__has_feature(objc_arc)
#error "core.m requires ARC (-fobjc-arc)"
#endif

#ifdef NV_NOTIFICATIONS_APPLE_RUST_BUILD
#define NvNotificationsAppleDelegate NvNotificationsAppleRustDelegate
#endif

static NSString* const kNvActionPrefix = @"nv.action.";
static NSString* const kNvCategoryPrefix = @"nv.category.";
static pthread_mutex_t g_nv_cat_mu = PTHREAD_MUTEX_INITIALIZER;
static _Thread_local const void* g_nv_active_delegate = NULL;
static _Thread_local size_t g_nv_active_depth = 0u;

static NSString* nv_utf8_string(const uint8_t* ptr, size_t len, NSString* fallback) {
  if (ptr == NULL || len == 0u) return fallback;
  NSString* s = [[NSString alloc] initWithBytes:ptr length:len encoding:NSUTF8StringEncoding];
  return (s != nil && s.length > 0u) ? s : fallback;
}

static int nv_parse_action_index(NSString* suffix, uint32_t* out_idx) {
  if (suffix == nil || suffix.length == 0u || suffix.length > 10u) return 0;
  uint32_t val = 0u;
  for (NSUInteger i = 0u; i < suffix.length; ++i) {
    unichar ch = [suffix characterAtIndex:i];
    if (ch < (unichar)'0' || ch > (unichar)'9') return 0;
    val = val * 10u + (uint32_t)(ch - (unichar)'0');
    if (val >= (uint32_t)NV_MAX_NOTIFICATION_ACTION_LABELS) return 0;
  }
  *out_idx = val;
  return 1;
}

static uint8_t nv_map_auth_status(UNAuthorizationStatus status) {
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

/* ARC-exception-safe thin `@try/@catch` wrappers: zero local ObjC objects inside `@try` so an
 * exception never leaks strong locals even without `-fobjc-arc-exceptions`. */
static UNUserNotificationCenter* nv_apple_center_safe(void) {
  if (!nv_notifications_apple_is_bundled()) return nil;
  @try { return [UNUserNotificationCenter currentNotificationCenter]; }
  @catch (NSException* ex) { (void)ex; return nil; }
}

static int nv_try_void(void (^op)(void)) {
  @try { op(); return 1; }
  @catch (NSException* ex) { (void)ex; return 0; }
}

/* Serialized category RMW: removes matching identifier (or prunes on `new_category == nil` /
 * `prune_all`), caps `nv.category.*` at `NV_MAX_NOTIFICATION_PENDING_EVENTS`, and inserts
 * `new_category`. Always invoked off the UI main thread. */
static void nv_apple_update_categories_bg(
    UNUserNotificationCenter* center,
    NSString* target_cat_id,
    UNNotificationCategory* new_category,
    int prune_all) {
  if (center == nil) return;
  pthread_mutex_lock(&g_nv_cat_mu);
  dispatch_semaphore_t sem = dispatch_semaphore_create(0);
  void (^handler)(NSSet<UNNotificationCategory*>*) = ^(NSSet<UNNotificationCategory*>* existing) {
    NSMutableSet<UNNotificationCategory*>* next = [NSMutableSet set];
    NSMutableArray<UNNotificationCategory*>* nv_cats = [NSMutableArray array];
    for (UNNotificationCategory* cat in existing) {
      NSString* cid = cat.identifier;
      if (prune_all && [cid hasPrefix:kNvCategoryPrefix]) continue;
      if (target_cat_id != nil && [cid isEqualToString:target_cat_id]) continue;
      if ([cid hasPrefix:kNvCategoryPrefix]) [nv_cats addObject:cat];
      else [next addObject:cat];
    }
    size_t max_keep = (new_category != nil && NV_MAX_NOTIFICATION_PENDING_EVENTS > 0u)
                          ? (size_t)(NV_MAX_NOTIFICATION_PENDING_EVENTS - 1u)
                          : (size_t)NV_MAX_NOTIFICATION_PENDING_EVENTS;
    NSUInteger start = (nv_cats.count > max_keep) ? (nv_cats.count - max_keep) : 0u;
    for (NSUInteger i = start; i < nv_cats.count; ++i) [next addObject:nv_cats[i]];
    if (new_category != nil) [next addObject:new_category];
    [center setNotificationCategories:next];
    dispatch_semaphore_signal(sem);
  };
  if (nv_try_void(^{ [center getNotificationCategoriesWithCompletionHandler:handler]; })) {
    (void)dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)NSEC_PER_SEC));
  }
  pthread_mutex_unlock(&g_nv_cat_mu);
}

@interface NvNotificationsAppleDelegate : NSObject <UNUserNotificationCenterDelegate>
@property(nonatomic, weak) id<UNUserNotificationCenterDelegate> previousDelegate;
- (instancetype)initWithCallback:(nv_notifications_apple_event_cb)cb
                             ctx:(void*)ctx
                           queue:(dispatch_queue_t)queue;
- (void)detach;
- (void)updateCachedPerm:(uint8_t)perm;
- (int)readCachedPerm:(uint8_t*)out_perm;
@end

@implementation NvNotificationsAppleDelegate {
  pthread_mutex_t _mu;
  pthread_cond_t _cond;
  nv_notifications_apple_event_cb _cb;
  void* _ctx;
  size_t _in_flight;
  uint8_t _detached;
  atomic_uint_fast8_t _cached_perm;
  atomic_uint_fast8_t _perm_valid;
  dispatch_queue_t _work_queue;
}

- (instancetype)initWithCallback:(nv_notifications_apple_event_cb)cb
                             ctx:(void*)ctx
                           queue:(dispatch_queue_t)queue {
  if ((self = [super init])) {
    pthread_mutex_init(&_mu, NULL);
    pthread_cond_init(&_cond, NULL);
    _cb = cb;
    _ctx = ctx;
    _in_flight = 0u;
    _detached = 0u;
    atomic_init(&_cached_perm, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
    atomic_init(&_perm_valid, 0u);
    _work_queue = queue;
  }
  return self;
}

- (void)dealloc {
  pthread_cond_destroy(&_cond);
  pthread_mutex_destroy(&_mu);
}

- (void)updateCachedPerm:(uint8_t)perm {
  atomic_store_explicit(&_cached_perm, perm, memory_order_release);
  atomic_store_explicit(&_perm_valid, 1u, memory_order_release);
}

- (int)readCachedPerm:(uint8_t*)out_perm {
  if (atomic_load_explicit(&_perm_valid, memory_order_acquire) == 0u) return 0;
  *out_perm = (uint8_t)atomic_load_explicit(&_cached_perm, memory_order_acquire);
  return 1;
}

- (void)detach {
  pthread_mutex_lock(&_mu);
  _detached = 1u;
  _cb = NULL;
  _ctx = NULL;
  size_t self_depth =
      (g_nv_active_delegate == (__bridge const void*)self) ? g_nv_active_depth : 0u;
  while (_in_flight > self_depth) {
    pthread_cond_wait(&_cond, &_mu);
  }
  pthread_mutex_unlock(&_mu);
}

- (void)userNotificationCenter:(UNUserNotificationCenter*)center
       willPresentNotification:(UNNotification*)notification
         withCompletionHandler:
             (void (^)(UNNotificationPresentationOptions options))completionHandler {
  id<UNUserNotificationCenterDelegate> prev = self.previousDelegate;
  pthread_mutex_lock(&_mu);
  uint8_t detached = _detached;
  pthread_mutex_unlock(&_mu);
  if (detached && prev != nil &&
      [prev respondsToSelector:@selector(userNotificationCenter:
                                        willPresentNotification:withCompletionHandler:)]) {
    [prev userNotificationCenter:center
         willPresentNotification:notification
           withCompletionHandler:completionHandler];
    return;
  }
  UNNotificationPresentationOptions opts = UNNotificationPresentationOptionSound;
  if (@available(macOS 11.0, iOS 14.0, *)) {
    opts |= UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList;
  } else {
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
    NSString* notif_id = response.notification.request.identifier;
    NSString* action_id = response.actionIdentifier;
    uint8_t kind = NV_NOTIFICATIONS_EVENT_CLICKED;
    uint32_t action_index = NV_NOTIFICATIONS_NO_ACTION_INDEX;

    if ([action_id isEqualToString:UNNotificationDismissActionIdentifier]) {
      kind = NV_NOTIFICATIONS_EVENT_DISMISSED;
    } else if ([action_id hasPrefix:kNvActionPrefix]) {
      uint32_t parsed = 0u;
      if (nv_parse_action_index([action_id substringFromIndex:kNvActionPrefix.length], &parsed)) {
        action_index = parsed;
      }
    }

    NSData* utf8 = [notif_id dataUsingEncoding:NSUTF8StringEncoding];
    pthread_mutex_lock(&_mu);
    if (_detached || _cb == NULL) {
      pthread_mutex_unlock(&_mu);
      id<UNUserNotificationCenterDelegate> prev = self.previousDelegate;
      if (prev != nil &&
          [prev respondsToSelector:@selector(userNotificationCenter:
                                       didReceiveNotificationResponse:withCompletionHandler:)]) {
        [prev userNotificationCenter:center
            didReceiveNotificationResponse:response
                     withCompletionHandler:completionHandler];
        return;
      }
      completionHandler();
      return;
    }
    nv_notifications_apple_event_cb cb = _cb;
    void* ctx = _ctx;
    _in_flight += 1u;
    pthread_mutex_unlock(&_mu);

    const void* prev_tls_del = g_nv_active_delegate;
    size_t prev_tls_depth = g_nv_active_depth;
    g_nv_active_delegate = (__bridge const void*)self;
    g_nv_active_depth = (prev_tls_del == g_nv_active_delegate) ? (prev_tls_depth + 1u) : 1u;
    if (utf8 != nil && utf8.length > 0u) {
      cb(ctx, kind, (const uint8_t*)utf8.bytes, (size_t)utf8.length, action_index);
    }
    g_nv_active_delegate = prev_tls_del;
    g_nv_active_depth = prev_tls_depth;

    pthread_mutex_lock(&_mu);
    _in_flight -= 1u;
    pthread_cond_broadcast(&_cond);
    pthread_mutex_unlock(&_mu);

    if (notif_id != nil && notif_id.length > 0u && _work_queue != nil) {
      NSString* cat_id = [NSString stringWithFormat:@"%@%@", kNvCategoryPrefix, notif_id];
      dispatch_async(_work_queue, ^{ nv_apple_update_categories_bg(center, cat_id, nil, 0); });
    }
  }
  completionHandler();
}

@end

struct NvNotificationsAppleHost {
  void* retained_delegate;
  void* retained_queue;
  uint8_t bundled;
};

static void nv_apple_refresh_perm_async(
    UNUserNotificationCenter* center,
    NvNotificationsAppleDelegate* del) {
  if (center == nil || del == nil) return;
  void (^handler)(UNNotificationSettings*) = ^(UNNotificationSettings* settings) {
    if (settings != nil) [del updateCachedPerm:nv_map_auth_status(settings.authorizationStatus)];
  };
  (void)nv_try_void(^{ [center getNotificationSettingsWithCompletionHandler:handler]; });
}

NvNotificationsAppleHost* nv_notifications_apple_create(
    nv_notifications_apple_event_cb on_event,
    void* ctx) {
  @autoreleasepool {
    NvNotificationsAppleHost* host =
        (NvNotificationsAppleHost*)calloc(1u, sizeof(NvNotificationsAppleHost));
    if (host == NULL) return NULL;
    UNUserNotificationCenter* center = nv_apple_center_safe();
    if (center != nil) {
      host->bundled = 1u;
      dispatch_queue_t q =
          dispatch_queue_create("io.nativeview.notifications.apple", DISPATCH_QUEUE_SERIAL);
      if (q != nil) host->retained_queue = (void*)CFBridgingRetain(q);
      NvNotificationsAppleDelegate* del =
          [[NvNotificationsAppleDelegate alloc] initWithCallback:on_event ctx:ctx queue:q];
      if (del != nil) {
        id<UNUserNotificationCenterDelegate> prev = center.delegate;
        if (prev != nil && ![prev isKindOfClass:[NvNotificationsAppleDelegate class]]) {
          del.previousDelegate = prev;
        }
        host->retained_delegate = (void*)CFBridgingRetain(del);
        (void)nv_try_void(^{ center.delegate = del; });
        nv_apple_refresh_perm_async(center, del);
      }
    }
    return host;
  }
}

void nv_notifications_apple_destroy(NvNotificationsAppleHost* host) {
  if (host == NULL) return;
  @autoreleasepool {
    if (host->retained_delegate != NULL) {
      NvNotificationsAppleDelegate* del =
          (NvNotificationsAppleDelegate*)CFBridgingRelease(host->retained_delegate);
      host->retained_delegate = NULL;
      [del detach];
      UNUserNotificationCenter* center = nv_apple_center_safe();
      if (center != nil && center.delegate == del) {
        id<UNUserNotificationCenterDelegate> prev = del.previousDelegate;
        (void)nv_try_void(^{ center.delegate = prev; });
      }
    }
    if (host->retained_queue != NULL) {
      (void)CFBridgingRelease(host->retained_queue);
      host->retained_queue = NULL;
    }
    free(host);
  }
}

int32_t nv_notifications_apple_check_permission(
    NvNotificationsAppleHost* host,
    uint8_t* out_perm) {
  if (host == NULL || out_perm == NULL) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  *out_perm = NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
  @autoreleasepool {
    UNUserNotificationCenter* center = nv_apple_center_safe();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_OK;
    NvNotificationsAppleDelegate* del =
        host->retained_delegate != NULL
            ? (__bridge NvNotificationsAppleDelegate*)host->retained_delegate
            : nil;

    /* Never block the UI main thread on `dispatch_semaphore_wait`. */
    if ([NSThread isMainThread]) {
      uint8_t cached = NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
      if (del != nil && [del readCachedPerm:&cached]) *out_perm = cached;
      nv_apple_refresh_perm_async(center, del);
      return NV_NOTIFICATIONS_APPLE_OK;
    }

    __block uint8_t perm = NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    void (^handler)(UNNotificationSettings*) = ^(UNNotificationSettings* settings) {
      if (settings != nil) {
        perm = nv_map_auth_status(settings.authorizationStatus);
        if (del != nil) [del updateCachedPerm:perm];
      }
      dispatch_semaphore_signal(sem);
    };
    if (!nv_try_void(^{ [center getNotificationSettingsWithCompletionHandler:handler]; })) {
      return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    }
    if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(2 * NSEC_PER_SEC))) != 0) {
      return NV_NOTIFICATIONS_APPLE_IO_ERROR;
    }
    *out_perm = perm;
    return NV_NOTIFICATIONS_APPLE_OK;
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
    UNUserNotificationCenter* center = nv_apple_center_safe();
    if (center == nil) {
      on_done(ctx, NV_NOTIFICATIONS_APPLE_UNSUPPORTED, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
      return;
    }
    NvNotificationsAppleDelegate* del =
        host->retained_delegate != NULL
            ? (__bridge NvNotificationsAppleDelegate*)host->retained_delegate
            : nil;
    UNAuthorizationOptions opts =
        UNAuthorizationOptionAlert | UNAuthorizationOptionSound | UNAuthorizationOptionBadge;
    void (^handler)(BOOL, NSError*) = ^(BOOL granted, NSError* error) {
      if (error != nil) {
        on_done(ctx, NV_NOTIFICATIONS_APPLE_IO_ERROR, NV_NOTIFICATIONS_PERM_DENIED);
      } else {
        uint8_t next_perm = granted ? NV_NOTIFICATIONS_PERM_GRANTED : NV_NOTIFICATIONS_PERM_DENIED;
        if (del != nil) [del updateCachedPerm:next_perm];
        on_done(ctx, NV_NOTIFICATIONS_APPLE_OK, next_perm);
      }
    };
    if (!nv_try_void(^{ [center requestAuthorizationWithOptions:opts completionHandler:handler]; })) {
      on_done(ctx, NV_NOTIFICATIONS_APPLE_UNSUPPORTED, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
    }
  }
}

int32_t nv_notifications_apple_show(
    NvNotificationsAppleHost* host,
    const NvNotificationsAppleShowRequest* req) {
  if (host == NULL || req == NULL ||
      (req->action_count > 0u && (req->action_ptrs == NULL || req->action_lens == NULL)) ||
      !nv_notif_validate_show_fields(
          req->id, req->id_len, req->title, req->title_len, req->body, req->body_len,
          req->subtitle, req->subtitle_len, req->tag, req->tag_len,
          req->action_ptrs, req->action_lens, req->action_count)) {
    return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  }
  uint8_t title_buf[NV_MAX_NOTIFICATION_TITLE_BYTES];
  uint8_t body_buf[NV_MAX_NOTIFICATION_BODY_BYTES];
  uint8_t sub_buf[NV_MAX_NOTIFICATION_SUBTITLE_BYTES];
  size_t title_len = 0u, body_len = 0u, sub_len = 0u;
  if (!nv_notif_sanitize_single_line(req->title, req->title_len, title_buf, sizeof(title_buf), &title_len) ||
      !nv_notif_sanitize_body(req->body, req->body_len, body_buf, sizeof(body_buf), &body_len) ||
      !nv_notif_sanitize_single_line(req->subtitle, req->subtitle_len, sub_buf, sizeof(sub_buf), &sub_len)) {
    return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  }
  if (!nv_notif_has_visible_content(sub_buf, sub_len)) sub_len = 0u;

  @autoreleasepool {
    UNUserNotificationCenter* center = nv_apple_center_safe();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;

    NSString* notif_id = nv_utf8_string(req->id, req->id_len, nil);
    NSString* title = nv_utf8_string(title_buf, title_len, nil);
    if (notif_id == nil || title == nil) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;

    UNMutableNotificationContent* content = [[UNMutableNotificationContent alloc] init];
    content.title = title;
    content.body = nv_utf8_string(body_buf, body_len, @"");
    if (sub_len > 0u) {
      content.subtitle = nv_utf8_string(sub_buf, sub_len, @"");
    }
    if (req->tag != NULL && req->tag_len > 0u) {
      content.threadIdentifier = nv_utf8_string(req->tag, req->tag_len, @"");
    }
    if (req->silent == 0u) content.sound = [UNNotificationSound defaultSound];
    if (@available(macOS 12.0, iOS 15.0, *)) {
      content.interruptionLevel = (req->urgency == NV_NOTIFICATIONS_URGENCY_LOW)
                                      ? UNNotificationInterruptionLevelPassive
                                      : (req->urgency == NV_NOTIFICATIONS_URGENCY_CRITICAL)
                                            ? UNNotificationInterruptionLevelTimeSensitive
                                            : UNNotificationInterruptionLevelActive;
    }

    NSString* cat_id = nil;
    UNNotificationCategory* category = nil;
    if (req->action_count > 0u) {
      NSMutableArray<UNNotificationAction*>* actions =
          [NSMutableArray arrayWithCapacity:req->action_count];
      for (size_t i = 0u; i < req->action_count; ++i) {
        uint8_t act_buf[NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES];
        size_t act_len = 0u;
        if (!nv_notif_sanitize_single_line(
                req->action_ptrs[i], req->action_lens[i], act_buf, sizeof(act_buf), &act_len)) {
          return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
        }
        NSString* act_id = [NSString stringWithFormat:@"%@%zu", kNvActionPrefix, i];
        NSString* label = nv_utf8_string(act_buf, act_len, @"");
        [actions addObject:[UNNotificationAction actionWithIdentifier:act_id
                                                                title:label
                                                              options:UNNotificationActionOptionForeground]];
      }
      cat_id = [NSString stringWithFormat:@"%@%@", kNvCategoryPrefix, notif_id];
      category = [UNNotificationCategory
          categoryWithIdentifier:cat_id
                         actions:actions
               intentIdentifiers:@[]
                         options:UNNotificationCategoryOptionCustomDismissAction];
      content.categoryIdentifier = cat_id;
    }

    UNNotificationRequest* un_req =
        [UNNotificationRequest requestWithIdentifier:notif_id content:content trigger:nil];
    dispatch_queue_t q =
        host->retained_queue != NULL ? (__bridge dispatch_queue_t)host->retained_queue : nil;

    /* Avoid blocking the UI main thread on `dispatch_semaphore_wait`. */
    if ([NSThread isMainThread]) {
      dispatch_queue_t target_q =
          q != nil ? q : dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0);
      dispatch_async(target_q, ^{
        if (category != nil) nv_apple_update_categories_bg(center, cat_id, category, 0);
        (void)nv_try_void(^{
          [center addNotificationRequest:un_req withCompletionHandler:^(NSError* err) { (void)err; }];
        });
      });
      return NV_NOTIFICATIONS_APPLE_OK;
    }

    if (category != nil) nv_apple_update_categories_bg(center, cat_id, category, 0);
    __block int32_t rc = NV_NOTIFICATIONS_APPLE_OK;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    void (^handler)(NSError*) = ^(NSError* error) {
      if (error != nil) rc = NV_NOTIFICATIONS_APPLE_IO_ERROR;
      dispatch_semaphore_signal(sem);
    };
    if (!nv_try_void(^{ [center addNotificationRequest:un_req withCompletionHandler:handler]; })) {
      return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    }
    if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(2 * NSEC_PER_SEC))) != 0) {
      return NV_NOTIFICATIONS_APPLE_IO_ERROR;
    }
    return rc;
  }
}

int32_t nv_notifications_apple_cancel(
    NvNotificationsAppleHost* host,
    const uint8_t* id,
    size_t id_len) {
  if (host == NULL || !nv_notif_validate_id(id, id_len)) {
    return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  }
  @autoreleasepool {
    UNUserNotificationCenter* center = nv_apple_center_safe();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    NSString* notif_id = nv_utf8_string(id, id_len, nil);
    if (notif_id == nil) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
    NSArray<NSString*>* ids = @[notif_id];
    NSString* cat_id = [NSString stringWithFormat:@"%@%@", kNvCategoryPrefix, notif_id];
    dispatch_queue_t q =
        host->retained_queue != NULL ? (__bridge dispatch_queue_t)host->retained_queue : nil;
    /* Preserve strict FIFO ordering with main-thread `show` on the same serial queue `q`. */
    if ([NSThread isMainThread] && q != nil) {
      dispatch_async(q, ^{
        (void)nv_try_void(^{
          [center removePendingNotificationRequestsWithIdentifiers:ids];
          [center removeDeliveredNotificationsWithIdentifiers:ids];
        });
        nv_apple_update_categories_bg(center, cat_id, nil, 0);
      });
      return NV_NOTIFICATIONS_APPLE_OK;
    }
    if (!nv_try_void(^{
          [center removePendingNotificationRequestsWithIdentifiers:ids];
          [center removeDeliveredNotificationsWithIdentifiers:ids];
        })) {
      return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    }
    if (q != nil) {
      dispatch_async(q, ^{ nv_apple_update_categories_bg(center, cat_id, nil, 0); });
    }
    return NV_NOTIFICATIONS_APPLE_OK;
  }
}

int32_t nv_notifications_apple_cancel_all(NvNotificationsAppleHost* host) {
  if (host == NULL) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  @autoreleasepool {
    UNUserNotificationCenter* center = nv_apple_center_safe();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    dispatch_queue_t q =
        host->retained_queue != NULL ? (__bridge dispatch_queue_t)host->retained_queue : nil;
    /* Preserve strict FIFO ordering with main-thread `show` on the same serial queue `q`. */
    if ([NSThread isMainThread] && q != nil) {
      dispatch_async(q, ^{
        (void)nv_try_void(^{
          [center removeAllPendingNotificationRequests];
          [center removeAllDeliveredNotifications];
        });
        nv_apple_update_categories_bg(center, nil, nil, 1);
      });
      return NV_NOTIFICATIONS_APPLE_OK;
    }
    if (!nv_try_void(^{
          [center removeAllPendingNotificationRequests];
          [center removeAllDeliveredNotifications];
        })) {
      return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    }
    if (q != nil) {
      dispatch_async(q, ^{ nv_apple_update_categories_bg(center, nil, nil, 1); });
    }
    return NV_NOTIFICATIONS_APPLE_OK;
  }
}
