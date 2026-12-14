/* Canonical Windows notifications core (pure C11, zero WinAppSDK / C++/WinRT).
 *
 * Two delivery modes, chosen at runtime:
 * - Toast mode: raw-ABI WinRT `ToastNotificationManager` (resolved from `combase.dll` at runtime)
 *   once `nv_notifications_win_configure_toasts` succeeds. Supports action buttons, an inline reply
 *   box, a hero image, one-shot scheduling, history (`list_delivered` / `cancel`), a COM activator
 *   (`INotificationActivationCallback`) for click/action/reply events, and, for packaged (MSIX)
 *   processes, badges and WNS channels.
 * - Balloon mode (default): `Shell_NotifyIconW` `NIF_INFO` balloons over a `HWND_MESSAGE` window.
 *   Needs no AppUserModelID, works in ephemeral/unregistered executables, shows one balloon at a
 *   time, and renders no actions. */
#ifndef NV_NOTIFICATIONS_WIN_CORE_H
#define NV_NOTIFICATIONS_WIN_CORE_H

#include <nv/notifications/NotificationsHybridAbi.generated.h>
#include <nv/notifications/nv_notifications_core_abi.generated.h>

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes are `NV_MOD_*` and every enum value is the generated `NV_HYBRID_*` constant. */
#define NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX 0xFFFFFFFFu

#ifdef NV_NOTIFICATIONS_WIN_RUST_BUILD
#define nv_notifications_win_create nv_notifications_win_rs_create
#define nv_notifications_win_destroy nv_notifications_win_rs_destroy
#define nv_notifications_win_configure_toasts nv_notifications_win_rs_configure_toasts
#define nv_notifications_win_unregister_toasts nv_notifications_win_rs_unregister_toasts
#define nv_notifications_win_capabilities nv_notifications_win_rs_capabilities
#define nv_notifications_win_check_permission nv_notifications_win_rs_check_permission
#define nv_notifications_win_show nv_notifications_win_rs_show
#define nv_notifications_win_cancel nv_notifications_win_rs_cancel
#define nv_notifications_win_cancel_all nv_notifications_win_rs_cancel_all
#define nv_notifications_win_list_pending nv_notifications_win_rs_list_pending
#define nv_notifications_win_list_delivered nv_notifications_win_rs_list_delivered
#define nv_notifications_win_set_badge nv_notifications_win_rs_set_badge
#define nv_notifications_win_register_push nv_notifications_win_rs_register_push
#define nv_notifications_win_unregister_push nv_notifications_win_rs_unregister_push
#define nv_notifications_win_cancel_push nv_notifications_win_rs_cancel_push
#endif

typedef struct NvNotificationsWinHost NvNotificationsWinHost;

/* Borrowed UTF-8 byte slice (`ptr` may be NULL when `len == 0`). */
typedef struct NvNotificationsWinStr {
  const uint8_t* ptr;
  size_t len;
} NvNotificationsWinStr;

typedef struct NvNotificationsWinAction {
  NvNotificationsWinStr id;
  NvNotificationsWinStr label;
  NvNotificationsWinStr placeholder;
  NvNotificationsWinStr submit_label;
  uint8_t kind;
  uint8_t foreground;
  uint8_t destructive;
} NvNotificationsWinAction;

typedef struct NvNotificationsWinAttachment {
  NvNotificationsWinStr uri;
  uint8_t kind;
} NvNotificationsWinAttachment;

typedef struct NvNotificationsWinData {
  NvNotificationsWinStr key;
  NvNotificationsWinStr value;
} NvNotificationsWinData;

typedef struct NvNotificationsWinShowRequest {
  NvNotificationsWinStr id;
  NvNotificationsWinStr title;
  NvNotificationsWinStr body;
  NvNotificationsWinStr subtitle;
  NvNotificationsWinStr url;
  const NvNotificationsWinAction* actions;
  size_t action_count;
  const NvNotificationsWinAttachment* attachments;
  size_t attachment_count;
  const NvNotificationsWinData* data;
  size_t data_count;
  NvHybridNotificationTrigger trigger;
  uint32_t badge;
  uint8_t has_badge;
  uint8_t urgency;
  uint8_t silent;
  const NvNotifCLive* live;
} NvNotificationsWinShowRequest;

/* Toast-mode registration. Unpackaged processes need `aumid`, `display_name`, and
 * `activator_clsid` (`{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`); `icon_path` is optional. They are
 * written to `HKCU\Software\Classes\AppUserModelId\<aumid>` (`DisplayName`, `IconUri`,
 * `CustomActivator`) and `HKCU\Software\Classes\CLSID\<clsid>\LocalServer32`. Packaged processes
 * use their package identity: `aumid` and `display_name` are ignored and `activator_clsid` must
 * match the manifest's `ToastNotificationActivation` CLSID (empty disables click events). */
typedef struct NvNotificationsWinToastConfig {
  NvNotificationsWinStr aumid;
  NvNotificationsWinStr display_name;
  NvNotificationsWinStr icon_path;
  NvNotificationsWinStr activator_clsid;
} NvNotificationsWinToastConfig;

/* One interaction event; every slice borrows memory valid only for the callback. */
typedef struct NvNotificationsWinEvent {
  NvNotificationsWinStr id;
  NvNotificationsWinStr action_id;
  NvNotificationsWinStr reply;
  NvNotificationsWinStr url;
  const NvNotificationsWinData* data;
  size_t data_count;
  uint32_t action_index;
  uint8_t kind;
  uint8_t has_reply;
  /* 1 for body clicks and foreground actions; 0 for dismissals and background actions. */
  uint8_t foreground;
} NvNotificationsWinEvent;

typedef void (*nv_notifications_win_event_cb)(void* ctx, const NvNotificationsWinEvent* event);

typedef struct NvNotificationsWinPending {
  NvNotificationsWinStr id;
  NvNotificationsWinStr title;
  int64_t next_fire_unix_ms;
} NvNotificationsWinPending;

typedef void (*nv_notifications_win_pending_cb)(void* ctx, const NvNotificationsWinPending* item);
typedef void (*nv_notifications_win_id_cb)(void* ctx, const uint8_t* id, size_t id_len);

/* `on_push` (may be NULL) receives WNS raw notifications as `NvNotifCPushMessage`s once a
 * packaged process holds a channel (`register_push`); the message and its slices are valid only
 * for the callback. Both callbacks may run on any thread and may destroy the host. */
NvNotificationsWinHost* nv_notifications_win_create(nv_notifications_win_event_cb on_event,
                                                    NvNotifCPushMessageCb on_push, void* ctx);

void nv_notifications_win_destroy(NvNotificationsWinHost* host);

/* Switches the host into toast mode. Returns `UNSUPPORTED` when WinRT toasts are unavailable
 * (pre-Windows 10, missing `combase.dll` exports); the host then stays in balloon mode. */
int32_t nv_notifications_win_configure_toasts(NvNotificationsWinHost* host,
                                              const NvNotificationsWinToastConfig* config);

/* Removes an unpackaged registry registration and returns to balloon mode. With `config`, deletes
 * that registration even when toasts were never configured in this process (uninstallers); with
 * NULL, deletes the active engine's registration. */
int32_t nv_notifications_win_unregister_toasts(NvNotificationsWinHost* host,
                                               const NvNotificationsWinToastConfig* config);

int32_t nv_notifications_win_capabilities(NvNotificationsWinHost* host,
                                          NvHybridNotificationsCapabilities* out_caps);

int32_t nv_notifications_win_check_permission(NvNotificationsWinHost* host, uint8_t* out_perm);

int32_t nv_notifications_win_show(NvNotificationsWinHost* host,
                                  const NvNotificationsWinShowRequest* req);

int32_t nv_notifications_win_cancel(NvNotificationsWinHost* host, const uint8_t* id, size_t id_len);

int32_t nv_notifications_win_cancel_all(NvNotificationsWinHost* host);

int32_t nv_notifications_win_list_pending(NvNotificationsWinHost* host,
                                          nv_notifications_win_pending_cb cb,
                                          void* ctx);

int32_t nv_notifications_win_list_delivered(NvNotificationsWinHost* host,
                                            nv_notifications_win_id_cb cb,
                                            void* ctx);

/* `has_count == 0` or `count == 0` clears the badge. */
int32_t nv_notifications_win_set_badge(NvNotificationsWinHost* host,
                                       uint8_t has_count,
                                       uint32_t count);

/* Blocks (up to 30 s, holding no host lock) while WNS creates a channel; `cb` receives the
 * channel URI. Raw notifications pushed to the channel then reach `on_push` (which also stops
 * Windows from starting a background task for them) until `unregister_push`, reconfiguration, or
 * destroy. Returns `NV_MOD_CANCELLED` after `nv_notifications_win_cancel_push(request_id)`,
 * `unregister_push`, reconfiguration, or destroy. `request_id` must be non-zero. */
int32_t nv_notifications_win_register_push(NvNotificationsWinHost* host,
                                           uint64_t request_id,
                                           nv_notifications_win_id_cb cb,
                                           void* ctx);

/* Aborts the in-flight `register_push(request_id)` (`0`: whichever is in flight). */
void nv_notifications_win_cancel_push(NvNotificationsWinHost* host, uint64_t request_id);

int32_t nv_notifications_win_unregister_push(NvNotificationsWinHost* host);

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_WIN_CORE_H */
