/* Package-identity-gated toast extras (Windows only): app badges and WNS push channels.
 *
 * WNS channel creation is an `IAsyncOperation` polled through `IAsyncInfo` (no parameterized
 * completion delegate). The wait holds no lock and wakes on engine shutdown or request cancel,
 * calling `IAsyncInfo::Cancel` immediately.
 *
 * A published channel carries an agile `PushNotificationReceived` delegate: raw notifications are
 * decoded (`push_payload.c`) and emitted through the engine's refcounted sink, so a callback that
 * tears the host down never deadlocks or outlives the sink. Toast / tile / badge pushes are left
 * to the shell. The handler is always removed outside `e->lock`. */
#if defined(_WIN32)

#include "toast_engine.h"

#include <stdio.h>
#include <stdlib.h>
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

/* ---- TypedEventHandler<PushNotificationChannel, PushNotificationReceivedEventArgs> ---- */

typedef struct NvPushDelegate {
  NvPushReceivedHandler base;
  volatile LONG refs;
  NvToastSink* sink;
} NvPushDelegate;

/* Process-wide sequence for `wns-<seq>` fallback message ids. */
static volatile LONG64 g_push_seq = 0;

static HRESULT STDMETHODCALLTYPE push_qi(NvPushReceivedHandler* self, REFIID iid, void** out) {
  if (out == NULL) return E_POINTER;
  if (IsEqualIID(iid, &kIidUnknown) || IsEqualIID(iid, &kIidPushReceivedHandler) ||
      IsEqualIID(iid, &kIidAgileObject)) {
    *out = self;
    (void)self->v->AddRef(self);
    return S_OK;
  }
  *out = NULL;
  return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE push_add_ref(NvPushReceivedHandler* self) {
  return (ULONG)InterlockedIncrement(&((NvPushDelegate*)self)->refs);
}

static ULONG STDMETHODCALLTYPE push_release(NvPushReceivedHandler* self) {
  NvPushDelegate* del = (NvPushDelegate*)self;
  const LONG left = InterlockedDecrement(&del->refs);
  if (left == 0) {
    nv_toast_sink_release(del->sink);
    free(del);
  }
  return (ULONG)left;
}

/* Decodes a raw notification's content and emits it (oversized / invalid content is dropped).
 * Returns 1 when the app's push callback received it. */
static int emit_raw(NvToastSink* sink, NvRawNotification* raw) {
  NvHstring content = NULL;
  if (FAILED(NV_CALL(raw, get_Content, &content))) return 0;
  UINT32 units = 0u;
  PCWSTR wide = nv_winrt_api()->WindowsGetStringRawBuffer(content, &units);
  NvToastBuf utf8 = {0};
  NvWinPushPayload* payload = NULL;
  /* Every UTF-16 unit encodes to at least one UTF-8 byte: bound before converting. */
  if (wide != NULL && units <= NV_WIN_PUSH_MAX_PAYLOAD_BYTES &&
      (units == 0u || nv_toast_buf_append_wide(&utf8, wide, (int)units))) {
    payload = (NvWinPushPayload*)malloc(sizeof(NvWinPushPayload));
  }
  const uint64_t seq = (uint64_t)InterlockedIncrement64(&g_push_seq);
  int handled = 0;
  if (payload != NULL &&
      nv_win_push_payload_decode((const uint8_t*)utf8.data, utf8.len, seq, payload)) {
    payload->msg.received_unix_ms = nv_toast_now_unix_ms();
    handled = nv_toast_sink_emit_push(sink, &payload->msg);
  }
  free(payload);
  nv_toast_buf_free(&utf8);
  nv_winrt_hstring_free(content);
  return handled;
}

static HRESULT STDMETHODCALLTYPE push_invoke(NvPushReceivedHandler* self, NvPushChannel* sender,
                                             NvPushReceivedArgs* args) {
  (void)sender;
  int type = -1;
  NvRawNotification* raw = NULL;
  if (args != NULL && SUCCEEDED(NV_CALL(args, get_NotificationType, &type)) &&
      type == NV_PUSH_NOTIFICATION_TYPE_RAW &&
      SUCCEEDED(NV_CALL(args, get_RawNotification, &raw)) && raw != NULL &&
      emit_raw(((NvPushDelegate*)self)->sink, raw)) {
    /* The running app consumed it: keep Windows from also starting a `PushNotificationTrigger`
     * background task for the same raw push. Toast / tile / badge pushes stay untouched. */
    (void)NV_CALL(args, put_Cancel, 1u);
  }
  NV_RELEASE(raw);
  return S_OK;
}

static const NvPushReceivedHandlerVtbl kPushVtbl = {push_qi, push_add_ref, push_release,
                                                    push_invoke};

/* Subscribes a new delegate (holding a sink reference) to `channel`; 0 when it fails. */
static int attach_receiver(NvToastEngine* e, NvPushChannel* channel, int64_t* out_token) {
  NvPushDelegate* del = (NvPushDelegate*)calloc(1u, sizeof(NvPushDelegate));
  if (del == NULL) return 0;
  del->base.v = &kPushVtbl;
  del->refs = 1;
  del->sink = e->sink;
  nv_toast_sink_retain(e->sink);
  const HRESULT hr = NV_CALL(channel, add_PushNotificationReceived, &del->base, out_token);
  (void)push_release(&del->base); /* The channel holds its own reference while subscribed. */
  return SUCCEEDED(hr);
}

/* Unsubscribes, optionally invalidates (`Close`), and releases a channel. Never under `e->lock`. */
static void drop_channel(NvPushChannel* channel, int64_t token, int has_token, int close) {
  if (channel == NULL) return;
  if (has_token) (void)NV_CALL(channel, remove_PushNotificationReceived, token);
  if (close) (void)NV_CALL0(channel, Close);
  NV_RELEASE(channel);
}

/* Unpublishes the engine's channel (detached under the lock, dropped outside it). `unregister`
 * also supersedes any registration in flight. */
static void take_channel(NvToastEngine* e, int unregister) {
  AcquireSRWLockExclusive(&e->lock);
  if (unregister) e->push_unregister_gen += 1u;
  NvPushChannel* channel = e->push_channel;
  const int64_t token = e->push_token;
  const int has_token = e->push_has_token;
  e->push_channel = NULL;
  e->push_has_token = 0;
  ReleaseSRWLockExclusive(&e->lock);
  drop_channel(channel, token, has_token, unregister);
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
  /* After `ResetEvent`: an `unregister_push` whose cancel this reset swallowed already bumped the
   * generation, so this request counts as a new registration after it. */
  AcquireSRWLockShared(&e->lock);
  const uint64_t generation = e->push_unregister_gen;
  ReleaseSRWLockShared(&e->lock);
  NvPushChannel* channel = NULL;
  NvHstring uri = NULL;
  NvToastBuf utf8 = {0};
  HRESULT hr = create_channel(e, &channel);
  if (SUCCEEDED(hr)) hr = NV_CALL(channel, get_Uri, &uri);
  if (SUCCEEDED(hr)) {
    UINT32 n = 0u;
    PCWSTR raw = nv_winrt_api()->WindowsGetStringRawBuffer(uri, &n);
    if (raw == NULL || n == 0u || n > NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES ||
        !nv_toast_buf_append_wide(&utf8, raw, (int)n) ||
        utf8.len > NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES) {
      hr = E_UNEXPECTED;
    }
  }
  /* A cancel that raced the completion still wins: the caller asked to drop this request. */
  if (SUCCEEDED(hr) && WaitForSingleObject(e->push_cancel, 0u) == WAIT_OBJECT_0) hr = E_ABORT;
  (void)InterlockedExchange64(&e->push_request_id, 0);
  LeaveCriticalSection(&e->push_cs);
  int64_t token = 0;
  int has_token = 0;
  int close = 0;
  if (SUCCEEDED(hr)) {
    /* Subscribe before publishing so no push between the two is missed. A failed subscription
     * keeps the channel usable for toast / tile / badge pushes; only `push_received` is lost. */
    has_token = attach_receiver(e, channel, &token);
    AcquireSRWLockExclusive(&e->lock);
    /* Shutdown sets `stop_event` before it unpublishes: a channel completing after that would
     * leak its handler into a retired engine. An `unregister_push` since this request started
     * wins too: its caller asked for no channel, so this one is closed instead of published. */
    const int unregistered = e->push_unregister_gen != generation;
    const int stopped = unregistered || WaitForSingleObject(e->stop_event, 0u) == WAIT_OBJECT_0;
    close = unregistered;
    if (!stopped) {
      NvPushChannel* old = e->push_channel;
      const int64_t old_token = e->push_token;
      const int old_has_token = e->push_has_token;
      e->push_channel = channel;
      e->push_token = token;
      e->push_has_token = has_token;
      channel = old;
      token = old_token;
      has_token = old_has_token;
    }
    ReleaseSRWLockExclusive(&e->lock);
    /* Unsubscribe the replaced channel before reporting, so the old and new handlers never both
     * deliver after `register_push` returns. A replaced channel is never closed: WNS hands out
     * the same channel to every request while it is valid, so `Close` would invalidate the one
     * just published. */
    drop_channel(channel, token, has_token, close);
    channel = NULL;
    if (stopped) {
      hr = E_ABORT;
    } else {
      cb(ctx, (const uint8_t*)utf8.data, utf8.len);
    }
  }
  nv_toast_buf_free(&utf8);
  nv_winrt_hstring_free(uri);
  NV_RELEASE(channel); /* A failed request's channel (never subscribed or published). */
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
  take_channel(e, 1);
  /* After the generation bump: a request that already passed its wait still sees the bump. */
  nv_toast_engine_cancel_push(e, 0u);
  return NV_MOD_OK;
}

void nv_toast_engine_release_push(NvToastEngine* e) { take_channel(e, 0); }

#else
typedef int nv_notifications_win_toast_push_unused;
#endif /* _WIN32 */
