#include "core.h"

#include <nv/share/validation.h>

#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <shellapi.h>
#include <objbase.h>
#endif

struct NvShareWinHost {
  int initialized;
};

static void nv_share_win_set_activity(NvShareWinResult* out_res, const char* name) {
  if (out_res == NULL) return;
  out_res->activity_type_len = 0u;
  if (name == NULL) return;
  size_t len = strlen(name);
  if (len > (size_t)NV_MAX_SHARE_ACTIVITY_TYPE_BYTES) {
    len = (size_t)NV_MAX_SHARE_ACTIVITY_TYPE_BYTES;
  }
  memcpy(out_res->activity_type, name, len);
  out_res->activity_type_len = len;
}

#if defined(_WIN32)

typedef void* NvHString;

typedef struct NvEventRegistrationToken {
  int64_t value;
} NvEventRegistrationToken;

typedef HRESULT(WINAPI* NvRoGetActivationFactoryFn)(NvHString activatableClassId, REFIID iid,
                                                    void** factory);
typedef HRESULT(WINAPI* NvWindowsCreateStringFn)(LPCWSTR sourceString, UINT32 length,
                                                 NvHString* string);
typedef HRESULT(WINAPI* NvWindowsDeleteStringFn)(NvHString string);

/* GUIDs for WinRT DataTransferManager interop & Uri factory. */
static const GUID NV_IID_IDataTransferManagerInterop = {
    0x3a3dcd6cu, 0x3eabu, 0x43dcu, {0xbcu, 0xdeu, 0x45u, 0x67u, 0x1cu, 0xe8u, 0x00u, 0xc8u}};
static const GUID NV_IID_IDataTransferManager = {
    0xa5caee9bu, 0x8708u, 0x49d1u, {0x8du, 0x36u, 0x67u, 0xd2u, 0x5au, 0x8du, 0xa0u, 0x0cu}};
static const GUID NV_IID_ITypedEventHandler_DataRequested = {
    0xec6f9cc8u, 0x46d0u, 0x5e0eu, {0xb4u, 0xd2u, 0x7du, 0x77u, 0x73u, 0xaeu, 0x37u, 0xa0u}};
static const GUID NV_IID_IUriRuntimeClassFactory = {
    0x44a9796fu, 0x723eu, 0x4fdfu, {0xa2u, 0x18u, 0x03u, 0x3eu, 0x75u, 0xb0u, 0xc0u, 0x84u}};
static const GUID NV_IID_IAgileObject = {
    0x94ea2b94u, 0xe9ccu, 0x49e0u, {0xc0u, 0xffu, 0xeeu, 0x64u, 0xcau, 0x8fu, 0x5bu, 0x90u}};

/* Minimal C COM vtable definitions matching Windows SDK / MinGW WinRT IDL verbatim. */
typedef struct NvIDataPackagePropertySet NvIDataPackagePropertySet;
typedef struct NvIDataPackagePropertySetVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIDataPackagePropertySet*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIDataPackagePropertySet*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIDataPackagePropertySet*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIDataPackagePropertySet*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIDataPackagePropertySet*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIDataPackagePropertySet*, int*);
  HRESULT(STDMETHODCALLTYPE* get_Title)(NvIDataPackagePropertySet*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* put_Title)(NvIDataPackagePropertySet*, NvHString);
  HRESULT(STDMETHODCALLTYPE* get_Description)(NvIDataPackagePropertySet*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* put_Description)(NvIDataPackagePropertySet*, NvHString);
} NvIDataPackagePropertySetVtbl;
struct NvIDataPackagePropertySet {
  const NvIDataPackagePropertySetVtbl* lpVtbl;
};

typedef struct NvIUriRuntimeClassFactory NvIUriRuntimeClassFactory;
typedef struct NvIUriRuntimeClassFactoryVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIUriRuntimeClassFactory*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIUriRuntimeClassFactory*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIUriRuntimeClassFactory*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIUriRuntimeClassFactory*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIUriRuntimeClassFactory*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIUriRuntimeClassFactory*, int*);
  HRESULT(STDMETHODCALLTYPE* CreateUri)(NvIUriRuntimeClassFactory*, NvHString, IUnknown**);
} NvIUriRuntimeClassFactoryVtbl;
struct NvIUriRuntimeClassFactory {
  const NvIUriRuntimeClassFactoryVtbl* lpVtbl;
};

typedef struct NvIDataPackage NvIDataPackage;
typedef struct NvIDataPackageVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIDataPackage*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIDataPackage*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIDataPackage*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIDataPackage*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIDataPackage*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIDataPackage*, int*);
  HRESULT(STDMETHODCALLTYPE* GetView)(NvIDataPackage*, void**);
  HRESULT(STDMETHODCALLTYPE* get_Properties)(NvIDataPackage*, NvIDataPackagePropertySet**);
  HRESULT(STDMETHODCALLTYPE* get_RequestedOperation)(NvIDataPackage*, int*);
  HRESULT(STDMETHODCALLTYPE* put_RequestedOperation)(NvIDataPackage*, int);
  HRESULT(STDMETHODCALLTYPE* add_OperationCompleted)(NvIDataPackage*, void*,
                                                     NvEventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_OperationCompleted)(NvIDataPackage*, NvEventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* add_Destroyed)(NvIDataPackage*, void*, NvEventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_Destroyed)(NvIDataPackage*, NvEventRegistrationToken);
  HRESULT(STDMETHODCALLTYPE* SetData)(NvIDataPackage*, NvHString, void*);
  HRESULT(STDMETHODCALLTYPE* SetDataProvider)(NvIDataPackage*, NvHString, void*);
  HRESULT(STDMETHODCALLTYPE* SetText)(NvIDataPackage*, NvHString);
  HRESULT(STDMETHODCALLTYPE* SetUri)(NvIDataPackage*, IUnknown*);
} NvIDataPackageVtbl;
struct NvIDataPackage {
  const NvIDataPackageVtbl* lpVtbl;
};

typedef struct NvIDataRequest NvIDataRequest;
typedef struct NvIDataRequestVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIDataRequest*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIDataRequest*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIDataRequest*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIDataRequest*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIDataRequest*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIDataRequest*, int*);
  HRESULT(STDMETHODCALLTYPE* get_Data)(NvIDataRequest*, NvIDataPackage**);
} NvIDataRequestVtbl;
struct NvIDataRequest {
  const NvIDataRequestVtbl* lpVtbl;
};

typedef struct NvIDataRequestedEventArgs NvIDataRequestedEventArgs;
typedef struct NvIDataRequestedEventArgsVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIDataRequestedEventArgs*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIDataRequestedEventArgs*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIDataRequestedEventArgs*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIDataRequestedEventArgs*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIDataRequestedEventArgs*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIDataRequestedEventArgs*, int*);
  HRESULT(STDMETHODCALLTYPE* get_Request)(NvIDataRequestedEventArgs*, NvIDataRequest**);
} NvIDataRequestedEventArgsVtbl;
struct NvIDataRequestedEventArgs {
  const NvIDataRequestedEventArgsVtbl* lpVtbl;
};

typedef struct NvIDataTransferManager NvIDataTransferManager;
typedef struct NvIDataTransferManagerVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIDataTransferManager*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIDataTransferManager*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIDataTransferManager*);
  HRESULT(STDMETHODCALLTYPE* GetIids)(NvIDataTransferManager*, ULONG*, IID**);
  HRESULT(STDMETHODCALLTYPE* GetRuntimeClassName)(NvIDataTransferManager*, NvHString*);
  HRESULT(STDMETHODCALLTYPE* GetTrustLevel)(NvIDataTransferManager*, int*);
  HRESULT(STDMETHODCALLTYPE* add_DataRequested)(NvIDataTransferManager*, void*,
                                                NvEventRegistrationToken*);
  HRESULT(STDMETHODCALLTYPE* remove_DataRequested)(NvIDataTransferManager*,
                                                   NvEventRegistrationToken);
} NvIDataTransferManagerVtbl;
struct NvIDataTransferManager {
  const NvIDataTransferManagerVtbl* lpVtbl;
};

typedef struct NvIDataTransferManagerInterop NvIDataTransferManagerInterop;
typedef struct NvIDataTransferManagerInteropVtbl {
  HRESULT(STDMETHODCALLTYPE* QueryInterface)(NvIDataTransferManagerInterop*, REFIID, void**);
  ULONG(STDMETHODCALLTYPE* AddRef)(NvIDataTransferManagerInterop*);
  ULONG(STDMETHODCALLTYPE* Release)(NvIDataTransferManagerInterop*);
  HRESULT(STDMETHODCALLTYPE* GetForWindow)(NvIDataTransferManagerInterop*, HWND, REFIID, void**);
  HRESULT(STDMETHODCALLTYPE* ShowShareUIForWindow)(NvIDataTransferManagerInterop*, HWND);
} NvIDataTransferManagerInteropVtbl;
struct NvIDataTransferManagerInterop {
  const NvIDataTransferManagerInteropVtbl* lpVtbl;
};

typedef struct NvCombaseApi {
  HMODULE mod;
  NvRoGetActivationFactoryFn ro_get_factory;
  NvWindowsCreateStringFn create_string;
  NvWindowsDeleteStringFn delete_string;
} NvCombaseApi;

static int nv_share_load_combase(NvCombaseApi* api) {
  memset(api, 0, sizeof(*api));
  api->mod = LoadLibraryW(L"combase.dll");
  if (api->mod == NULL) return 0;
  FARPROC f1 = GetProcAddress(api->mod, "RoGetActivationFactory");
  FARPROC f2 = GetProcAddress(api->mod, "WindowsCreateString");
  FARPROC f3 = GetProcAddress(api->mod, "WindowsDeleteString");
  if (f1 == NULL || f2 == NULL || f3 == NULL) {
    FreeLibrary(api->mod);
    api->mod = NULL;
    return 0;
  }
  memcpy(&api->ro_get_factory, &f1, sizeof(f1));
  memcpy(&api->create_string, &f2, sizeof(f2));
  memcpy(&api->delete_string, &f3, sizeof(f3));
  return 1;
}

static void nv_share_unload_combase(NvCombaseApi* api) {
  if (api->mod != NULL) {
    FreeLibrary(api->mod);
    api->mod = NULL;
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

static HWND nv_win_find_process_window(void) {
  DWORD pid = GetCurrentProcessId();
  HWND fg = GetForegroundWindow();
  if (fg != NULL && IsWindowVisible(fg)) {
    DWORD fg_pid = 0u;
    GetWindowThreadProcessId(fg, &fg_pid);
    if (fg_pid == pid) return fg;
  }
  HWND active = GetActiveWindow();
  if (active != NULL && IsWindowVisible(active)) return active;
  return NULL;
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
  const NvCombaseApi* combase;
  wchar_t* title;
  int title_len;
  wchar_t* text;
  int text_len;
  wchar_t* url;
  int url_len;
};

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
  (void)sender;
  if (args == NULL) return E_INVALIDARG;
  NvIDataRequest* req = NULL;
  HRESULT hr = args->lpVtbl->get_Request(args, &req);
  if (FAILED(hr) || req == NULL) return hr;

  NvIDataPackage* pkg = NULL;
  hr = req->lpVtbl->get_Data(req, &pkg);
  req->lpVtbl->Release(req);
  if (FAILED(hr) || pkg == NULL) return hr;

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
  return S_OK;
}

static const NvDataRequestedHandlerVtbl NV_HANDLER_VTBL = {
    nv_handler_qi,
    nv_handler_addref,
    nv_handler_release,
    nv_handler_invoke,
};

static int nv_win_try_share_ui(const NvShareWinPayload* payload, HWND hwnd) {
  NvCombaseApi combase;
  if (!nv_share_load_combase(&combase)) return 0;

  HRESULT co_hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
  int co_uninit = SUCCEEDED(co_hr);

  static const wchar_t kDtmClass[] = L"Windows.ApplicationModel.DataTransfer.DataTransferManager";
  NvHString h_class = NULL;
  int shown = 0;
  if (SUCCEEDED(combase.create_string(
          kDtmClass, (UINT32)(sizeof(kDtmClass) / sizeof(wchar_t) - 1u), &h_class))) {
    NvIDataTransferManagerInterop* interop = NULL;
    if (SUCCEEDED(combase.ro_get_factory(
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
          handler->combase = &combase;
          const uint8_t* title_ptr = payload->title_len > 0u ? payload->title : payload->subject;
          size_t title_len = payload->title_len > 0u ? payload->title_len : payload->subject_len;
          handler->title = nv_utf8_to_wide(title_ptr, title_len, &handler->title_len);
          handler->text = nv_utf8_to_wide(payload->text, payload->text_len, &handler->text_len);
          handler->url = nv_utf8_to_wide(payload->url, payload->url_len, &handler->url_len);

          NvEventRegistrationToken token = {0};
          if (SUCCEEDED(dtm->lpVtbl->add_DataRequested(dtm, handler, &token))) {
            if (SUCCEEDED(interop->lpVtbl->ShowShareUIForWindow(interop, hwnd))) {
              shown = 1;
            }
            (void)dtm->lpVtbl->remove_DataRequested(dtm, token);
          }
          nv_handler_release(handler);
        }
        dtm->lpVtbl->Release(dtm);
      }
      interop->lpVtbl->Release(interop);
    }
    (void)combase.delete_string(h_class);
  }

  if (co_uninit) {
    CoUninitialize();
  }
  nv_share_unload_combase(&combase);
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
  size_t cap = 16u + nv_pct_encode_len(subj, subj_len) + nv_pct_encode_len(payload->text, payload->text_len) +
               nv_pct_encode_len(payload->url, payload->url_len) + 32u;
  char* uri = (char*)malloc(cap);
  if (uri == NULL) return 0;

  size_t w = 0u;
  memcpy(uri + w, "mailto:?", 8u);
  w += 8u;
  int has_param = 0;
  if (subj != NULL && subj_len > 0u) {
    memcpy(uri + w, "subject=", 8u);
    w += 8u;
    w += nv_pct_encode_write(uri + w, subj, subj_len);
    has_param = 1;
  }
  if (payload->text_len > 0u || payload->url_len > 0u) {
    if (has_param) uri[w++] = '&';
    memcpy(uri + w, "body=", 5u);
    w += 5u;
    if (payload->text_len > 0u) {
      w += nv_pct_encode_write(uri + w, payload->text, payload->text_len);
    }
    if (payload->text_len > 0u && payload->url_len > 0u) {
      memcpy(uri + w, "%0A", 3u);
      w += 3u;
    }
    if (payload->url_len > 0u) {
      w += nv_pct_encode_write(uri + w, payload->url, payload->url_len);
    }
  }
  uri[w] = '\0';

  wchar_t* wide_uri = nv_utf8_to_wide((const uint8_t*)uri, w, NULL);
  free(uri);
  if (wide_uri == NULL) return 0;

  HINSTANCE res = ShellExecuteW(NULL, L"open", wide_uri, NULL, NULL, SW_SHOWNORMAL);
  free(wide_uri);
  return ((INT_PTR)res > 32) ? 1 : 0;
}

#endif

NvShareWinHost* nv_share_win_create(void) {
  NvShareWinHost* host = (NvShareWinHost*)calloc(1u, sizeof(*host));
  if (host != NULL) {
    host->initialized = 1;
  }
  return host;
}

void nv_share_win_destroy(NvShareWinHost* host) {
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
  if (nv_win_find_process_window() != NULL) {
    NvCombaseApi combase;
    if (nv_share_load_combase(&combase)) {
      nv_share_unload_combase(&combase);
      *out_can = 1u;
      return NV_SHARE_WIN_OK;
    }
  }
  *out_can = 1u;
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
  if (!nv_win_is_interactive_station()) {
    return NV_SHARE_WIN_UNSUPPORTED;
  }
  HWND hwnd = nv_win_find_process_window();
  if (hwnd != NULL && nv_win_try_share_ui(payload, hwnd)) {
    out_res->outcome = NV_SHARE_WIN_OUTCOME_COMPLETED;
    nv_share_win_set_activity(out_res, "windows.share_ui");
    return NV_SHARE_WIN_OK;
  }
  if (payload->text_len > 0u || payload->url_len > 0u) {
    if (nv_win_try_mailto_fallback(payload)) {
      out_res->outcome = NV_SHARE_WIN_OUTCOME_COMPLETED;
      nv_share_win_set_activity(out_res, "windows.mailto");
      return NV_SHARE_WIN_OK;
    }
    return NV_SHARE_WIN_IO_ERROR;
  }
  return NV_SHARE_WIN_UNSUPPORTED;
#else
  return NV_SHARE_WIN_UNSUPPORTED;
#endif
}
