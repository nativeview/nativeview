/* Canonical Win32 notifications core (`Shell_NotifyIconW` `NIF_INFO` over `HWND_MESSAGE`).
 * Works out-of-the-box for unpackaged Win32 desktop executables without requiring MSIX identity.
 *
 * Platform limitations of Win32 `Shell_NotifyIconW` balloons:
 * - Only one balloon notification is visible at a time; newer notifications supersede older ones
 *   using distinct per-notification icon generation IDs so delayed `NIN_BALLOONTIMEOUT` messages
 *   from superseded balloons are never attributed to a newer notification ID.
 * - Interactive action buttons (`NotificationRequest::actions`) are not rendered by `Shell_NotifyIconW`
 *   balloons (action buttons on Windows require WinRT Toast Notifications with an AppUserModelID
 *   or MSIX package identity). `action_count` is still validated against `NV_MAX_NOTIFICATION_ACTIONS`. */
#ifndef NV_NOTIFICATIONS_WIN_CORE_H
#define NV_NOTIFICATIONS_WIN_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_NOTIFICATIONS_WIN_OK 0
#define NV_NOTIFICATIONS_WIN_UNSUPPORTED -2
#define NV_NOTIFICATIONS_WIN_PERMISSION_DENIED -3
#define NV_NOTIFICATIONS_WIN_INVALID_ARG -4
#define NV_NOTIFICATIONS_WIN_IO_ERROR -7
#define NV_NOTIFICATIONS_WIN_INTERNAL_ERROR -8

#define NV_NOTIFICATIONS_WIN_PERM_NOT_DETERMINED 0u
#define NV_NOTIFICATIONS_WIN_PERM_DENIED 1u
#define NV_NOTIFICATIONS_WIN_PERM_GRANTED 2u
#define NV_NOTIFICATIONS_WIN_PERM_PROVISIONAL 3u

#define NV_NOTIFICATIONS_WIN_URGENCY_LOW 0u
#define NV_NOTIFICATIONS_WIN_URGENCY_NORMAL 1u
#define NV_NOTIFICATIONS_WIN_URGENCY_CRITICAL 2u

#define NV_NOTIFICATIONS_WIN_EVENT_CLICKED 1u
#define NV_NOTIFICATIONS_WIN_EVENT_DISMISSED 2u
#define NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX 0xFFFFFFFFu

#ifdef NV_NOTIFICATIONS_WIN_RUST_BUILD
#define nv_notifications_win_create nv_notifications_win_rs_create
#define nv_notifications_win_destroy nv_notifications_win_rs_destroy
#define nv_notifications_win_check_permission nv_notifications_win_rs_check_permission
#define nv_notifications_win_show nv_notifications_win_rs_show
#define nv_notifications_win_cancel nv_notifications_win_rs_cancel
#define nv_notifications_win_cancel_all nv_notifications_win_rs_cancel_all
#endif

typedef struct NvNotificationsWinHost NvNotificationsWinHost;

typedef struct NvNotificationsWinShowRequest {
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
  size_t action_count;
} NvNotificationsWinShowRequest;

typedef void (*nv_notifications_win_event_cb)(
    void* ctx,
    uint8_t kind,
    const uint8_t* id,
    size_t id_len,
    uint32_t action_index);

NvNotificationsWinHost* nv_notifications_win_create(
    nv_notifications_win_event_cb on_event,
    void* ctx);

void nv_notifications_win_destroy(NvNotificationsWinHost* host);

int32_t nv_notifications_win_check_permission(
    NvNotificationsWinHost* host,
    uint8_t* out_perm);

int32_t nv_notifications_win_show(
    NvNotificationsWinHost* host,
    const NvNotificationsWinShowRequest* req);

int32_t nv_notifications_win_cancel(
    NvNotificationsWinHost* host,
    const uint8_t* id,
    size_t id_len);

int32_t nv_notifications_win_cancel_all(NvNotificationsWinHost* host);

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_WIN_CORE_H */
