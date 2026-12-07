#import "nv/notifications/apple/core.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <UserNotifications/UserNotifications.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#import <stdlib.h>
#import <string.h>

#if !__has_feature(objc_arc)
#error "core.m requires ARC (-fobjc-arc)"
#endif

#ifdef NV_NOTIFICATIONS_APPLE_RUST_BUILD
/* Keep Objective-C runtime class names distinct when a host links both a Rust cdylib
 * (built via build.rs) and a native Apple Swift/ObjC target in the same process. */
#define NvNotificationsAppleDelegate NvNotificationsAppleRustDelegate
#endif

static NSString* const kNvActionPrefix = @"nv.action.";

static NSString* nv_nsstring_utf8(const uint8_t* ptr, size_t len) {
  if (ptr == NULL || len == 0u) return @"";
  NSString* s = [[NSString alloc] initWithBytes:ptr length:len encoding:NSUTF8StringEncoding];
  return s != nil ? s : @"";
}

static uint8_t nv_map_auth_status(UNAuthorizationStatus status) {
  switch (status) {
    case UNAuthorizationStatusNotDetermined:
      return NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
    case UNAuthorizationStatusDenied:
      return NV_NOTIFICATIONS_PERM_DENIED;
    case UNAuthorizationStatusAuthorized:
      return NV_NOTIFICATIONS_PERM_GRANTED;
    case UNAuthorizationStatusProvisional:
      return NV_NOTIFICATIONS_PERM_PROVISIONAL;
    default:
#if TARGET_OS_IPHONE && !TARGET_OS_TV
      if (@available(iOS 14.0, *)) {
        if (status == UNAuthorizationStatusEphemeral) {
          return NV_NOTIFICATIONS_PERM_PROVISIONAL;
        }
      }
#endif
      return NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
  }
}

uint8_t nv_notifications_apple_is_bundled(void) {
  @autoreleasepool {
    NSBundle* bundle = [NSBundle mainBundle];
    if (bundle == nil) return 0u;
    NSString* bundle_id = bundle.bundleIdentifier;
    if (bundle_id == nil || bundle_id.length == 0u) return 0u;
    NSURL* bundle_url = bundle.bundleURL;
    if (bundle_url == nil) return 0u;
    NSString* path = bundle_url.path;
    if (path == nil || path.length == 0u) return 0u;
    /* Unbundled macOS test/CLI binaries can occasionally receive a synthesized identifier
     * while not living inside an `.app` / `.appex` bundle; guard both. */
#if TARGET_OS_OSX
    if (![path hasSuffix:@".app"] && ![path hasSuffix:@".appex"]) {
      return 0u;
    }
#endif
    return 1u;
  }
}

/* Safely obtains `UNUserNotificationCenter.currentNotificationCenter` ONLY when running inside
 * a real app bundle, wrapped in `@try/@catch` to prevent `NSInternalInconsistencyException`
 * from aborting unbundled/headless test processes. */
static UNUserNotificationCenter* nv_apple_center_safe(void) {
  if (!nv_notifications_apple_is_bundled()) {
    return nil;
  }
  @try {
    return [UNUserNotificationCenter currentNotificationCenter];
  } @catch (NSException* ex) {
    (void)ex;
    return nil;
  }
}

@interface NvNotificationsAppleDelegate : NSObject <UNUserNotificationCenterDelegate>
- (instancetype)initWithCallback:(nv_notifications_apple_event_cb)cb ctx:(void*)ctx;
- (void)detach;
@end

@implementation NvNotificationsAppleDelegate {
  pthread_mutex_t _mu;
  nv_notifications_apple_event_cb _cb;
  void* _ctx;
}

- (instancetype)initWithCallback:(nv_notifications_apple_event_cb)cb ctx:(void*)ctx {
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

- (void)userNotificationCenter:(UNUserNotificationCenter*)center
       willPresentNotification:(UNNotification*)notification
         withCompletionHandler:
             (void (^)(UNNotificationPresentationOptions options))completionHandler {
  (void)center;
  (void)notification;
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
  (void)center;
  @autoreleasepool {
    NSString* notif_id = response.notification.request.identifier;
    NSString* action_id = response.actionIdentifier;
    uint8_t kind = NV_NOTIFICATIONS_EVENT_CLICKED;
    uint32_t action_index = NV_NOTIFICATIONS_NO_ACTION_INDEX;

    if ([action_id isEqualToString:UNNotificationDismissActionIdentifier]) {
      kind = NV_NOTIFICATIONS_EVENT_DISMISSED;
    } else if ([action_id hasPrefix:kNvActionPrefix]) {
      NSString* suffix = [action_id substringFromIndex:kNvActionPrefix.length];
      NSInteger parsed = [suffix integerValue];
      if (parsed >= 0 && parsed < 16) {
        action_index = (uint32_t)parsed;
      }
    }

    NSData* utf8 = [notif_id dataUsingEncoding:NSUTF8StringEncoding];
    pthread_mutex_lock(&_mu);
    nv_notifications_apple_event_cb cb = _cb;
    void* ctx = _ctx;
    pthread_mutex_unlock(&_mu);

    if (cb != NULL && utf8 != nil && utf8.length > 0u) {
      cb(ctx, kind, (const uint8_t*)utf8.bytes, (size_t)utf8.length, action_index);
    }
  }
  completionHandler();
}

@end

struct NvNotificationsAppleHost {
  void* retained_delegate;
  uint8_t bundled;
};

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
      NvNotificationsAppleDelegate* del =
          [[NvNotificationsAppleDelegate alloc] initWithCallback:on_event ctx:ctx];
      if (del != nil) {
        host->retained_delegate = (void*)CFBridgingRetain(del);
        @try {
          center.delegate = del;
        } @catch (NSException* ex) {
          (void)ex;
        }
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
      if (center != nil) {
        @try {
          if (center.delegate == del) {
            center.delegate = nil;
          }
        } @catch (NSException* ex) {
          (void)ex;
        }
      }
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
    if (center == nil) {
      return NV_NOTIFICATIONS_APPLE_OK;
    }
    __block uint8_t perm = NV_NOTIFICATIONS_PERM_NOT_DETERMINED;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    @try {
      [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings* settings) {
        if (settings != nil) {
          perm = nv_map_auth_status(settings.authorizationStatus);
        }
        dispatch_semaphore_signal(sem);
      }];
    } @catch (NSException* ex) {
      (void)ex;
      return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    }
    dispatch_time_t timeout = dispatch_time(DISPATCH_TIME_NOW, (int64_t)(2 * NSEC_PER_SEC));
    if (dispatch_semaphore_wait(sem, timeout) != 0) {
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
    UNAuthorizationOptions opts =
        UNAuthorizationOptionAlert | UNAuthorizationOptionSound | UNAuthorizationOptionBadge;
    @try {
      [center requestAuthorizationWithOptions:opts
                            completionHandler:^(BOOL granted, NSError* error) {
                              if (error != nil) {
                                on_done(ctx, NV_NOTIFICATIONS_APPLE_IO_ERROR,
                                        NV_NOTIFICATIONS_PERM_DENIED);
                              } else {
                                on_done(ctx, NV_NOTIFICATIONS_APPLE_OK,
                                        granted ? NV_NOTIFICATIONS_PERM_GRANTED
                                                : NV_NOTIFICATIONS_PERM_DENIED);
                              }
                            }];
    } @catch (NSException* ex) {
      (void)ex;
      on_done(ctx, NV_NOTIFICATIONS_APPLE_UNSUPPORTED, NV_NOTIFICATIONS_PERM_NOT_DETERMINED);
    }
  }
}

int32_t nv_notifications_apple_show(
    NvNotificationsAppleHost* host,
    const NvNotificationsAppleShowRequest* req) {
  if (host == NULL || req == NULL || req->id == NULL || req->id_len == 0u ||
      req->title == NULL || req->title_len == 0u) {
    return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  }
  @autoreleasepool {
    UNUserNotificationCenter* center = nv_apple_center_safe();
    if (center == nil) {
      return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    }
    NSString* notif_id = nv_nsstring_utf8(req->id, req->id_len);
    NSString* title = nv_nsstring_utf8(req->title, req->title_len);
    NSString* body = nv_nsstring_utf8(req->body, req->body_len);
    if (notif_id.length == 0u || title.length == 0u) {
      return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
    }

    UNMutableNotificationContent* content = [[UNMutableNotificationContent alloc] init];
    content.title = title;
    content.body = body;
    if (req->subtitle != NULL && req->subtitle_len > 0u) {
      content.subtitle = nv_nsstring_utf8(req->subtitle, req->subtitle_len);
    }
    if (req->tag != NULL && req->tag_len > 0u) {
      content.threadIdentifier = nv_nsstring_utf8(req->tag, req->tag_len);
    }
    if (req->silent == 0u) {
      content.sound = [UNNotificationSound defaultSound];
    }
    if (@available(macOS 12.0, iOS 15.0, *)) {
      if (req->urgency == NV_NOTIFICATIONS_URGENCY_LOW) {
        content.interruptionLevel = UNNotificationInterruptionLevelPassive;
      } else if (req->urgency == NV_NOTIFICATIONS_URGENCY_CRITICAL) {
        content.interruptionLevel = UNNotificationInterruptionLevelTimeSensitive;
      } else {
        content.interruptionLevel = UNNotificationInterruptionLevelActive;
      }
    }

    if (req->action_count > 0u && req->action_ptrs != NULL && req->action_lens != NULL) {
      NSMutableArray<UNNotificationAction*>* actions =
          [NSMutableArray arrayWithCapacity:req->action_count];
      for (size_t i = 0u; i < req->action_count; ++i) {
        NSString* act_id = [NSString stringWithFormat:@"%@%zu", kNvActionPrefix, i];
        NSString* label = nv_nsstring_utf8(req->action_ptrs[i], req->action_lens[i]);
        UNNotificationAction* act =
            [UNNotificationAction actionWithIdentifier:act_id
                                                 title:label
                                               options:UNNotificationActionOptionForeground];
        [actions addObject:act];
      }
      NSString* cat_id = [NSString stringWithFormat:@"nv.category.%@", notif_id];
      UNNotificationCategory* category =
          [UNNotificationCategory categoryWithIdentifier:cat_id
                                                 actions:actions
                                       intentIdentifiers:@[]
                                                 options:UNNotificationCategoryOptionCustomDismissAction];
      content.categoryIdentifier = cat_id;
      dispatch_semaphore_t cat_sem = dispatch_semaphore_create(0);
      @try {
        [center getNotificationCategoriesWithCompletionHandler:^(NSSet<UNNotificationCategory*>* existing) {
          NSMutableSet<UNNotificationCategory*>* merged =
              existing != nil ? [existing mutableCopy] : [NSMutableSet set];
          [merged addObject:category];
          [center setNotificationCategories:merged];
          dispatch_semaphore_signal(cat_sem);
        }];
        dispatch_semaphore_wait(cat_sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(NSEC_PER_SEC)));
      } @catch (NSException* ex) {
        (void)ex;
      }
    }

    UNNotificationRequest* un_req =
        [UNNotificationRequest requestWithIdentifier:notif_id content:content trigger:nil];

    __block int32_t rc = NV_NOTIFICATIONS_APPLE_OK;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    @try {
      [center addNotificationRequest:un_req
               withCompletionHandler:^(NSError* error) {
                 if (error != nil) {
                   rc = NV_NOTIFICATIONS_APPLE_IO_ERROR;
                 }
                 dispatch_semaphore_signal(sem);
               }];
    } @catch (NSException* ex) {
      (void)ex;
      return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    }
    dispatch_time_t timeout = dispatch_time(DISPATCH_TIME_NOW, (int64_t)(2 * NSEC_PER_SEC));
    if (dispatch_semaphore_wait(sem, timeout) != 0) {
      return NV_NOTIFICATIONS_APPLE_IO_ERROR;
    }
    return rc;
  }
}

int32_t nv_notifications_apple_cancel(
    NvNotificationsAppleHost* host,
    const uint8_t* id,
    size_t id_len) {
  if (host == NULL || id == NULL || id_len == 0u) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  @autoreleasepool {
    UNUserNotificationCenter* center = nv_apple_center_safe();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    NSString* notif_id = nv_nsstring_utf8(id, id_len);
    if (notif_id.length == 0u) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
    @try {
      NSArray<NSString*>* ids = @[notif_id];
      [center removePendingNotificationRequestsWithIdentifiers:ids];
      [center removeDeliveredNotificationsWithIdentifiers:ids];
      return NV_NOTIFICATIONS_APPLE_OK;
    } @catch (NSException* ex) {
      (void)ex;
      return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    }
  }
}

int32_t nv_notifications_apple_cancel_all(NvNotificationsAppleHost* host) {
  if (host == NULL) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
  @autoreleasepool {
    UNUserNotificationCenter* center = nv_apple_center_safe();
    if (center == nil) return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    @try {
      [center removeAllPendingNotificationRequests];
      [center removeAllDeliveredNotifications];
      return NV_NOTIFICATIONS_APPLE_OK;
    } @catch (NSException* ex) {
      (void)ex;
      return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
    }
  }
}
