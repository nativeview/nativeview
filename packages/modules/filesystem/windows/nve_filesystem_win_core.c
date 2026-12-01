#include "nve_filesystem_win_core.h"
#include "../cxx/include/nve/filesystem/filesystem_helpers_c.h"

#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#ifndef COBJMACROS
#define COBJMACROS
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <objbase.h>
#include <shlobj.h>
#include <shobjidl.h>
#endif

void nve_fs_win_cancel_token_init(NveFsWinCancelToken* token) {
  if (token == NULL) return;
  token->cancelled = 0;
  token->dialog_hwnd = NULL;
}

void nve_fs_win_cancel_request(NveFsWinCancelToken* token) {
  if (token == NULL) return;
#if defined(_WIN32)
  InterlockedExchange(&token->cancelled, 1);
  HWND dlg = (HWND)InterlockedCompareExchangePointer(&token->dialog_hwnd, NULL, NULL);
  if (dlg != NULL) {
    PostMessageW(dlg, WM_CLOSE, 0, 0);
  }
#else
  token->cancelled = 1;
#endif
}

#if defined(_WIN32)

static int nve_win_is_cancelled(NveFsWinCancelToken* token) {
  if (token == NULL) return 0;
  return InterlockedCompareExchange(&token->cancelled, 0, 0) != 0;
}

static wchar_t* nve_win_utf8_to_wide(const char* src, size_t len) {
  if (src == NULL || len == 0u) return NULL;
  if (len > (size_t)INT_MAX) return NULL;
  int needed = MultiByteToWideChar(CP_UTF8, 0u, src, (int)len, NULL, 0);
  if (needed <= 0) return NULL;
  wchar_t* out = (wchar_t*)malloc(((size_t)needed + 1u) * sizeof(wchar_t));
  if (out == NULL) return NULL;
  int written = MultiByteToWideChar(CP_UTF8, 0u, src, (int)len, out, needed);
  if (written <= 0) {
    free(out);
    return NULL;
  }
  out[written] = L'\0';
  return out;
}

static char* nve_win_wide_to_utf8(const wchar_t* wide, int wlen, size_t* out_len) {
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

static int nve_win_emit_env_path(const wchar_t* var_name, const wchar_t* suffix, nve_fs_win_str_cb on_path, void* ctx) {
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
  char* utf8 = nve_win_wide_to_utf8(wbuf, (int)got, &ulen);
  free(wbuf);
  if (utf8 == NULL || ulen == 0u) {
    free(utf8);
    return 0;
  }
  on_path(ctx, (const uint8_t*)utf8, ulen);
  free(utf8);
  return 1;
}

typedef struct NveWinDialogListener {
  IFileDialogEvents iface;
  volatile long ref_count;
  NveFsWinCancelToken* cancel;
} NveWinDialogListener;

static void nve_win_listener_capture_hwnd(NveWinDialogListener* self, IFileDialog* dlg) {
  if (self == NULL || self->cancel == NULL || dlg == NULL) return;
  IOleWindow* win = NULL;
  if (SUCCEEDED(IFileDialog_QueryInterface(dlg, &IID_IOleWindow, (void**)&win)) && win != NULL) {
    HWND hwnd = NULL;
    if (SUCCEEDED(IOleWindow_GetWindow(win, &hwnd)) && hwnd != NULL) {
      InterlockedExchangePointer(&self->cancel->dialog_hwnd, (void*)hwnd);
      if (nve_win_is_cancelled(self->cancel)) {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
      }
    }
    IOleWindow_Release(win);
  }
}

static HRESULT STDMETHODCALLTYPE nve_win_ev_qi(IFileDialogEvents* This, REFIID riid, void** ppv) {
  if (ppv == NULL) return E_POINTER;
  if (IsEqualIID(riid, &IID_IUnknown) || IsEqualIID(riid, &IID_IFileDialogEvents)) {
    *ppv = This;
    IFileDialogEvents_AddRef(This);
    return S_OK;
  }
  *ppv = NULL;
  return E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE nve_win_ev_addref(IFileDialogEvents* This) {
  NveWinDialogListener* self = (NveWinDialogListener*)This;
  return (ULONG)InterlockedIncrement(&self->ref_count);
}

static ULONG STDMETHODCALLTYPE nve_win_ev_release(IFileDialogEvents* This) {
  NveWinDialogListener* self = (NveWinDialogListener*)This;
  ULONG c = (ULONG)InterlockedDecrement(&self->ref_count);
  if (c == 0u) free(self);
  return c;
}

static HRESULT STDMETHODCALLTYPE nve_win_ev_file_ok(IFileDialogEvents* This, IFileDialog* dlg) {
  (void)This; (void)dlg; return S_OK;
}

static HRESULT STDMETHODCALLTYPE nve_win_ev_folder_changing(
    IFileDialogEvents* This, IFileDialog* dlg, IShellItem* folder) {
  (void)This; (void)dlg; (void)folder; return S_OK;
}

static HRESULT STDMETHODCALLTYPE nve_win_ev_folder_change(IFileDialogEvents* This, IFileDialog* dlg) {
  nve_win_listener_capture_hwnd((NveWinDialogListener*)This, dlg);
  return S_OK;
}

static HRESULT STDMETHODCALLTYPE nve_win_ev_selection_change(IFileDialogEvents* This, IFileDialog* dlg) {
  nve_win_listener_capture_hwnd((NveWinDialogListener*)This, dlg);
  return S_OK;
}

static HRESULT STDMETHODCALLTYPE nve_win_ev_share_violation(
    IFileDialogEvents* This, IFileDialog* dlg, IShellItem* item, FDE_SHAREVIOLATION_RESPONSE* resp) {
  (void)This; (void)dlg; (void)item; (void)resp; return E_NOTIMPL;
}

static HRESULT STDMETHODCALLTYPE nve_win_ev_type_change(IFileDialogEvents* This, IFileDialog* dlg) {
  nve_win_listener_capture_hwnd((NveWinDialogListener*)This, dlg);
  return S_OK;
}

static HRESULT STDMETHODCALLTYPE nve_win_ev_overwrite(
    IFileDialogEvents* This, IFileDialog* dlg, IShellItem* item, FDE_OVERWRITE_RESPONSE* resp) {
  (void)This; (void)dlg; (void)item; (void)resp; return E_NOTIMPL;
}

static IFileDialogEventsVtbl kNveWinDialogEventsVtbl = {
    nve_win_ev_qi,
    nve_win_ev_addref,
    nve_win_ev_release,
    nve_win_ev_file_ok,
    nve_win_ev_folder_changing,
    nve_win_ev_folder_change,
    nve_win_ev_selection_change,
    nve_win_ev_share_violation,
    nve_win_ev_type_change,
    nve_win_ev_overwrite,
};

static IFileDialogEvents* nve_win_listener_create(NveFsWinCancelToken* cancel) {
  NveWinDialogListener* self = (NveWinDialogListener*)malloc(sizeof(NveWinDialogListener));
  if (self == NULL) return NULL;
  self->iface.lpVtbl = &kNveWinDialogEventsVtbl;
  self->ref_count = 1;
  self->cancel = cancel;
  return &self->iface;
}

static int nve_win_append_bytes(char** buf, size_t* len, size_t* cap, const char* s, size_t n) {
  if (*len + n + 1u > *cap) {
    size_t next = (*cap == 0u) ? 64u : (*cap * 2u);
    while (next < *len + n + 1u) next *= 2u;
    char* nb = (char*)realloc(*buf, next);
    if (nb == NULL) return 0;
    *buf = nb;
    *cap = next;
  }
  memcpy(*buf + *len, s, n);
  *len += n;
  (*buf)[*len] = '\0';
  return 1;
}

static void nve_win_apply_common_opts(
    IFileDialog* dlg,
    const char* title,
    size_t title_len,
    const char* initial_dir,
    size_t initial_dir_len,
    const NveFsWinFilter* filters,
    size_t filter_count,
    int apply_filters) {
  if (title != NULL && title_len > 0u) {
    wchar_t* wt = nve_win_utf8_to_wide(title, title_len);
    if (wt != NULL) {
      (void)IFileDialog_SetTitle(dlg, wt);
      free(wt);
    }
  }
  if (initial_dir != NULL && initial_dir_len > 0u) {
    wchar_t* wd = nve_win_utf8_to_wide(initial_dir, initial_dir_len);
    if (wd != NULL) {
      IShellItem* folder = NULL;
      if (SUCCEEDED(SHCreateItemFromParsingName(wd, NULL, &IID_IShellItem, (void**)&folder)) &&
          folder != NULL) {
        (void)IFileDialog_SetFolder(dlg, folder);
        IShellItem_Release(folder);
      }
      free(wd);
    }
  }
  if (apply_filters && filters != NULL && filter_count > 0u) {
    COMDLG_FILTERSPEC* specs = (COMDLG_FILTERSPEC*)calloc(filter_count, sizeof(COMDLG_FILTERSPEC));
    wchar_t** owned = (wchar_t**)calloc(filter_count * 2u, sizeof(wchar_t*));
    if (specs != NULL && owned != NULL) {
      size_t spec_count = 0u;
      for (size_t i = 0u; i < filter_count; ++i) {
        const NveFsWinFilter* f = &filters[i];
        char* pat = NULL;
        size_t pat_len = 0u;
        size_t pat_cap = 0u;
        for (size_t j = 0u; j < f->extension_count; ++j) {
          const char* raw = f->extensions != NULL ? f->extensions[j] : NULL;
          size_t raw_len = f->extension_lens != NULL ? f->extension_lens[j] : 0u;
          if (raw == NULL || raw_len == 0u) continue;
          if (nve_fs_c_is_wildcard_ext(raw, raw_len) != 0u) {
            if (pat_len > 0u) (void)nve_win_append_bytes(&pat, &pat_len, &pat_cap, ";", 1u);
            (void)nve_win_append_bytes(&pat, &pat_len, &pat_cap, "*.*", 3u);
            continue;
          }
          size_t start = 0u;
          size_t elen = 0u;
          if (nve_fs_c_sanitize_extension(raw, raw_len, &start, &elen) == 0u) continue;
          if (pat_len > 0u) (void)nve_win_append_bytes(&pat, &pat_len, &pat_cap, ";", 1u);
          (void)nve_win_append_bytes(&pat, &pat_len, &pat_cap, "*.", 2u);
          (void)nve_win_append_bytes(&pat, &pat_len, &pat_cap, raw + start, elen);
        }
        if (pat_len > 0u) {
          const char* lbl = (f->name != NULL && f->name_len > 0u) ? f->name : "Files";
          size_t lbl_len = (f->name != NULL && f->name_len > 0u) ? f->name_len : 5u;
          wchar_t* wname = nve_win_utf8_to_wide(lbl, lbl_len);
          wchar_t* wpat = nve_win_utf8_to_wide(pat, pat_len);
          if (wname != NULL && wpat != NULL) {
            owned[spec_count * 2u] = wname;
            owned[spec_count * 2u + 1u] = wpat;
            specs[spec_count].pszName = wname;
            specs[spec_count].pszSpec = wpat;
            ++spec_count;
          } else {
            free(wname);
            free(wpat);
          }
        }
        free(pat);
      }
      if (spec_count > 0u) {
        (void)IFileDialog_SetFileTypes(dlg, (UINT)spec_count, specs);
      }
      for (size_t i = 0u; i < spec_count * 2u; ++i) free(owned[i]);
    }
    free(owned);
    free(specs);
  }
}

typedef struct NveWinPickArgs {
  const NveFsWinPickOpts* opts;
  NveFsWinCancelToken* cancel;
  nve_fs_win_pick_done_cb on_done;
  void* ctx;
  int32_t rc;
} NveWinPickArgs;

typedef struct NveWinSaveArgs {
  const NveFsWinSaveOpts* opts;
  NveFsWinCancelToken* cancel;
  nve_fs_win_save_done_cb on_done;
  void* ctx;
  int32_t rc;
} NveWinSaveArgs;

static int32_t nve_win_pick_files_on_sta(NveWinPickArgs* a) {
  if (nve_win_is_cancelled(a->cancel)) {
    if (a->on_done != NULL) a->on_done(a->ctx, NVE_FS_WIN_CANCELLED, NULL, NULL, 0u);
    return NVE_FS_WIN_CANCELLED;
  }
  IFileOpenDialog* dlg = NULL;
  HRESULT hr = CoCreateInstance(
      &CLSID_FileOpenDialog, NULL, CLSCTX_INPROC_SERVER, &IID_IFileOpenDialog, (void**)&dlg);
  if (FAILED(hr) || dlg == NULL) {
    if (a->on_done != NULL) a->on_done(a->ctx, NVE_FS_WIN_IO_ERROR, NULL, NULL, 0u);
    return NVE_FS_WIN_IO_ERROR;
  }

  FILEOPENDIALOGOPTIONS flags = 0u;
  (void)IFileOpenDialog_GetOptions(dlg, &flags);
  flags |= FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
  if (a->opts->pick_directories != 0u) flags |= FOS_PICKFOLDERS;
  if (a->opts->allow_multiple != 0u) flags |= FOS_ALLOWMULTISELECT;
  (void)IFileOpenDialog_SetOptions(dlg, flags);
  nve_win_apply_common_opts(
      (IFileDialog*)dlg, a->opts->title, a->opts->title_len, a->opts->initial_dir,
      a->opts->initial_dir_len, a->opts->filters, a->opts->filter_count,
      a->opts->pick_directories == 0u);

  IFileDialogEvents* listener = a->cancel != NULL ? nve_win_listener_create(a->cancel) : NULL;
  DWORD cookie = 0u;
  int advised = (listener != NULL && SUCCEEDED(IFileOpenDialog_Advise(dlg, listener, &cookie)));
  if (nve_win_is_cancelled(a->cancel)) {
    if (advised) (void)IFileOpenDialog_Unadvise(dlg, cookie);
    if (listener != NULL) IFileDialogEvents_Release(listener);
    IFileOpenDialog_Release(dlg);
    if (a->on_done != NULL) a->on_done(a->ctx, NVE_FS_WIN_CANCELLED, NULL, NULL, 0u);
    return NVE_FS_WIN_CANCELLED;
  }

  HRESULT show_hr = IFileOpenDialog_Show(dlg, (HWND)a->opts->owner_hwnd);
  if (advised) (void)IFileOpenDialog_Unadvise(dlg, cookie);
  if (listener != NULL) IFileDialogEvents_Release(listener);
  if (a->cancel != NULL) InterlockedExchangePointer(&a->cancel->dialog_hwnd, NULL);

  int32_t status = NVE_FS_WIN_OK;
  char** owned_strs = NULL;
  const uint8_t** ptrs = NULL;
  size_t* lens = NULL;
  size_t count = 0u;
  if (nve_win_is_cancelled(a->cancel)) {
    status = NVE_FS_WIN_CANCELLED;
  } else if (show_hr == HRESULT_FROM_WIN32(ERROR_CANCELLED)) {
    status = NVE_FS_WIN_OK;
  } else if (FAILED(show_hr)) {
    status = NVE_FS_WIN_IO_ERROR;
  } else {
    IShellItemArray* items = NULL;
    if (SUCCEEDED(IFileOpenDialog_GetResults(dlg, &items)) && items != NULL) {
      DWORD total = 0u;
      (void)IShellItemArray_GetCount(items, &total);
      if (total > 0u) {
        owned_strs = (char**)calloc((size_t)total, sizeof(char*));
        ptrs = (const uint8_t**)calloc((size_t)total, sizeof(const uint8_t*));
        lens = (size_t*)calloc((size_t)total, sizeof(size_t));
        if (owned_strs != NULL && ptrs != NULL && lens != NULL) {
          for (DWORD i = 0u; i < total; ++i) {
            IShellItem* item = NULL;
            if (SUCCEEDED(IShellItemArray_GetItemAt(items, i, &item)) && item != NULL) {
              PWSTR wpath = NULL;
              if (SUCCEEDED(IShellItem_GetDisplayName(item, SIGDN_FILESYSPATH, &wpath)) &&
                  wpath != NULL) {
                size_t ulen = 0u;
                char* utf8 = nve_win_wide_to_utf8(wpath, -1, &ulen);
                CoTaskMemFree(wpath);
                if (utf8 != NULL && ulen > 0u) {
                  owned_strs[count] = utf8;
                  ptrs[count] = (const uint8_t*)utf8;
                  lens[count] = ulen;
                  ++count;
                } else {
                  free(utf8);
                }
              }
              IShellItem_Release(item);
            }
          }
        }
      }
      IShellItemArray_Release(items);
    }
  }
  IFileOpenDialog_Release(dlg);

  if (a->on_done != NULL) {
    a->on_done(a->ctx, status, count > 0u ? ptrs : NULL, count > 0u ? lens : NULL, count);
  }
  for (size_t i = 0u; i < count; ++i) free(owned_strs[i]);
  free(owned_strs);
  free(ptrs);
  free(lens);
  return status;
}

static int32_t nve_win_save_file_on_sta(NveWinSaveArgs* a) {
  if (nve_win_is_cancelled(a->cancel)) {
    if (a->on_done != NULL) a->on_done(a->ctx, NVE_FS_WIN_CANCELLED, NULL, 0u, 0u);
    return NVE_FS_WIN_CANCELLED;
  }
  IFileSaveDialog* dlg = NULL;
  HRESULT hr = CoCreateInstance(
      &CLSID_FileSaveDialog, NULL, CLSCTX_INPROC_SERVER, &IID_IFileSaveDialog, (void**)&dlg);
  if (FAILED(hr) || dlg == NULL) {
    if (a->on_done != NULL) a->on_done(a->ctx, NVE_FS_WIN_IO_ERROR, NULL, 0u, 0u);
    return NVE_FS_WIN_IO_ERROR;
  }

  FILEOPENDIALOGOPTIONS flags = 0u;
  (void)IFileSaveDialog_GetOptions(dlg, &flags);
  flags |= FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_OVERWRITEPROMPT;
  (void)IFileSaveDialog_SetOptions(dlg, flags);
  nve_win_apply_common_opts(
      (IFileDialog*)dlg, a->opts->title, a->opts->title_len, a->opts->initial_dir,
      a->opts->initial_dir_len, a->opts->filters, a->opts->filter_count, 1);
  if (a->opts->default_name != NULL && a->opts->default_name_len > 0u) {
    wchar_t* wname = nve_win_utf8_to_wide(a->opts->default_name, a->opts->default_name_len);
    if (wname != NULL) {
      (void)IFileSaveDialog_SetFileName(dlg, wname);
      free(wname);
    }
  }

  IFileDialogEvents* listener = a->cancel != NULL ? nve_win_listener_create(a->cancel) : NULL;
  DWORD cookie = 0u;
  int advised = (listener != NULL && SUCCEEDED(IFileSaveDialog_Advise(dlg, listener, &cookie)));
  if (nve_win_is_cancelled(a->cancel)) {
    if (advised) (void)IFileSaveDialog_Unadvise(dlg, cookie);
    if (listener != NULL) IFileDialogEvents_Release(listener);
    IFileSaveDialog_Release(dlg);
    if (a->on_done != NULL) a->on_done(a->ctx, NVE_FS_WIN_CANCELLED, NULL, 0u, 0u);
    return NVE_FS_WIN_CANCELLED;
  }

  HRESULT show_hr = IFileSaveDialog_Show(dlg, (HWND)a->opts->owner_hwnd);
  if (advised) (void)IFileSaveDialog_Unadvise(dlg, cookie);
  if (listener != NULL) IFileDialogEvents_Release(listener);
  if (a->cancel != NULL) InterlockedExchangePointer(&a->cancel->dialog_hwnd, NULL);

  int32_t status = NVE_FS_WIN_OK;
  char* out_path = NULL;
  size_t out_len = 0u;
  if (nve_win_is_cancelled(a->cancel)) {
    status = NVE_FS_WIN_CANCELLED;
  } else if (show_hr == HRESULT_FROM_WIN32(ERROR_CANCELLED)) {
    status = NVE_FS_WIN_OK;
  } else if (FAILED(show_hr)) {
    status = NVE_FS_WIN_IO_ERROR;
  } else {
    IShellItem* item = NULL;
    if (SUCCEEDED(IFileSaveDialog_GetResult(dlg, &item)) && item != NULL) {
      PWSTR wpath = NULL;
      if (SUCCEEDED(IShellItem_GetDisplayName(item, SIGDN_FILESYSPATH, &wpath)) && wpath != NULL) {
        out_path = nve_win_wide_to_utf8(wpath, -1, &out_len);
        CoTaskMemFree(wpath);
      }
      IShellItem_Release(item);
    }
  }
  IFileSaveDialog_Release(dlg);

  if (a->on_done != NULL) {
    uint8_t has_path = (out_path != NULL && out_len > 0u) ? 1u : 0u;
    a->on_done(a->ctx, status, has_path ? (const uint8_t*)out_path : NULL, out_len, has_path);
  }
  free(out_path);
  return status;
}

static DWORD WINAPI nve_win_pick_sta_thread(LPVOID param) {
  NveWinPickArgs* a = (NveWinPickArgs*)param;
  HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
  if (FAILED(hr)) {
    if (a->on_done != NULL) a->on_done(a->ctx, NVE_FS_WIN_IO_ERROR, NULL, NULL, 0u);
    a->rc = NVE_FS_WIN_IO_ERROR;
    return 0u;
  }
  a->rc = nve_win_pick_files_on_sta(a);
  CoUninitialize();
  return 0u;
}

static DWORD WINAPI nve_win_save_sta_thread(LPVOID param) {
  NveWinSaveArgs* a = (NveWinSaveArgs*)param;
  HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
  if (FAILED(hr)) {
    if (a->on_done != NULL) a->on_done(a->ctx, NVE_FS_WIN_IO_ERROR, NULL, 0u, 0u);
    a->rc = NVE_FS_WIN_IO_ERROR;
    return 0u;
  }
  a->rc = nve_win_save_file_on_sta(a);
  CoUninitialize();
  return 0u;
}

int32_t nve_fs_win_standard_path(uint8_t kind, nve_fs_win_str_cb on_path, void* ctx) {
  if (on_path == NULL) return NVE_FS_WIN_INVALID_ARG;
  if (kind == NVE_FS_STD_TEMP) {
    wchar_t stack_buf[MAX_PATH + 2u];
    DWORD n = GetTempPathW((DWORD)(MAX_PATH + 2u), stack_buf);
    if (n == 0u) return NVE_FS_WIN_IO_ERROR;
    wchar_t* wide = stack_buf;
    wchar_t* heap_buf = NULL;
    if (n > (DWORD)(MAX_PATH + 1u)) {
      heap_buf = (wchar_t*)malloc(((size_t)n + 1u) * sizeof(wchar_t));
      if (heap_buf == NULL) return NVE_FS_WIN_IO_ERROR;
      n = GetTempPathW(n + 1u, heap_buf);
      if (n == 0u) {
        free(heap_buf);
        return NVE_FS_WIN_IO_ERROR;
      }
      wide = heap_buf;
    }
    size_t ulen = 0u;
    char* utf8 = nve_win_wide_to_utf8(wide, (int)n, &ulen);
    free(heap_buf);
    if (utf8 == NULL || ulen == 0u) {
      free(utf8);
      return NVE_FS_WIN_IO_ERROR;
    }
    on_path(ctx, (const uint8_t*)utf8, ulen);
    free(utf8);
    return NVE_FS_WIN_OK;
  }

  const KNOWNFOLDERID* folder_id = NULL;
  const wchar_t* env_var = NULL;
  const wchar_t* env_suffix = NULL;
  switch (kind) {
    case NVE_FS_STD_DATA:
    case NVE_FS_STD_CONFIG:
      folder_id = &FOLDERID_RoamingAppData;
      env_var = L"APPDATA";
      break;
    case NVE_FS_STD_CACHE:
      folder_id = &FOLDERID_LocalAppData;
      env_var = L"LOCALAPPDATA";
      break;
    case NVE_FS_STD_DOCUMENTS:
      folder_id = &FOLDERID_Documents;
      env_var = L"USERPROFILE";
      env_suffix = L"\\Documents";
      break;
    case NVE_FS_STD_DOWNLOADS:
      folder_id = &FOLDERID_Downloads;
      env_var = L"USERPROFILE";
      env_suffix = L"\\Downloads";
      break;
    default:
      return NVE_FS_WIN_INVALID_ARG;
  }

  PWSTR wpath = NULL;
  HRESULT hr = SHGetKnownFolderPath(folder_id, 0u, NULL, &wpath);
  if (SUCCEEDED(hr) && wpath != NULL) {
    size_t ulen = 0u;
    char* utf8 = nve_win_wide_to_utf8(wpath, -1, &ulen);
    CoTaskMemFree(wpath);
    if (utf8 != NULL && ulen > 0u) {
      on_path(ctx, (const uint8_t*)utf8, ulen);
      free(utf8);
      return NVE_FS_WIN_OK;
    }
    free(utf8);
  }
  if (env_var != NULL && nve_win_emit_env_path(env_var, env_suffix, on_path, ctx)) {
    return NVE_FS_WIN_OK;
  }
  return NVE_FS_WIN_IO_ERROR;
}

int32_t nve_fs_win_pick_files(
    const NveFsWinPickOpts* opts,
    NveFsWinCancelToken* cancel,
    nve_fs_win_pick_done_cb on_done,
    void* ctx) {
  if (opts == NULL) {
    if (on_done != NULL) on_done(ctx, NVE_FS_WIN_INVALID_ARG, NULL, NULL, 0u);
    return NVE_FS_WIN_INVALID_ARG;
  }
  NveWinPickArgs args = {opts, cancel, on_done, ctx, NVE_FS_WIN_IO_ERROR};
  HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
  if (SUCCEEDED(hr)) {
    int32_t rc = nve_win_pick_files_on_sta(&args);
    CoUninitialize();
    return rc;
  }
  if (hr == RPC_E_CHANGED_MODE) {
    HANDLE th = CreateThread(NULL, 0u, nve_win_pick_sta_thread, &args, 0u, NULL);
    if (th != NULL) {
      WaitForSingleObject(th, INFINITE);
      CloseHandle(th);
      return args.rc;
    }
  }
  if (on_done != NULL) on_done(ctx, NVE_FS_WIN_IO_ERROR, NULL, NULL, 0u);
  return NVE_FS_WIN_IO_ERROR;
}

int32_t nve_fs_win_save_file(
    const NveFsWinSaveOpts* opts,
    NveFsWinCancelToken* cancel,
    nve_fs_win_save_done_cb on_done,
    void* ctx) {
  if (opts == NULL) {
    if (on_done != NULL) on_done(ctx, NVE_FS_WIN_INVALID_ARG, NULL, 0u, 0u);
    return NVE_FS_WIN_INVALID_ARG;
  }
  NveWinSaveArgs args = {opts, cancel, on_done, ctx, NVE_FS_WIN_IO_ERROR};
  HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
  if (SUCCEEDED(hr)) {
    int32_t rc = nve_win_save_file_on_sta(&args);
    CoUninitialize();
    return rc;
  }
  if (hr == RPC_E_CHANGED_MODE) {
    HANDLE th = CreateThread(NULL, 0u, nve_win_save_sta_thread, &args, 0u, NULL);
    if (th != NULL) {
      WaitForSingleObject(th, INFINITE);
      CloseHandle(th);
      return args.rc;
    }
  }
  if (on_done != NULL) on_done(ctx, NVE_FS_WIN_IO_ERROR, NULL, 0u, 0u);
  return NVE_FS_WIN_IO_ERROR;
}

#else

int32_t nve_fs_win_standard_path(uint8_t kind, nve_fs_win_str_cb on_path, void* ctx) {
  (void)kind;
  (void)on_path;
  (void)ctx;
  return NVE_FS_WIN_UNSUPPORTED;
}

int32_t nve_fs_win_pick_files(
    const NveFsWinPickOpts* opts,
    NveFsWinCancelToken* cancel,
    nve_fs_win_pick_done_cb on_done,
    void* ctx) {
  (void)opts;
  (void)cancel;
  if (on_done != NULL) on_done(ctx, NVE_FS_WIN_UNSUPPORTED, NULL, NULL, 0u);
  return NVE_FS_WIN_UNSUPPORTED;
}

int32_t nve_fs_win_save_file(
    const NveFsWinSaveOpts* opts,
    NveFsWinCancelToken* cancel,
    nve_fs_win_save_done_cb on_done,
    void* ctx) {
  (void)opts;
  (void)cancel;
  if (on_done != NULL) on_done(ctx, NVE_FS_WIN_UNSUPPORTED, NULL, 0u, 0u);
  return NVE_FS_WIN_UNSUPPORTED;
}

#endif
