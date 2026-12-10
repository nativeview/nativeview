/* Canonical Linux notifications core: `org.freedesktop.Notifications` or the XDG Desktop Portal
 * (`org.freedesktop.portal.Notification`), an in-process trigger scheduler, Unity LauncherEntry
 * badges, and a UnifiedPush D-Bus connector, all over pure GIO GDBus (zero `libnotify`, zero GTK).
 * Request/event records come from the generated `nv_notifications_core_abi.generated.h`. */
#ifndef NV_NOTIFICATIONS_LINUX_CORE_H
#define NV_NOTIFICATIONS_LINUX_CORE_H

#include <nv/notifications/NotificationsHybridAbi.generated.h>
#include <nv/notifications/nv_notifications_core_abi.generated.h>

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_NOTIFICATIONS_LINUX_OK 0
#define NV_NOTIFICATIONS_LINUX_UNSUPPORTED -2
#define NV_NOTIFICATIONS_LINUX_PERMISSION_DENIED -3
#define NV_NOTIFICATIONS_LINUX_INVALID_ARG -4
#define NV_NOTIFICATIONS_LINUX_NOT_FOUND -5
#define NV_NOTIFICATIONS_LINUX_CANCELLED -6
#define NV_NOTIFICATIONS_LINUX_IO_ERROR -7
#define NV_NOTIFICATIONS_LINUX_INTERNAL_ERROR -8

#define NV_NOTIFICATIONS_LINUX_PERM_NOT_DETERMINED 0u
#define NV_NOTIFICATIONS_LINUX_PERM_DENIED 1u
#define NV_NOTIFICATIONS_LINUX_PERM_GRANTED 2u

#define NV_NOTIFICATIONS_LINUX_EVENT_CLICKED 1u
#define NV_NOTIFICATIONS_LINUX_EVENT_DISMISSED 2u
#define NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX 0xFFFFFFFFu

/* Delivery backend selected at startup (`NV_NOTIFICATIONS_BACKEND=portal|freedesktop` overrides). */
#define NV_NOTIFICATIONS_LINUX_BACKEND_NONE 0u
#define NV_NOTIFICATIONS_LINUX_BACKEND_FREEDESKTOP 1u
#define NV_NOTIFICATIONS_LINUX_BACKEND_PORTAL 2u

#ifdef NV_NOTIFICATIONS_LINUX_RUST_BUILD
#define nv_notifications_linux_create nv_notifications_linux_rs_create
#define nv_notifications_linux_destroy nv_notifications_linux_rs_destroy
#define nv_notifications_linux_capabilities nv_notifications_linux_rs_capabilities
#define nv_notifications_linux_check_permission nv_notifications_linux_rs_check_permission
#define nv_notifications_linux_show nv_notifications_linux_rs_show
#define nv_notifications_linux_cancel nv_notifications_linux_rs_cancel
#define nv_notifications_linux_cancel_all nv_notifications_linux_rs_cancel_all
#define nv_notifications_linux_list_pending nv_notifications_linux_rs_list_pending
#define nv_notifications_linux_list_delivered nv_notifications_linux_rs_list_delivered
#define nv_notifications_linux_set_badge nv_notifications_linux_rs_set_badge
#define nv_notifications_linux_register_push nv_notifications_linux_rs_register_push
#define nv_notifications_linux_unregister_push nv_notifications_linux_rs_unregister_push
#define nv_notifications_linux_current_push nv_notifications_linux_rs_current_push
#endif

typedef struct NvNotificationsLinuxHost NvNotificationsLinuxHost;

/* Starts the GLib worker thread. `callbacks` is copied; its `ctx` must outlive the host. */
NvNotificationsLinuxHost* nv_notifications_linux_create(const NvNotifCHostCallbacks* callbacks);

/* Stops the worker, cancels pending timers, and guarantees zero callbacks after return. */
void nv_notifications_linux_destroy(NvNotificationsLinuxHost* host);

/* Probes the live session (backend, launcher badge target, UnifiedPush distributor). */
int32_t nv_notifications_linux_capabilities(
    NvNotificationsLinuxHost* host,
    NvHybridNotificationsCapabilities* out_caps);

int32_t nv_notifications_linux_check_permission(
    NvNotificationsLinuxHost* host,
    uint8_t* out_perm);

/* Shows immediately, or schedules when `req->has_trigger` holds a future trigger. */
int32_t nv_notifications_linux_show(
    NvNotificationsLinuxHost* host,
    const NvNotifCShowRequest* req);

/* Cancels both the pending schedule and the delivered notification for `id`. */
int32_t nv_notifications_linux_cancel(
    NvNotificationsLinuxHost* host,
    const uint8_t* id,
    size_t id_len);

int32_t nv_notifications_linux_cancel_all(NvNotificationsLinuxHost* host);

int32_t nv_notifications_linux_list_pending(
    NvNotificationsLinuxHost* host,
    NvNotifCPendingCb visit,
    void* ctx);

int32_t nv_notifications_linux_list_delivered(
    NvNotificationsLinuxHost* host,
    NvNotifCIdCb visit,
    void* ctx);

/* `visible == 0` (or `count == 0`) hides the launcher badge. */
int32_t nv_notifications_linux_set_badge(
    NvNotificationsLinuxHost* host,
    uint32_t count,
    uint8_t visible);

/* Registers with the session's UnifiedPush distributor. Returns non-OK synchronously (and never
 * calls `on_done`) when no distributor is installed; otherwise `on_done` runs exactly once on the
 * worker thread with the endpoint or a failure status. */
int32_t nv_notifications_linux_register_push(
    NvNotificationsLinuxHost* host,
    const uint8_t* vapid,
    size_t vapid_len,
    NvNotifCPushEndpointCb on_done,
    void* ctx);

/* Unregisters the stored UnifiedPush token; `on_done` semantics match `register_push`. */
int32_t nv_notifications_linux_unregister_push(
    NvNotificationsLinuxHost* host,
    NvNotifCPushEndpointCb on_done,
    void* ctx);

/* Visits the stored endpoint synchronously; `NV_NOTIFICATIONS_LINUX_NOT_FOUND` when unregistered. */
int32_t nv_notifications_linux_current_push(
    NvNotificationsLinuxHost* host,
    NvNotifCPushEndpointCb visit,
    void* ctx);

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_LINUX_CORE_H */
