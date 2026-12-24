#include "core.h"
#include "../cxx/include/nv/linking/url_validate_c.h"

#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <objbase.h>
#include <shellapi.h>
#include <shlwapi.h>
#endif

static uint8_t nv_win_ascii_lower(uint8_t b) {
  return (b >= 0x41u && b <= 0x5Au) ? (uint8_t)(b + 0x20u) : b;
}

static int nv_win_ascii_iequals(const uint8_t* ptr, size_t len, const char* lit) {
  size_t lit_len = strlen(lit);
  if (len != lit_len) return 0;
  for (size_t i = 0u; i < len; ++i) {
    if (nv_win_ascii_lower(ptr[i]) != (uint8_t)lit[i]) return 0;
  }
  return 1;
}

uint8_t nv_linking_win_is_safe_open_url(const uint8_t* trimmed_url, size_t len) {
  if (trimmed_url == NULL || len == 0u || len > (size_t)NV_MAX_URL_BYTES) return 0u;
  size_t colon = len;
  for (size_t i = 0u; i < len; ++i) {
    uint8_t b = trimmed_url[i];
    if (b <= 0x20u || b == 0x7Fu || b == '"') return 0u;
    if (colon == len && b == ':') colon = i;
  }
  if (colon < 2u || colon + 1u >= len) return 0u;

  static const char* const kDeniedSchemes[] = {
      "file",          "javascript",    "vbscript",     "data",          "cmd",
      "shell",         "ms-msdt",       "search",       "search-ms",     "ms-cxh",
      "ms-officecmd",  "ms-appinstaller", "ms-word",    "ms-excel",      "ms-powerpoint",
      "ms-access",     "ms-visio",      "ms-project",   "mhtml",         "jscript",
      "wsh",           "powershell",
  };
  for (size_t i = 0u; i < sizeof(kDeniedSchemes) / sizeof(kDeniedSchemes[0]); ++i) {
    if (nv_win_ascii_iequals(trimmed_url, colon, kDeniedSchemes[i])) return 0u;
  }

  const uint8_t* rest = trimmed_url + colon + 1u;
  size_t rest_len = len - colon - 1u;
  for (size_t i = 0u; i < rest_len; ++i) {
    if (rest[i] == '?' || rest[i] == '#') break;
    if (rest[i] == '\\') return 0u;
  }

  if (nv_win_ascii_iequals(trimmed_url, colon, "http") ||
      nv_win_ascii_iequals(trimmed_url, colon, "https")) {
    return (rest_len > 2u && rest[0] == '/' && rest[1] == '/' &&
            rest[2] != '/' && rest[2] != '\\') ? 1u : 0u;
  }
  return 1u;
}

#if defined(_WIN32)
static wchar_t* nv_win_utf8_to_wide_nul(const uint8_t* ptr, size_t len) {
  if (len == 0u || ptr == NULL) return NULL;
  int needed = MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, (const char*)ptr, (int)len, NULL, 0);
  if (needed <= 0) return NULL;
  wchar_t* out = (wchar_t*)malloc(((size_t)needed + 1u) * sizeof(wchar_t));
  if (out == NULL) return NULL;
  int written = MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, (const char*)ptr, (int)len, out, needed);
  if (written <= 0) {
    free(out);
    return NULL;
  }
  out[written] = L'\0';
  return out;
}
#endif

int32_t nv_linking_win_open_url(
    void* owner_hwnd,
    const uint8_t* url,
    size_t url_len,
    intptr_t* out_shell_rc) {
  if (out_shell_rc != NULL) *out_shell_rc = 0;
  size_t start = 0u;
  size_t len = 0u;
  size_t colon = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NV_LINKING_WIN_INVALID_ARG;
  }
  const uint8_t* valid = url + start;
  if (!nv_linking_win_is_safe_open_url(valid, len)) {
    return NV_LINKING_WIN_PERMISSION_DENIED;
  }
#if defined(_WIN32)
  wchar_t* wurl = nv_win_utf8_to_wide_nul(valid, len);
  if (wurl == NULL) return NV_LINKING_WIN_INVALID_ARG;
  HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
  int should_uninit = SUCCEEDED(hr);
  HINSTANCE rc = ShellExecuteW(
      (HWND)owner_hwnd, L"open", wurl, NULL, NULL, SW_SHOWNORMAL);
  if (should_uninit) CoUninitialize();
  free(wurl);
  intptr_t rc_val = (intptr_t)rc;
  if (rc_val > 32) return NV_LINKING_WIN_OK;
  if (out_shell_rc != NULL) *out_shell_rc = rc_val;
  return NV_LINKING_WIN_IO_ERROR;
#else
  (void)owner_hwnd;
  return NV_LINKING_WIN_UNSUPPORTED;
#endif
}

int32_t nv_linking_win_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can) {
  if (out_can == NULL) return NV_LINKING_WIN_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u;
  size_t len = 0u;
  size_t colon = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NV_LINKING_WIN_INVALID_ARG;
  }
  const uint8_t* valid = url + start;
  if (!nv_linking_win_is_safe_open_url(valid, len)) {
    *out_can = 0u;
    return NV_LINKING_WIN_OK;
  }
#if defined(_WIN32)
  wchar_t* wscheme = nv_win_utf8_to_wide_nul(valid, colon);
  if (wscheme == NULL) return NV_LINKING_WIN_OK;
  DWORD cch = 0u;
  HRESULT hr = AssocQueryStringW(
      ASSOCF_IS_PROTOCOL | ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOFIXUPS,
      ASSOCSTR_COMMAND,
      wscheme,
      L"open",
      NULL,
      &cch);
  // The query answers for file types such as `txtfile` too; only a URL protocol has this value.
  const LSTATUS protocol =
      RegGetValueW(HKEY_CLASSES_ROOT, wscheme, L"URL Protocol", RRF_RT_ANY, NULL, NULL, NULL);
  free(wscheme);
  *out_can = ((hr == S_OK || hr == S_FALSE) && cch > 1u && protocol == ERROR_SUCCESS) ? 1u : 0u;
  return NV_LINKING_WIN_OK;
#else
  return NV_LINKING_WIN_UNSUPPORTED;
#endif
}

uint8_t nv_linking_win_validate_copydata_payload(
    uintptr_t dw_data,
    const uint8_t* data,
    size_t len,
    size_t* out_start,
    size_t* out_len) {
  if (dw_data != NV_LINKING_WIN_COPYDATA_MAGIC || data == NULL || len == 0u ||
      len > (size_t)NV_MAX_URL_BYTES + 1u) {
    return 0u;
  }
  size_t eff_len = (data[len - 1u] == 0u) ? (len - 1u) : len;
  return nv_linking_c_validate_url(data, eff_len, 0u, out_start, out_len, NULL);
}

#if defined(_WIN32)

static const wchar_t kNvWinIpcClass[] = L"NvLinkingWinIpcClass";
static const wchar_t kNvWinDefaultChannel[] = L"NativeView.Linking.Ipc";

struct NvLinkingWinUrlHook {
  nv_linking_win_bytes_cb on_url;
  void* ctx;
  wchar_t* channel_name;
  HANDLE instance_mutex;
  HANDLE thread;
  HANDLE ready_event;
  PVOID volatile hwnd;
  volatile LONG aborted;
  int started_ok;
};

static wchar_t* nv_win_resolve_channel_wide(const char* channel_name) {
  if (channel_name != NULL && channel_name[0] != '\0') {
    return nv_win_utf8_to_wide_nul((const uint8_t*)channel_name, strlen(channel_name));
  }
  SetLastError(ERROR_SUCCESS);
  DWORD env_len = GetEnvironmentVariableW(L"NV_LINKING_WIN_CHANNEL", NULL, 0u);
  if (env_len > 0u) {
    if (env_len > 1024u) return NULL;
    wchar_t* env_buf = (wchar_t*)malloc((size_t)env_len * sizeof(wchar_t));
    if (env_buf == NULL) return NULL;
    DWORD got = GetEnvironmentVariableW(L"NV_LINKING_WIN_CHANNEL", env_buf, env_len);
    if (got > 0u && got < env_len) return env_buf;
    free(env_buf);
    if (got >= env_len) return NULL;
  }
  size_t def_chars = (sizeof(kNvWinDefaultChannel) / sizeof(kNvWinDefaultChannel[0]));
  wchar_t* copy = (wchar_t*)malloc(def_chars * sizeof(wchar_t));
  if (copy != NULL) memcpy(copy, kNvWinDefaultChannel, def_chars * sizeof(wchar_t));
  return copy;
}

static HANDLE nv_win_acquire_channel_mutex(const wchar_t* channel_name) {
  static const wchar_t kPrefix[] = L"Local\\NvLinking.";
  const size_t prefix_len = (sizeof(kPrefix) / sizeof(kPrefix[0])) - 1u;
  wchar_t name[260];
  memcpy(name, kPrefix, prefix_len * sizeof(wchar_t));
  size_t w = prefix_len;
  for (size_t i = 0u; channel_name[i] != L'\0' && w + 1u < 260u; ++i) {
    wchar_t ch = channel_name[i];
    name[w++] = (ch == L'\\' || ch < 0x20) ? L'_' : ch;
  }
  name[w] = L'\0';
  SetLastError(ERROR_SUCCESS);
  HANDLE mutex = CreateMutexW(NULL, FALSE, name);
  if (mutex == NULL) return NULL;
  if (GetLastError() == ERROR_ALREADY_EXISTS) {
    CloseHandle(mutex);
    return NULL;
  }
  return mutex;
}

static LRESULT CALLBACK nv_win_ipc_wndproc(
    HWND hwnd,
    UINT msg,
    WPARAM wparam,
    LPARAM lparam) {
  if (msg == WM_NCCREATE) {
    const CREATESTRUCTW* cs = (const CREATESTRUCTW*)lparam;
    if (cs != NULL) {
      SetWindowLongPtrW(hwnd, GWLP_USERDATA, (LONG_PTR)cs->lpCreateParams);
    }
    return DefWindowProcW(hwnd, msg, wparam, lparam);
  }
  if (msg == WM_COPYDATA) {
    NvLinkingWinUrlHook* hook =
        (NvLinkingWinUrlHook*)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    const COPYDATASTRUCT* cds = (const COPYDATASTRUCT*)lparam;
    if (hook == NULL || cds == NULL || cds->lpData == NULL) return FALSE;
    size_t start = 0u;
    size_t len = 0u;
    const uint8_t* bytes = (const uint8_t*)cds->lpData;
    if (!nv_linking_win_validate_copydata_payload(
            (uintptr_t)cds->dwData, bytes, (size_t)cds->cbData, &start, &len)) {
      return FALSE;
    }
    if (hook->on_url != NULL) {
      hook->on_url(hook->ctx, bytes + start, len);
    }
    return TRUE;
  }
  if (msg == WM_CLOSE) {
    DestroyWindow(hwnd);
    return 0;
  }
  if (msg == WM_DESTROY) {
    PostQuitMessage(0);
    return 0;
  }
  return DefWindowProcW(hwnd, msg, wparam, lparam);
}

static DWORD WINAPI nv_win_ipc_thread(LPVOID param) {
  NvLinkingWinUrlHook* hook = (NvLinkingWinUrlHook*)param;
  HINSTANCE hinst = GetModuleHandleW(NULL);

  WNDCLASSEXW wc;
  memset(&wc, 0, sizeof(wc));
  wc.cbSize = sizeof(wc);
  wc.lpfnWndProc = nv_win_ipc_wndproc;
  wc.hInstance = hinst;
  wc.lpszClassName = kNvWinIpcClass;
  if (RegisterClassExW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
    hook->started_ok = 0;
    SetEvent(hook->ready_event);
    return 0u;
  }

  HWND hwnd = CreateWindowExW(
      0u, kNvWinIpcClass, hook->channel_name, 0u, 0, 0, 0, 0, HWND_MESSAGE, NULL, hinst, hook);
  InterlockedExchangePointer(&hook->hwnd, (PVOID)hwnd);
  if (hwnd == NULL || InterlockedCompareExchange(&hook->aborted, 0, 0) != 0) {
    if (hwnd != NULL) {
      DestroyWindow(hwnd);
      InterlockedExchangePointer(&hook->hwnd, NULL);
    }
    hook->started_ok = 0;
    SetEvent(hook->ready_event);
    return 0u;
  }
  hook->started_ok = 1;
  SetEvent(hook->ready_event);

  MSG msg;
  while (InterlockedCompareExchange(&hook->aborted, 0, 0) == 0 &&
         GetMessageW(&msg, NULL, 0u, 0u) > 0) {
    TranslateMessage(&msg);
    DispatchMessageW(&msg);
  }
  if (IsWindow(hwnd)) {
    DestroyWindow(hwnd);
  }
  InterlockedExchangePointer(&hook->hwnd, NULL);
  return 0u;
}

NvLinkingWinUrlHook* nv_linking_win_install_inbound_hook(
    const char* channel_name,
    nv_linking_win_bytes_cb on_url,
    void* ctx) {
  if (on_url == NULL) return NULL;
  NvLinkingWinUrlHook* hook = (NvLinkingWinUrlHook*)calloc(1u, sizeof(*hook));
  if (hook == NULL) return NULL;
  hook->on_url = on_url;
  hook->ctx = ctx;
  hook->channel_name = nv_win_resolve_channel_wide(channel_name);
  if (hook->channel_name == NULL) {
    free(hook);
    return NULL;
  }
  hook->instance_mutex = nv_win_acquire_channel_mutex(hook->channel_name);
  if (hook->instance_mutex == NULL) {
    free(hook->channel_name);
    free(hook);
    return NULL;
  }
  hook->ready_event = CreateEventW(NULL, TRUE, FALSE, NULL);
  if (hook->ready_event == NULL) {
    CloseHandle(hook->instance_mutex);
    free(hook->channel_name);
    free(hook);
    return NULL;
  }
  hook->thread = CreateThread(NULL, 0u, nv_win_ipc_thread, hook, 0u, NULL);
  if (hook->thread == NULL) {
    CloseHandle(hook->ready_event);
    CloseHandle(hook->instance_mutex);
    free(hook->channel_name);
    free(hook);
    return NULL;
  }
  DWORD wait_rc = WaitForSingleObject(hook->ready_event, 5000u);
  if (wait_rc != WAIT_OBJECT_0 || !hook->started_ok) {
    InterlockedExchange(&hook->aborted, 1);
    HWND hwnd = (HWND)InterlockedCompareExchangePointer(&hook->hwnd, NULL, NULL);
    if (hwnd != NULL) {
      PostMessageW(hwnd, WM_CLOSE, 0u, 0);
    }
    WaitForSingleObject(hook->thread, INFINITE);
    CloseHandle(hook->thread);
    CloseHandle(hook->ready_event);
    CloseHandle(hook->instance_mutex);
    free(hook->channel_name);
    free(hook);
    return NULL;
  }
  CloseHandle(hook->ready_event);
  hook->ready_event = NULL;
  return hook;
}

void nv_linking_win_uninstall_inbound_hook(NvLinkingWinUrlHook* hook) {
  if (hook == NULL) return;
  InterlockedExchange(&hook->aborted, 1);
  HWND hwnd = (HWND)InterlockedCompareExchangePointer(&hook->hwnd, NULL, NULL);
  if (hwnd != NULL) {
    PostMessageW(hwnd, WM_CLOSE, 0u, 0);
  }
  if (hook->thread != NULL) {
    WaitForSingleObject(hook->thread, INFINITE);
    CloseHandle(hook->thread);
  }
  if (hook->instance_mutex != NULL) {
    CloseHandle(hook->instance_mutex);
  }
  free(hook->channel_name);
  free(hook);
}

int32_t nv_linking_win_forward_url(
    const char* channel_name,
    const uint8_t* url,
    size_t url_len) {
  size_t start = 0u;
  size_t len = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, NULL)) {
    return NV_LINKING_WIN_INVALID_ARG;
  }
  wchar_t* wchannel = nv_win_resolve_channel_wide(channel_name);
  if (wchannel == NULL) return NV_LINKING_WIN_INVALID_ARG;
  HWND target = FindWindowExW(HWND_MESSAGE, NULL, kNvWinIpcClass, wchannel);
  free(wchannel);
  if (target == NULL) return NV_LINKING_WIN_NOT_FOUND;

  COPYDATASTRUCT cds;
  cds.dwData = (ULONG_PTR)NV_LINKING_WIN_COPYDATA_MAGIC;
  cds.cbData = (DWORD)len;
  cds.lpData = (PVOID)(uintptr_t)(url + start);
  DWORD_PTR result = 0u;
  LRESULT ok = SendMessageTimeoutW(
      target, WM_COPYDATA, 0u, (LPARAM)&cds, SMTO_ABORTIFHUNG, 2000u, &result);
  return (ok != 0 && result != 0u) ? NV_LINKING_WIN_OK : NV_LINKING_WIN_IO_ERROR;
}

#else

NvLinkingWinUrlHook* nv_linking_win_install_inbound_hook(
    const char* channel_name,
    nv_linking_win_bytes_cb on_url,
    void* ctx) {
  (void)channel_name;
  (void)on_url;
  (void)ctx;
  return NULL;
}

void nv_linking_win_uninstall_inbound_hook(NvLinkingWinUrlHook* hook) {
  (void)hook;
}

int32_t nv_linking_win_forward_url(
    const char* channel_name,
    const uint8_t* url,
    size_t url_len) {
  (void)channel_name;
  size_t start = 0u;
  size_t len = 0u;
  if (!nv_linking_c_validate_url(url, url_len, 0u, &start, &len, NULL)) {
    return NV_LINKING_WIN_INVALID_ARG;
  }
  return NV_LINKING_WIN_UNSUPPORTED;
}

#endif
