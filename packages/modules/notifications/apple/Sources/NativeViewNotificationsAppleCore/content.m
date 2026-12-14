/* Local notification content: validation, actions/categories, attachments, triggers, listing,
 * cancellation, and the app icon badge. */
#import "shared.h"

#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <math.h>
#import <pthread.h>
#import <stdatomic.h>

#if !TARGET_OS_TV
static pthread_mutex_t g_cat_mu = PTHREAD_MUTEX_INITIALIZER;
#endif
static const int64_t kNvnWaitNs = (int64_t)(2 * NSEC_PER_SEC);

/* ---- validation + sanitization ----------------------------------------------------------- */

static int nvn_valid_opt_text(NvNotificationsAppleStr s, size_t cap) {
  return s.ptr == NULL || nv_notif_validate_text(s.ptr, s.len, cap, 0);
}

static int nvn_validate_request(const NvNotificationsAppleShowRequest* r) {
  if (!nv_notif_validate_id(r->id.ptr, r->id.len) ||
      !nv_notif_validate_text(r->title.ptr, r->title.len, (size_t)NV_MAX_NOTIFICATION_TITLE_BYTES, 1) ||
      !nv_notif_validate_text(r->body.ptr, r->body.len, (size_t)NV_MAX_NOTIFICATION_BODY_BYTES, 0) ||
      !nvn_valid_opt_text(r->subtitle, (size_t)NV_MAX_NOTIFICATION_SUBTITLE_BYTES) ||
      (r->tag.ptr != NULL && !nv_notif_validate_tag(r->tag.ptr, r->tag.len)) ||
      (r->channel_id.ptr != NULL && !nv_notif_validate_channel_id(r->channel_id.ptr, r->channel_id.len)) ||
      (r->url.ptr != NULL && !nv_notif_validate_url(r->url.ptr, r->url.len)) ||
      r->urgency > NV_NOTIFICATIONS_URGENCY_CRITICAL ||
      !nv_notif_validate_trigger(r->trigger.kind, r->trigger.value_i64, r->trigger.hour,
                                 r->trigger.minute, r->trigger.weekday, r->trigger.repeats)) {
    return 0;
  }
  if (r->action_count > (size_t)NV_MAX_NOTIFICATION_ACTIONS || (r->action_count > 0u && r->actions == NULL)) {
    return 0;
  }
  for (size_t i = 0u; i < r->action_count; ++i) {
    const NvNotificationsAppleAction* a = &r->actions[i];
    if (!nv_notif_validate_action(a->kind, a->id.ptr, a->id.len, a->label.ptr, a->label.len,
                                  a->input_placeholder.ptr, a->input_placeholder.len,
                                  a->submit_label.ptr, a->submit_label.len)) {
      return 0;
    }
    for (size_t j = 0u; j < i; ++j) {
      const NvNotificationsAppleStr* prev = &r->actions[j].id;
      if (prev->len == a->id.len && memcmp(prev->ptr, a->id.ptr, a->id.len) == 0) return 0;
    }
  }
  if (r->attachment_count > (size_t)NV_MAX_NOTIFICATION_ATTACHMENTS ||
      (r->attachment_count > 0u && r->attachments == NULL)) {
    return 0;
  }
  for (size_t i = 0u; i < r->attachment_count; ++i) {
    const NvNotificationsAppleAttachment* att = &r->attachments[i];
    if (!nv_notif_validate_attachment_uri(att->uri.ptr, att->uri.len) ||
        (att->mime_type.ptr != NULL && !nv_notif_validate_mime_type(att->mime_type.ptr, att->mime_type.len))) {
      return 0;
    }
  }
  if (r->data_count > (size_t)NV_MAX_NOTIFICATION_DATA_ENTRIES || (r->data_count > 0u && r->data == NULL)) {
    return 0;
  }
  for (size_t i = 0u; i < r->data_count; ++i) {
    const NvNotificationsAppleDataEntry* e = &r->data[i];
    if (!nv_notif_validate_data_entry(e->key.ptr, e->key.len, e->value.ptr, e->value.len)) return 0;
  }
  if (r->live != NULL) {
    const NvNotificationsAppleLive* lv = r->live;
    if (lv->phase != NV_NOTIFICATIONS_LIVE_PHASE_ACTIVE &&
        lv->phase != NV_NOTIFICATIONS_LIVE_PHASE_ENDED) {
      return 0;
    }
    if (!nvn_valid_opt_text(lv->compact_label, (size_t)NV_MAX_NOTIFICATION_LIVE_COMPACT_LABEL_BYTES)) {
      return 0;
    }
    if (lv->has_progress != 0u && lv->progress_indeterminate == 0u) {
      if (!isfinite(lv->progress_value) || lv->progress_value < 0.0f || lv->progress_value > 1.0f) {
        return 0;
      }
    }
  }
  return 1;
}

/* Sanitized copy of already-validated text; nil when empty or (with `require_visible`) blank. */
static NSString* nvn_clean(NvNotificationsAppleStr s, BOOL body, BOOL require_visible) {
  if (s.ptr == NULL || s.len == 0u) return nil;
  NSMutableData* buf = [NSMutableData dataWithLength:s.len];
  size_t out_len = 0u;
  if (!nv_notif_sanitize_utf8(s.ptr, s.len, (uint8_t*)buf.mutableBytes, s.len, &out_len, body ? 1 : 0)) {
    return nil;
  }
  if (require_visible && !nv_notif_has_visible_content((const uint8_t*)buf.bytes, out_len)) return nil;
  return nvn_string((NvNotificationsAppleStr){(const uint8_t*)buf.bytes, out_len});
}

/* ---- categories -------------------------------------------------------------------------- */

NSString* const nvn_default_category_id = @"nv.default-category";

#if !TARGET_OS_TV
/* Serialized category read-modify-write: drops `target` (or every `nv.category.*` when
 * `prune_all`), caps `nv.category.*` at `NV_MAX_NOTIFICATION_PENDING_EVENTS`, inserts `added`. */
static void nvn_update_categories(
    UNUserNotificationCenter* center,
    NSString* target,
    UNNotificationCategory* added,
    BOOL prune_all) {
  pthread_mutex_lock(&g_cat_mu);
  dispatch_semaphore_t sem = dispatch_semaphore_create(0);
  void (^handler)(NSSet<UNNotificationCategory*>*) = ^(NSSet<UNNotificationCategory*>* existing) {
    NSMutableSet<UNNotificationCategory*>* next = [NSMutableSet set];
    NSMutableArray<UNNotificationCategory*>* ours = [NSMutableArray array];
    for (UNNotificationCategory* cat in existing) {
      NSString* cid = cat.identifier;
      BOOL is_ours = [cid hasPrefix:NVN_CATEGORY_PREFIX];
      if ((prune_all && is_ours) || (target != nil && [cid isEqualToString:target])) continue;
      if (is_ours) [ours addObject:cat];
      else [next addObject:cat];
    }
    NSUInteger keep = (NSUInteger)NV_MAX_NOTIFICATION_PENDING_EVENTS - (added != nil ? 1u : 0u);
    NSUInteger start = ours.count > keep ? ours.count - keep : 0u;
    for (NSUInteger i = start; i < ours.count; ++i) [next addObject:ours[i]];
    if (added != nil) [next addObject:added];
    [center setNotificationCategories:next];
    dispatch_semaphore_signal(sem);
  };
  if (nvn_try(^{ [center getNotificationCategoriesWithCompletionHandler:handler]; })) {
    (void)dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)NSEC_PER_SEC));
  }
  pthread_mutex_unlock(&g_cat_mu);
}

void nvn_prune_category(UNUserNotificationCenter* center, NSString* notification_id) {
  if (notification_id == nil) {
    nvn_update_categories(center, nil, nil, YES);
    return;
  }
  nvn_update_categories(center, [NVN_CATEGORY_PREFIX stringByAppendingString:notification_id], nil, NO);
}

static atomic_uchar g_default_category_registered = 0u;

/* Notifications without actions share one category (still with `CustomDismissAction`, so their
 * dismissals are reported); it is registered once instead of churning the category set. */
static UNNotificationCategory* nvn_default_category(void) {
  return [UNNotificationCategory categoryWithIdentifier:nvn_default_category_id
                                                actions:@[]
                                      intentIdentifiers:@[]
                                                options:UNNotificationCategoryOptionCustomDismissAction];
}

static UNNotificationCategory* nvn_make_category(
    NSString* notif_id,
    const NvNotificationsAppleShowRequest* r,
    NSMutableArray<NSString*>* out_action_ids,
    NSMutableArray<NSNumber*>* out_action_fg) {
  if (r->action_count == 0u) return nvn_default_category();
  NSMutableArray<UNNotificationAction*>* actions = [NSMutableArray arrayWithCapacity:r->action_count];
  for (size_t i = 0u; i < r->action_count; ++i) {
    const NvNotificationsAppleAction* a = &r->actions[i];
    NSString* action_id = nvn_string(a->id);
    NSString* label = nvn_clean(a->label, NO, YES) ?: action_id;
    UNNotificationActionOptions opts = UNNotificationActionOptionNone;
    if (a->foreground) opts |= UNNotificationActionOptionForeground;
    if (a->destructive) opts |= UNNotificationActionOptionDestructive;
    [out_action_ids addObject:action_id];
    [out_action_fg addObject:@(a->foreground != 0u)];
    if (a->kind == NV_NOTIF_ACTION_TEXT_INPUT) {
      [actions addObject:[UNTextInputNotificationAction
                             actionWithIdentifier:action_id
                                            title:label
                                          options:opts
                             textInputButtonTitle:nvn_clean(a->submit_label, NO, YES) ?: label
                             textInputPlaceholder:nvn_clean(a->input_placeholder, NO, YES) ?: @""]];
    } else {
      [actions addObject:[UNNotificationAction actionWithIdentifier:action_id title:label options:opts]];
    }
  }
  /* Custom dismiss action so dismissals reach the delegate as `Dismissed` events. */
  return [UNNotificationCategory categoryWithIdentifier:[NVN_CATEGORY_PREFIX stringByAppendingString:notif_id]
                                                actions:actions
                                      intentIdentifiers:@[]
                                                options:UNNotificationCategoryOptionCustomDismissAction];
}
#else
void nvn_prune_category(UNUserNotificationCenter* center, NSString* notification_id) {
  (void)center;
  (void)notification_id;
}
#endif

/* ---- triggers ---------------------------------------------------------------------------- */

/* Longest schedule accepted for `UnixTimestampMs` (~100 years); later values are rejected. */
static const double kNvnMaxDelaySeconds = 3.2e9;

/* Builds the trigger for `t` into `*out` (nil = deliver now). Returns OK / INVALID_ARG. */
static int32_t nvn_make_trigger(const NvNotificationsAppleTrigger* t, UNNotificationTrigger** out) {
  *out = nil;
  BOOL repeats = t->repeats != 0u;
  __block UNNotificationTrigger* made = nil;
  switch (t->kind) {
    case NV_NOTIF_TRIGGER_DELAY_SECONDS: {
      NSTimeInterval secs = (NSTimeInterval)t->value_i64;
      if (secs > kNvnMaxDelaySeconds) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
      if (!nvn_try(^{ made = [UNTimeIntervalNotificationTrigger triggerWithTimeInterval:secs repeats:repeats]; })) {
        return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
      }
      break;
    }
    case NV_NOTIF_TRIGGER_UNIX_TIMESTAMP_MS: {
      /* A relative interval keeps millisecond precision (calendar components stop at seconds). */
      NSTimeInterval secs = (NSTimeInterval)t->value_i64 / 1000.0 - [NSDate date].timeIntervalSince1970;
      if (!isfinite(secs) || secs > kNvnMaxDelaySeconds) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
      if (secs <= 0.0) return NV_NOTIFICATIONS_APPLE_OK; /* already due: deliver now */
      NSTimeInterval interval = fmax(0.001, secs);
      if (!nvn_try(^{ made = [UNTimeIntervalNotificationTrigger triggerWithTimeInterval:interval repeats:NO]; })) {
        return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
      }
      break;
    }
    case NV_NOTIF_TRIGGER_CALENDAR_DAILY:
    case NV_NOTIF_TRIGGER_CALENDAR_WEEKLY: {
      NSDateComponents* comps = [[NSDateComponents alloc] init];
      comps.hour = t->hour;
      comps.minute = t->minute;
      /* ISO 1 = Monday .. 7 = Sunday  ->  Gregorian 1 = Sunday .. 7 = Saturday. */
      if (t->kind == NV_NOTIF_TRIGGER_CALENDAR_WEEKLY) comps.weekday = (t->weekday % 7) + 1;
      if (!nvn_try(^{ made = [UNCalendarNotificationTrigger triggerWithDateMatchingComponents:comps repeats:repeats]; })) {
        return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
      }
      break;
    }
    default: break;
  }
  *out = made;
  return NV_NOTIFICATIONS_APPLE_OK;
}

/* ---- show / cancel ----------------------------------------------------------------------- */

static const void* const kNvnWorkQueueKey = &kNvnWorkQueueKey;

/* iOS 27 rejects `addNotificationRequest:` / `setBadgeCount:` from an app without authorization
 * with this undocumented `UNErrorDomain` code ("Source is not authorized"), not
 * `UNErrorCodeNotificationsNotAllowed`. */
static const NSInteger kNvnErrorSourceNotAuthorized = 2003;

int32_t nvn_center_error_status(NSError* err) {
  if (err == nil) return NV_NOTIFICATIONS_APPLE_OK;
  if (![err.domain isEqualToString:UNErrorDomain] ||
      (err.code != UNErrorCodeNotificationsNotAllowed && err.code != kNvnErrorSourceNotAuthorized)) {
    return NV_NOTIFICATIONS_APPLE_IO_ERROR;
  }
  /* The OS revoked or never granted authorization: the cached answer is stale. */
  nvn_refresh_permission(nvn_center());
  return NV_NOTIFICATIONS_APPLE_PERMISSION_DENIED;
}

int32_t nvn_center_error_status_for_testing(const char* domain, int64_t code) {
  NSString* name = domain != NULL ? [NSString stringWithUTF8String:domain] : nil;
  if (name == nil) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  return nvn_center_error_status([NSError errorWithDomain:name code:(NSInteger)code userInfo:nil]);
}

/* Every center mutation runs on the serial work queue, so calls from the main thread (fire and
 * forget) and from other threads (waited for, bounded) keep their submission order. */
static int32_t nvn_submit(void (^op)(void (^done)(NSError* err))) {
  dispatch_queue_t q = nvn_work_queue();
  static dispatch_once_t once;
  dispatch_once(&once, ^{ dispatch_queue_set_specific(q, kNvnWorkQueueKey, (void*)kNvnWorkQueueKey, NULL); });
  if ([NSThread isMainThread]) {
    dispatch_async(q, ^{
      (void)nvn_try(^{ op(^(NSError* err) { (void)nvn_center_error_status(err); }); });
    });
    return NV_NOTIFICATIONS_APPLE_OK;
  }
  __block int32_t rc = NV_NOTIFICATIONS_APPLE_OK;
  dispatch_semaphore_t sem = dispatch_semaphore_create(0);
  void (^done)(NSError*) = ^(NSError* err) {
    rc = nvn_center_error_status(err);
    dispatch_semaphore_signal(sem);
  };
  __block int ok = 0;
  if (dispatch_get_specific(kNvnWorkQueueKey) != NULL) {
    ok = nvn_try(^{ op(done); });
  } else {
    dispatch_sync(q, ^{ ok = nvn_try(^{ op(done); }); });
  }
  if (!ok) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
  if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, kNvnWaitNs)) != 0) {
    return NV_NOTIFICATIONS_APPLE_IO_ERROR;
  }
  return rc;
}

int32_t nv_notifications_apple_show(NvNotificationsAppleHost* host, const NvNotificationsAppleShowRequest* req) {
  if (host == NULL || req == NULL || !nvn_validate_request(req)) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
#if TARGET_OS_TV
  if (req->action_count > 0u || req->attachment_count > 0u) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
#endif
  @autoreleasepool {
    UNUserNotificationCenter* center = nvn_center();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    NSString* notif_id = nvn_string(req->id);
    NSString* title = nvn_clean(req->title, NO, YES);
    if (notif_id == nil || title == nil) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;

    NvnLivePlan live_plan;
    memset(&live_plan, 0, sizeof(live_plan));
    if (req->live != NULL) {
      int64_t now_epoch_s = (int64_t)[NSDate date].timeIntervalSince1970;
      live_plan = nvn_live_begin(host, notif_id, req->live, now_epoch_s);
      if (live_plan.action == NVN_LIVE_ACTION_IGNORE_STALE) {
        return NV_NOTIFICATIONS_APPLE_OK;
      }
      if (live_plan.action == NVN_LIVE_ACTION_CANCEL_NOW) {
        return nvn_submit(^(void (^done)(NSError*)) {
          [center removePendingNotificationRequestsWithIdentifiers:@[ notif_id ]];
#if !TARGET_OS_TV
          [center removeDeliveredNotificationsWithIdentifiers:@[ notif_id ]];
#endif
          nvn_prune_category(center, notif_id);
          done(nil);
        });
      }
    } else {
      nvn_live_clear(host, notif_id);
    }

    UNMutableNotificationContent* content = [[UNMutableNotificationContent alloc] init];
#if !TARGET_OS_TV
    content.title = title;
    NSString* clean_body = nvn_clean(req->body, YES, NO) ?: @"";
    content.body = clean_body;
    NSString* subtitle = nvn_clean(req->subtitle, NO, YES);
    if (req->live != NULL) {
      NSString* compact = nvn_clean(req->live->compact_label, NO, YES);
      subtitle = nvn_live_format_subtitle(
          subtitle, clean_body, compact, req->live->has_progress,
          req->live->progress_indeterminate, req->live->progress_value);
    }
    if (subtitle != nil) content.subtitle = subtitle;
    NSString* tag = nvn_string(req->tag);
    if (tag != nil) content.threadIdentifier = tag;
    if (req->silent == 0u && live_plan.suppress_sound == 0u) {
      content.sound = [UNNotificationSound defaultSound];
    }
#else
    (void)title;
#endif
    if (req->has_badge) content.badge = @(req->badge);
    if (@available(macOS 12.0, iOS 15.0, tvOS 15.0, watchOS 8.0, *)) {
      content.interruptionLevel = req->urgency == NV_NOTIFICATIONS_URGENCY_LOW ? UNNotificationInterruptionLevelPassive
                                  : req->urgency == NV_NOTIFICATIONS_URGENCY_CRITICAL
                                      ? UNNotificationInterruptionLevelTimeSensitive
                                      : UNNotificationInterruptionLevelActive;
    }

#if !TARGET_OS_TV
    NSMutableDictionary* user_info = [NSMutableDictionary dictionary];
    NSString* url = nvn_string(req->url);
    if (url != nil) user_info[NVN_KEY_URL] = url;
    NSString* channel = nvn_string(req->channel_id);
    if (channel != nil) user_info[NVN_KEY_CHANNEL] = channel;
    if (req->data_count > 0u) {
      NSMutableDictionary<NSString*, NSString*>* data = [NSMutableDictionary dictionary];
      for (size_t i = 0u; i < req->data_count; ++i) {
        NSString* key = nvn_string(req->data[i].key);
        if (key != nil) data[key] = nvn_clean(req->data[i].value, YES, NO) ?: @"";
      }
      user_info[NVN_KEY_DATA] = data;
    }
    NSMutableArray<NSString*>* action_ids = [NSMutableArray array];
    NSMutableArray<NSNumber*>* action_fg = [NSMutableArray array];
    UNNotificationCategory* category = nvn_make_category(notif_id, req, action_ids, action_fg);
    if (action_ids.count > 0u) {
      user_info[NVN_KEY_ACTION_IDS] = action_ids;
      user_info[NVN_KEY_ACTION_FOREGROUND] = action_fg;
    }
    content.userInfo = user_info;
    content.categoryIdentifier = category.identifier;
#endif

    UNNotificationTrigger* trigger = nil;
    int32_t rc = nvn_make_trigger(&req->trigger, &trigger);
    if (rc != NV_NOTIFICATIONS_APPLE_OK) return rc;

#if !TARGET_OS_TV
    NSMutableArray<UNNotificationAttachment*>* attachments = [NSMutableArray array];
    NSMutableArray<NSURL*>* staged = [NSMutableArray array];
    rc = nvn_stage_attachments(req, attachments, staged);
    if (rc != NV_NOTIFICATIONS_APPLE_OK) return rc;
    if (attachments.count > 0u) content.attachments = attachments;
#endif

    __block UNNotificationRequest* un_req = nil;
    if (!nvn_try(^{ un_req = [UNNotificationRequest requestWithIdentifier:notif_id content:content trigger:trigger]; })) {
#if !TARGET_OS_TV
      nvn_discard_staged(staged);
#endif
      return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
    }
#if !TARGET_OS_TV
    BOOL shared_category = [category.identifier isEqualToString:nvn_default_category_id];
    rc = nvn_submit(^(void (^done)(NSError*)) {
      if (!shared_category) {
        nvn_update_categories(center, category.identifier, category, NO);
      } else if (atomic_exchange(&g_default_category_registered, 1u) == 0u) {
        nvn_update_categories(center, nil, category, NO);
      }
      [center addNotificationRequest:un_req
               withCompletionHandler:^(NSError* err) {
                 if (err != nil) nvn_discard_staged(staged); /* the system took nothing */
                 done(err);
               }];
    });
    if (rc == NV_NOTIFICATIONS_APPLE_UNSUPPORTED) nvn_discard_staged(staged);
#else
    rc = nvn_submit(^(void (^done)(NSError*)) {
      [center addNotificationRequest:un_req withCompletionHandler:done];
    });
#endif
    if (rc == NV_NOTIFICATIONS_APPLE_OK && live_plan.schedule_dismiss != 0u && live_plan.dismiss_delay_s > 0.0) {
      uint64_t host_id = live_plan.host_id;
      uint64_t gen = live_plan.generation;
      int64_t delay_ns = (int64_t)(fmin(live_plan.dismiss_delay_s, kNvnMaxDelaySeconds) * (double)NSEC_PER_SEC);
      dispatch_after(dispatch_time(DISPATCH_TIME_NOW, delay_ns), nvn_work_queue(), ^{
        if (!nvn_live_check_generation(host_id, notif_id, gen)) return;
        [center removePendingNotificationRequestsWithIdentifiers:@[ notif_id ]];
#if !TARGET_OS_TV
        [center removeDeliveredNotificationsWithIdentifiers:@[ notif_id ]];
#endif
        nvn_prune_category(center, notif_id);
      });
    }
    return rc;
  }
}

int32_t nv_notifications_apple_cancel(NvNotificationsAppleHost* host, const uint8_t* id, size_t id_len) {
  if (host == NULL || !nv_notif_validate_id(id, id_len)) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  @autoreleasepool {
    NSString* notif_id = nvn_string((NvNotificationsAppleStr){id, id_len});
    if (notif_id == nil) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
    nvn_live_clear(host, notif_id);
    UNUserNotificationCenter* center = nvn_center();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    return nvn_submit(^(void (^done)(NSError*)) {
      [center removePendingNotificationRequestsWithIdentifiers:@[ notif_id ]];
#if !TARGET_OS_TV
      [center removeDeliveredNotificationsWithIdentifiers:@[ notif_id ]];
#endif
      nvn_prune_category(center, notif_id);
      done(nil);
    });
  }
}

int32_t nv_notifications_apple_cancel_all(NvNotificationsAppleHost* host) {
  if (host == NULL) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  @autoreleasepool {
    nvn_live_clear_all(host);
    UNUserNotificationCenter* center = nvn_center();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    return nvn_submit(^(void (^done)(NSError*)) {
      [center removeAllPendingNotificationRequests];
#if !TARGET_OS_TV
      [center removeAllDeliveredNotifications];
#endif
      nvn_prune_category(center, nil);
      done(nil);
    });
  }
}

/* ---- listing ----------------------------------------------------------------------------- */

/* Runs `fetch` and blocks (bounded) for its completion. UN completion handlers run on a private
 * queue, so waiting is deadlock-free on any thread, including main. */
static int32_t nvn_wait(void (^fetch)(dispatch_semaphore_t sem)) {
  dispatch_semaphore_t sem = dispatch_semaphore_create(0);
  if (!nvn_try(^{ fetch(sem); })) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
  if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, kNvnWaitNs)) != 0) {
    return NV_NOTIFICATIONS_APPLE_IO_ERROR;
  }
  return NV_NOTIFICATIONS_APPLE_OK;
}

int32_t nv_notifications_apple_list_pending(
    NvNotificationsAppleHost* host,
    nv_notifications_apple_pending_cb on_item,
    void* ctx) {
  if (host == NULL || on_item == NULL) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  @autoreleasepool {
    UNUserNotificationCenter* center = nvn_center();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    __block NSArray<UNNotificationRequest*>* items = nil;
    int32_t rc = nvn_wait(^(dispatch_semaphore_t sem) {
      [center getPendingNotificationRequestsWithCompletionHandler:^(NSArray<UNNotificationRequest*>* reqs) {
        items = reqs;
        dispatch_semaphore_signal(sem);
      }];
    });
    if (rc != NV_NOTIFICATIONS_APPLE_OK) return rc;
    NSUInteger n = MIN(items.count, (NSUInteger)NV_MAX_NOTIFICATION_PENDING_LIST);
    for (NSUInteger i = 0u; i < n; ++i) {
      UNNotificationRequest* r = items[i];
      NvNotificationsApplePending p;
      memset(&p, 0, sizeof(p));
      p.id = nvn_slice(r.identifier);
      if (!nv_notif_validate_id(p.id.ptr, p.id.len)) continue;
#if !TARGET_OS_TV
      /* Titles of requests not posted by this core (remote, other SDKs) may be unbounded or hold NUL. */
      NSString* title = nvn_bounded(r.content.title, (size_t)NV_MAX_NOTIFICATION_TITLE_BYTES);
      p.title = nvn_slice(title); /* `title` outlives `on_item` below (same iteration). */
      id channel = r.content.userInfo[NVN_KEY_CHANNEL];
      p.channel_id = nvn_slice([channel isKindOfClass:[NSString class]] ? channel : nil);
#endif
      p.next_fire_unix_ms = -1;
      NSDate* next = nil;
      if ([r.trigger isKindOfClass:[UNCalendarNotificationTrigger class]]) {
        next = [(UNCalendarNotificationTrigger*)r.trigger nextTriggerDate];
      } else if ([r.trigger isKindOfClass:[UNTimeIntervalNotificationTrigger class]]) {
        next = [(UNTimeIntervalNotificationTrigger*)r.trigger nextTriggerDate];
      }
      p.next_fire_unix_ms = nvn_unix_ms(next);
      p.repeats = r.trigger.repeats ? 1u : 0u;
      on_item(ctx, &p);
    }
    return NV_NOTIFICATIONS_APPLE_OK;
  }
}

int32_t nv_notifications_apple_list_delivered(
    NvNotificationsAppleHost* host,
    nv_notifications_apple_delivered_cb on_item,
    void* ctx) {
  if (host == NULL || on_item == NULL) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
#if TARGET_OS_TV
  (void)ctx;
  return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
#else
  @autoreleasepool {
    UNUserNotificationCenter* center = nvn_center();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    __block NSArray<UNNotification*>* items = nil;
    int32_t rc = nvn_wait(^(dispatch_semaphore_t sem) {
      [center getDeliveredNotificationsWithCompletionHandler:^(NSArray<UNNotification*>* notes) {
        items = notes;
        dispatch_semaphore_signal(sem);
      }];
    });
    if (rc != NV_NOTIFICATIONS_APPLE_OK) return rc;
    NSUInteger n = MIN(items.count, (NSUInteger)NV_MAX_NOTIFICATION_PENDING_LIST);
    for (NSUInteger i = 0u; i < n; ++i) {
      NvNotificationsAppleStr id_slice = nvn_slice(items[i].request.identifier);
      if (nv_notif_validate_id(id_slice.ptr, id_slice.len)) on_item(ctx, id_slice);
    }
    return NV_NOTIFICATIONS_APPLE_OK;
  }
#endif
}

/* ---- badge ------------------------------------------------------------------------------- */

/* Pre-iOS 16 / macOS 13 fallback through the application object, resolved at runtime so the core
 * never links UIKit/AppKit (and stays safe inside app extensions). */
static void nvn_legacy_badge(NSInteger count) {
  dispatch_async(dispatch_get_main_queue(), ^{
    (void)nvn_try(^{
#if TARGET_OS_OSX
      Class cls = NSClassFromString(@"NSApplication");
      id app = [cls respondsToSelector:@selector(sharedApplication)] ? [cls valueForKey:@"sharedApplication"] : nil;
      id tile = [app valueForKey:@"dockTile"];
      [tile setValue:(count > 0 ? [@(count) stringValue] : nil) forKey:@"badgeLabel"];
#else
      Class cls = NSClassFromString(@"UIApplication");
      id app = [cls respondsToSelector:@selector(sharedApplication)] ? [cls valueForKey:@"sharedApplication"] : nil;
      [app setValue:@(count) forKey:@"applicationIconBadgeNumber"];
#endif
    });
  });
}

int32_t nv_notifications_apple_set_badge_count(NvNotificationsAppleHost* host, uint8_t has_count, uint32_t count) {
  if (host == NULL || count > (uint32_t)INT32_MAX) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  @autoreleasepool {
    UNUserNotificationCenter* center = nvn_center();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    NSInteger value = has_count ? (NSInteger)count : 0;
#if !TARGET_OS_WATCH
    if (@available(macOS 13.0, iOS 16.0, tvOS 16.0, *)) {
      return nvn_submit(^(void (^done)(NSError*)) { [center setBadgeCount:value withCompletionHandler:done]; });
    }
#endif
    nvn_legacy_badge(value);
    return NV_NOTIFICATIONS_APPLE_OK;
  }
}
