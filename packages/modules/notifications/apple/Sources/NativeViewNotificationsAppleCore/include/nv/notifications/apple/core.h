/* Canonical Apple notifications core (`UserNotifications.framework` / `UNUserNotificationCenter`).
 * Compiled identically by Cargo (`nativeview-notifications` `build.rs`) and Apple host targets.
 * Safely detects unbundled/headless processes before touching `UNUserNotificationCenter` so
 * CLI and unit-test binaries never abort with `NSInternalInconsistencyException`. */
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

/* Sentinel for body click / dismissal (no action button index). */
#define NV_NOTIFICATIONS_NO_ACTION_INDEX 0xFFFFFFFFu

#ifdef NV_NOTIFICATIONS_APPLE_RUST_BUILD
#define nv_notifications_apple_is_bundled nv_notifications_apple_rs_is_bundled
#define nv_notifications_apple_create nv_notifications_apple_rs_create
#define nv_notifications_apple_destroy nv_notifications_apple_rs_destroy
#define nv_notifications_apple_check_permission nv_notifications_apple_rs_check_permission
#define nv_notifications_apple_request_permission nv_notifications_apple_rs_request_permission
#define nv_notifications_apple_show nv_notifications_apple_rs_show
#define nv_notifications_apple_cancel nv_notifications_apple_rs_cancel
#define nv_notifications_apple_cancel_all nv_notifications_apple_rs_cancel_all
#endif

typedef struct NvNotificationsAppleHost NvNotificationsAppleHost;

typedef struct NvNotificationsAppleShowRequest {
  const uint8_t* id;
  size_t id_len;
  const uint8_t* title;
  size_t title_len;
  const uint8_t* body;
  size_t body_len;
  const uint8_t* subtitle;
  size_t subtitle_len;
  const uint8_t* tag;
  size_t tag_len;
  uint8_t urgency;
  uint8_t silent;
  const uint8_t* const* action_ptrs;
  const size_t* action_lens;
  size_t action_count;
} NvNotificationsAppleShowRequest;

typedef void (*nv_notifications_apple_event_cb)(
    void* ctx,
    uint8_t kind,
    const uint8_t* id,
    size_t id_len,
    uint32_t action_index);

typedef void (*nv_notifications_apple_perm_cb)(
    void* ctx,
    int32_t status,
    uint8_t permission);

/* Returns 1 when the current process has a valid `NSBundle.mainBundle.bundleIdentifier`, 0 otherwise. */
uint8_t nv_notifications_apple_is_bundled(void);

/* Creates an Apple notification host handle and installs a `UNUserNotificationCenterDelegate` when bundled. */
NvNotificationsAppleHost* nv_notifications_apple_create(
    nv_notifications_apple_event_cb on_event,
    void* ctx);

/* Detaches the delegate and frees `host`. Zero callbacks fire after return. */
void nv_notifications_apple_destroy(NvNotificationsAppleHost* host);

/* Queries current `UNUserNotificationCenter` authorization state.
 * In unbundled/headless processes, writes `NV_NOTIFICATIONS_PERM_NOT_DETERMINED` and returns OK. */
int32_t nv_notifications_apple_check_permission(
    NvNotificationsAppleHost* host,
    uint8_t* out_perm);

/* Requests OS notification permission asynchronously and invokes `on_done(ctx, status, perm)`.
 * In unbundled/headless processes, invokes `on_done` synchronously with `UNSUPPORTED` and `NOT_DETERMINED`. */
void nv_notifications_apple_request_permission(
    NvNotificationsAppleHost* host,
    nv_notifications_apple_perm_cb on_done,
    void* ctx);

/* Schedules/displays a local notification via `UNUserNotificationCenter`. */
int32_t nv_notifications_apple_show(
    NvNotificationsAppleHost* host,
    const NvNotificationsAppleShowRequest* req);

/* Removes pending and delivered notifications matching `id`. */
int32_t nv_notifications_apple_cancel(
    NvNotificationsAppleHost* host,
    const uint8_t* id,
    size_t id_len);

/* Removes all pending and delivered notifications for the current app bundle. */
int32_t nv_notifications_apple_cancel_all(NvNotificationsAppleHost* host);

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_APPLE_CORE_H */
