/* WinRT toast engine lifecycle (Windows only): creation in a registry-safe order, reference
 * counting, COM activator attach/detach, capabilities, and permission.
 *
 * Every toast and scheduled toast carries `Group = "nv"` and `Tag = xxh64(id)` (16 hex digits,
 * within every Windows 10/11 tag limit), so `cancel(id)` addresses both the Action Center entry
 * and a pending schedule. Listings recover the original id from the `<toast launch>` arguments. */
#if defined(_WIN32)

#include "toast_engine.h"

#include <stdlib.h>
#include <string.h>

int64_t nv_toast_now_unix_ms(void) {
  FILETIME ft;
  GetSystemTimeAsFileTime(&ft);
  int64_t t = (int64_t)(((uint64_t)ft.dwHighDateTime << 32) | ft.dwLowDateTime);
  return (t - NV_TOAST_FILETIME_UNIX_EPOCH) / 10000;
}

/* Parses the already validated `{XXXXXXXX-...}` text with `IIDFromString`, which (unlike
 * `CLSIDFromString`) never resolves ProgIDs through `HKCU\Software\Classes`. */
static int32_t parse_clsid(NvToastEngine* e, NvNotificationsWinStr text) {
  wchar_t* wide = nv_win_utf8_to_wide(text.ptr, text.len);
  HRESULT hr = wide != NULL ? IIDFromString(wide, &e->clsid) : E_OUTOFMEMORY;
  free(wide);
  if (FAILED(hr)) return NV_MOD_INVALID_ARG;
  if (StringFromGUID2(&e->clsid, e->clsid_text, 40) == 0) return NV_MOD_INTERNAL_ERROR;
  e->has_clsid = 1;
  return NV_MOD_OK;
}

static HRESULT create_winrt_objects(NvToastEngine* e) {
  NvToastManagerStatics* statics = NULL;
  NvToastManagerStatics2* statics2 = NULL;
  HRESULT hr = nv_winrt_factory(L"Windows.UI.Notifications.ToastNotificationManager",
                                &kIidToastManagerStatics, (void**)&statics);
  if (SUCCEEDED(hr)) {
    hr = e->packaged ? NV_CALL(statics, CreateToastNotifier, &e->notifier)
                     : NV_CALL(statics, CreateToastNotifierWithId, e->aumid_hs, &e->notifier);
  }
  if (SUCCEEDED(hr)) {
    hr = NV_CALL(statics, QueryInterface, &kIidToastManagerStatics2, (void**)&statics2);
  }
  if (SUCCEEDED(hr)) hr = NV_CALL(statics2, get_History, &e->history);
  if (SUCCEEDED(hr)) {
    hr = NV_CALL(e->history, QueryInterface, &kIidToastHistory2, (void**)&e->history2);
  }
  NV_RELEASE(statics2);
  NV_RELEASE(statics);
  if (SUCCEEDED(hr)) {
    hr = nv_winrt_factory(L"Windows.UI.Notifications.ToastNotification", &kIidToastFactory,
                          (void**)&e->toast_factory);
  }
  if (SUCCEEDED(hr)) {
    hr = nv_winrt_factory(L"Windows.UI.Notifications.ScheduledToastNotification",
                          &kIidScheduledToastFactory, (void**)&e->sched_factory);
  }
  if (SUCCEEDED(hr)) hr = nv_winrt_hstring(NV_TOAST_GROUP, &e->group_hs);
  return hr;
}

/* WinRT objects first, registry last: a machine without toast support never gets keys. */
static int32_t engine_init(NvToastEngine* e, const NvNotificationsWinToastConfig* c) {
  if (c->activator_clsid.len > 0u) {
    int32_t status = parse_clsid(e, c->activator_clsid);
    if (status != NV_MOD_OK) return status;
  }
  if (!e->packaged) {
    e->aumid = nv_win_utf8_to_wide(c->aumid.ptr, c->aumid.len);
    if (e->aumid == NULL) return NV_MOD_INVALID_ARG;
    if (FAILED(nv_winrt_hstring(e->aumid, &e->aumid_hs))) return NV_MOD_INTERNAL_ERROR;
  }
  if (FAILED(create_winrt_objects(e))) return NV_MOD_UNSUPPORTED;
  e->dismiss = nv_toast_dismiss_handler_create(e->sink);
  if (e->dismiss == NULL) return NV_MOD_INTERNAL_ERROR;
  e->urgent = nv_win_supports_urgent_scenario();
  if (e->packaged) return NV_MOD_OK;
  wchar_t* display = nv_win_utf8_to_wide(c->display_name.ptr, c->display_name.len);
  wchar_t* icon = nv_win_utf8_to_wide(c->icon_path.ptr, c->icon_path.len);
  int32_t status = (display == NULL || icon == NULL)
                       ? NV_MOD_INVALID_ARG
                       : nv_toast_registry_register(e->aumid, display, icon, e->clsid_text,
                                                    &e->registry_created);
  free(display);
  free(icon);
  return status;
}

int32_t nv_toast_engine_create(const NvNotificationsWinToastConfig* config,
                               nv_notifications_win_event_cb cb, NvNotifCPushMessageCb push_cb,
                               void* ctx, NvToastEngine** out) {
  if (out == NULL || config == NULL) return NV_MOD_INVALID_ARG;
  *out = NULL;
  if (nv_winrt_api() == NULL) return NV_MOD_UNSUPPORTED;
  NvToastEngine* e = (NvToastEngine*)calloc(1u, sizeof(NvToastEngine));
  if (e == NULL) return NV_MOD_INTERNAL_ERROR;
  e->refs = 1;
  InitializeSRWLock(&e->lock);
  InitializeCriticalSection(&e->push_cs);
  e->packaged = nv_win_is_packaged();
  e->sink = nv_toast_sink_create(cb, push_cb, ctx);
  e->stop_event = CreateEventW(NULL, TRUE, FALSE, NULL);
  e->push_cancel = CreateEventW(NULL, TRUE, FALSE, NULL);
  int32_t status = (e->sink != NULL && e->stop_event != NULL && e->push_cancel != NULL)
                       ? engine_init(e, config)
                       : NV_MOD_INTERNAL_ERROR;
  if (status != NV_MOD_OK) {
    nv_toast_engine_rollback_registration(e);
    nv_toast_engine_shutdown(e);
    nv_toast_engine_release(e);
    return status;
  }
  *out = e;
  return NV_MOD_OK;
}

void nv_toast_engine_retain(NvToastEngine* e) { (void)InterlockedIncrement(&e->refs); }

static void engine_free(NvToastEngine* e) {
  AcquireSRWLockExclusive(&e->lock);
  size_t live_count = e->live_count;
  e->live_count = 0u;
  ReleaseSRWLockExclusive(&e->lock);
  for (size_t i = 0u; i < live_count; ++i) {
    (void)NV_CALL(e->live[i].toast, remove_Dismissed, e->live[i].token);
    NV_RELEASE(e->live[i].toast);
  }
  nv_toast_engine_release_push(e);
  NV_RELEASE(e->dismiss);
  NV_RELEASE(e->sched_factory);
  NV_RELEASE(e->toast_factory);
  NV_RELEASE(e->history2);
  NV_RELEASE(e->history);
  NV_RELEASE(e->notifier);
  nv_winrt_hstring_free(e->group_hs);
  nv_winrt_hstring_free(e->aumid_hs);
  nv_toast_sink_release(e->sink);
  if (e->stop_event != NULL) CloseHandle(e->stop_event);
  if (e->push_cancel != NULL) CloseHandle(e->push_cancel);
  DeleteCriticalSection(&e->push_cs);
  free(e->aumid);
  free(e);
}

void nv_toast_engine_release(NvToastEngine* e) {
  if (e != NULL && InterlockedDecrement(&e->refs) == 0) engine_free(e);
}

void nv_toast_engine_shutdown(NvToastEngine* e) {
  /* `stop_event` first: a `register_push` completing now sees it and never publishes. */
  if (e->stop_event != NULL) SetEvent(e->stop_event);
  nv_toast_engine_release_push(e);
  nv_toast_sink_close(e->sink);
}

void nv_toast_engine_rollback_registration(NvToastEngine* e) {
  if (e->registry_created == 0u) return;
  (void)nv_toast_registry_unregister(
      (e->registry_created & NV_TOAST_REG_CREATED_AUMID) ? e->aumid : NULL,
      (e->registry_created & NV_TOAST_REG_CREATED_CLSID) ? e->clsid_text : NULL);
  e->registry_created = 0u;
}

HRESULT nv_toast_engine_attach_activator(NvToastEngine* e) {
  if (!e->has_clsid || e->cookie != 0u) return S_OK;
  return nv_toast_activator_register(&e->clsid, e->sink, &e->cookie);
}

void nv_toast_engine_detach_activator(NvToastEngine* e) {
  nv_toast_activator_revoke(e->cookie);
  e->cookie = 0u;
}

int32_t nv_toast_engine_unregister(NvToastEngine* e) {
  return e->packaged ? NV_MOD_OK : nv_toast_registry_unregister(e->aumid, e->clsid_text);
}

void nv_toast_engine_capabilities(const NvToastEngine* e, NvHybridNotificationsCapabilities* c) {
  memset(c, 0, sizeof(*c));
  c->supports_scheduling = true;
  /* Buttons and replies only make sense with a registered activator to receive them. */
  c->supports_action_buttons = e->has_clsid != 0;
  c->supports_inline_reply = e->has_clsid != 0;
  c->supports_attachments = true;
  c->supports_app_badge = e->packaged != 0;
  c->supports_remote_push = e->packaged != 0;
  /* WNS raw notifications reach the app as `push_received` without showing a toast. */
  c->supports_silent_push = e->packaged != 0;
  c->max_actions = (uint8_t)(e->has_clsid ? NV_MAX_NOTIFICATION_ACTIONS : 0u);
  c->max_attachments = 1u;
  c->push_transport = (NvHybridPushTransportKind)(e->packaged ? NV_HYBRID_PUSH_TRANSPORT_KIND_WNS
                                                              : NV_HYBRID_PUSH_TRANSPORT_KIND_NONE);
  c->live_surface = NV_HYBRID_LIVE_SURFACE_KIND_WIN_RT_LIVE_TOAST;
  c->supports_live_promoted = false;
  c->supports_live_progress = true;
  c->supports_live_timer = false;
}

int32_t nv_toast_engine_permission(NvToastEngine* e, uint8_t* out_perm) {
  int setting = 0;
  HRESULT hr = NV_CALL(e->notifier, get_Setting, &setting);
  if (FAILED(hr)) return nv_win_status_from_hr(hr);
  /* `NotificationSetting.Enabled == 0`; every other value is a user/policy/manifest block. */
  *out_perm = (uint8_t)(setting == 0 ? NV_HYBRID_NOTIFICATION_PERMISSION_GRANTED
                                     : NV_HYBRID_NOTIFICATION_PERMISSION_DENIED);
  return NV_MOD_OK;
}

#else
typedef int nv_notifications_win_toast_winrt_unused;
#endif /* _WIN32 */
