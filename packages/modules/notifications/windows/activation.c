/* Toast activation plumbing (Windows only): the refcounted event sink, the
 * `INotificationActivationCallback` COM class object, the `ToastNotification.Dismissed` delegate,
 * and the unpackaged AppUserModelID registry registration. */
#if defined(_WIN32)

#include "toast_winrt.h"

#include <stdlib.h>
#include <string.h>
#include <wchar.h>

/* ---- Event sink: shared by every COM object; outlives the engine until the last release ----
 *
 * `cb` is never invoked under `lock`: an emit snapshots `(cb, ctx)` and bumps `in_flight` under
 * the lock, calls out unlocked, then drops `in_flight`. `close` clears the callback and waits for
 * in-flight emits on *other* threads; emits on the closing thread (a callback that tears the host
 * down) are counted through a thread-local stack so they never self-deadlock. */

#if defined(_MSC_VER)
#define NV_THREAD_LOCAL __declspec(thread)
#else
#define NV_THREAD_LOCAL _Thread_local
#endif

#define NV_SINK_MAX_NESTED_EMITS 16u

struct NvToastSink {
  volatile LONG refs;
  SRWLOCK lock;
  CONDITION_VARIABLE idle;
  size_t in_flight;
  int closed;
  nv_notifications_win_event_cb cb;
  NvNotifCPushMessageCb push_cb;
  void* ctx;
};

/* Callbacks snapshotted by `sink_enter` for one emit. */
typedef struct NvSinkCall {
  nv_notifications_win_event_cb cb;
  NvNotifCPushMessageCb push_cb;
  void* ctx;
} NvSinkCall;

static NV_THREAD_LOCAL NvToastSink* t_emitting[NV_SINK_MAX_NESTED_EMITS];
static NV_THREAD_LOCAL size_t t_emitting_depth;

static size_t emits_on_this_thread(const NvToastSink* sink) {
  size_t n = 0u;
  for (size_t i = 0u; i < t_emitting_depth; ++i) n += t_emitting[i] == sink ? 1u : 0u;
  return n;
}

NvToastSink* nv_toast_sink_create(nv_notifications_win_event_cb cb, NvNotifCPushMessageCb push_cb,
                                  void* ctx) {
  NvToastSink* sink = (NvToastSink*)calloc(1u, sizeof(NvToastSink));
  if (sink == NULL) return NULL;
  sink->refs = 1;
  InitializeSRWLock(&sink->lock);
  InitializeConditionVariable(&sink->idle);
  sink->cb = cb;
  sink->push_cb = push_cb;
  sink->ctx = ctx;
  return sink;
}

void nv_toast_sink_retain(NvToastSink* sink) { (void)InterlockedIncrement(&sink->refs); }

void nv_toast_sink_release(NvToastSink* sink) {
  if (sink != NULL && InterlockedDecrement(&sink->refs) == 0) free(sink);
}

void nv_toast_sink_close(NvToastSink* sink) {
  if (sink == NULL) return;
  const size_t own = emits_on_this_thread(sink);
  AcquireSRWLockExclusive(&sink->lock);
  sink->closed = 1;
  sink->cb = NULL;
  sink->push_cb = NULL;
  sink->ctx = NULL;
  while (sink->in_flight > own) {
    (void)SleepConditionVariableSRW(&sink->idle, &sink->lock, INFINITE, 0u);
  }
  ReleaseSRWLockExclusive(&sink->lock);
}

/* Snapshots the callbacks and counts this emit as in flight (on this thread's stack too); 0 once
 * the sink is closed or the nesting cap is reached. The emit holds its own sink reference: a
 * callback that destroys the host can drop the engine's and the delegate's references before
 * `sink_leave` runs. */
static int sink_enter(NvToastSink* sink, NvSinkCall* call) {
  if (t_emitting_depth >= NV_SINK_MAX_NESTED_EMITS) return 0;
  AcquireSRWLockExclusive(&sink->lock);
  const int open = !sink->closed;
  call->cb = sink->cb;
  call->push_cb = sink->push_cb;
  call->ctx = sink->ctx;
  if (open) sink->in_flight += 1u;
  ReleaseSRWLockExclusive(&sink->lock);
  if (!open) return 0;
  nv_toast_sink_retain(sink);
  t_emitting[t_emitting_depth++] = sink;
  return 1;
}

static void sink_leave(NvToastSink* sink) {
  t_emitting_depth -= 1u;
  AcquireSRWLockExclusive(&sink->lock);
  sink->in_flight -= 1u;
  ReleaseSRWLockExclusive(&sink->lock);
  WakeAllConditionVariable(&sink->idle);
  nv_toast_sink_release(sink);
}

static void nv_toast_sink_emit(NvToastSink* sink, const NvNotificationsWinEvent* ev) {
  NvSinkCall call;
  if (!sink_enter(sink, &call)) return;
  if (call.cb != NULL) call.cb(call.ctx, ev);
  sink_leave(sink);
}

int nv_toast_sink_emit_push(NvToastSink* sink, const NvNotifCPushMessage* msg) {
  NvSinkCall call;
  if (!sink_enter(sink, &call)) return 0;
  const int handled = call.push_cb != NULL;
  if (handled) call.push_cb(call.ctx, msg);
  sink_leave(sink);
  return handled;
}

/* Fills `ev` from decoded activation arguments. */
static void nv_event_from_args(const NvToastArgs* args, uint8_t kind, NvNotificationsWinEvent* ev) {
  memset(ev, 0, sizeof(*ev));
  ev->kind = kind;
  ev->id = args->id;
  ev->action_index = NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX;
  if (kind != NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED) {
    ev->foreground = (uint8_t)(args->action_index == NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX ||
                               !args->background);
    ev->action_id = args->action_id;
    ev->action_index = args->action_index;
    ev->url = args->url;
    ev->data = args->data;
    ev->data_count = args->data_count;
  }
}

static int nv_iid_eq(REFIID a, const IID* b) { return memcmp(a, b, sizeof(IID)) == 0; }

/* ---- INotificationActivationCallback ---- */

typedef struct NvActivator {
  NvActivationCallback base;
  volatile LONG refs;
  NvToastSink* sink;
} NvActivator;

static HRESULT STDMETHODCALLTYPE act_qi(NvActivationCallback* self, REFIID iid, void** out) {
  if (out == NULL) return E_POINTER;
  if (nv_iid_eq(iid, &kIidUnknown) || nv_iid_eq(iid, &kIidActivationCallback) ||
      nv_iid_eq(iid, &kIidAgileObject)) {
    *out = self;
    (void)self->v->AddRef(self);
    return S_OK;
  }
  *out = NULL;
  return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE act_add_ref(NvActivationCallback* self) {
  return (ULONG)InterlockedIncrement(&((NvActivator*)self)->refs);
}

static ULONG STDMETHODCALLTYPE act_release(NvActivationCallback* self) {
  NvActivator* act = (NvActivator*)self;
  LONG left = InterlockedDecrement(&act->refs);
  if (left == 0) {
    nv_toast_sink_release(act->sink);
    free(act);
  }
  return (ULONG)left;
}

/* Copies the `nv_reply` input as UTF-8, truncated on a code point boundary to the reply cap. */
static int nv_reply_text(const NvUserInputData* data, ULONG count, NvToastBuf* out) {
  for (ULONG i = 0u; data != NULL && i < count; ++i) {
    if (data[i].key == NULL || data[i].value == NULL ||
        wcscmp(data[i].key, L"" NV_TOAST_REPLY_INPUT_ID) != 0) {
      continue;
    }
    if (!nv_toast_buf_append_wide(out, data[i].value, -1)) return 0;
    if (out->len > NV_MAX_NOTIFICATION_REPLY_BYTES) {
      size_t n = NV_MAX_NOTIFICATION_REPLY_BYTES;
      while (n > 0u && ((uint8_t)out->data[n] & 0xC0u) == 0x80u) --n;
      out->len = n;
      out->data[n] = '\0';
    }
    return 1;
  }
  return 0;
}

static HRESULT STDMETHODCALLTYPE act_activate(NvActivationCallback* self, LPCWSTR aumid,
                                              LPCWSTR invoked_args, const NvUserInputData* data,
                                              ULONG count) {
  (void)aumid;
  NvActivator* act = (NvActivator*)self;
  NvToastBuf utf8 = {0};
  NvToastBuf reply = {0};
  NvToastArgs* args = (NvToastArgs*)malloc(sizeof(NvToastArgs));
  if (args != NULL && invoked_args != NULL && nv_toast_buf_append_wide(&utf8, invoked_args, -1) &&
      utf8.len > 0u && nv_toast_args_decode((const uint8_t*)utf8.data, utf8.len, args)) {
    const int has_reply = args->text_input && nv_reply_text(data, count, &reply) &&
                          reply.len > 0u;
    NvNotificationsWinEvent ev;
    nv_event_from_args(args,
                       (uint8_t)(has_reply ? NV_HYBRID_NOTIFICATION_EVENT_KIND_REPLIED
                                           : NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED),
                       &ev);
    if (has_reply) {
      ev.has_reply = 1u;
      ev.reply.ptr = (const uint8_t*)reply.data;
      ev.reply.len = reply.len;
    }
    nv_toast_sink_emit(act->sink, &ev);
  }
  free(args);
  nv_toast_buf_free(&utf8);
  nv_toast_buf_free(&reply);
  return S_OK;
}

static const NvActivationCallbackVtbl kActivatorVtbl = {act_qi, act_add_ref, act_release,
                                                        act_activate};

/* ---- IClassFactory ---- */

typedef struct NvFactory {
  NvClassFactory base;
  volatile LONG refs;
  NvToastSink* sink;
} NvFactory;

static HRESULT STDMETHODCALLTYPE fac_qi(NvClassFactory* self, REFIID iid, void** out) {
  if (out == NULL) return E_POINTER;
  if (nv_iid_eq(iid, &kIidUnknown) || nv_iid_eq(iid, &kIidClassFactory) ||
      nv_iid_eq(iid, &kIidAgileObject)) {
    *out = self;
    (void)self->v->AddRef(self);
    return S_OK;
  }
  *out = NULL;
  return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE fac_add_ref(NvClassFactory* self) {
  return (ULONG)InterlockedIncrement(&((NvFactory*)self)->refs);
}

static ULONG STDMETHODCALLTYPE fac_release(NvClassFactory* self) {
  NvFactory* fac = (NvFactory*)self;
  LONG left = InterlockedDecrement(&fac->refs);
  if (left == 0) {
    nv_toast_sink_release(fac->sink);
    free(fac);
  }
  return (ULONG)left;
}

static HRESULT STDMETHODCALLTYPE fac_create(NvClassFactory* self, IUnknown* outer, REFIID iid,
                                            void** out) {
  if (out == NULL) return E_POINTER;
  *out = NULL;
  if (outer != NULL) return CLASS_E_NOAGGREGATION;
  NvActivator* act = (NvActivator*)calloc(1u, sizeof(NvActivator));
  if (act == NULL) return E_OUTOFMEMORY;
  act->base.v = &kActivatorVtbl;
  act->refs = 1;
  act->sink = ((NvFactory*)self)->sink;
  nv_toast_sink_retain(act->sink);
  HRESULT hr = act_qi(&act->base, iid, out);
  (void)act_release(&act->base);
  return hr;
}

static HRESULT STDMETHODCALLTYPE fac_lock(NvClassFactory* self, BOOL lock) {
  (void)self;
  (void)lock;
  return S_OK;
}

static const NvClassFactoryVtbl kFactoryVtbl = {fac_qi, fac_add_ref, fac_release, fac_create,
                                                fac_lock};

HRESULT nv_toast_activator_register(const CLSID* clsid, NvToastSink* sink, DWORD* out_cookie) {
  NvFactory* fac = (NvFactory*)calloc(1u, sizeof(NvFactory));
  if (fac == NULL) return E_OUTOFMEMORY;
  fac->base.v = &kFactoryVtbl;
  fac->refs = 1;
  fac->sink = sink;
  nv_toast_sink_retain(sink);
  HRESULT hr = CoRegisterClassObject(clsid, (IUnknown*)(void*)&fac->base, CLSCTX_LOCAL_SERVER,
                                     REGCLS_MULTIPLEUSE, out_cookie);
  (void)fac_release(&fac->base); /* COM holds its own reference while registered. */
  return hr;
}

void nv_toast_activator_revoke(DWORD cookie) {
  if (cookie != 0u) (void)CoRevokeClassObject(cookie);
}

/* ---- TypedEventHandler<ToastNotification, ToastDismissedEventArgs> ---- */

typedef struct NvDismissDelegate {
  NvDismissHandler base;
  volatile LONG refs;
  NvToastSink* sink;
} NvDismissDelegate;

static HRESULT STDMETHODCALLTYPE dis_qi(NvDismissHandler* self, REFIID iid, void** out) {
  if (out == NULL) return E_POINTER;
  if (nv_iid_eq(iid, &kIidUnknown) || nv_iid_eq(iid, &kIidDismissHandler) ||
      nv_iid_eq(iid, &kIidAgileObject)) {
    *out = self;
    (void)self->v->AddRef(self);
    return S_OK;
  }
  *out = NULL;
  return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE dis_add_ref(NvDismissHandler* self) {
  return (ULONG)InterlockedIncrement(&((NvDismissDelegate*)self)->refs);
}

static ULONG STDMETHODCALLTYPE dis_release(NvDismissHandler* self) {
  NvDismissDelegate* del = (NvDismissDelegate*)self;
  LONG left = InterlockedDecrement(&del->refs);
  if (left == 0) {
    nv_toast_sink_release(del->sink);
    free(del);
  }
  return (ULONG)left;
}

/* `ToastDismissalReason.UserCanceled`; `ApplicationHidden` / `TimedOut` are not user dismissals. */
#define NV_TOAST_DISMISS_USER_CANCELED 0

static HRESULT STDMETHODCALLTYPE dis_invoke(NvDismissHandler* self, NvToastNotification* sender,
                                            NvToastDismissedArgs* args) {
  int reason = -1;
  if (sender == NULL || args == NULL || FAILED(NV_CALL(args, get_Reason, &reason)) ||
      reason != NV_TOAST_DISMISS_USER_CANCELED) {
    return S_OK;
  }
  NvXmlDocument* doc = NULL;
  NvToastArgs* decoded = (NvToastArgs*)malloc(sizeof(NvToastArgs));
  if (decoded != NULL && SUCCEEDED(NV_CALL(sender, get_Content, &doc)) &&
      nv_winrt_content_ids(doc, decoded, NULL, 0u, NULL)) {
    NvNotificationsWinEvent ev;
    nv_event_from_args(decoded, NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED, &ev);
    nv_toast_sink_emit(((NvDismissDelegate*)self)->sink, &ev);
  }
  NV_RELEASE(doc);
  free(decoded);
  return S_OK;
}

static const NvDismissHandlerVtbl kDismissVtbl = {dis_qi, dis_add_ref, dis_release, dis_invoke};

NvDismissHandler* nv_toast_dismiss_handler_create(NvToastSink* sink) {
  NvDismissDelegate* del = (NvDismissDelegate*)calloc(1u, sizeof(NvDismissDelegate));
  if (del == NULL) return NULL;
  del->base.v = &kDismissVtbl;
  del->refs = 1;
  del->sink = sink;
  nv_toast_sink_retain(sink);
  return &del->base;
}

/* ---- Unpackaged registration (HKCU, no elevation, no Start Menu shortcut) ---- */

static int nv_reg_path(wchar_t* out, size_t cap, const wchar_t* prefix, const wchar_t* name,
                       const wchar_t* suffix) {
  size_t a = wcslen(prefix);
  size_t b = wcslen(name);
  size_t c = wcslen(suffix);
  if (a + b + c + 1u > cap) return 0;
  memcpy(out, prefix, a * sizeof(wchar_t));
  memcpy(out + a, name, b * sizeof(wchar_t));
  memcpy(out + a + b, suffix, (c + 1u) * sizeof(wchar_t));
  return 1;
}

static LSTATUS nv_reg_set(HKEY key, const wchar_t* name, const wchar_t* value) {
  size_t bytes = (wcslen(value) + 1u) * sizeof(wchar_t);
  return RegSetValueExW(key, name, 0u, REG_SZ, (const BYTE*)value, (DWORD)bytes);
}

static int nv_reg_key_exists(const wchar_t* path) {
  HKEY key = NULL;
  if (RegOpenKeyExW(HKEY_CURRENT_USER, path, 0u, KEY_READ, &key) != ERROR_SUCCESS) return 0;
  RegCloseKey(key);
  return 1;
}

static int32_t nv_reg_write_aumid(const wchar_t* path, const wchar_t* display_name,
                                  const wchar_t* icon_path, const wchar_t* clsid) {
  HKEY key = NULL;
  LSTATUS rc = RegCreateKeyExW(HKEY_CURRENT_USER, path, 0u, NULL, REG_OPTION_NON_VOLATILE,
                               KEY_SET_VALUE, NULL, &key, NULL);
  if (rc != ERROR_SUCCESS) return NV_MOD_IO_ERROR;
  rc = nv_reg_set(key, L"DisplayName", display_name);
  if (rc == ERROR_SUCCESS) {
    rc = (icon_path != NULL && icon_path[0] != L'\0') ? nv_reg_set(key, L"IconUri", icon_path)
                                                       : RegDeleteValueW(key, L"IconUri");
    if (rc == ERROR_FILE_NOT_FOUND) rc = ERROR_SUCCESS;
  }
  if (rc == ERROR_SUCCESS) rc = nv_reg_set(key, L"CustomActivator", clsid);
  RegCloseKey(key);
  return rc == ERROR_SUCCESS ? NV_MOD_OK : NV_MOD_IO_ERROR;
}

/* `LocalServer32` lets Windows relaunch the app (with `-Embedding`) when a toast is activated from
 * Action Center after the process exited. */
static int32_t nv_reg_write_server(const wchar_t* clsid) {
  wchar_t exe[MAX_PATH + 3];
  wchar_t path[512];
  HKEY key = NULL;
  DWORD n = GetModuleFileNameW(NULL, exe + 1, MAX_PATH);
  if (n == 0u || n >= MAX_PATH) return NV_MOD_IO_ERROR;
  exe[0] = L'"';
  exe[n + 1u] = L'"';
  exe[n + 2u] = L'\0';
  if (!nv_reg_path(path, 512u, L"Software\\Classes\\CLSID\\", clsid, L"\\LocalServer32")) {
    return NV_MOD_INVALID_ARG;
  }
  LSTATUS rc = RegCreateKeyExW(HKEY_CURRENT_USER, path, 0u, NULL, REG_OPTION_NON_VOLATILE,
                               KEY_SET_VALUE, NULL, &key, NULL);
  if (rc != ERROR_SUCCESS) return NV_MOD_IO_ERROR;
  rc = nv_reg_set(key, NULL, exe);
  RegCloseKey(key);
  return rc == ERROR_SUCCESS ? NV_MOD_OK : NV_MOD_IO_ERROR;
}

int32_t nv_toast_registry_register(const wchar_t* aumid, const wchar_t* display_name,
                                   const wchar_t* icon_path, const wchar_t* clsid,
                                   unsigned* out_created) {
  wchar_t aumid_path[512];
  wchar_t clsid_path[512];
  *out_created = 0u;
  if (!nv_reg_path(aumid_path, 512u, L"Software\\Classes\\AppUserModelId\\", aumid, L"") ||
      !nv_reg_path(clsid_path, 512u, L"Software\\Classes\\CLSID\\", clsid, L"")) {
    return NV_MOD_INVALID_ARG;
  }
  const unsigned created = (nv_reg_key_exists(aumid_path) ? 0u : NV_TOAST_REG_CREATED_AUMID) |
                           (nv_reg_key_exists(clsid_path) ? 0u : NV_TOAST_REG_CREATED_CLSID);
  int32_t status = nv_reg_write_aumid(aumid_path, display_name, icon_path, clsid);
  if (status == NV_MOD_OK) status = nv_reg_write_server(clsid);
  if (status != NV_MOD_OK) {
    /* Roll back keys this call created; pre-existing registrations stay untouched. */
    (void)nv_toast_registry_unregister((created & NV_TOAST_REG_CREATED_AUMID) ? aumid : NULL,
                                       (created & NV_TOAST_REG_CREATED_CLSID) ? clsid : NULL);
    return status;
  }
  *out_created = created;
  return NV_MOD_OK;
}

int32_t nv_toast_registry_unregister_config(const NvNotificationsWinToastConfig* config) {
  wchar_t* aumid = nv_win_utf8_to_wide(config->aumid.ptr, config->aumid.len);
  wchar_t* clsid = nv_win_utf8_to_wide(config->activator_clsid.ptr, config->activator_clsid.len);
  const int32_t status = (aumid == NULL || clsid == NULL)
                             ? NV_MOD_INVALID_ARG
                             : nv_toast_registry_unregister(aumid, clsid);
  free(aumid);
  free(clsid);
  return status;
}

int32_t nv_toast_registry_unregister(const wchar_t* aumid, const wchar_t* clsid) {
  wchar_t path[512];
  int32_t status = NV_MOD_OK;
  if (aumid != NULL && aumid[0] != L'\0' &&
      nv_reg_path(path, 512u, L"Software\\Classes\\AppUserModelId\\", aumid, L"")) {
    LSTATUS rc = RegDeleteTreeW(HKEY_CURRENT_USER, path);
    if (rc != ERROR_SUCCESS && rc != ERROR_FILE_NOT_FOUND) status = NV_MOD_IO_ERROR;
  }
  if (clsid != NULL && clsid[0] != L'\0' &&
      nv_reg_path(path, 512u, L"Software\\Classes\\CLSID\\", clsid, L"")) {
    LSTATUS rc = RegDeleteTreeW(HKEY_CURRENT_USER, path);
    if (rc != ERROR_SUCCESS && rc != ERROR_FILE_NOT_FOUND) status = NV_MOD_IO_ERROR;
  }
  return status;
}

#else
typedef int nv_notifications_win_activation_unused;
#endif /* _WIN32 */
