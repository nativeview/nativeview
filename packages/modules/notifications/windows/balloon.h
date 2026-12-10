/* `Shell_NotifyIconW` `NIF_INFO` balloon fallback (Windows only). Needs no AppUserModelID and
 * works in unregistered executables; shows one balloon at a time and renders no actions. Each
 * balloon uses a fresh 16-bit icon `uID`, so a late `NIN_BALLOONTIMEOUT` from a superseded
 * balloon is never attributed to a newer notification id. */
#ifndef NV_NOTIFICATIONS_WIN_BALLOON_H
#define NV_NOTIFICATIONS_WIN_BALLOON_H

#include "core.h"
#include <nv/notifications/validation.h>

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#define NV_BALLOON_NOTIFY_MSG (WM_APP + 0x4Eu)

typedef struct NvBalloonSlot {
  uint16_t uid;
  uint8_t active;
  char id[NV_MAX_NOTIFICATION_ID_BYTES + 1u];
  size_t id_len;
} NvBalloonSlot;

typedef struct NvBalloon {
  /* Serializes `Shell_NotifyIconW` RPCs outside `cs` so the window procedure never deadlocks. */
  CRITICAL_SECTION icon_cs;
  /* Protects every field below. */
  CRITICAL_SECTION cs;
  nv_notifications_win_event_cb on_event;
  void* ctx;
  HWND hwnd;
  int stopping;
  uint16_t active_uid;
  uint16_t next_uid;
  NvBalloonSlot slots[NV_MAX_NOTIFICATION_PENDING_EVENTS];
  size_t slot_cursor;
} NvBalloon;

void nv_balloon_init(NvBalloon* b, nv_notifications_win_event_cb on_event, void* ctx);
/* Stops events and removes the visible balloon icon; the window is destroyed by its thread. */
void nv_balloon_shutdown(NvBalloon* b);
void nv_balloon_deinit(NvBalloon* b);
/* Handles `NV_BALLOON_NOTIFY_MSG` (`NOTIFYICON_VERSION_4` packing: event in LOWORD, uID HIWORD). */
void nv_balloon_on_notify(NvBalloon* b, LPARAM lparam);
int32_t nv_balloon_show(NvBalloon* b, const NvNotificationsWinShowRequest* req);
/* Clears the active balloon when its id matches (`id == NULL`: unconditionally). */
int32_t nv_balloon_clear(NvBalloon* b, const uint8_t* id, size_t id_len);
int32_t nv_balloon_list_active(NvBalloon* b, nv_notifications_win_id_cb cb, void* ctx);

#endif /* NV_NOTIFICATIONS_WIN_BALLOON_H */
