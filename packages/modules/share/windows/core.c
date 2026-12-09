#include <nv/share/windows/core.h>

#include <nv/share/validation.h>

#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#if !defined(_WIN32_WINNT) || _WIN32_WINNT < 0x0A00
#undef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#if !defined(NTDDI_VERSION) || NTDDI_VERSION < 0x0A000000
#undef NTDDI_VERSION
#define NTDDI_VERSION 0x0A000000
#endif
#include <windows.h>
#include <shellapi.h>
#include <shlwapi.h>
#include <objbase.h>
#endif

static void nv_share_win_set_activity(NvShareWinResult* out_res, const char* name) {
  if (out_res == NULL) return;
  out_res->activity_type_len = 0u;
  if (name == NULL) return;
  size_t raw_len = strlen(name);
  size_t len = nv_share_utf8_truncate_len(
      (const uint8_t*)name, raw_len, (size_t)NV_MAX_SHARE_ACTIVITY_TYPE_BYTES);
  memcpy(out_res->activity_type, name, len);
  out_res->activity_type_len = len;
}

#if defined(_WIN32)

#include "winrt_abi.h"

#define NV_SHARE_WIN_MAX_MAILTO_CHARS 2048u

/* Heap-allocated, refcounted combase.dll handle so asynchronous COM handlers never UAF. */
typedef struct NvCombaseRef {
  LONG ref_count;
  HMODULE mod;
  NvRoGetActivationFactoryFn ro_get_factory;
  NvWindowsCreateStringFn create_string;
  NvWindowsDeleteStringFn delete_string;
} NvCombaseRef;

static NvCombaseRef* nv_combase_acquire(void) {
  HMODULE mod = LoadLibraryW(L"combase.dll");
  if (mod == NULL) return NULL;
  FARPROC f1 = GetProcAddress(mod, "RoGetActivationFactory");
  FARPROC f2 = GetProcAddress(mod, "WindowsCreateString");
  FARPROC f3 = GetProcAddress(mod, "WindowsDeleteString");
  if (f1 == NULL || f2 == NULL || f3 == NULL) {
    FreeLibrary(mod);
    return NULL;
  }
  NvCombaseRef* ref = (NvCombaseRef*)calloc(1u, sizeof(*ref));
  if (ref == NULL) {
    FreeLibrary(mod);
    return NULL;
  }
  ref->ref_count = 1;
  ref->mod = mod;
  memcpy(&ref->ro_get_factory, &f1, sizeof(f1));
  memcpy(&ref->create_string, &f2, sizeof(f2));
  memcpy(&ref->delete_string, &f3, sizeof(f3));
  return ref;
}

static void nv_combase_addref(NvCombaseRef* ref) {
  if (ref != NULL) InterlockedIncrement(&ref->ref_count);
}

static void nv_combase_release(NvCombaseRef* ref) {
  if (ref == NULL) return;
  if (InterlockedDecrement(&ref->ref_count) == 0) {
    if (ref->mod != NULL) FreeLibrary(ref->mod);
    free(ref);
  }
}

static wchar_t* nv_utf8_to_wide(const uint8_t* bytes, size_t len, int* out_chars) {
  if (out_chars != NULL) *out_chars = 0;
  if (bytes == NULL || len == 0u) return NULL;
  int needed = MultiByteToWideChar(CP_UTF8, 0, (const char*)bytes, (int)len, NULL, 0);
  if (needed <= 0) return NULL;
  wchar_t* out = (wchar_t*)calloc((size_t)needed + 1u, sizeof(wchar_t));
  if (out == NULL) return NULL;
  int written = MultiByteToWideChar(CP_UTF8, 0, (const char*)bytes, (int)len, out, needed);
  if (written <= 0) {
    free(out);
    return NULL;
  }
  out[written] = L'\0';
  if (out_chars != NULL) *out_chars = written;
  return out;
}

static int nv_win_is_interactive_station(void) {
  HWINSTA station = GetProcessWindowStation();
  if (station == NULL) return 0;
  USEROBJECTFLAGS flags;
  DWORD needed = 0u;
  memset(&flags, 0, sizeof(flags));
  if (!GetUserObjectInformationW(station, UOI_FLAGS, &flags, (DWORD)sizeof(flags), &needed)) {
    return 0;
  }
  return (flags.dwFlags & WSF_VISIBLE) != 0u ? 1 : 0;
}

/* Returns a visible window owned by the current process AND current thread (required for STA
 * WinRT DataTransferManagerInterop::GetForWindow / ShowShareUIForWindow). */
static HWND nv_win_find_current_thread_window(void) {
  const DWORD pid = GetCurrentProcessId();
  const DWORD tid = GetCurrentThreadId();
  HWND candidates[2];
  candidates[0] = GetActiveWindow();
  candidates[1] = GetForegroundWindow();
  for (size_t i = 0u; i < 2u; ++i) {
    HWND hwnd = candidates[i];
    if (hwnd == NULL || !IsWindow(hwnd) || !IsWindowVisible(hwnd)) continue;
    DWORD h_pid = 0u;
    DWORD h_tid = GetWindowThreadProcessId(hwnd, &h_pid);
    if (h_pid == pid && h_tid == tid) return hwnd;
  }
  return NULL;
}

static int nv_win_has_mailto_handler(void) {
  HMODULE shlwapi = LoadLibraryW(L"shlwapi.dll");
  if (shlwapi == NULL) return 0;
  FARPROC fn_raw = GetProcAddress(shlwapi, "AssocQueryStringW");
  int ok = 0;
  if (fn_raw != NULL) {
    NvAssocQueryStringWFn assoc_fn = NULL;
    memcpy(&assoc_fn, &fn_raw, sizeof(fn_raw));
    const DWORD kFlags = ASSOCF_IS_PROTOCOL | ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOFIXUPS;
    const DWORD kQueries[4] = {
        (DWORD)ASSOCSTR_COMMAND,
        (DWORD)ASSOCSTR_APPID,
        (DWORD)ASSOCSTR_DELEGATEEXECUTE,
        (DWORD)ASSOCSTR_EXECUTABLE,
    };
    for (size_t i = 0u; i < 4u; ++i) {
      DWORD len = 0u;
      HRESULT hr = assoc_fn(kFlags, kQueries[i], L"mailto", L"open", NULL, &len);
      if ((hr == S_OK || hr == S_FALSE) && len > 1u) {
        ok = 1;
        break;
      }
    }
  }
  FreeLibrary(shlwapi);
  return ok;
}

typedef struct NvDataRequestedHandler NvDataRequestedHandler;
typedef struct NvDataRequestedHandlerVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvDataRequestedHandler*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvDataRequestedHandler*);
  ULONG(STDMETHODCALLTYPE* Release)(NvDataRequestedHandler*);
  HRESULT(STDMETHODCALLTYPE* Invoke)(NvDataRequestedHandler*, NvIDataTransferManager*,
                                     NvIDataRequestedEventArgs*);
} NvDataRequestedHandlerVtbl;

struct NvDataRequestedHandler {
  const NvDataRequestedHandlerVtbl* lpVtbl;
  LONG ref_count;
  LONG revoked;
  NvCombaseRef* combase;
  NvIDataTransferManager* dtm;
  NvEventRegistrationToken token;
  wchar_t* title;
  int title_len;
  wchar_t* text;
  int text_len;
  wchar_t* url;
  int url_len;
};

static void nv_handler_revoke_once(NvDataRequestedHandler* self, NvIDataTransferManager* sender) {
  if (self == NULL) return;
  if (InterlockedExchange(&self->revoked, 1) != 0) return;
  NvIDataTransferManager* dtm = self->dtm;
  self->dtm = NULL;
  NvIDataTransferManager* target = sender != NULL ? sender : dtm;
  if (target != NULL && self->token.value != 0) {
    (void)target->lpVtbl->remove_DataRequested(target, self->token);
  }
  if (dtm != NULL) {
    dtm->lpVtbl->Release(dtm);
  }
}

static HRESULT STDMETHODCALLTYPE nv_handler_qi(NvDataRequestedHandler* self, REFIID riid,
                                               void** ppv) {
  if (ppv == NULL) return E_POINTER;
  if (IsEqualGUID(riid, &IID_IUnknown) ||
      IsEqualGUID(riid, &NV_IID_ITypedEventHandler_DataRequested) ||
      IsEqualGUID(riid, &NV_IID_IAgileObject)) {
    *ppv = self;
    InterlockedIncrement(&self->ref_count);
    return S_OK;
  }
  *ppv = NULL;
  return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE nv_handler_addref(NvDataRequestedHandler* self) {
  return (ULONG)InterlockedIncrement(&self->ref_count);
}

static ULONG STDMETHODCALLTYPE nv_handler_release(NvDataRequestedHandler* self) {
  ULONG rc = (ULONG)InterlockedDecrement(&self->ref_count);
  if (rc == 0u) {
    if (self->dtm != NULL) {
      self->dtm->lpVtbl->Release(self->dtm);
      self->dtm = NULL;
    }
    nv_combase_release(self->combase);
    free(self->title);
    free(self->text);
    free(self->url);
    free(self);
  }
  return rc;
}

static HRESULT STDMETHODCALLTYPE nv_handler_invoke(NvDataRequestedHandler* self,
                                                   NvIDataTransferManager* sender,
                                                   NvIDataRequestedEventArgs* args) {
  if (args == NULL) {
    nv_handler_revoke_once(self, sender);
    return E_INVALIDARG;
  }
  NvIDataRequest* req = NULL;
  HRESULT hr = args->lpVtbl->get_Request(args, &req);
  if (FAILED(hr) || req == NULL) {
    nv_handler_revoke_once(self, sender);
    return hr;
  }

  NvIDataPackage* pkg = NULL;
  hr = req->lpVtbl->get_Data(req, &pkg);
  req->lpVtbl->Release(req);
  if (FAILED(hr) || pkg == NULL) {
    nv_handler_revoke_once(self, sender);
    return hr;
  }

  NvIDataPackagePropertySet* props = NULL;
  if (SUCCEEDED(pkg->lpVtbl->get_Properties(pkg, &props)) && props != NULL) {
    const wchar_t* title_src = (self->title != NULL && self->title_len > 0) ? self->title : L"Share";
    int title_len = (self->title != NULL && self->title_len > 0) ? self->title_len : 5;
    NvHString h_title = NULL;
    if (SUCCEEDED(self->combase->create_string(title_src, (UINT32)title_len, &h_title))) {
      (void)props->lpVtbl->put_Title(props, h_title);
      (void)self->combase->delete_string(h_title);
    }
    if (self->text != NULL && self->text_len > 0) {
      NvHString h_desc = NULL;
      if (SUCCEEDED(self->combase->create_string(self->text, (UINT32)self->text_len, &h_desc))) {
        (void)props->lpVtbl->put_Description(props, h_desc);
        (void)self->combase->delete_string(h_desc);
      }
    }
    props->lpVtbl->Release(props);
  }

  if (self->text != NULL && self->text_len > 0) {
    NvHString h_text = NULL;
    if (SUCCEEDED(self->combase->create_string(self->text, (UINT32)self->text_len, &h_text))) {
      (void)pkg->lpVtbl->SetText(pkg, h_text);
      (void)self->combase->delete_string(h_text);
    }
  }

  if (self->url != NULL && self->url_len > 0) {
    static const wchar_t kUriClass[] = L"Windows.Foundation.Uri";
    NvHString h_uri_class = NULL;
    if (SUCCEEDED(self->combase->create_string(
            kUriClass, (UINT32)(sizeof(kUriClass) / sizeof(wchar_t) - 1u), &h_uri_class))) {
      NvIUriRuntimeClassFactory* uri_factory = NULL;
      if (SUCCEEDED(self->combase->ro_get_factory(
              h_uri_class, &NV_IID_IUriRuntimeClassFactory, (void**)&uri_factory)) &&
          uri_factory != NULL) {
        NvHString h_url = NULL;
        if (SUCCEEDED(self->combase->create_string(self->url, (UINT32)self->url_len, &h_url))) {
          IUnknown* uri_obj = NULL;
          if (SUCCEEDED(uri_factory->lpVtbl->CreateUri(uri_factory, h_url, &uri_obj)) &&
              uri_obj != NULL) {
            (void)pkg->lpVtbl->SetUri(pkg, uri_obj);
            uri_obj->lpVtbl->Release(uri_obj);
          }
          (void)self->combase->delete_string(h_url);
        }
        uri_factory->lpVtbl->Release(uri_factory);
      }
      (void)self->combase->delete_string(h_uri_class);
    }
  }

  pkg->lpVtbl->Release(pkg);
  /* Revoke registration once the Share UI has consumed our DataPackage. */
  nv_handler_revoke_once(self, sender);
  return S_OK;
}

static const NvDataRequestedHandlerVtbl NV_HANDLER_VTBL = {
    nv_handler_qi,
    nv_handler_addref,
    nv_handler_release,
    nv_handler_invoke,
};

struct NvShareWinHost {
  CRITICAL_SECTION lock;
  NvDataRequestedHandler* active_handler;
  int initialized;
};

static void nv_win_swap_active_handler(NvShareWinHost* host, NvDataRequestedHandler* next) {
  NvDataRequestedHandler* prev = NULL;
  EnterCriticalSection(&host->lock);
  prev = host->active_handler;
  host->active_handler = next;
  if (next != NULL) nv_handler_addref(next);
  LeaveCriticalSection(&host->lock);
  if (prev != NULL) {
    nv_handler_revoke_once(prev, NULL);
    nv_handler_release(prev);
  }
}

static int nv_win_try_share_ui(NvShareWinHost* host, const NvShareWinPayload* payload, HWND hwnd) {
  HRESULT co_hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
  if (co_hr == RPC_E_CHANGED_MODE) {
    /* Current thread is MTA; WinRT DataTransferManagerInterop requires STA. */
    return 0;
  }
  const int co_uninit = SUCCEEDED(co_hr);

  NvCombaseRef* combase = nv_combase_acquire();
  if (combase == NULL) {
    if (co_uninit) CoUninitialize();
    return 0;
  }

  static const wchar_t kDtmClass[] = L"Windows.ApplicationModel.DataTransfer.DataTransferManager";
  NvHString h_class = NULL;
  int shown = 0;
  if (SUCCEEDED(combase->create_string(
          kDtmClass, (UINT32)(sizeof(kDtmClass) / sizeof(wchar_t) - 1u), &h_class))) {
    NvIDataTransferManagerInterop* interop = NULL;
    if (SUCCEEDED(combase->ro_get_factory(
            h_class, &NV_IID_IDataTransferManagerInterop, (void**)&interop)) &&
        interop != NULL) {
      NvIDataTransferManager* dtm = NULL;
      if (SUCCEEDED(interop->lpVtbl->GetForWindow(
              interop, hwnd, &NV_IID_IDataTransferManager, (void**)&dtm)) &&
          dtm != NULL) {
        NvDataRequestedHandler* handler =
            (NvDataRequestedHandler*)calloc(1u, sizeof(*handler));
        if (handler != NULL) {
          handler->lpVtbl = &NV_HANDLER_VTBL;
          handler->ref_count = 1;
          handler->revoked = 0;
          handler->combase = combase;
          nv_combase_addref(combase);
          const uint8_t* title_ptr = payload->title_len > 0u ? payload->title : payload->subject;
          size_t title_len = payload->title_len > 0u ? payload->title_len : payload->subject_len;
          handler->title = nv_utf8_to_wide(title_ptr, title_len, &handler->title_len);
          handler->text = nv_utf8_to_wide(payload->text, payload->text_len, &handler->text_len);
          handler->url = nv_utf8_to_wide(payload->url, payload->url_len, &handler->url_len);

          NvEventRegistrationToken token = {0};
          if (SUCCEEDED(dtm->lpVtbl->add_DataRequested(dtm, handler, &token))) {
            handler->token = token;
            handler->dtm = dtm;
            dtm->lpVtbl->AddRef(dtm);
            nv_win_swap_active_handler(host, handler);
            if (SUCCEEDED(interop->lpVtbl->ShowShareUIForWindow(interop, hwnd))) {
              shown = 1;
            } else {
              nv_win_swap_active_handler(host, NULL);
            }
          }
          nv_handler_release(handler);
        }
        dtm->lpVtbl->Release(dtm);
      }
      interop->lpVtbl->Release(interop);
    }
    (void)combase->delete_string(h_class);
  }

  nv_combase_release(combase);
  if (co_uninit) {
    CoUninitialize();
  }
  return shown;
}

static size_t nv_pct_encode_len(const uint8_t* src, size_t len) {
  size_t out = 0u;
  for (size_t i = 0u; i < len; ++i) {
    uint8_t c = src[i];
    if ((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') ||
        c == '-' || c == '_' || c == '.' || c == '~') {
      out += 1u;
    } else {
      out += 3u;
    }
  }
  return out;
}

static size_t nv_pct_encode_write(char* dst, const uint8_t* src, size_t len) {
  static const char kHex[] = "0123456789ABCDEF";
  size_t w = 0u;
  for (size_t i = 0u; i < len; ++i) {
    uint8_t c = src[i];
    if ((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') ||
        c == '-' || c == '_' || c == '.' || c == '~') {
      dst[w++] = (char)c;
    } else {
      dst[w++] = '%';
      dst[w++] = kHex[(c >> 4) & 0x0Fu];
      dst[w++] = kHex[c & 0x0Fu];
    }
  }
  return w;
}

static int nv_win_try_mailto_fallback(const NvShareWinPayload* payload) {
  const uint8_t* subj = payload->subject_len > 0u ? payload->subject : payload->title;
  size_t subj_len = payload->subject_len > 0u ? payload->subject_len : payload->title_len;
  const int url_is_mailto =
      (payload->url != NULL && payload->url_len > 7u &&
       nv_share_ascii_eq_ci(payload->url, "mailto:", 7u));

  size_t base_len = url_is_mailto ? payload->url_len : 7u;
  size_t extra_url_len = url_is_mailto ? 0u : nv_pct_encode_len(payload->url, payload->url_len);
  size_t cap = base_len + 24u + nv_pct_encode_len(subj, subj_len) +
               nv_pct_encode_len(payload->text, payload->text_len) + extra_url_len;
  char* uri = (char*)malloc(cap);
  if (uri == NULL) return 0;

  size_t w = 0u;
  int has_query = 0;
  if (url_is_mailto) {
    memcpy(uri + w, payload->url, payload->url_len);
    w += payload->url_len;
    for (size_t i = 0u; i < payload->url_len; ++i) {
      if (payload->url[i] == '?') {
        has_query = 1;
        break;
      }
    }
  } else {
    memcpy(uri + w, "mailto:", 7u);
    w += 7u;
  }

  int has_param = has_query;
  if (subj != NULL && subj_len > 0u) {
    uri[w++] = has_query ? '&' : '?';
    has_query = 1;
    memcpy(uri + w, "subject=", 8u);
    w += 8u;
    w += nv_pct_encode_write(uri + w, subj, subj_len);
    has_param = 1;
  }
  const int has_body = (payload->text_len > 0u) || (!url_is_mailto && payload->url_len > 0u);
  if (has_body) {
    uri[w++] = has_param ? '&' : '?';
    memcpy(uri + w, "body=", 5u);
    w += 5u;
    if (payload->text_len > 0u) {
      w += nv_pct_encode_write(uri + w, payload->text, payload->text_len);
    }
    if (payload->text_len > 0u && !url_is_mailto && payload->url_len > 0u) {
      memcpy(uri + w, "%0A", 3u);
      w += 3u;
    }
    if (!url_is_mailto && payload->url_len > 0u) {
      w += nv_pct_encode_write(uri + w, payload->url, payload->url_len);
    }
  }
  uri[w] = '\0';

  int wide_chars = 0;
  wchar_t* wide_uri = nv_utf8_to_wide((const uint8_t*)uri, w, &wide_chars);
  free(uri);
  if (wide_uri == NULL || (size_t)wide_chars > (size_t)NV_SHARE_WIN_MAX_MAILTO_CHARS) {
    free(wide_uri);
    return 0;
  }

  HINSTANCE res = ShellExecuteW(NULL, L"open", wide_uri, NULL, NULL, SW_SHOWNORMAL);
  free(wide_uri);
  return ((INT_PTR)res > 32) ? 1 : 0;
}

#else

struct NvShareWinHost {
  int initialized;
};

#endif

NvShareWinHost* nv_share_win_create(void) {
  NvShareWinHost* host = (NvShareWinHost*)calloc(1u, sizeof(*host));
  if (host != NULL) {
#if defined(_WIN32)
    InitializeCriticalSection(&host->lock);
#endif
    host->initialized = 1;
  }
  return host;
}

void nv_share_win_destroy(NvShareWinHost* host) {
  if (host == NULL) return;
#if defined(_WIN32)
  nv_win_swap_active_handler(host, NULL);
  DeleteCriticalSection(&host->lock);
#endif
  free(host);
}

int32_t nv_share_win_can_share(NvShareWinHost* host, uint8_t* out_can) {
  if (out_can == NULL) return NV_SHARE_WIN_INVALID_ARG;
  *out_can = 0u;
  if (host == NULL) return NV_SHARE_WIN_OK;
#if defined(_WIN32)
  if (!nv_win_is_interactive_station()) {
    return NV_SHARE_WIN_OK;
  }
  if (nv_win_find_current_thread_window() != NULL) {
    NvCombaseRef* combase = nv_combase_acquire();
    if (combase != NULL) {
      nv_combase_release(combase);
      *out_can = 1u;
      return NV_SHARE_WIN_OK;
    }
  }
  if (nv_win_has_mailto_handler()) {
    *out_can = 1u;
  }
#endif
  return NV_SHARE_WIN_OK;
}

int32_t nv_share_win_share(
    NvShareWinHost* host,
    const NvShareWinPayload* payload,
    NvShareWinResult* out_res) {
  if (out_res == NULL || payload == NULL) return NV_SHARE_WIN_INVALID_ARG;
  memset(out_res, 0, sizeof(*out_res));
  out_res->outcome = NV_SHARE_WIN_OUTCOME_DISMISSED;

  const int has_url_field = (payload->url != NULL) ? 1 : 0;
  if (!nv_share_validate_raw_payload(
          payload->title, payload->title_len,
          payload->text, payload->text_len,
          payload->url, payload->url_len, has_url_field,
          payload->subject, payload->subject_len,
          payload->file_ptrs, payload->file_lens, payload->file_count)) {
    return NV_SHARE_WIN_INVALID_ARG;
  }
  if (host == NULL) return NV_SHARE_WIN_UNSUPPORTED;

#if defined(_WIN32)
  if (payload->file_count > 0u) {
    /* File sharing via SetStorageItems is not yet wired on Windows; refuse honestly. */
    return NV_SHARE_WIN_UNSUPPORTED;
  }
  if (!nv_win_is_interactive_station()) {
    return NV_SHARE_WIN_UNSUPPORTED;
  }
  HWND hwnd = nv_win_find_current_thread_window();
  if (hwnd != NULL && nv_win_try_share_ui(host, payload, hwnd)) {
    out_res->outcome = NV_SHARE_WIN_OUTCOME_COMPLETED;
    nv_share_win_set_activity(out_res, "windows.share_ui");
    return NV_SHARE_WIN_OK;
  }
  if ((payload->text_len > 0u || payload->url_len > 0u) && nv_win_has_mailto_handler()) {
    if (nv_win_try_mailto_fallback(payload)) {
      out_res->outcome = NV_SHARE_WIN_OUTCOME_COMPLETED;
      nv_share_win_set_activity(out_res, "windows.mailto");
      return NV_SHARE_WIN_OK;
    }
    return NV_SHARE_WIN_UNSUPPORTED;
  }
  return NV_SHARE_WIN_UNSUPPORTED;
#else
  return NV_SHARE_WIN_UNSUPPORTED;
#endif
}
