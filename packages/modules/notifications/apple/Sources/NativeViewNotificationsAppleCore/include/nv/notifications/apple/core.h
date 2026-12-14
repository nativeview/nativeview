/* Canonical Apple notifications core (`UserNotifications.framework` / `UNUserNotificationCenter`).
 * Compiled identically by Cargo (`nativeview-notifications` `build.rs`), SwiftPM, CMake, and the
 * Flutter Darwin pod. Detects unbundled/headless processes before touching
 * `UNUserNotificationCenter` so CLI and unit-test binaries never abort with
 * `NSInternalInconsistencyException`.
 *
 * One process-wide `UNUserNotificationCenterDelegate` fans interaction and push events out to every
 * live host. Events that arrive before any host exists (cold-launch taps, early pushes) are buffered
 * and replayed to the first host created. */
#ifndef NV_NOTIFICATIONS_APPLE_CORE_H
#define NV_NOTIFICATIONS_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus`. */
#define NV_NOTIFICATIONS_APPLE_OK 0
#define NV_NOTIFICATIONS_APPLE_UNSUPPORTED -2
#define NV_NOTIFICATIONS_APPLE_PERMISSION_DENIED -3
#define NV_NOTIFICATIONS_APPLE_INVALID_ARG -4
#define NV_NOTIFICATIONS_APPLE_CANCELLED -6
#define NV_NOTIFICATIONS_APPLE_IO_ERROR -7
#define NV_NOTIFICATIONS_APPLE_INTERNAL_ERROR -8

/* Matches `NotificationPermission`. */
#define NV_NOTIFICATIONS_PERM_NOT_DETERMINED 0u
#define NV_NOTIFICATIONS_PERM_DENIED 1u
#define NV_NOTIFICATIONS_PERM_GRANTED 2u
#define NV_NOTIFICATIONS_PERM_PROVISIONAL 3u

/* Matches `NotificationUrgency`. */
#define NV_NOTIFICATIONS_URGENCY_LOW 0u
#define NV_NOTIFICATIONS_URGENCY_NORMAL 1u
#define NV_NOTIFICATIONS_URGENCY_CRITICAL 2u

/* Matches `NotificationEventKind`. */
#define NV_NOTIFICATIONS_EVENT_CLICKED 1u
#define NV_NOTIFICATIONS_EVENT_DISMISSED 2u
#define NV_NOTIFICATIONS_EVENT_REPLIED 3u

/* Sentinel for body click / dismissal (no action button index). */
#define NV_NOTIFICATIONS_NO_ACTION_INDEX 0xFFFFFFFFu

/* Matches `PushTransportKind::Apns`. */
#define NV_NOTIFICATIONS_PUSH_TRANSPORT_APNS 1u

/* Matches `LiveSurfaceKind`. */
#define NV_NOTIFICATIONS_LIVE_SURFACE_NONE 0u
#define NV_NOTIFICATIONS_LIVE_SURFACE_ACTIVITY_KIT 1u
#define NV_NOTIFICATIONS_LIVE_SURFACE_USER_NOTIFICATION 4u

/* Matches `LivePhase`. */
#define NV_NOTIFICATIONS_LIVE_PHASE_ACTIVE 0u
#define NV_NOTIFICATIONS_LIVE_PHASE_ENDED 1u

/* `ForegroundPresentation` bit flags for `nv_notifications_apple_set_foreground_presentation`. */
#define NV_NOTIFICATIONS_FG_BANNER 0x1u
#define NV_NOTIFICATIONS_FG_SOUND 0x2u
#define NV_NOTIFICATIONS_FG_BADGE 0x4u
#define NV_NOTIFICATIONS_FG_LIST 0x8u

#ifdef NV_NOTIFICATIONS_APPLE_RUST_BUILD
#define nv_notifications_apple_is_bundled nv_notifications_apple_rs_is_bundled
#define nv_notifications_apple_capabilities nv_notifications_apple_rs_capabilities
#define nv_notifications_apple_install nv_notifications_apple_rs_install
#define nv_notifications_apple_create nv_notifications_apple_rs_create
#define nv_notifications_apple_destroy nv_notifications_apple_rs_destroy
#define nv_notifications_apple_check_permission nv_notifications_apple_rs_check_permission
#define nv_notifications_apple_request_permission nv_notifications_apple_rs_request_permission
#define nv_notifications_apple_show nv_notifications_apple_rs_show
#define nv_notifications_apple_cancel nv_notifications_apple_rs_cancel
#define nv_notifications_apple_cancel_all nv_notifications_apple_rs_cancel_all
#define nv_notifications_apple_list_pending nv_notifications_apple_rs_list_pending
#define nv_notifications_apple_list_delivered nv_notifications_apple_rs_list_delivered
#define nv_notifications_apple_set_badge_count nv_notifications_apple_rs_set_badge_count
#define nv_notifications_apple_set_foreground_presentation \
  nv_notifications_apple_rs_set_foreground_presentation
#define nv_notifications_apple_register_push nv_notifications_apple_rs_register_push
#define nv_notifications_apple_unregister_push nv_notifications_apple_rs_unregister_push
#define nv_notifications_apple_push_did_register nv_notifications_apple_rs_push_did_register
#define nv_notifications_apple_push_did_fail nv_notifications_apple_rs_push_did_fail
#define nv_notifications_apple_push_did_receive nv_notifications_apple_rs_push_did_receive
#define nv_notifications_apple_cancel_request nv_notifications_apple_rs_cancel_request
#define nv_notifications_apple_push_capable nv_notifications_apple_rs_push_capable
#endif

typedef struct NvNotificationsAppleHost NvNotificationsAppleHost;

/* Borrowed UTF-8 slice. `ptr == NULL` means "absent" for optional fields. */
typedef struct NvNotificationsAppleStr {
  const uint8_t* ptr;
  size_t len;
} NvNotificationsAppleStr;

typedef struct NvNotificationsAppleDataEntry {
  NvNotificationsAppleStr key;
  NvNotificationsAppleStr value;
} NvNotificationsAppleDataEntry;

/* `kind` is `NV_NOTIF_ACTION_BUTTON` or `NV_NOTIF_ACTION_TEXT_INPUT`. */
typedef struct NvNotificationsAppleAction {
  NvNotificationsAppleStr id;
  NvNotificationsAppleStr label;
  NvNotificationsAppleStr input_placeholder;
  NvNotificationsAppleStr submit_label;
  uint8_t kind;
  uint8_t destructive;
  uint8_t foreground;
} NvNotificationsAppleAction;

/* Local notifications accept `file://` URIs only (copied to a private staging file first; the
 * caller's file is never moved). Remote `https://` media belongs in the Notification Service
 * Extension (`NativeViewNotificationsExtensionApple`). */
typedef struct NvNotificationsAppleAttachment {
  NvNotificationsAppleStr uri;
  NvNotificationsAppleStr mime_type;
  uint8_t kind;
} NvNotificationsAppleAttachment;

/* `kind` is one of `NV_NOTIF_TRIGGER_*`; `IMMEDIATE` delivers now. */
typedef struct NvNotificationsAppleTrigger {
  int64_t value_i64;
  uint8_t kind;
  uint8_t hour;
  uint8_t minute;
  uint8_t weekday;
  uint8_t repeats;
} NvNotificationsAppleTrigger;

/* Borrowed live-session descriptor (`LiveNotification`) attached to `NvNotificationsAppleShowRequest`. */
typedef struct NvNotificationsAppleLive {
  uint64_t rev;
  NvNotificationsAppleStr compact_label;
  int64_t timer_target_unix_ms;
  int64_t dismiss_after_epoch_s;
  int64_t stale_after_epoch_s;
  float progress_value;
  uint32_t accent_rgba;
  uint8_t phase;
  uint8_t has_progress;
  uint8_t progress_indeterminate;
  uint8_t has_accent;
  uint8_t has_timer;
  uint8_t timer_count_down;
  uint8_t has_dismiss_after;
  uint8_t has_stale_after;
} NvNotificationsAppleLive;

typedef struct NvNotificationsAppleShowRequest {
  NvNotificationsAppleStr id;
  NvNotificationsAppleStr title;
  NvNotificationsAppleStr body;
  NvNotificationsAppleStr subtitle;
  NvNotificationsAppleStr tag;
  NvNotificationsAppleStr channel_id;
  NvNotificationsAppleStr url;
  const NvNotificationsAppleAction* actions;
  size_t action_count;
  const NvNotificationsAppleAttachment* attachments;
  size_t attachment_count;
  const NvNotificationsAppleDataEntry* data;
  size_t data_count;
  NvNotificationsAppleTrigger trigger;
  uint32_t badge;
  uint8_t has_badge;
  uint8_t urgency;
  uint8_t silent;
  const NvNotificationsAppleLive* live;
} NvNotificationsAppleShowRequest;

/* One interaction (click / action / inline reply / dismissal). All slices are borrowed for the
 * duration of the callback. `action_index == NV_NOTIFICATIONS_NO_ACTION_INDEX` for body clicks. */
typedef struct NvNotificationsAppleEvent {
  NvNotificationsAppleStr id;
  NvNotificationsAppleStr action_id;
  NvNotificationsAppleStr reply_text;
  NvNotificationsAppleStr url;
  const NvNotificationsAppleDataEntry* data;
  size_t data_count;
  uint32_t action_index;
  uint8_t kind;
  uint8_t is_remote;
  /* 1 for body taps and `UNNotificationActionOptionForeground` actions; 0 for dismissals and
   * background actions / inline replies. */
  uint8_t foreground;
} NvNotificationsAppleEvent;

/* One inbound remote push payload (foreground alert or `content-available: 1` silent push). */
typedef struct NvNotificationsApplePushMessage {
  NvNotificationsAppleStr id;
  NvNotificationsAppleStr title;
  NvNotificationsAppleStr body;
  NvNotificationsAppleStr url;
  const NvNotificationsAppleDataEntry* data;
  size_t data_count;
  int64_t received_unix_ms;
  uint8_t silent;
} NvNotificationsApplePushMessage;

/* One pending scheduled request. `next_fire_unix_ms < 0` when unknown. */
typedef struct NvNotificationsApplePending {
  NvNotificationsAppleStr id;
  NvNotificationsAppleStr title;
  NvNotificationsAppleStr channel_id;
  int64_t next_fire_unix_ms;
  uint8_t repeats;
} NvNotificationsApplePending;

/* Features this core renders on the running OS (mirrors `NotificationsCapabilities`; Apple has no
 * user-configurable channels and no sandboxed portal). */
typedef struct NvNotificationsAppleCapabilities {
  uint8_t supports_scheduling;
  uint8_t supports_repeating_schedule;
  uint8_t supports_action_buttons;
  uint8_t supports_inline_reply;
  uint8_t supports_attachments;
  uint8_t supports_app_badge;
  uint8_t supports_remote_push;
  uint8_t supports_silent_push;
  uint8_t supports_foreground_policy;
  uint8_t max_actions;
  uint8_t max_attachments;
  uint8_t push_transport;
  uint8_t live_surface;
  uint8_t supports_live_promoted;
  uint8_t supports_live_progress;
  uint8_t supports_live_timer;
} NvNotificationsAppleCapabilities;

typedef void (*nv_notifications_apple_event_cb)(void* ctx, const NvNotificationsAppleEvent* ev);
/* `token_hex` is the lowercase hex APNs device token. */
typedef void (*nv_notifications_apple_push_token_cb)(
    void* ctx,
    NvNotificationsAppleStr token_hex,
    uint8_t sandbox);
typedef void (*nv_notifications_apple_push_message_cb)(
    void* ctx,
    const NvNotificationsApplePushMessage* msg);

typedef struct NvNotificationsAppleCallbacks {
  void* ctx;
  nv_notifications_apple_event_cb on_event;
  nv_notifications_apple_push_token_cb on_push_token;
  nv_notifications_apple_push_message_cb on_push_message;
} NvNotificationsAppleCallbacks;

typedef void (*nv_notifications_apple_perm_cb)(void* ctx, int32_t status, uint8_t permission);
/* Completes `register_push`: on `OK`, `token_hex` holds the device token. */
typedef void (*nv_notifications_apple_register_cb)(
    void* ctx,
    int32_t status,
    NvNotificationsAppleStr token_hex,
    uint8_t sandbox);
typedef void (*nv_notifications_apple_pending_cb)(void* ctx, const NvNotificationsApplePending* p);
typedef void (*nv_notifications_apple_delivered_cb)(void* ctx, NvNotificationsAppleStr id);

/* Returns 1 when the current process has a valid `NSBundle.mainBundle.bundleIdentifier`, 0 otherwise. */
uint8_t nv_notifications_apple_is_bundled(void);

/* Writes the feature set of this core on the running OS (remote push is unavailable on tvOS and
 * watchOS). Every Apple host leaf (Swift, Rust, Flutter) reports these values. */
void nv_notifications_apple_capabilities(NvNotificationsAppleCapabilities* out);

/* Installs the process-wide `UNUserNotificationCenterDelegate` now. Call from
 * `application(_:didFinishLaunchingWithOptions:)` (or the SwiftUI `App` initializer) so a tap that
 * launched the app is captured before any host exists. Idempotent; no-op when unbundled. */
void nv_notifications_apple_install(void);

/* Creates a host, installs the shared delegate when bundled, replays buffered cold-launch events
 * and the cached push token (retained) to `cbs`. `cbs->ctx` must outlive `destroy`. */
NvNotificationsAppleHost* nv_notifications_apple_create(const NvNotificationsAppleCallbacks* cbs);

/* Detaches `host` and frees it. Blocks until in-flight callbacks on other threads return; zero
 * callbacks fire after return. Pending `register_push` callbacks for this host complete with
 * `UNSUPPORTED` before return. */
void nv_notifications_apple_destroy(NvNotificationsAppleHost* host);

/* Queries current authorization state. Unbundled: writes `NOT_DETERMINED`, returns OK. */
int32_t nv_notifications_apple_check_permission(NvNotificationsAppleHost* host, uint8_t* out_perm);

/* Requests authorization asynchronously and invokes `on_done(ctx, status, perm)` exactly once
 * (`UNSUPPORTED` when `host` is destroyed first, `CANCELLED` after `cancel_request`). Returns the
 * request's sequence number, or 0 when `on_done` already ran synchronously (e.g. unbundled). */
uint64_t nv_notifications_apple_request_permission(
    NvNotificationsAppleHost* host,
    nv_notifications_apple_perm_cb on_done,
    void* ctx);

/* Validates, then schedules or displays a notification (same `id` replaces). */
int32_t nv_notifications_apple_show(
    NvNotificationsAppleHost* host,
    const NvNotificationsAppleShowRequest* req);

/* Removes pending and delivered notifications matching `id`. */
int32_t nv_notifications_apple_cancel(NvNotificationsAppleHost* host, const uint8_t* id, size_t id_len);

/* Removes all pending and delivered notifications for the current app bundle. */
int32_t nv_notifications_apple_cancel_all(NvNotificationsAppleHost* host);

/* Synchronously enumerates pending scheduled requests (bounded by `NV_MAX_NOTIFICATION_PENDING_LIST`). */
int32_t nv_notifications_apple_list_pending(
    NvNotificationsAppleHost* host,
    nv_notifications_apple_pending_cb on_item,
    void* ctx);

/* Synchronously enumerates delivered notification ids (bounded by `NV_MAX_NOTIFICATION_PENDING_LIST`). */
int32_t nv_notifications_apple_list_delivered(
    NvNotificationsAppleHost* host,
    nv_notifications_apple_delivered_cb on_item,
    void* ctx);

/* Sets (`has_count != 0 && count > 0`) or clears the app icon badge. */
int32_t nv_notifications_apple_set_badge_count(
    NvNotificationsAppleHost* host,
    uint8_t has_count,
    uint32_t count);

/* Sets the process-wide foreground presentation policy (`NV_NOTIFICATIONS_FG_*` bits). */
int32_t nv_notifications_apple_set_foreground_presentation(NvNotificationsAppleHost* host, uint8_t flags);

/* Requests authorization (`UNAuthorizationOptionProvisional` when `provisional != 0`), then calls
 * `registerForRemoteNotifications`. `on_done` fires exactly once: when the app delegate forwards
 * `didRegisterForRemoteNotificationsWithDeviceToken` / `didFailToRegister…` via
 * `nv_notifications_apple_push_did_*`, with `IO_ERROR` after 30 s without an answer, with
 * `UNSUPPORTED` when unbundled, when the application delegate cannot receive the token, or when
 * `host` is destroyed first, and with `CANCELLED` after `cancel_request`. Returns the request's
 * sequence number, or 0 when `on_done` already ran synchronously. */
uint64_t nv_notifications_apple_register_push(
    NvNotificationsAppleHost* host,
    uint8_t provisional,
    nv_notifications_apple_register_cb on_done,
    void* ctx);

/* Completes the pending `request_permission` / `register_push` with sequence number `seq` with
 * `CANCELLED` (no-op when it already completed). */
void nv_notifications_apple_cancel_request(NvNotificationsAppleHost* host, uint64_t seq);

/* 1 when remote push can work in this process: bundled, and the application delegate implements
 * `application:didRegisterForRemoteNotificationsWithDeviceToken:` (checked on the main thread at
 * install; 0 until then). */
uint8_t nv_notifications_apple_push_capable(void);

/* Calls `unregisterForRemoteNotifications` and clears the cached token. */
int32_t nv_notifications_apple_unregister_push(NvNotificationsAppleHost* host);

/* App-delegate bridge: forward `didRegisterForRemoteNotificationsWithDeviceToken` bytes. Hex-encodes
 * the token, completes pending registrations, and emits `push_token_changed` when it rotated. An
 * empty or oversized token fails pending registrations with `IO_ERROR`. Each `push_did_*` call is
 * also forwarded to every other copy of this core linked into the process (SwiftPM and Cargo). */
void nv_notifications_apple_push_did_register(const uint8_t* token, size_t token_len);

/* App-delegate bridge: forward `didFailToRegisterForRemoteNotificationsWithError`. */
void nv_notifications_apple_push_did_fail(int32_t error_code);

#ifdef __OBJC__
@class NSDictionary;
/* App-delegate bridge: forward `didReceiveRemoteNotification:fetchCompletionHandler:`. Emits
 * `push_received` for `content-available: 1` payloads (`silent` when the payload has no alert).
 * Returns 1 when the payload produced a `push_received` event (new data), 0 otherwise. */
uint8_t nv_notifications_apple_push_did_receive(NSDictionary* user_info);
#endif

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_APPLE_CORE_H */
