#include "nve_linking_win_core.h"
#include "../cxx/include/nve/linking/url_validate_c.h"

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

static uint8_t nve_win_ascii_lower(uint8_t b) {
  return (b >= 0x41u && b <= 0x5Au) ? (uint8_t)(b + 0x20u) : b;
}

static int nve_win_ascii_iequals(const uint8_t* ptr, size_t len, const char* lit) {
  size_t lit_len = strlen(lit);
  if (len != lit_len) return 0;
  for (size_t i = 0u; i < len; ++i) {
    if (nve_win_ascii_lower(ptr[i]) != (uint8_t)lit[i]) return 0;
  }
  return 1;
}

uint8_t nve_linking_win_is_safe_open_url(const uint8_t* trimmed_url, size_t len) {
  if (trimmed_url == NULL || len == 0u || len > (size_t)NVE_MAX_URL_BYTES) return 0u;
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
    if (nve_win_ascii_iequals(trimmed_url, colon, kDeniedSchemes[i])) return 0u;
  }

  const uint8_t* rest = trimmed_url + colon + 1u;
  size_t rest_len = len - colon - 1u;
  for (size_t i = 0u; i < rest_len; ++i) {
    if (rest[i] == '?' || rest[i] == '#') break;
    if (rest[i] == '\\') return 0u;
  }

  if (nve_win_ascii_iequals(trimmed_url, colon, "http") ||
      nve_win_ascii_iequals(trimmed_url, colon, "https")) {
    return (rest_len > 2u && rest[0] == '/' && rest[1] == '/' &&
            rest[2] != '/' && rest[2] != '\\') ? 1u : 0u;
  }
  return 1u;
}

#if defined(_WIN32)
static wchar_t* nve_win_utf8_to_wide_nul(const uint8_t* ptr, size_t len) {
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

int32_t nve_linking_win_open_url(
    void* owner_hwnd,
    const uint8_t* url,
    size_t url_len,
    intptr_t* out_shell_rc) {
  if (out_shell_rc != NULL) *out_shell_rc = 0;
  size_t start = 0u;
  size_t len = 0u;
  size_t colon = 0u;
  if (!nve_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NVE_LINKING_WIN_INVALID_ARG;
  }
  const uint8_t* valid = url + start;
  if (!nve_linking_win_is_safe_open_url(valid, len)) {
    return NVE_LINKING_WIN_PERMISSION_DENIED;
  }
#if defined(_WIN32)
  wchar_t* wurl = nve_win_utf8_to_wide_nul(valid, len);
  if (wurl == NULL) return NVE_LINKING_WIN_INVALID_ARG;
  HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
  int should_uninit = SUCCEEDED(hr);
  HINSTANCE rc = ShellExecuteW(
      (HWND)owner_hwnd, L"open", wurl, NULL, NULL, SW_SHOWNORMAL);
  if (should_uninit) CoUninitialize();
  free(wurl);
  intptr_t rc_val = (intptr_t)rc;
  if (rc_val > 32) return NVE_LINKING_WIN_OK;
  if (out_shell_rc != NULL) *out_shell_rc = rc_val;
  return NVE_LINKING_WIN_IO_ERROR;
#else
  (void)owner_hwnd;
  return NVE_LINKING_WIN_UNSUPPORTED;
#endif
}

int32_t nve_linking_win_can_open_url(
    const uint8_t* url,
    size_t url_len,
    uint8_t* out_can) {
  if (out_can == NULL) return NVE_LINKING_WIN_INVALID_ARG;
  *out_can = 0u;
  size_t start = 0u;
  size_t len = 0u;
  size_t colon = 0u;
  if (!nve_linking_c_validate_url(url, url_len, 0u, &start, &len, &colon)) {
    return NVE_LINKING_WIN_INVALID_ARG;
  }
  const uint8_t* valid = url + start;
  if (!nve_linking_win_is_safe_open_url(valid, len)) {
    *out_can = 0u;
    return NVE_LINKING_WIN_OK;
  }
#if defined(_WIN32)
  wchar_t* wscheme = nve_win_utf8_to_wide_nul(valid, colon);
  if (wscheme == NULL) return NVE_LINKING_WIN_OK;
  DWORD cch = 0u;
  HRESULT hr = AssocQueryStringW(
      ASSOCF_IS_PROTOCOL | ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOFIXUPS,
      ASSOCSTR_COMMAND,
      wscheme,
      L"open",
      NULL,
      &cch);
  free(wscheme);
  *out_can = ((hr == S_OK || hr == S_FALSE) && cch > 1u) ? 1u : 0u;
  return NVE_LINKING_WIN_OK;
#else
  return NVE_LINKING_WIN_UNSUPPORTED;
#endif
}
