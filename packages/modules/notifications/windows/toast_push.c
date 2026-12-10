/* Package-identity-gated toast extras (Windows only): app badges and WNS push channels.
 *
 * WNS channel creation is an `IAsyncOperation` polled through `IAsyncInfo` (no parameterized
 * completion delegate). The wait holds no lock and wakes on engine shutdown or request cancel,
 * calling `IAsyncInfo::Cancel` immediately. */
#if defined(_WIN32)

#include "toast_engine.h"

#include <stdio.h>
#include <string.h>

#define NV_PUSH_TIMEOUT_MS 30000u
#define NV_PUSH_POLL_MS 20u

/* `AsyncStatus` values. */
#define NV_ASYNC_STARTED 0
#define NV_ASYNC_COMPLETED 1
#define NV_ASYNC_ERROR 3

int32_t nv_toast_engine_set_badge(NvToastEngine* e, uint8_t has_count, uint32_t count) {
  /* Unpackaged apps have no tile/taskbar identity to badge. */
  if (!e->packaged) return NV_MOD_UNSUPPORTED;
  NvBadgeManagerStatics* statics = NULL;
  NvBadgeUpdater* updater = NULL;
  HRESULT hr = nv_winrt_factory(L"Windows.UI.Notifications.BadgeUpdateManager",
                                &kIidBadgeManagerStatics, (void**)&statics);
  if (SUCCEEDED(hr)) hr = NV_CALL(statics, CreateBadgeUpdaterForApplication, &updater);
  if (SUCCEEDED(hr) && (!has_count || count == 0u)) {
    hr = NV_CALL0(updater, Clear);
  } else if (SUCCEEDED(hr)) {
    char xml[48];
    int n = snprintf(xml, sizeof(xml), "<badge value=\"%u\"/>", (unsigned)count);
    NvXmlDocument* doc = NULL;
    NvBadgeFactory* factory = NULL;
    NvInspectable* badge = NULL;
    hr = n > 0 ? nv_winrt_load_xml(xml, (size_t)n, &doc) : E_FAIL;
    if (SUCCEEDED(hr)) {
      hr = nv_winrt_factory(L"Windows.UI.Notifications.BadgeNotification", &kIidBadgeFactory,
                            (void**)&factory);
    }
    if (SUCCEEDED(hr)) hr = NV_CALL(factory, CreateBadgeNotification, doc, &badge);
    if (SUCCEEDED(hr)) hr = NV_CALL(updater, Update, badge);
    NV_RELEASE(badge);
    NV_RELEASE(factory);
    NV_RELEASE(doc);
  }
  NV_RELEASE(updater);
  NV_RELEASE(statics);
  return nv_win_status_from_hr(hr);
}

/* Polls `info` until it leaves `Started`; returns `E_ABORT` when stopped or cancelled. */
static HRESULT wait_async(NvToastEngine* e, NvAsyncInfo* info, int* out_status) {
  HANDLE waits[2] = {e->stop_event, e->push_cancel};
  for (DWORD waited = 0u;; waited += NV_PUSH_POLL_MS) {
    HRESULT hr = NV_CALL(info, get_Status, out_status);
    if (FAILED(hr) || *out_status != NV_ASYNC_STARTED) return hr;
    if (waited >= NV_PUSH_TIMEOUT_MS) {
      (void)NV_CALL0(info, Cancel);
      return HRESULT_FROM_WIN32(ERROR_TIMEOUT);
    }
    if (WaitForMultipleObjects(2u, waits, FALSE, NV_PUSH_POLL_MS) != WAIT_TIMEOUT) {
      (void)NV_CALL0(info, Cancel);
      return E_ABORT;
    }
  }
}

static HRESULT create_channel(NvToastEngine* e, NvPushChannel** out) {
  NvPushChannelManagerStatics* statics = NULL;
  NvAsyncOperation* op = NULL;
  NvAsyncInfo* info = NULL;
  HRESULT hr = nv_winrt_factory(
      L"Windows.Networking.PushNotifications.PushNotificationChannelManager",
      &kIidPushChannelManagerStatics, (void**)&statics);
  if (SUCCEEDED(hr)) hr = NV_CALL(statics, CreatePushNotificationChannelForApplicationAsync, &op);
  if (SUCCEEDED(hr)) hr = NV_CALL(op, QueryInterface, &kIidAsyncInfo, (void**)&info);
  int status = NV_ASYNC_STARTED;
  if (SUCCEEDED(hr)) hr = wait_async(e, info, &status);
  if (SUCCEEDED(hr) && status == NV_ASYNC_ERROR) {
    HRESULT op_hr = E_FAIL;
    hr = SUCCEEDED(NV_CALL(info, get_ErrorCode, &op_hr)) ? op_hr : E_FAIL;
  } else if (SUCCEEDED(hr) && status != NV_ASYNC_COMPLETED) {
    hr = E_ABORT;
  }
  if (SUCCEEDED(hr)) hr = NV_CALL(op, GetResults, (void**)out);
  if (info != NULL) (void)NV_CALL0(info, Close);
  NV_RELEASE(info);
  NV_RELEASE(op);
  NV_RELEASE(statics);
  return hr;
}

int32_t nv_toast_engine_register_push(NvToastEngine* e, uint64_t request_id,
                                      nv_notifications_win_id_cb cb, void* ctx) {
  /* WNS channels require package identity (`ERROR_NOT_FOUND` otherwise). */
  if (!e->packaged) return NV_MOD_UNSUPPORTED;
  /* One channel request at a time; a later request waits for (or cancels) the earlier one. */
  EnterCriticalSection(&e->push_cs);
  (void)InterlockedExchange64(&e->push_request_id, (LONG64)request_id);
  ResetEvent(e->push_cancel);
  NvPushChannel* channel = NULL;
  NvHstring uri = NULL;
  NvToastBuf utf8 = {0};
  HRESULT hr = create_channel(e, &channel);
  if (SUCCEEDED(hr)) hr = NV_CALL(channel, get_Uri, &uri);
  if (SUCCEEDED(hr)) {
    UINT32 n = 0u;
    PCWSTR raw = nv_winrt_api()->WindowsGetStringRawBuffer(uri, &n);
    if (raw == NULL || n == 0u || n > NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES ||
        !nv_win_wide_to_utf8(raw, (int)n, &utf8) ||
        utf8.len > NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES) {
      hr = E_UNEXPECTED;
    }
  }
  /* A cancel that raced the completion still wins: the caller asked to drop this request. */
  if (SUCCEEDED(hr) && WaitForSingleObject(e->push_cancel, 0u) == WAIT_OBJECT_0) hr = E_ABORT;
  (void)InterlockedExchange64(&e->push_request_id, 0);
  LeaveCriticalSection(&e->push_cs);
  if (SUCCEEDED(hr)) {
    AcquireSRWLockExclusive(&e->lock);
    NvPushChannel* old = e->push_channel;
    e->push_channel = channel;
    channel = old;
    ReleaseSRWLockExclusive(&e->lock);
    cb(ctx, (const uint8_t*)utf8.data, utf8.len);
  }
  nv_toast_buf_free(&utf8);
  nv_winrt_hstring_free(uri);
  NV_RELEASE(channel);
  if (hr == E_ABORT) return NV_MOD_CANCELLED;
  return nv_win_status_from_hr(hr);
}

void nv_toast_engine_cancel_push(NvToastEngine* e, uint64_t request_id) {
  /* A cancel for a request that already finished (or not yet started) is a no-op. */
  const LONG64 current = InterlockedCompareExchange64(&e->push_request_id, 0, 0);
  if (current != 0 && (request_id == 0u || (LONG64)request_id == current)) {
    SetEvent(e->push_cancel);
  }
}

int32_t nv_toast_engine_unregister_push(NvToastEngine* e) {
  if (!e->packaged) return NV_MOD_UNSUPPORTED;
  AcquireSRWLockExclusive(&e->lock);
  NvPushChannel* channel = e->push_channel;
  e->push_channel = NULL;
  ReleaseSRWLockExclusive(&e->lock);
  if (channel != NULL) (void)NV_CALL0(channel, Close);
  NV_RELEASE(channel);
  return NV_MOD_OK;
}

#else
typedef int nv_notifications_win_toast_push_unused;
#endif /* _WIN32 */
