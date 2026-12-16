/* WinRT runtime loading, HSTRING / UTF-8 helpers, XML documents, and OS probes (Windows only). */
#if defined(_WIN32)

#include "toast_winrt.h"

#include <stdlib.h>
#include <string.h>
#include <wchar.h>

static INIT_ONCE g_winrt_once = INIT_ONCE_STATIC_INIT;
static NvWinRtApi g_winrt;
static int g_winrt_ok = 0;

/* Casts a `GetProcAddress` result to a typed function pointer without `-Wcast-function-type`. */
static void* nv_proc(HMODULE mod, const char* name) {
  FARPROC proc = GetProcAddress(mod, name);
  void* out = NULL;
  memcpy(&out, &proc, sizeof(out));
  return out;
}

static void nv_load(HMODULE mod, const char* name, void* field) {
  void* proc = nv_proc(mod, name);
  memcpy(field, &proc, sizeof(proc));
}

static BOOL CALLBACK nv_winrt_load(PINIT_ONCE once, PVOID param, PVOID* ctx) {
  (void)once;
  (void)param;
  (void)ctx;
  HMODULE combase = LoadLibraryExW(L"combase.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
  if (combase == NULL) return TRUE;
  nv_load(combase, "RoInitialize", &g_winrt.RoInitialize);
  nv_load(combase, "RoUninitialize", &g_winrt.RoUninitialize);
  nv_load(combase, "RoGetActivationFactory", &g_winrt.RoGetActivationFactory);
  nv_load(combase, "RoActivateInstance", &g_winrt.RoActivateInstance);
  nv_load(combase, "WindowsCreateString", &g_winrt.WindowsCreateString);
  nv_load(combase, "WindowsDeleteString", &g_winrt.WindowsDeleteString);
  nv_load(combase, "WindowsGetStringRawBuffer", &g_winrt.WindowsGetStringRawBuffer);
  g_winrt_ok = g_winrt.RoGetActivationFactory != NULL && g_winrt.RoActivateInstance != NULL &&
               g_winrt.WindowsCreateString != NULL && g_winrt.WindowsDeleteString != NULL &&
               g_winrt.WindowsGetStringRawBuffer != NULL;
  /* `combase.dll` stays loaded for the process lifetime (WinRT objects outlive any host). */
  return TRUE;
}

const NvWinRtApi* nv_winrt_api(void) {
  (void)InitOnceExecuteOnce(&g_winrt_once, nv_winrt_load, NULL, NULL);
  return g_winrt_ok ? &g_winrt : NULL;
}

HRESULT nv_winrt_hstring(const wchar_t* s, NvHstring* out) {
  const NvWinRtApi* api = nv_winrt_api();
  *out = NULL;
  if (api == NULL) return E_NOTIMPL;
  size_t len = wcslen(s);
  if (len > 0x7FFFFFFFu) return E_INVALIDARG;
  return api->WindowsCreateString(s, (UINT32)len, out);
}

void nv_winrt_hstring_free(NvHstring s) {
  const NvWinRtApi* api = nv_winrt_api();
  if (api != NULL && s != NULL) (void)api->WindowsDeleteString(s);
}

HRESULT nv_winrt_factory(const wchar_t* class_id, REFIID iid, void** out) {
  const NvWinRtApi* api = nv_winrt_api();
  *out = NULL;
  if (api == NULL) return E_NOTIMPL;
  NvHstring hs = NULL;
  HRESULT hr = nv_winrt_hstring(class_id, &hs);
  if (SUCCEEDED(hr)) hr = api->RoGetActivationFactory(hs, iid, out);
  nv_winrt_hstring_free(hs);
  return hr;
}

wchar_t* nv_win_utf8_to_wide(const uint8_t* s, size_t len) {
  if (len > 0x3FFFFFFFu) return NULL;
  int n = 0;
  if (len > 0u) {
    n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char*)s, (int)len, NULL, 0);
    if (n <= 0) return NULL;
  }
  wchar_t* out = (wchar_t*)malloc(((size_t)n + 1u) * sizeof(wchar_t));
  if (out == NULL) return NULL;
  if (n > 0 &&
      MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char*)s, (int)len, out, n) != n) {
    free(out);
    return NULL;
  }
  out[n] = L'\0';
  return out;
}

int nv_toast_buf_append_wide(NvToastBuf* out, const wchar_t* s, int len) {
  if (s == NULL) return 0;
  if (len < 0) len = (int)wcslen(s);
  if (len == 0) return 1;
  int n = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, s, len, NULL, 0, NULL, NULL);
  if (n <= 0) return 0;
  char* tmp = (char*)malloc((size_t)n);
  if (tmp == NULL) return 0;
  int ok = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, s, len, tmp, n, NULL, NULL) == n;
  if (ok) nv_toast_buf_append(out, tmp, (size_t)n);
  free(tmp);
  return ok && !out->failed;
}

HRESULT nv_winrt_load_xml(const char* utf8, size_t len, NvXmlDocument** out) {
  const NvWinRtApi* api = nv_winrt_api();
  *out = NULL;
  if (api == NULL) return E_NOTIMPL;
  wchar_t* wide = nv_win_utf8_to_wide((const uint8_t*)utf8, len);
  if (wide == NULL) return E_INVALIDARG;
  NvHstring class_id = NULL;
  NvHstring xml = NULL;
  NvInspectable* inst = NULL;
  NvXmlDocumentIO* io = NULL;
  HRESULT hr = nv_winrt_hstring(L"Windows.Data.Xml.Dom.XmlDocument", &class_id);
  if (SUCCEEDED(hr)) hr = api->RoActivateInstance(class_id, &inst);
  if (SUCCEEDED(hr)) hr = NV_CALL(inst, QueryInterface, &kIidXmlDocumentIO, (void**)&io);
  if (SUCCEEDED(hr)) hr = nv_winrt_hstring(wide, &xml);
  if (SUCCEEDED(hr)) hr = NV_CALL(io, LoadXml, xml);
  if (SUCCEEDED(hr)) hr = NV_CALL(inst, QueryInterface, &kIidXmlDocument, (void**)out);
  nv_winrt_hstring_free(xml);
  nv_winrt_hstring_free(class_id);
  NV_RELEASE(io);
  NV_RELEASE(inst);
  free(wide);
  return hr;
}

int nv_winrt_content_ids(NvXmlDocument* doc, NvToastArgs* args, uint8_t* title, size_t title_cap,
                         size_t* title_len) {
  const NvWinRtApi* api = nv_winrt_api();
  if (api == NULL || doc == NULL) return 0;
  NvXmlNodeSerializer* ser = NULL;
  NvHstring xml = NULL;
  NvToastBuf utf8 = {0};
  int ok = 0;
  if (SUCCEEDED(NV_CALL(doc, QueryInterface, &kIidXmlNodeSerializer, (void**)&ser)) &&
      SUCCEEDED(NV_CALL(ser, GetXml, &xml))) {
    UINT32 n = 0u;
    PCWSTR raw = api->WindowsGetStringRawBuffer(xml, &n);
    if (raw != NULL && n > 0u && n <= 0x7FFFFFFFu && nv_toast_buf_append_wide(&utf8, raw, (int)n)) {
      /* The unescaped `launch` value is never longer than the serialized document. */
      uint8_t* launch = (uint8_t*)malloc(utf8.len + 1u);
      size_t launch_len = 0u;
      uint8_t title_tmp[NV_MAX_NOTIFICATION_TITLE_BYTES];
      size_t title_tmp_len = 0u;
      ok = launch != NULL &&
           nv_toast_xml_extract((const uint8_t*)utf8.data, utf8.len, launch, utf8.len + 1u,
                                &launch_len, title_tmp, sizeof(title_tmp), &title_tmp_len) &&
           nv_toast_args_decode(launch, launch_len, args);
      if (ok && title != NULL && title_len != NULL) {
        *title_len = title_tmp_len <= title_cap ? title_tmp_len : 0u;
        memcpy(title, title_tmp, *title_len);
      }
      free(launch);
    }
  }
  nv_winrt_hstring_free(xml);
  NV_RELEASE(ser);
  nv_toast_buf_free(&utf8);
  return ok;
}

int nv_win_is_packaged(void) {
  typedef LONG(WINAPI * GetPackageNameFn)(UINT32*, PWSTR);
  HMODULE kernel = GetModuleHandleW(L"kernel32.dll");
  if (kernel == NULL) return 0;
  GetPackageNameFn fn = NULL;
  void* proc = nv_proc(kernel, "GetCurrentPackageFullName");
  memcpy(&fn, &proc, sizeof(fn));
  if (fn == NULL) return 0;
  UINT32 len = 0u;
  /* `ERROR_INSUFFICIENT_BUFFER` means a package identity exists; `APPMODEL_ERROR_NO_PACKAGE`
   * (15700) means unpackaged. */
  return fn(&len, NULL) == ERROR_INSUFFICIENT_BUFFER;
}

int nv_win_supports_urgent_scenario(void) {
  typedef LONG(WINAPI * RtlGetVersionFn)(OSVERSIONINFOW*);
  HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");
  if (ntdll == NULL) return 0;
  RtlGetVersionFn fn = NULL;
  void* proc = nv_proc(ntdll, "RtlGetVersion");
  memcpy(&fn, &proc, sizeof(fn));
  if (fn == NULL) return 0;
  OSVERSIONINFOW info;
  memset(&info, 0, sizeof(info));
  info.dwOSVersionInfoSize = sizeof(info);
  return fn(&info) == 0 && info.dwMajorVersion >= 10u && info.dwBuildNumber >= 22546u;
}

HRESULT nv_hr_ignore_not_found(HRESULT hr) {
  return hr == HRESULT_FROM_WIN32(ERROR_NOT_FOUND) ? S_OK : hr;
}

int32_t nv_win_status_from_hr(HRESULT hr) {
  if (SUCCEEDED(hr)) return NV_MOD_OK;
  if (hr == E_INVALIDARG) return NV_MOD_INVALID_ARG;
  if (hr == E_ACCESSDENIED) return NV_MOD_PERMISSION_DENIED;
  if (hr == E_NOTIMPL || hr == REGDB_E_CLASSNOTREG || hr == HRESULT_FROM_WIN32(ERROR_NOT_FOUND)) {
    return NV_MOD_UNSUPPORTED;
  }
  if (hr == E_OUTOFMEMORY) return NV_MOD_INTERNAL_ERROR;
  return NV_MOD_IO_ERROR;
}

#else
typedef int nv_notifications_win_winrt_unused;
#endif /* _WIN32 */
