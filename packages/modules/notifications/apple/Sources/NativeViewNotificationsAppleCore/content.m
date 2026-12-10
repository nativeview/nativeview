/* Local notification content: validation, actions/categories, attachments, triggers, listing,
 * cancellation, and the app icon badge. */
#import "shared.h"

#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#import <pthread.h>

static pthread_mutex_t g_cat_mu = PTHREAD_MUTEX_INITIALIZER;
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

static UNNotificationCategory* nvn_make_category(
    NSString* notif_id,
    const NvNotificationsAppleShowRequest* r,
    NSMutableArray<NSString*>* out_action_ids) {
  NSMutableArray<UNNotificationAction*>* actions = [NSMutableArray arrayWithCapacity:r->action_count];
  for (size_t i = 0u; i < r->action_count; ++i) {
    const NvNotificationsAppleAction* a = &r->actions[i];
    NSString* action_id = nvn_string(a->id);
    NSString* label = nvn_clean(a->label, NO, YES) ?: action_id;
    UNNotificationActionOptions opts = UNNotificationActionOptionNone;
    if (a->foreground) opts |= UNNotificationActionOptionForeground;
    if (a->destructive) opts |= UNNotificationActionOptionDestructive;
    [out_action_ids addObject:action_id];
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

/* ---- attachments ------------------------------------------------------------------------- */

static NSString* nvn_type_hint(NSString* mime) {
  static NSDictionary<NSString*, NSString*>* map;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    map = @{
      @"image/png" : @"public.png", @"image/jpeg" : @"public.jpeg", @"image/gif" : @"com.compuserve.gif",
      @"audio/mpeg" : @"public.mp3", @"audio/mp4" : @"public.mpeg-4-audio",
      @"audio/x-m4a" : @"public.mpeg-4-audio", @"audio/wav" : @"com.microsoft.waveform-audio",
      @"audio/aiff" : @"public.aiff-audio", @"video/mp4" : @"public.mpeg-4",
      @"video/quicktime" : @"com.apple.quicktime-movie", @"video/mpeg" : @"public.mpeg",
    };
  });
  return mime != nil ? map[mime.lowercaseString] : nil;
}

/* Copies each `file://` attachment into a unique staging file (the system later moves the staged
 * copy into its own store, never the caller's file). Returns OK / UNSUPPORTED / IO_ERROR. */
static int32_t nvn_stage_attachments(
    const NvNotificationsAppleShowRequest* r,
    NSMutableArray<UNNotificationAttachment*>* out) {
  if (r->attachment_count == 0u) return NV_NOTIFICATIONS_APPLE_OK;
  NSFileManager* fm = [NSFileManager defaultManager];
  NSURL* dir = [[NSURL fileURLWithPath:NSTemporaryDirectory() isDirectory:YES]
      URLByAppendingPathComponent:@"nv-notifications-staging"
                      isDirectory:YES];
  if (![fm createDirectoryAtURL:dir withIntermediateDirectories:YES attributes:nil error:NULL]) {
    return NV_NOTIFICATIONS_APPLE_IO_ERROR;
  }
  for (size_t i = 0u; i < r->attachment_count; ++i) {
    const NvNotificationsAppleAttachment* att = &r->attachments[i];
    NSURL* src = [NSURL URLWithString:nvn_string(att->uri) ?: @""];
    if (src == nil || !src.isFileURL) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    NSString* ext = src.pathExtension.length > 0u ? src.pathExtension : nil;
    NSString* name = [[NSUUID UUID] UUIDString];
    NSURL* staged = [dir URLByAppendingPathComponent:ext != nil ? [name stringByAppendingPathExtension:ext] : name];
    if (![fm copyItemAtURL:src toURL:staged error:NULL]) return NV_NOTIFICATIONS_APPLE_IO_ERROR;
    NSString* hint = nvn_type_hint(nvn_string(att->mime_type));
    NSDictionary* opts = hint != nil ? @{UNNotificationAttachmentOptionsTypeHintKey : hint} : nil;
    NSError* err = nil;
    UNNotificationAttachment* made =
        [UNNotificationAttachment attachmentWithIdentifier:[NSString stringWithFormat:@"nv.attachment.%zu", i]
                                                       URL:staged
                                                   options:opts
                                                     error:&err];
    if (made == nil) {
      [fm removeItemAtURL:staged error:NULL];
      return NV_NOTIFICATIONS_APPLE_IO_ERROR;
    }
    [out addObject:made];
  }
  return NV_NOTIFICATIONS_APPLE_OK;
}

/* ---- triggers ---------------------------------------------------------------------------- */

static UNNotificationTrigger* nvn_make_trigger(const NvNotificationsAppleTrigger* t) {
  BOOL repeats = t->repeats != 0u;
  switch (t->kind) {
    case NV_NOTIF_TRIGGER_DELAY_SECONDS:
      return [UNTimeIntervalNotificationTrigger triggerWithTimeInterval:(NSTimeInterval)t->value_i64
                                                                repeats:repeats];
    case NV_NOTIF_TRIGGER_UNIX_TIMESTAMP_MS: {
      NSDate* at = [NSDate dateWithTimeIntervalSince1970:(NSTimeInterval)t->value_i64 / 1000.0];
      if (at.timeIntervalSinceNow <= 0.0) return nil; /* already due: deliver now */
      NSCalendarUnit units = NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay |
                             NSCalendarUnitHour | NSCalendarUnitMinute | NSCalendarUnitSecond;
      NSDateComponents* comps = [[NSCalendar currentCalendar] components:units fromDate:at];
      return [UNCalendarNotificationTrigger triggerWithDateMatchingComponents:comps repeats:NO];
    }
    case NV_NOTIF_TRIGGER_CALENDAR_DAILY:
    case NV_NOTIF_TRIGGER_CALENDAR_WEEKLY: {
      NSDateComponents* comps = [[NSDateComponents alloc] init];
      comps.hour = t->hour;
      comps.minute = t->minute;
      /* ISO 1 = Monday .. 7 = Sunday  ->  Gregorian 1 = Sunday .. 7 = Saturday. */
      if (t->kind == NV_NOTIF_TRIGGER_CALENDAR_WEEKLY) comps.weekday = (t->weekday % 7) + 1;
      return [UNCalendarNotificationTrigger triggerWithDateMatchingComponents:comps repeats:repeats];
    }
    default: return nil;
  }
}

/* ---- show / cancel ----------------------------------------------------------------------- */

/* Off the main thread: run `op` with a completion and wait (bounded); on main: fire and forget on
 * the serial work queue so ordering with later cancels is preserved. */
static int32_t nvn_submit(void (^op)(void (^done)(NSError* err))) {
  if ([NSThread isMainThread]) {
    dispatch_async(nvn_work_queue(), ^{
      (void)nvn_try(^{ op(^(NSError* err) { (void)err; }); });
    });
    return NV_NOTIFICATIONS_APPLE_OK;
  }
  __block int32_t rc = NV_NOTIFICATIONS_APPLE_OK;
  dispatch_semaphore_t sem = dispatch_semaphore_create(0);
  void (^done)(NSError*) = ^(NSError* err) {
    if (err != nil) {
      rc = ([err.domain isEqualToString:UNErrorDomain] && err.code == UNErrorCodeNotificationsNotAllowed)
               ? NV_NOTIFICATIONS_APPLE_PERMISSION_DENIED
               : NV_NOTIFICATIONS_APPLE_IO_ERROR;
    }
    dispatch_semaphore_signal(sem);
  };
  if (!nvn_try(^{ op(done); })) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
  if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, kNvnWaitNs)) != 0) {
    return NV_NOTIFICATIONS_APPLE_IO_ERROR;
  }
  return rc;
}

int32_t nv_notifications_apple_show(NvNotificationsAppleHost* host, const NvNotificationsAppleShowRequest* req) {
  if (host == NULL || req == NULL || !nvn_validate_request(req)) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  @autoreleasepool {
    UNUserNotificationCenter* center = nvn_center();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    NSString* notif_id = nvn_string(req->id);
    NSString* title = nvn_clean(req->title, NO, YES);
    if (notif_id == nil || title == nil) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;

    UNMutableNotificationContent* content = [[UNMutableNotificationContent alloc] init];
    content.title = title;
    content.body = nvn_clean(req->body, YES, NO) ?: @"";
    NSString* subtitle = nvn_clean(req->subtitle, NO, YES);
    if (subtitle != nil) content.subtitle = subtitle;
    NSString* tag = nvn_string(req->tag);
    if (tag != nil) content.threadIdentifier = tag;
    if (req->silent == 0u) content.sound = [UNNotificationSound defaultSound];
    if (req->has_badge) content.badge = @(req->badge);
    if (@available(macOS 12.0, iOS 15.0, tvOS 15.0, watchOS 8.0, *)) {
      content.interruptionLevel = req->urgency == NV_NOTIFICATIONS_URGENCY_LOW ? UNNotificationInterruptionLevelPassive
                                  : req->urgency == NV_NOTIFICATIONS_URGENCY_CRITICAL
                                      ? UNNotificationInterruptionLevelTimeSensitive
                                      : UNNotificationInterruptionLevelActive;
    }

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
    UNNotificationCategory* category = nvn_make_category(notif_id, req, action_ids);
    if (action_ids.count > 0u) user_info[NVN_KEY_ACTION_IDS] = action_ids;
    content.userInfo = user_info;
    content.categoryIdentifier = category.identifier;

    NSMutableArray<UNNotificationAttachment*>* attachments = [NSMutableArray array];
    int32_t staged = nvn_stage_attachments(req, attachments);
    if (staged != NV_NOTIFICATIONS_APPLE_OK) return staged;
    if (attachments.count > 0u) content.attachments = attachments;

    UNNotificationRequest* un_req =
        [UNNotificationRequest requestWithIdentifier:notif_id
                                             content:content
                                             trigger:nvn_make_trigger(&req->trigger)];
    return nvn_submit(^(void (^done)(NSError*)) {
      nvn_update_categories(center, category.identifier, category, NO);
      [center addNotificationRequest:un_req withCompletionHandler:done];
    });
  }
}

int32_t nv_notifications_apple_cancel(NvNotificationsAppleHost* host, const uint8_t* id, size_t id_len) {
  if (host == NULL || !nv_notif_validate_id(id, id_len)) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  @autoreleasepool {
    UNUserNotificationCenter* center = nvn_center();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    NSString* notif_id = nvn_string((NvNotificationsAppleStr){id, id_len});
    if (notif_id == nil) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
    return nvn_submit(^(void (^done)(NSError*)) {
      [center removePendingNotificationRequestsWithIdentifiers:@[ notif_id ]];
      [center removeDeliveredNotificationsWithIdentifiers:@[ notif_id ]];
      nvn_prune_category(center, notif_id);
      done(nil);
    });
  }
}

int32_t nv_notifications_apple_cancel_all(NvNotificationsAppleHost* host) {
  if (host == NULL) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  @autoreleasepool {
    UNUserNotificationCenter* center = nvn_center();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    return nvn_submit(^(void (^done)(NSError*)) {
      [center removeAllPendingNotificationRequests];
      [center removeAllDeliveredNotifications];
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
      p.title = nvn_slice(r.content.title);
      id channel = r.content.userInfo[NVN_KEY_CHANNEL];
      p.channel_id = nvn_slice([channel isKindOfClass:[NSString class]] ? channel : nil);
      p.next_fire_unix_ms = -1;
      NSDate* next = nil;
      if ([r.trigger isKindOfClass:[UNCalendarNotificationTrigger class]]) {
        next = [(UNCalendarNotificationTrigger*)r.trigger nextTriggerDate];
      } else if ([r.trigger isKindOfClass:[UNTimeIntervalNotificationTrigger class]]) {
        next = [(UNTimeIntervalNotificationTrigger*)r.trigger nextTriggerDate];
      }
      if (next != nil) p.next_fire_unix_ms = (int64_t)(next.timeIntervalSince1970 * 1000.0);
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
