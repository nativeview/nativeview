/* Internal Windows-only toast engine API (raw-ABI WinRT over dynamically loaded `combase.dll`). */
#ifndef NV_NOTIFICATIONS_WIN_TOAST_WINRT_H
#define NV_NOTIFICATIONS_WIN_TOAST_WINRT_H

#include "push_payload.h"
#include "toast_xml.h"
#include "winrt_abi.h"

/* ---- winrt.c: runtime loading, strings, XML documents, OS probes ---- */

/* Returns the resolved `combase.dll` API, or NULL when WinRT is unavailable. */
const NvWinRtApi* nv_winrt_api(void);
HRESULT nv_winrt_hstring(const wchar_t* s, NvHstring* out);
void nv_winrt_hstring_free(NvHstring s);
HRESULT nv_winrt_factory(const wchar_t* class_id, REFIID iid, void** out);
/* Parses a UTF-8 XML payload into a new `Windows.Data.Xml.Dom.XmlDocument`. */
HRESULT nv_winrt_load_xml(const char* utf8, size_t len, NvXmlDocument** out);
/* Decodes the notification id (`<toast launch>`) and optional title of a toast's content. */
int nv_winrt_content_ids(NvXmlDocument* doc, NvToastArgs* args, uint8_t* title, size_t title_cap,
                         size_t* title_len);
/* `malloc`ed NUL-terminated UTF-16 copy of UTF-8 bytes (NULL on invalid input / OOM). */
wchar_t* nv_win_utf8_to_wide(const uint8_t* s, size_t len);
/* Appends the UTF-8 form of `len` UTF-16 units (`len < 0`: NUL-terminated). */
int nv_toast_buf_append_wide(NvToastBuf* out, const wchar_t* s, int len);
int nv_win_is_packaged(void);
/* Windows 11 22H2+ (build 22546+) renders `scenario="urgent"` toasts. */
int nv_win_supports_urgent_scenario(void);
/* History and schedule APIs report "nothing there" as `ERROR_NOT_FOUND`: a successful no-op. */
HRESULT nv_hr_ignore_not_found(HRESULT hr);
/* `ERROR_NOT_FOUND` maps to `UNSUPPORTED` (package-identity-gated APIs such as WNS / badges). */
int32_t nv_win_status_from_hr(HRESULT hr);

/* ---- activation.c: event sink, COM activator, dismiss delegate, registry ---- */

typedef struct NvToastSink NvToastSink;

/* `push_cb` may be NULL (push messages are then dropped). */
NvToastSink* nv_toast_sink_create(nv_notifications_win_event_cb cb, NvNotifCPushMessageCb push_cb,
                                  void* ctx);
void nv_toast_sink_retain(NvToastSink* sink);
void nv_toast_sink_release(NvToastSink* sink);
/* Delivers one push message (never under a lock). Returns 1 when a push callback received it, 0
 * when it was dropped (sink closed, no push callback, or nesting cap). */
int nv_toast_sink_emit_push(NvToastSink* sink, const NvNotifCPushMessage* msg);
/* Stops delivery; blocks until callbacks in flight on *other* threads return, so it may be called
 * from inside an event callback. */
void nv_toast_sink_close(NvToastSink* sink);

/* Registers the `INotificationActivationCallback` class object. Must run on an MTA thread. */
HRESULT nv_toast_activator_register(const CLSID* clsid, NvToastSink* sink, DWORD* out_cookie);
void nv_toast_activator_revoke(DWORD cookie);

NvDismissHandler* nv_toast_dismiss_handler_create(NvToastSink* sink);

/* Bits returned by `nv_toast_registry_register`: keys this call created (for rollback). */
#define NV_TOAST_REG_CREATED_AUMID 1u
#define NV_TOAST_REG_CREATED_CLSID 2u

int32_t nv_toast_registry_register(const wchar_t* aumid, const wchar_t* display_name,
                                   const wchar_t* icon_path, const wchar_t* clsid,
                                   unsigned* out_created);
/* Deletes the AppUserModelId and/or CLSID keys (`aumid` / `clsid` may be NULL). */
int32_t nv_toast_registry_unregister(const wchar_t* aumid, const wchar_t* clsid);
/* Deletes the registration of a validated (unpackaged) config without a running engine. */
int32_t nv_toast_registry_unregister_config(const NvNotificationsWinToastConfig* config);

/* ---- toast_winrt.c / toast_ops.c / toast_push.c: the refcounted engine ---- */

typedef struct NvToastEngine NvToastEngine;

/* `config` must already have passed `nv_toast_config_validate`. */
int32_t nv_toast_engine_create(const NvNotificationsWinToastConfig* config,
                               nv_notifications_win_event_cb cb, NvNotifCPushMessageCb push_cb,
                               void* ctx, NvToastEngine** out);
void nv_toast_engine_retain(NvToastEngine* engine);
/* Drops a reference; the last one frees every WinRT object. */
void nv_toast_engine_release(NvToastEngine* engine);
/* COM class registration; both must run on an MTA thread. */
HRESULT nv_toast_engine_attach_activator(NvToastEngine* engine);
void nv_toast_engine_detach_activator(NvToastEngine* engine);
/* Stops event delivery, aborts in-flight WNS waits, and detaches the WNS channel's
 * `PushNotificationReceived` handler. Safe from inside an event callback. */
void nv_toast_engine_shutdown(NvToastEngine* engine);
/* Deletes registry keys this engine's `create` wrote (failed configure rollback). */
void nv_toast_engine_rollback_registration(NvToastEngine* engine);
int32_t nv_toast_engine_unregister(NvToastEngine* engine);
void nv_toast_engine_capabilities(const NvToastEngine* engine,
                                  NvHybridNotificationsCapabilities* out);
int32_t nv_toast_engine_permission(NvToastEngine* engine, uint8_t* out_perm);
int32_t nv_toast_engine_show(NvToastEngine* engine, const NvNotificationsWinShowRequest* req);
int32_t nv_toast_engine_cancel(NvToastEngine* engine, const uint8_t* id, size_t id_len);
int32_t nv_toast_engine_cancel_all(NvToastEngine* engine);
int32_t nv_toast_engine_list_pending(NvToastEngine* engine, nv_notifications_win_pending_cb cb,
                                     void* ctx);
int32_t nv_toast_engine_list_delivered(NvToastEngine* engine, nv_notifications_win_id_cb cb,
                                       void* ctx);
int32_t nv_toast_engine_set_badge(NvToastEngine* engine, uint8_t has_count, uint32_t count);
/* Blocks (no locks held) until WNS answers, 30 s pass, or the request / engine is cancelled. */
int32_t nv_toast_engine_register_push(NvToastEngine* engine, uint64_t request_id,
                                      nv_notifications_win_id_cb cb, void* ctx);
void nv_toast_engine_cancel_push(NvToastEngine* engine, uint64_t request_id);
/* Detaches the receive handler and closes (invalidates) the WNS channel. */
int32_t nv_toast_engine_unregister_push(NvToastEngine* engine);
/* Detaches the receive handler and releases the channel without invalidating it (shutdown). */
void nv_toast_engine_release_push(NvToastEngine* engine);

#endif /* NV_NOTIFICATIONS_WIN_TOAST_WINRT_H */
