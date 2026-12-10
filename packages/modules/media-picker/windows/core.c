#include "nv/media_picker/windows/core.h"

#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#define COBJMACROS
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <shobjidl.h>
#endif

enum {
  NV_MP_WIN_OK = 0,
  NV_MP_WIN_INTERNAL = 1,
  NV_MP_WIN_INVALID_ARG = 2,
  NV_MP_WIN_UNSUPPORTED = 4,
};

NvMediaPickerWinCapabilities nv_media_picker_win_capabilities(void) {
  NvMediaPickerWinCapabilities caps;
  memset(&caps, 0, sizeof(caps));
#ifdef _WIN32
  caps.supports_photo_picker = 1u;
  caps.supports_embedded_picker = 0u;
  caps.supports_system_camera = 0u;
  caps.supports_video = 1u;
  caps.supports_multi_select = 1u;
  caps.supports_ordered_selection = 0u;
#endif
  return caps;
}

void nv_media_picker_win_free_result(NvMediaPickerWinResult* result) {
  if (!result) return;
  for (size_t i = 0; i < result->count; i++) {
    free(result->items[i].asset_id);
    free(result->items[i].uri_or_path);
    free(result->items[i].mime_type);
  }
  free(result->items);
  result->items = NULL;
  result->count = 0;
}

#ifdef _WIN32
static char* nv_mp_win_wide_to_utf8(const wchar_t* wide) {
  if (!wide) return NULL;
  int len = WideCharToMultiByte(CP_UTF8, 0, wide, -1, NULL, 0, NULL, NULL);
  if (len <= 0) return NULL;
  char* out = (char*)malloc((size_t)len);
  if (!out) return NULL;
  if (WideCharToMultiByte(CP_UTF8, 0, wide, -1, out, len, NULL, NULL) <= 0) {
    free(out);
    return NULL;
  }
  return out;
}

static uint8_t nv_mp_win_kind_from_path(const char* path, const char** out_mime) {
  const char* dot = strrchr(path, '.');
  if (dot) {
    if (_stricmp(dot, ".mp4") == 0) { *out_mime = "video/mp4"; return 2u; }
    if (_stricmp(dot, ".mov") == 0) { *out_mime = "video/quicktime"; return 2u; }
    if (_stricmp(dot, ".webm") == 0) { *out_mime = "video/webm"; return 2u; }
    if (_stricmp(dot, ".mkv") == 0) { *out_mime = "video/x-matroska"; return 2u; }
    if (_stricmp(dot, ".avi") == 0) { *out_mime = "video/x-msvideo"; return 2u; }
    if (_stricmp(dot, ".png") == 0) { *out_mime = "image/png"; return 1u; }
    if (_stricmp(dot, ".webp") == 0) { *out_mime = "image/webp"; return 1u; }
    if (_stricmp(dot, ".gif") == 0) { *out_mime = "image/gif"; return 1u; }
    if (_stricmp(dot, ".heic") == 0) { *out_mime = "image/heic"; return 1u; }
    if (_stricmp(dot, ".bmp") == 0) { *out_mime = "image/bmp"; return 1u; }
  }
  *out_mime = "image/jpeg";
  return 1u;
}
#endif

int32_t nv_media_picker_win_pick_media(
    uint8_t filter,
    uint32_t max_selection,
    NvMediaPickerWinResult* out_result) {
  if (!out_result) return NV_MP_WIN_INVALID_ARG;
  out_result->items = NULL;
  out_result->count = 0;

#ifndef _WIN32
  (void)filter;
  (void)max_selection;
  return NV_MP_WIN_UNSUPPORTED;
#else
  HRESULT hr_init = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
  BOOL should_uninit = SUCCEEDED(hr_init);

  IFileOpenDialog* dialog = NULL;
  HRESULT hr = CoCreateInstance(
      &CLSID_FileOpenDialog, NULL, CLSCTX_INPROC_SERVER, &IID_IFileOpenDialog, (void**)&dialog);
  if (FAILED(hr) || !dialog) {
    if (should_uninit) CoUninitialize();
    return NV_MP_WIN_INTERNAL;
  }

  DWORD options = 0;
  if (SUCCEEDED(IFileOpenDialog_GetOptions(dialog, &options))) {
    options |= FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST;
    if (max_selection != 1u) options |= FOS_ALLOWMULTISELECT;
    IFileOpenDialog_SetOptions(dialog, options);
  }

  COMDLG_FILTERSPEC spec;
  if (filter == 2u) {
    spec.pszName = L"Videos";
    spec.pszSpec = L"*.mp4;*.mov;*.webm;*.mkv;*.avi";
  } else if (filter == 1u || filter == 4u) {
    spec.pszName = L"Images";
    spec.pszSpec = L"*.jpg;*.jpeg;*.png;*.webp;*.gif;*.heic;*.bmp";
  } else {
    spec.pszName = L"Photos and Videos";
    spec.pszSpec = L"*.jpg;*.jpeg;*.png;*.webp;*.gif;*.heic;*.mp4;*.mov;*.webm";
  }
  IFileOpenDialog_SetFileTypes(dialog, 1, &spec);

  hr = IFileOpenDialog_Show(dialog, NULL);
  if (hr == HRESULT_FROM_WIN32(ERROR_CANCELLED)) {
    IFileOpenDialog_Release(dialog);
    if (should_uninit) CoUninitialize();
    return NV_MP_WIN_OK;
  }
  if (FAILED(hr)) {
    IFileOpenDialog_Release(dialog);
    if (should_uninit) CoUninitialize();
    return NV_MP_WIN_INTERNAL;
  }

  IShellItemArray* arr = NULL;
  hr = IFileOpenDialog_GetResults(dialog, &arr);
  if (SUCCEEDED(hr) && arr) {
    DWORD total = 0;
    if (SUCCEEDED(IShellItemArray_GetCount(arr, &total)) && total > 0) {
      size_t cap = (max_selection > 0u && max_selection < total) ? (size_t)max_selection : (size_t)total;
      out_result->items = (NvMediaPickerWinItem*)calloc(cap, sizeof(NvMediaPickerWinItem));
      if (out_result->items) {
        size_t written = 0;
        for (DWORD i = 0; i < total && written < cap; i++) {
          IShellItem* item = NULL;
          if (FAILED(IShellItemArray_GetItemAt(arr, i, &item)) || !item) continue;
          PWSTR wpath = NULL;
          if (SUCCEEDED(IShellItem_GetDisplayName(item, SIGDN_FILESYSPATH, &wpath)) && wpath) {
            char* utf8 = nv_mp_win_wide_to_utf8(wpath);
            WIN32_FILE_ATTRIBUTE_DATA fad;
            uint64_t sz = 0;
            if (GetFileAttributesExW(wpath, GetFileExInfoStandard, &fad)) {
              sz = ((uint64_t)fad.nFileSizeHigh << 32) | (uint64_t)fad.nFileSizeLow;
            }
            CoTaskMemFree(wpath);
            if (utf8) {
              const char* mime = "image/jpeg";
              uint8_t kind = nv_mp_win_kind_from_path(utf8, &mime);
              out_result->items[written].asset_id = _strdup(utf8);
              out_result->items[written].uri_or_path = utf8;
              out_result->items[written].mime_type = _strdup(mime);
              out_result->items[written].kind = kind;
              out_result->items[written].file_size_bytes = sz;
              written++;
            }
          }
          IShellItem_Release(item);
        }
        out_result->count = written;
      }
    }
    IShellItemArray_Release(arr);
  }

  IFileOpenDialog_Release(dialog);
  if (should_uninit) CoUninitialize();
  return NV_MP_WIN_OK;
#endif
}
