/* Private declarations shared by `core.m`, `hosts.m`, `content.m`, and `push.m`. Never installed. */
#ifndef NV_NOTIFICATIONS_APPLE_SHARED_H
#define NV_NOTIFICATIONS_APPLE_SHARED_H

#import <nv/notifications/apple/core.h>

#include <nv/notifications/validation.h>

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <UserNotifications/UserNotifications.h>

#if !__has_feature(objc_arc)
#error "NativeViewNotificationsAppleCore requires ARC (-fobjc-arc)"
#endif

/* Cargo links its own copy next to the SwiftPM/CocoaPods one; keep every non-static symbol unique. */
#ifdef NV_NOTIFICATIONS_APPLE_RUST_BUILD
#define NvnEvent NvnRsEvent
#define NvnPushMessage NvnRsPushMessage
#define NvnToken NvnRsToken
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
#define nvn_fail_ops_for_host nvn_rs_fail_ops_for_host
#define nvn_op_add nvn_rs_op_add
#define nvn_op_live nvn_rs_op_live
#define nvn_op_complete nvn_rs_op_complete
#define nvn_op_status nvn_rs_op_status
#define nvn_bounded nvn_rs_bounded
#define nvn_unix_ms nvn_rs_unix_ms
#define nvn_bridge_listen nvn_rs_bridge_listen
#define nvn_stage_attachments nvn_rs_stage_attachments
#define nvn_discard_staged nvn_rs_discard_staged
#define nvn_file_uri_path nvn_rs_file_uri_path
#define nvn_stage_file_for_testing nvn_rs_stage_file_for_testing
#define nvn_default_category_id nvn_rs_default_category_id
#define nvn_refresh_push_capable nvn_rs_refresh_push_capable
#define nvn_push_message_from_payload nvn_rs_push_message_from_payload
#define nvn_prune_category nvn_rs_prune_category
#define nvn_request_authorization nvn_rs_request_authorization
#define nvn_authorization_outcome nvn_rs_authorization_outcome
#define nvn_tracked_action nvn_rs_tracked_action
#define nvn_auth_request nvn_rs_auth_request
#define nvn_auth_settle nvn_rs_auth_settle
#define nvn_auth_request_for_testing nvn_rs_auth_request_for_testing
#define nvn_tracked_action_for_testing nvn_rs_tracked_action_for_testing
#define nvn_refresh_permission nvn_rs_refresh_permission
#define nvn_center_error_status nvn_rs_center_error_status
#define nvn_center_error_status_for_testing nvn_rs_center_error_status_for_testing
#define nvn_work_queue nvn_rs_work_queue
#define NvnLiveEntry NvnRsLiveEntry
#define nvn_live_begin nvn_rs_live_begin
#define nvn_live_clear nvn_rs_live_clear
#define nvn_live_clear_all nvn_rs_live_clear_all
#define nvn_live_check_generation nvn_rs_live_check_generation
#define nvn_live_format_subtitle nvn_rs_live_format_subtitle
#define nvn_live_plan_for_testing nvn_rs_live_plan_for_testing
#define nvn_live_clear_for_testing nvn_rs_live_clear_for_testing
#define nvn_live_clear_all_for_testing nvn_rs_live_clear_all_for_testing
#endif

/* userInfo keys written by `nv_notifications_apple_show` and read back on interaction. */
#define NVN_KEY_URL @"nv_url"
#define NVN_KEY_DATA @"nv_data"
#define NVN_KEY_ACTION_IDS @"nv_action_ids"
/* Per-action `UNNotificationActionOptionForeground` flags (`NSNumber` bools, parallel to ids). */
#define NVN_KEY_ACTION_FOREGROUND @"nv_action_fg"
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
@property(nonatomic) BOOL foreground;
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

/* Retained APNs registration replayed to hosts created later. */
@interface NvnToken : NSObject
@property(nonatomic, copy) NSString* hex;
@property(nonatomic) uint8_t sandbox;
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

/* Index of `action` among the tracked actions in `user_info` (`nv_action_ids`), or
 * `NV_NOTIFICATIONS_NO_ACTION_INDEX`. Overwrites `*foreground` with the action's `nv_action_fg`
 * flag when one is recorded. */
uint32_t nvn_tracked_action(NSDictionary* user_info, NSString* action, BOOL* foreground);
/* `nvn_tracked_action` over a JSON `user_info` (tests). */
uint32_t nvn_tracked_action_for_testing(const char* user_info_json, const char* action, uint8_t* foreground);

/* Fan-out to every live host, or buffer (bounded) while no host exists. */
void nvn_dispatch_event(NvnEvent* event);
void nvn_dispatch_push(NvnPushMessage* message);
/* Caches the token (replayed to hosts created later) and emits `push_token_changed` to every live
 * host when it changed. `token_hex == nil` clears the cache without emitting. */
void nvn_dispatch_token(NSString* token_hex, uint8_t sandbox);

/* Pending per-host completions (permission prompt, push registration). Completion pins the host,
 * so `destroy` waits for an in-flight callback and no callback fires after it returns. */
#define NVN_OP_ANY 0u
#define NVN_OP_PERMISSION 1u
#define NVN_OP_REGISTER 2u
typedef void (^NvnOpFinish)(uint8_t kind, void* cb, void* ctx);
/* Registers a pending op; returns its sequence number (0 when out of memory). */
uint64_t nvn_op_add(NvNotificationsAppleHost* host, uint8_t kind, void* cb, void* ctx);
/* 1 while `seq` is still pending. */
BOOL nvn_op_live(uint64_t seq);
/* Removes every op matching (`host` or any, `seq` or any, `kind` or any) and runs `finish` once
 * per op with its host pinned. */
void nvn_op_complete(NvNotificationsAppleHost* host, uint64_t seq, uint8_t kind, NvnOpFinish finish);
/* Finish block delivering `status` with empty outputs to either op kind. */
NvnOpFinish nvn_op_status(int32_t status);
/* Completes every op of `host` with `UNSUPPORTED` (host teardown). */
void nvn_fail_ops_for_host(NvNotificationsAppleHost* host);

/* `s` without NUL characters, truncated to `max_bytes` on a UTF-8 boundary; nil when empty. */
NSString* nvn_bounded(NSString* s, size_t max_bytes);
/* Unix epoch milliseconds of `date`, or -1 when absent / not representable. */
int64_t nvn_unix_ms(NSDate* date);

/* Local path of a `file://` URI (`localhost` host, percent-escapes, and literal spaces accepted);
 * nil for remote hosts, NUL bytes, or `..` components. */
NSString* nvn_file_uri_path(NSString* uri);
#if !TARGET_OS_TV
/* Stages every attachment of `r` (see `attachments.m`), appending to `out` and `staged`. On any
 * error, already staged files are removed and both arrays are emptied. */
int32_t nvn_stage_attachments(
    const NvNotificationsAppleShowRequest* r,
    NSMutableArray<UNNotificationAttachment*>* out,
    NSMutableArray<NSURL*>* staged);
#endif
/* Removes staged files that the system did not take (request failed). */
void nvn_discard_staged(NSArray<NSURL*>* staged);
int32_t nvn_stage_file_for_testing(const char* uri, uint8_t kind, char* out_path, size_t out_cap);

/* Shared category (with `CustomDismissAction`) for notifications without actions. */
extern NSString* const nvn_default_category_id;

/* Subscribes this copy of the core to APNs callbacks forwarded by other copies in the process
 * (SwiftPM and Cargo each link their own). Idempotent. */
void nvn_bridge_listen(void);
/* Recomputes `nv_notifications_apple_push_capable()` on the main thread. */
void nvn_refresh_push_capable(void);

typedef void (^NvnAuthDone)(int32_t status, uint8_t perm);
typedef void (^NvnAuthStart)(BOOL provisional);
/* Requests `alert | sound | badge` (+ `provisional`) authorization; `done(status, perm)` runs once
 * with the authorization status the OS recorded after the answer. Overlapping requests share one
 * prompt (see `nvn_auth_request`). */
void nvn_request_authorization(BOOL provisional, NvnAuthDone done);
/* Joins the active prompt when it has the same `provisional` flag, queues behind it otherwise, and
 * calls `start(provisional)` (outside the lock) when a new prompt must be shown. */
void nvn_auth_request(BOOL provisional, NvnAuthDone done, NvnAuthStart start);
/* Answers every caller of the active prompt, then starts the next queued one. */
void nvn_auth_settle(int32_t status, uint8_t perm);
typedef void (*nvn_auth_test_start_fn)(void* ctx, uint8_t provisional);
typedef void (*nvn_auth_test_done_fn)(void* ctx, int32_t status, uint8_t perm);
void nvn_auth_request_for_testing(uint8_t provisional, nvn_auth_test_start_fn start, nvn_auth_test_done_fn done,
                                  void* ctx);
/* `NV_NOTIFICATIONS_PERM_*` a successful authorization request reports, given its `granted` answer
 * and the `UNAuthorizationStatus` read right after it (`status < 0`: settings unavailable). */
uint8_t nvn_authorization_outcome(uint8_t granted, uint8_t provisional, int64_t status);
/* Refreshes the cached permission behind `nv_notifications_apple_check_permission` in the background. */
void nvn_refresh_permission(UNUserNotificationCenter* center);

/* `NV_NOTIFICATIONS_APPLE_*` status for a failed center request (`PERMISSION_DENIED` refreshes the
 * cached permission). */
int32_t nvn_center_error_status(NSError* err);
int32_t nvn_center_error_status_for_testing(const char* domain, int64_t code);

/* Serial queue used for category read-modify-write and main-thread-originated center calls. */
dispatch_queue_t nvn_work_queue(void);
/* Removes `nv.category.<id>` (or every `nv.category.*` when `notification_id == nil`). */
void nvn_prune_category(UNUserNotificationCenter* center, NSString* notification_id);

/* Live notification decision for `UNUserNotificationCenter` (macOS & iOS fallback). */
typedef enum {
  NVN_LIVE_ACTION_POST = 0,
  NVN_LIVE_ACTION_IGNORE_STALE = 1,
  NVN_LIVE_ACTION_CANCEL_NOW = 2,
} NvnLiveAction;

typedef struct NvnLivePlan {
  uint8_t action;          /* NvnLiveAction */
  uint8_t suppress_sound;  /* 1 when updating an already-active live id */
  uint8_t schedule_dismiss;/* 1 when ended with a future dismiss deadline */
  double dismiss_delay_s;  /* seconds until scheduled removal (> 0 when schedule_dismiss) */
  uint64_t host_id;        /* unique host id for safe lookup after dispatch_after */
  uint64_t generation;     /* per-id generation token for scheduled dismiss cancellation */
} NvnLivePlan;

/* Evaluates and updates per-host live state for `notif_id` at `now_epoch_s`. */
NvnLivePlan nvn_live_begin(
    NvNotificationsAppleHost* host,
    NSString* notif_id,
    const NvNotificationsAppleLive* live,
    int64_t now_epoch_s);
/* Clears per-host live tracking for `notif_id` (invalidating any pending dismiss timer). */
void nvn_live_clear(NvNotificationsAppleHost* host, NSString* notif_id);
/* Clears all per-host live tracking (invalidating all pending dismiss timers). */
void nvn_live_clear_all(NvNotificationsAppleHost* host);
/* Returns YES and removes tracking if live host `host_id` still has `notif_id` at `generation`. */
BOOL nvn_live_check_generation(uint64_t host_id, NSString* notif_id, uint64_t generation);
/* Formats compact label and progress percentage into `subtitle` without duplicating text already in
 * `subtitle` or `body`. Returns the formatted subtitle (or nil when empty). */
NSString* nvn_live_format_subtitle(
    NSString* subtitle,
    NSString* body,
    NSString* compact_label,
    uint8_t has_progress,
    uint8_t progress_indeterminate,
    float progress_value);

/* Test hooks driving the exact per-host live tracker and formatter without UserNotifications. */
void nvn_live_plan_for_testing(
    NvNotificationsAppleHost* host,
    const char* notif_id,
    const char* subtitle,
    const char* body,
    const NvNotificationsAppleLive* live,
    int64_t now_epoch_s,
    uint8_t* out_action,
    uint8_t* out_suppress_sound,
    uint8_t* out_schedule_dismiss,
    double* out_dismiss_delay_s,
    char* out_subtitle,
    size_t out_subtitle_cap);
void nvn_live_clear_for_testing(NvNotificationsAppleHost* host, const char* notif_id);
void nvn_live_clear_all_for_testing(NvNotificationsAppleHost* host);

#endif /* NV_NOTIFICATIONS_APPLE_SHARED_H */
