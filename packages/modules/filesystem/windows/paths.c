#include "internal.h"

#if defined(_WIN32)

char* nv_win_wide_to_utf8(const wchar_t* wide, int wlen, size_t* out_len) {
  if (out_len != NULL) *out_len = 0u;
  if (wide == NULL) return NULL;
  if (wlen < 0) wlen = (int)wcslen(wide);
  if (wlen == 0) {
    char* empty = (char*)malloc(1u);
    if (empty != NULL) empty[0] = '\0';
    return empty;
  }
  int needed = WideCharToMultiByte(CP_UTF8, 0u, wide, wlen, NULL, 0, NULL, NULL);
  if (needed <= 0) return NULL;
  char* out = (char*)malloc((size_t)needed + 1u);
  if (out == NULL) return NULL;
  int written = WideCharToMultiByte(CP_UTF8, 0u, wide, wlen, out, needed, NULL, NULL);
  if (written <= 0) {
    free(out);
    return NULL;
  }
  out[written] = '\0';
  if (out_len != NULL) *out_len = (size_t)written;
  return out;
}

static int nv_win_emit_env_path(
    const wchar_t* var_name,
    const wchar_t* suffix,
    nv_fs_win_str_cb on_path,
    void* ctx) {
  DWORD n = GetEnvironmentVariableW(var_name, NULL, 0u);
  if (n == 0u) return 0;
  size_t suf_len = suffix != NULL ? wcslen(suffix) : 0u;
  wchar_t* wbuf = (wchar_t*)malloc(((size_t)n + suf_len + 1u) * sizeof(wchar_t));
  if (wbuf == NULL) return 0;
  DWORD got = GetEnvironmentVariableW(var_name, wbuf, n);
  if (got == 0u || got >= n) {
    free(wbuf);
    return 0;
  }
  if (suf_len > 0u) {
    memcpy(wbuf + got, suffix, (suf_len + 1u) * sizeof(wchar_t));
    got += (DWORD)suf_len;
  }
  size_t ulen = 0u;
  char* utf8 = nv_win_wide_to_utf8(wbuf, (int)got, &ulen);
  free(wbuf);
  if (utf8 == NULL || ulen == 0u) {
    free(utf8);
    return 0;
  }
  on_path(ctx, (const uint8_t*)utf8, ulen);
  free(utf8);
  return 1;
}

int32_t nv_fs_win_standard_path(uint8_t kind, nv_fs_win_str_cb on_path, void* ctx) {
  if (on_path == NULL) return NV_FS_WIN_INVALID_ARG;
  if (kind == NV_FS_STD_TEMP) {
    wchar_t stack_buf[MAX_PATH + 2u];
    DWORD n = GetTempPathW((DWORD)(MAX_PATH + 2u), stack_buf);
    if (n == 0u) return NV_FS_WIN_IO_ERROR;
    wchar_t* wide = stack_buf;
    wchar_t* heap_buf = NULL;
    if (n > (DWORD)(MAX_PATH + 1u)) {
      heap_buf = (wchar_t*)malloc(((size_t)n + 1u) * sizeof(wchar_t));
      if (heap_buf == NULL) return NV_FS_WIN_IO_ERROR;
      n = GetTempPathW(n + 1u, heap_buf);
      if (n == 0u) {
        free(heap_buf);
        return NV_FS_WIN_IO_ERROR;
      }
      wide = heap_buf;
    }
    size_t ulen = 0u;
    char* utf8 = nv_win_wide_to_utf8(wide, (int)n, &ulen);
    free(heap_buf);
    if (utf8 == NULL || ulen == 0u) {
      free(utf8);
      return NV_FS_WIN_IO_ERROR;
    }
    on_path(ctx, (const uint8_t*)utf8, ulen);
    free(utf8);
    return NV_FS_WIN_OK;
  }

  const KNOWNFOLDERID* folder_id = NULL;
  const wchar_t* env_var = NULL;
  const wchar_t* env_suffix = NULL;
  switch (kind) {
    case NV_FS_STD_DATA:
    case NV_FS_STD_CONFIG:
      folder_id = &FOLDERID_RoamingAppData;
      env_var = L"APPDATA";
      break;
    case NV_FS_STD_CACHE:
      folder_id = &FOLDERID_LocalAppData;
      env_var = L"LOCALAPPDATA";
      break;
    case NV_FS_STD_DOCUMENTS:
      folder_id = &FOLDERID_Documents;
      env_var = L"USERPROFILE";
      env_suffix = L"\\Documents";
      break;
    case NV_FS_STD_DOWNLOADS:
      folder_id = &FOLDERID_Downloads;
      env_var = L"USERPROFILE";
      env_suffix = L"\\Downloads";
      break;
    default:
      return NV_FS_WIN_INVALID_ARG;
  }

  PWSTR wpath = NULL;
  HRESULT hr = SHGetKnownFolderPath(folder_id, 0u, NULL, &wpath);
  if (SUCCEEDED(hr) && wpath != NULL) {
    size_t ulen = 0u;
    char* utf8 = nv_win_wide_to_utf8(wpath, -1, &ulen);
    CoTaskMemFree(wpath);
    if (utf8 != NULL && ulen > 0u) {
      on_path(ctx, (const uint8_t*)utf8, ulen);
      free(utf8);
      return NV_FS_WIN_OK;
    }
    free(utf8);
  }
  if (env_var != NULL && nv_win_emit_env_path(env_var, env_suffix, on_path, ctx)) {
    return NV_FS_WIN_OK;
  }
  return NV_FS_WIN_IO_ERROR;
}

#else

int32_t nv_fs_win_standard_path(uint8_t kind, nv_fs_win_str_cb on_path, void* ctx) {
  (void)kind;
  (void)on_path;
  (void)ctx;
  return NV_FS_WIN_UNSUPPORTED;
}

#endif
