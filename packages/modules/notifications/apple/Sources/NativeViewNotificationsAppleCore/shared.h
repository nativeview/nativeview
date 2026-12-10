/* Private declarations shared by `core.m`, `content.m`, and `push.m`. Never installed. */
#ifndef NV_NOTIFICATIONS_APPLE_SHARED_H
#define NV_NOTIFICATIONS_APPLE_SHARED_H

#import "nv/notifications/apple/core.h"

#include <nv/notifications/validation.h>

#import <Foundation/Foundation.h>
#import <UserNotifications/UserNotifications.h>

#if !__has_feature(objc_arc)
#error "NativeViewNotificationsAppleCore requires ARC (-fobjc-arc)"
#endif

/* Cargo links its own copy next to the SwiftPM/CocoaPods one; keep every non-static symbol unique. */
#ifdef NV_NOTIFICATIONS_APPLE_RUST_BUILD
#define NvnEvent NvnRsEvent
#define NvnPushMessage NvnRsPushMessage
#define NvnCenterDelegate NvnRsCenterDelegate
#define nvn_center nvn_rs_center
#define nvn_try nvn_rs_try
#define nvn_string nvn_rs_string
#define nvn_slice nvn_rs_slice
#define nvn_with_entries nvn_rs_with_entries
#define nvn_payload_data nvn_rs_payload_data
#define nvn_payload_url nvn_rs_payload_url
#define nvn_dispatch_event nvn_rs_dispatch_event
#define nvn_dispatch_push nvn_rs_dispatch_push
#define nvn_dispatch_token nvn_rs_dispatch_token
#define nvn_fail_registers_for_host nvn_rs_fail_registers_for_host
#define nvn_push_message_from_payload nvn_rs_push_message_from_payload
#define nvn_prune_category nvn_rs_prune_category
#define nvn_request_authorization nvn_rs_request_authorization
#define nvn_work_queue nvn_rs_work_queue
#endif

/* userInfo keys written by `nv_notifications_apple_show` and read back on interaction. */
#define NVN_KEY_URL @"nv_url"
#define NVN_KEY_DATA @"nv_data"
#define NVN_KEY_ACTION_IDS @"nv_action_ids"
#define NVN_KEY_CHANNEL @"nv_channel"
#define NVN_CATEGORY_PREFIX @"nv.category."

/* Owned snapshot of one interaction event (buffered across threads / cold launch). */
@interface NvnEvent : NSObject
@property(nonatomic, copy) NSString* notificationId;
@property(nonatomic, copy) NSString* actionId;
@property(nonatomic, copy) NSString* replyText;
@property(nonatomic, copy) NSString* url;
@property(nonatomic, copy) NSArray<NSArray<NSString*>*>* data;
@property(nonatomic) uint32_t actionIndex;
@property(nonatomic) uint8_t kind;
@property(nonatomic) BOOL isRemote;
@end

/* Owned snapshot of one inbound remote push. */
@interface NvnPushMessage : NSObject
@property(nonatomic, copy) NSString* messageId;
@property(nonatomic, copy) NSString* title;
@property(nonatomic, copy) NSString* body;
@property(nonatomic, copy) NSString* url;
@property(nonatomic, copy) NSArray<NSArray<NSString*>*>* data;
@property(nonatomic) int64_t receivedUnixMs;
@property(nonatomic) BOOL silent;
@end

/* `UNUserNotificationCenter.currentNotificationCenter` when bundled and available, else nil. */
UNUserNotificationCenter* nvn_center(void);
/* Runs `op` inside `@try`; returns 0 when it raised. */
int nvn_try(void (^op)(void));
/* Strict UTF-8 decode; nil for absent/invalid/empty input. */
NSString* nvn_string(NvNotificationsAppleStr s);
/* Borrowed UTF-8 view of `s` valid for the current autorelease pool (`{NULL, 0}` for nil). */
NvNotificationsAppleStr nvn_slice(NSString* s);
/* Materializes `pairs` as a C entry array for the duration of `body`. */
void nvn_with_entries(
    NSArray<NSArray<NSString*>*>* pairs,
    void (^body)(const NvNotificationsAppleDataEntry* entries, size_t count));
/* Validated key/value entries from `nv_data` (or top-level scalar keys of a remote payload). */
NSArray<NSArray<NSString*>*>* nvn_payload_data(NSDictionary* user_info);
/* Validated deep link from `nv_url` (or `url` for remote payloads); nil when absent/invalid. */
NSString* nvn_payload_url(NSDictionary* user_info);
/* Builds a push record from an APNs payload; nil when the payload is not a dictionary. */
NvnPushMessage* nvn_push_message_from_payload(
    NSDictionary* user_info,
    NSString* fallback_id,
    BOOL silent);

/* Fan-out to every live host, or buffer (bounded) while no host exists. */
void nvn_dispatch_event(NvnEvent* event);
void nvn_dispatch_push(NvnPushMessage* message);
/* Caches the token (replayed to hosts created later) and emits `push_token_changed` to every live
 * host when it changed. `token_hex == nil` clears the cache without emitting. */
void nvn_dispatch_token(NSString* token_hex, uint8_t sandbox);
/* Completes every pending `register_push` owned by `host` with `UNSUPPORTED` (host teardown). */
void nvn_fail_registers_for_host(NvNotificationsAppleHost* host);

/* Requests `alert | sound | badge` (+ `provisional`) authorization; `done(status, perm)` runs once. */
void nvn_request_authorization(BOOL provisional, void (^done)(int32_t status, uint8_t perm));

/* Serial queue used for category read-modify-write and main-thread-originated center calls. */
dispatch_queue_t nvn_work_queue(void);
/* Removes `nv.category.<id>` (or every `nv.category.*` when `notification_id == nil`). */
void nvn_prune_category(UNUserNotificationCenter* center, NSString* notification_id);

#endif /* NV_NOTIFICATIONS_APPLE_SHARED_H */
