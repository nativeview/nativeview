/* Canonical Linux notifications core (`org.freedesktop.Notifications` over pure GIO GDBus).
 * Zero `libnotify`, zero GTK3. Compiled by Cargo (`nativeview-notifications` `build.rs`). */
#ifndef NV_NOTIFICATIONS_LINUX_CORE_H
#define NV_NOTIFICATIONS_LINUX_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NV_NOTIFICATIONS_LINUX_OK 0
#define NV_NOTIFICATIONS_LINUX_UNSUPPORTED -2
#define NV_NOTIFICATIONS_LINUX_PERMISSION_DENIED -3
#define NV_NOTIFICATIONS_LINUX_INVALID_ARG -4
#define NV_NOTIFICATIONS_LINUX_IO_ERROR -7
#define NV_NOTIFICATIONS_LINUX_INTERNAL_ERROR -8

#define NV_NOTIFICATIONS_LINUX_PERM_NOT_DETERMINED 0u
#define NV_NOTIFICATIONS_LINUX_PERM_DENIED 1u
#define NV_NOTIFICATIONS_LINUX_PERM_GRANTED 2u
#define NV_NOTIFICATIONS_LINUX_PERM_PROVISIONAL 3u

#define NV_NOTIFICATIONS_LINUX_URGENCY_LOW 0u
#define NV_NOTIFICATIONS_LINUX_URGENCY_NORMAL 1u
#define NV_NOTIFICATIONS_LINUX_URGENCY_CRITICAL 2u

#define NV_NOTIFICATIONS_LINUX_EVENT_CLICKED 1u
#define NV_NOTIFICATIONS_LINUX_EVENT_DISMISSED 2u
#define NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX 0xFFFFFFFFu

#ifdef NV_NOTIFICATIONS_LINUX_RUST_BUILD
#define nv_notifications_linux_create nv_notifications_linux_rs_create
#define nv_notifications_linux_destroy nv_notifications_linux_rs_destroy
#define nv_notifications_linux_check_permission nv_notifications_linux_rs_check_permission
#define nv_notifications_linux_show nv_notifications_linux_rs_show
#define nv_notifications_linux_cancel nv_notifications_linux_rs_cancel
#define nv_notifications_linux_cancel_all nv_notifications_linux_rs_cancel_all
#endif

typedef struct NvNotificationsLinuxHost NvNotificationsLinuxHost;

typedef struct NvNotificationsLinuxShowRequest {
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
} NvNotificationsLinuxShowRequest;

typedef void (*nv_notifications_linux_event_cb)(
    void* ctx,
    uint8_t kind,
    const uint8_t* id,
    size_t id_len,
    uint32_t action_index);

NvNotificationsLinuxHost* nv_notifications_linux_create(
    nv_notifications_linux_event_cb on_event,
    void* ctx);

void nv_notifications_linux_destroy(NvNotificationsLinuxHost* host);

int32_t nv_notifications_linux_check_permission(
    NvNotificationsLinuxHost* host,
    uint8_t* out_perm);

int32_t nv_notifications_linux_show(
    NvNotificationsLinuxHost* host,
    const NvNotificationsLinuxShowRequest* req);

int32_t nv_notifications_linux_cancel(
    NvNotificationsLinuxHost* host,
    const uint8_t* id,
    size_t id_len);

int32_t nv_notifications_linux_cancel_all(NvNotificationsLinuxHost* host);

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_LINUX_CORE_H */
