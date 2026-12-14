/* Private layout of `NvToastEngine`, shared by `toast_winrt.c` (lifecycle), `toast_ops.c`
 * (delivery / schedules / history), and `toast_push.c` (badges / WNS). Windows only. */
#ifndef NV_NOTIFICATIONS_WIN_TOAST_ENGINE_H
#define NV_NOTIFICATIONS_WIN_TOAST_ENGINE_H

#include "toast_winrt.h"

#define NV_TOAST_GROUP L"nv"

/* A shown toast kept alive with its `Dismissed` subscription. */
typedef struct NvLiveToast {
  NvToastNotification* toast;
  int64_t token;
  wchar_t tag[17];
  uint64_t live_rev;
  uint8_t is_live;
} NvLiveToast;

struct NvToastEngine {
  volatile LONG refs;
  /* Guards `live`, `push_channel` / `push_token`, and schedule/history mutations. Never held
   * across event callbacks, `remove_Dismissed`, `remove_PushNotificationReceived`, or WNS waits. */
  SRWLOCK lock;
  NvToastSink* sink;
  NvDismissHandler* dismiss;
  NvToastNotifier* notifier;
  NvToastHistory* history;
  NvToastHistory2* history2;
  NvToastFactory* toast_factory;
  NvScheduledToastFactory* sched_factory;
  NvPushChannel* push_channel;
  /* `PushNotificationReceived` registration on `push_channel` (valid when `push_has_token`). */
  int64_t push_token;
  int push_has_token;
  /* Bumped by `unregister_push`: a registration that started before it never publishes. */
  uint64_t push_unregister_gen;
  /* Manual-reset: `stop_event` on shutdown, `push_cancel` for the in-flight WNS request. */
  HANDLE stop_event;
  HANDLE push_cancel;
  CRITICAL_SECTION push_cs;
  volatile LONG64 push_request_id;
  NvHstring aumid_hs;
  NvHstring group_hs;
  wchar_t* aumid;
  wchar_t clsid_text[40];
  CLSID clsid;
  DWORD cookie;
  unsigned registry_created;
  int has_clsid;
  int packaged;
  int urgent;
  NvLiveToast live[NV_MAX_NOTIFICATION_PENDING_LIST];
  size_t live_count;
};

int64_t nv_toast_now_unix_ms(void);

#endif /* NV_NOTIFICATIONS_WIN_TOAST_ENGINE_H */
