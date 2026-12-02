/* Canonical Win32 + portable C11 app-scene OS core.
 * Strictly C11 (`/std:c11` MSVC `/W4 /WX` + MinGW `-std=gnu11 -Wall -Wextra -Werror` clean). */
#include "nve_app_scene_win_core.h"

#include <nve/os_modules/win_display_layout.h>

#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <dwmapi.h>
#include <objbase.h>
#include <shobjidl.h>

#ifndef DWMWA_WINDOW_CORNER_PREFERENCE
#define DWMWA_WINDOW_CORNER_PREFERENCE 33
#endif
#ifndef DWMWCP_ROUND
#define DWMWCP_ROUND 2
#endif
#ifndef DWMWA_SYSTEMBACKDROP_TYPE
#define DWMWA_SYSTEMBACKDROP_TYPE 38
#endif
#ifndef DWMSBT_NONE
#define DWMSBT_NONE 1
#endif
#ifndef DWMSBT_MAINWINDOW
#define DWMSBT_MAINWINDOW 2
#endif
#ifndef DWMSBT_TRANSIENTWINDOW
#define DWMSBT_TRANSIENTWINDOW 3
#endif

typedef HRESULT(WINAPI* NveGetDpiForMonitorFn)(HMONITOR, int, UINT*, UINT*);
#endif

#define NVE_AS_WIN_MAX_BADGE_BYTES 64u

struct NveAsWinCore {
  void* owner_hwnd;
  uint8_t presence;
  uint8_t has_badge;
  size_t badge_len;
  uint8_t badge_utf8[NVE_AS_WIN_MAX_BADGE_BYTES + 1u];
  nve_as_win_wake_cb wake_cb;
  void* wake_ctx;
#ifdef _WIN32
  CRITICAL_SECTION lock;
  HWND ui_hwnd;
  DWORD ui_tid;
  volatile LONG wake_pending;
  uint8_t alive;
  HICON overlay_icon;
  uint8_t com_initialized;
#endif
};

static uint8_t nve_as_win_validate_badge(const uint8_t* ptr, size_t len) {
  size_t i;
  if (len > NVE_AS_WIN_MAX_BADGE_BYTES || (len > 0u && ptr == NULL)) return 0u;
  for (i = 0u; i < len; ++i) {
    if (ptr[i] < 0x20u || ptr[i] == 0x7Fu) return 0u;
  }
  return 1u;
}

#ifdef _WIN32
static void nve_as_win_lock(const NveAsWinCore* core) {
  EnterCriticalSection((CRITICAL_SECTION*)&core->lock);
}

static void nve_as_win_unlock(const NveAsWinCore* core) {
  LeaveCriticalSection((CRITICAL_SECTION*)&core->lock);
}

static INIT_ONCE g_shcore_once = INIT_ONCE_STATIC_INIT;
static NveGetDpiForMonitorFn g_get_dpi_for_monitor = NULL;

static BOOL CALLBACK nve_as_win_init_shcore(PINIT_ONCE once, PVOID param, PVOID* ctx) {
  HMODULE shcore;
  (void)once;
  (void)param;
  (void)ctx;
  shcore = LoadLibraryW(L"Shcore.dll");
  if (shcore != NULL) {
    FARPROC proc = GetProcAddress(shcore, "GetDpiForMonitor");
    if (proc != NULL) memcpy(&g_get_dpi_for_monitor, &proc, sizeof(g_get_dpi_for_monitor));
  }
  return TRUE;
}

static NveGetDpiForMonitorFn nve_as_win_shcore_get_dpi(void) {
  (void)InitOnceExecuteOnce(&g_shcore_once, nve_as_win_init_shcore, NULL, NULL);
  return g_get_dpi_for_monitor;
}

static const wchar_t kNveAsUiMsgClass[] = L"NveAppSceneWinUiMsg";

static LRESULT CALLBACK nve_as_win_ui_msg_proc(
    HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  NveAsWinCore* core = NULL;
  if (msg == WM_NCCREATE) {
    const CREATESTRUCTW* cs = (const CREATESTRUCTW*)lparam;
    if (cs != NULL) {
      SetWindowLongPtrW(hwnd, GWLP_USERDATA, (LONG_PTR)cs->lpCreateParams);
    }
    return DefWindowProcW(hwnd, msg, wparam, lparam);
  }
  core = (NveAsWinCore*)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
  if (msg == NVE_AS_WIN_WM_INVOKE && wparam != 0u) {
    nve_as_win_invoke_cb cb = NULL;
    memcpy(&cb, &wparam, sizeof(cb));
    if (cb != NULL) cb((void*)lparam);
    return 1;
  }
  if (msg == NVE_AS_WIN_WM_WAKE && core != NULL) {
    nve_as_win_wake_cb cb = NULL;
    void* ctx = NULL;
    InterlockedExchange(&core->wake_pending, 0);
    nve_as_win_lock(core);
    if (core->alive != 0u) {
      cb = core->wake_cb;
      ctx = core->wake_ctx;
    }
    nve_as_win_unlock(core);
    if (cb != NULL) cb(ctx);
    return 0;
  }
  return DefWindowProcW(hwnd, msg, wparam, lparam);
}

static void nve_as_win_create_ui_hwnd(NveAsWinCore* core) {
  WNDCLASSEXW wc;
  HINSTANCE hinst = GetModuleHandleW(NULL);
  memset(&wc, 0, sizeof(wc));
  wc.cbSize = (UINT)sizeof(wc);
  wc.lpfnWndProc = nve_as_win_ui_msg_proc;
  wc.hInstance = hinst;
  wc.lpszClassName = kNveAsUiMsgClass;
  (void)RegisterClassExW(&wc);
  core->ui_hwnd = CreateWindowExW(
      0, kNveAsUiMsgClass, L"", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, hinst, core);
}

static void nve_as_win_teardown_on_ui(void* ctx) {
  NveAsWinCore* core = (NveAsWinCore*)ctx;
  if (core == NULL) return;
  if (core->overlay_icon != NULL) {
    DestroyIcon(core->overlay_icon);
    core->overlay_icon = NULL;
  }
  if (core->com_initialized != 0u) {
    CoUninitialize();
    core->com_initialized = 0u;
  }
  if (core->ui_hwnd != NULL) {
    if (IsWindow(core->ui_hwnd)) {
      SetWindowLongPtrW(core->ui_hwnd, GWLP_USERDATA, 0);
      DestroyWindow(core->ui_hwnd);
    }
    core->ui_hwnd = NULL;
  }
}

static void nve_as_win_fill_opaque_alpha(uint32_t* pixels, size_t count) {
  size_t i;
  GdiFlush();
  for (i = 0u; i < count; ++i) {
    if ((pixels[i] & 0x00FFFFFFu) != 0u) pixels[i] |= 0xFF000000u;
  }
}

static HICON nve_as_win_create_badge_icon(const wchar_t* text) {
  BITMAPV5HEADER bi;
  uint8_t mask_bits[32];
  HDC screen_dc = GetDC(NULL);
  HDC mem_dc;
  HBITMAP color_bmp = NULL;
  HBITMAP mask_bmp = NULL;
  HGDIOBJ old_bmp, old_brush, old_pen;
  HBRUSH brush;
  HPEN pen;
  void* bits = NULL;
  ICONINFO ii;
  HICON icon = NULL;
  uint32_t* pixels;

  if (screen_dc == NULL) return NULL;
  mem_dc = CreateCompatibleDC(screen_dc);
  if (mem_dc == NULL) {
    ReleaseDC(NULL, screen_dc);
    return NULL;
  }

  memset(&bi, 0, sizeof(bi));
  bi.bV5Size = (DWORD)sizeof(bi);
  bi.bV5Width = 16;
  bi.bV5Height = -16;
  bi.bV5Planes = 1;
  bi.bV5BitCount = 32;
  bi.bV5Compression = BI_BITFIELDS;
  bi.bV5RedMask = 0x00FF0000u;
  bi.bV5GreenMask = 0x0000FF00u;
  bi.bV5BlueMask = 0x000000FFu;
  bi.bV5AlphaMask = 0xFF000000u;

  memset(mask_bits, 0, sizeof(mask_bits));
  color_bmp = CreateDIBSection(screen_dc, (const BITMAPINFO*)&bi, DIB_RGB_COLORS, &bits, NULL, 0);
  mask_bmp = CreateBitmap(16, 16, 1, 1, mask_bits);
  if (color_bmp == NULL || mask_bmp == NULL || bits == NULL) {
    if (color_bmp != NULL) DeleteObject(color_bmp);
    if (mask_bmp != NULL) DeleteObject(mask_bmp);
    DeleteDC(mem_dc);
    ReleaseDC(NULL, screen_dc);
    return NULL;
  }

  memset(bits, 0, 16u * 16u * 4u);
  old_bmp = SelectObject(mem_dc, color_bmp);
  brush = CreateSolidBrush(RGB(220, 48, 48));
  pen = CreatePen(PS_SOLID, 1, RGB(220, 48, 48));
  old_brush = SelectObject(mem_dc, brush);
  old_pen = SelectObject(mem_dc, pen);
  Ellipse(mem_dc, 0, 0, 16, 16);
  pixels = (uint32_t*)bits;
  nve_as_win_fill_opaque_alpha(pixels, 16u * 16u);

  if (text != NULL && text[0] != L'\0') {
    HFONT font = CreateFontW(11, 0, 0, 0, FW_BOLD, FALSE, FALSE, FALSE, DEFAULT_CHARSET,
                             OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                             DEFAULT_PITCH | FF_SWISS, L"Segoe UI");
    HGDIOBJ old_font = font != NULL ? SelectObject(mem_dc, font) : NULL;
    RECT rc;
    rc.left = 0;
    rc.top = 0;
    rc.right = 16;
    rc.bottom = 16;
    SetBkMode(mem_dc, TRANSPARENT);
    SetTextColor(mem_dc, RGB(255, 255, 255));
    DrawTextW(mem_dc, text, -1, &rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    nve_as_win_fill_opaque_alpha(pixels, 16u * 16u);
    if (old_font != NULL) SelectObject(mem_dc, old_font);
    if (font != NULL) DeleteObject(font);
  }

  SelectObject(mem_dc, old_pen);
  SelectObject(mem_dc, old_brush);
  SelectObject(mem_dc, old_bmp);
  DeleteObject(pen);
  DeleteObject(brush);

  memset(&ii, 0, sizeof(ii));
  ii.fIcon = TRUE;
  ii.hbmMask = mask_bmp;
  ii.hbmColor = color_bmp;
  icon = CreateIconIndirect(&ii);

  DeleteObject(color_bmp);
  DeleteObject(mask_bmp);
  DeleteDC(mem_dc);
  ReleaseDC(NULL, screen_dc);
  return icon;
}

typedef struct NveAsWinBadgeCall {
  NveAsWinCore* core;
  HWND hwnd;
  const uint8_t* utf8_label;
  size_t label_len;
  uint8_t has_label;
  int32_t status;
} NveAsWinBadgeCall;

static void nve_as_win_apply_badge_on_ui(void* ctx) {
  NveAsWinBadgeCall* call = (NveAsWinBadgeCall*)ctx;
  NveAsWinCore* core = call->core;
  ITaskbarList3* taskbar = NULL;
  HRESULT hr;
  HICON next_icon = NULL;
  wchar_t wide[128];

  if (call->hwnd == NULL || !IsWindow(call->hwnd)) {
    call->status = NVE_AS_WIN_UNSUPPORTED;
    return;
  }
  if (core->com_initialized == 0u) {
    const HRESULT com_hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    if (com_hr == S_OK || com_hr == S_FALSE) core->com_initialized = 1u;
  }
  hr = CoCreateInstance(&CLSID_TaskbarList, NULL, CLSCTX_INPROC_SERVER,
                        &IID_ITaskbarList3, (void**)&taskbar);
  if (FAILED(hr) || taskbar == NULL) {
    call->status = NVE_AS_WIN_UNSUPPORTED;
    return;
  }
  hr = taskbar->lpVtbl->HrInit(taskbar);
  if (FAILED(hr)) {
    taskbar->lpVtbl->Release(taskbar);
    call->status = NVE_AS_WIN_UNSUPPORTED;
    return;
  }
  memset(wide, 0, sizeof(wide));
  if (call->has_label != 0u && call->label_len > 0u) {
    int wlen = MultiByteToWideChar(
        CP_UTF8, 0, (const char*)call->utf8_label, (int)call->label_len, wide, 127);
    if (wlen > 0 && wlen < 128) wide[wlen] = L'\0';
    next_icon = nve_as_win_create_badge_icon(wide);
    if (next_icon == NULL) {
      taskbar->lpVtbl->Release(taskbar);
      call->status = NVE_AS_WIN_INTERNAL_ERROR;
      return;
    }
    hr = taskbar->lpVtbl->SetOverlayIcon(taskbar, call->hwnd, next_icon, wide);
  } else {
    hr = taskbar->lpVtbl->SetOverlayIcon(taskbar, call->hwnd, NULL, L"");
  }
  taskbar->lpVtbl->Release(taskbar);
  if (FAILED(hr)) {
    if (next_icon != NULL) DestroyIcon(next_icon);
    call->status = NVE_AS_WIN_UNSUPPORTED;
    return;
  }
  if (core->overlay_icon != NULL) DestroyIcon(core->overlay_icon);
  core->overlay_icon = next_icon;
  call->status = NVE_AS_WIN_OK;
}

typedef struct NveAsWinRawEnumCtx {
  NveWinRawMonitor* out;
  size_t cap;
  size_t count;
  NveGetDpiForMonitorFn get_dpi;
} NveAsWinRawEnumCtx;

static BOOL CALLBACK nve_as_win_enum_raw_proc(
    HMONITOR hmon, HDC hdc, LPRECT lprc, LPARAM data) {
  NveAsWinRawEnumCtx* ctx = (NveAsWinRawEnumCtx*)data;
  MONITORINFO mi;
  UINT dpi_x = 96u;
  UINT dpi_y = 96u;
  (void)hdc;
  (void)lprc;
  if (ctx == NULL) return FALSE;
  memset(&mi, 0, sizeof(mi));
  mi.cbSize = (DWORD)sizeof(mi);
  if (!GetMonitorInfoW(hmon, &mi)) return TRUE;
  if (ctx->get_dpi != NULL &&
      (FAILED(ctx->get_dpi(hmon, 0 /* MDT_EFFECTIVE_DPI */, &dpi_x, &dpi_y)) || dpi_x == 0u)) {
    dpi_x = 96u;
  }
  if (ctx->out != NULL && ctx->count < ctx->cap) {
    NveWinRawMonitor* dst = &ctx->out[ctx->count];
    memset(dst, 0, sizeof(*dst));
    dst->mon_left = (int32_t)mi.rcMonitor.left;
    dst->mon_top = (int32_t)mi.rcMonitor.top;
    dst->mon_right = (int32_t)mi.rcMonitor.right;
    dst->mon_bottom = (int32_t)mi.rcMonitor.bottom;
    dst->work_left = (int32_t)mi.rcWork.left;
    dst->work_top = (int32_t)mi.rcWork.top;
    dst->work_right = (int32_t)mi.rcWork.right;
    dst->work_bottom = (int32_t)mi.rcWork.bottom;
    dst->dpi = (uint32_t)dpi_x;
    dst->display_id = (uint32_t)(ctx->count + 1u);
    dst->is_primary = (mi.dwFlags & MONITORINFOF_PRIMARY) != 0 ? 1u : 0u;
  }
  ctx->count += 1u;
  return TRUE;
}

static size_t nve_as_win_collect_logical_monitors(NveWinLogicalMonitor* out, size_t cap) {
  NveWinRawMonitor raw[NVE_WIN_LAYOUT_MAX_MONITORS];
  NveAsWinRawEnumCtx ctx;
  size_t n;
  memset(&ctx, 0, sizeof(ctx));
  ctx.out = raw;
  ctx.cap = cap < NVE_WIN_LAYOUT_MAX_MONITORS ? cap : NVE_WIN_LAYOUT_MAX_MONITORS;
  ctx.get_dpi = nve_as_win_shcore_get_dpi();
  (void)EnumDisplayMonitors(NULL, NULL, nve_as_win_enum_raw_proc, (LPARAM)&ctx);
  n = ctx.count < ctx.cap ? ctx.count : ctx.cap;
  if (n > 0u) nve_win_layout_monitors(raw, n, out);
  return n;
}

static void nve_as_win_apply_ex_tool_topmost(HWND hwnd, uint8_t always_on_top) {
  LONG_PTR ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
  ex_style &= ~(LONG_PTR)(WS_EX_APPWINDOW);
  ex_style |= (LONG_PTR)(WS_EX_TOOLWINDOW);
  if (always_on_top != 0u) {
    ex_style |= (LONG_PTR)(WS_EX_TOPMOST);
  } else {
    ex_style &= ~(LONG_PTR)(WS_EX_TOPMOST);
  }
  SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style);
  SetWindowPos(hwnd, always_on_top != 0u ? HWND_TOPMOST : HWND_NOTOPMOST,
               0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
}
#endif

NveAsWinCore* nve_as_win_core_create(void) {
  NveAsWinCore* core = (NveAsWinCore*)calloc(1u, sizeof(NveAsWinCore));
  if (core == NULL) return NULL;
  core->presence = NVE_AS_WIN_PRESENCE_STANDARD;
#ifdef _WIN32
  InitializeCriticalSection(&core->lock);
  core->ui_tid = GetCurrentThreadId();
  core->alive = 1u;
  nve_as_win_create_ui_hwnd(core);
#endif
  return core;
}

void nve_as_win_core_destroy(NveAsWinCore* core) {
  if (core == NULL) return;
#ifdef _WIN32
  nve_as_win_lock(core);
  core->alive = 0u;
  core->wake_cb = NULL;
  core->wake_ctx = NULL;
  nve_as_win_unlock(core);
  if (core->ui_hwnd != NULL && IsWindow(core->ui_hwnd) && GetCurrentThreadId() != core->ui_tid) {
    WPARAM wp = 0u;
    nve_as_win_invoke_cb cb = nve_as_win_teardown_on_ui;
    memcpy(&wp, &cb, sizeof(cb));
    (void)SendMessageW(core->ui_hwnd, NVE_AS_WIN_WM_INVOKE, wp, (LPARAM)core);
  } else {
    nve_as_win_teardown_on_ui(core);
  }
  DeleteCriticalSection(&core->lock);
#endif
  free(core);
}

void nve_as_win_capabilities(const NveAsWinCore* core, NveAsWinCapabilities* out) {
  (void)core;
  if (out == NULL) return;
  memset(out, 0, sizeof(*out));
  out->supports_multi_surface = 1u;
  out->supports_accessory_mode = 1u;
  out->supports_anchored_flyout = 1u;
  out->supports_status_item_anchor = 1u;
  out->supports_global_positioning = 1u;
  out->supports_sheet = 1u;
  out->supports_pip = 1u;
  /* Honest capability: DWM Acrylic/Mica requires premultiplied transparent composition. */
  out->supports_backdrop_material = 0u;
  out->supports_app_badge = 1u;
}

void nve_as_win_set_owner_hwnd(NveAsWinCore* core, void* hwnd) {
  if (core == NULL) return;
#ifdef _WIN32
  nve_as_win_lock(core);
  core->owner_hwnd = hwnd;
  nve_as_win_unlock(core);
#else
  core->owner_hwnd = hwnd;
#endif
}

void* nve_as_win_owner_hwnd(const NveAsWinCore* core) {
  void* res;
  if (core == NULL) return NULL;
#ifdef _WIN32
  nve_as_win_lock(core);
  res = core->owner_hwnd;
  nve_as_win_unlock(core);
#else
  res = core->owner_hwnd;
#endif
  return res;
}

int32_t nve_as_win_set_presence(NveAsWinCore* core, uint8_t presence) {
  if (core == NULL) return NVE_AS_WIN_INVALID_ARG;
  if (presence != NVE_AS_WIN_PRESENCE_STANDARD &&
      presence != NVE_AS_WIN_PRESENCE_ACCESSORY &&
      presence != NVE_AS_WIN_PRESENCE_ADAPTIVE) {
    return NVE_AS_WIN_INVALID_ARG;
  }
#ifdef _WIN32
  nve_as_win_lock(core);
  core->presence = presence;
  nve_as_win_unlock(core);
#else
  core->presence = presence;
#endif
  return NVE_AS_WIN_OK;
}

uint8_t nve_as_win_presence(const NveAsWinCore* core) {
  uint8_t p;
  if (core == NULL) return NVE_AS_WIN_PRESENCE_STANDARD;
#ifdef _WIN32
  nve_as_win_lock(core);
  p = core->presence;
  nve_as_win_unlock(core);
#else
  p = core->presence;
#endif
  return p;
}

void* nve_as_win_residency_hwnd(const NveAsWinCore* core) {
#ifdef _WIN32
  void* res = NULL;
  if (core == NULL) return NULL;
  nve_as_win_lock(core);
  if (core->presence != NVE_AS_WIN_PRESENCE_STANDARD) {
    res = (void*)core->ui_hwnd;
  }
  nve_as_win_unlock(core);
  return res;
#else
  (void)core;
  return NULL;
#endif
}

int32_t nve_as_win_invoke_on_ui(NveAsWinCore* core, nve_as_win_invoke_cb cb, void* ctx) {
  if (cb == NULL) return NVE_AS_WIN_INVALID_ARG;
  if (core == NULL) {
    cb(ctx);
    return NVE_AS_WIN_OK;
  }
#ifdef _WIN32
  {
    HWND target = NULL;
    DWORD ui_tid = 0u;
    uint8_t alive = 0u;
    nve_as_win_lock(core);
    alive = core->alive;
    target = core->ui_hwnd;
    ui_tid = core->ui_tid;
    nve_as_win_unlock(core);
    if (alive == 0u) return NVE_AS_WIN_CANCELLED;
    if (GetCurrentThreadId() == ui_tid || target == NULL || !IsWindow(target)) {
      cb(ctx);
      return NVE_AS_WIN_OK;
    }
    {
      WPARAM wp = 0u;
      memcpy(&wp, &cb, sizeof(cb));
      return SendMessageW(target, NVE_AS_WIN_WM_INVOKE, wp, (LPARAM)ctx) != 0
                 ? NVE_AS_WIN_OK
                 : NVE_AS_WIN_CANCELLED;
    }
  }
#else
  cb(ctx);
  return NVE_AS_WIN_OK;
#endif
}

void nve_as_win_set_wake_callback(NveAsWinCore* core, nve_as_win_wake_cb cb, void* ctx) {
  if (core == NULL) return;
#ifdef _WIN32
  nve_as_win_lock(core);
  core->wake_cb = cb;
  core->wake_ctx = ctx;
  nve_as_win_unlock(core);
#else
  core->wake_cb = cb;
  core->wake_ctx = ctx;
#endif
}

uint8_t nve_as_win_post_wake(NveAsWinCore* core) {
  if (core == NULL) return 0u;
#ifdef _WIN32
  {
    HWND target = NULL;
    uint8_t alive = 0u;
    nve_as_win_lock(core);
    alive = core->alive;
    target = core->ui_hwnd;
    nve_as_win_unlock(core);
    if (alive == 0u || target == NULL || !IsWindow(target)) return 0u;
    if (InterlockedExchange(&core->wake_pending, 1) != 0) return 1u;
    if (!PostMessageW(target, NVE_AS_WIN_WM_WAKE, 0, 0)) {
      InterlockedExchange(&core->wake_pending, 0);
      return 0u;
    }
    return 1u;
  }
#else
  return 0u;
#endif
}

int32_t nve_as_win_set_app_badge(
    NveAsWinCore* core, const uint8_t* utf8_label, size_t label_len, uint8_t has_label) {
  if (core == NULL) return NVE_AS_WIN_INVALID_ARG;
  if (has_label != 0u && nve_as_win_validate_badge(utf8_label, label_len) == 0u) {
    return NVE_AS_WIN_INVALID_ARG;
  }
#ifdef _WIN32
  {
    NveAsWinBadgeCall call;
    int32_t invoke_rc;
    memset(&call, 0, sizeof(call));
    call.core = core;
    call.hwnd = (HWND)nve_as_win_owner_hwnd(core);
    call.utf8_label = utf8_label;
    call.label_len = label_len;
    call.has_label = has_label;
    call.status = NVE_AS_WIN_UNSUPPORTED;
    invoke_rc = nve_as_win_invoke_on_ui(core, nve_as_win_apply_badge_on_ui, &call);
    if (invoke_rc != NVE_AS_WIN_OK) return invoke_rc;
    if (call.status != NVE_AS_WIN_OK) return call.status;
  }
  nve_as_win_lock(core);
#endif
  if (has_label != 0u && label_len > 0u) {
    memcpy(core->badge_utf8, utf8_label, label_len);
    core->badge_utf8[label_len] = 0u;
    core->badge_len = label_len;
    core->has_badge = 1u;
  } else {
    core->badge_utf8[0] = 0u;
    core->badge_len = 0u;
    core->has_badge = 0u;
  }
#ifdef _WIN32
  nve_as_win_unlock(core);
#endif
  return NVE_AS_WIN_OK;
}

size_t nve_as_win_badge_copy(const NveAsWinCore* core, uint8_t* out_buf, size_t cap) {
  size_t len = 0u;
  if (core == NULL) return 0u;
#ifdef _WIN32
  nve_as_win_lock(core);
#endif
  if (core->has_badge != 0u && core->badge_len > 0u) {
    len = core->badge_len;
    if (out_buf != NULL && cap > 0u) {
      size_t n = len < cap ? len : cap;
      memcpy(out_buf, core->badge_utf8, n);
    }
  }
#ifdef _WIN32
  nve_as_win_unlock(core);
#endif
  return len;
}

static void nve_as_win_logical_to_display(const NveWinLogicalMonitor* m, NveAsWinDisplayInfo* out) {
  memset(out, 0, sizeof(*out));
  out->display_id = m->raw.display_id != 0u ? m->raw.display_id : 1u;
  out->bounds_x = m->bounds_x;
  out->bounds_y = m->bounds_y;
  out->bounds_width = m->bounds_width;
  out->bounds_height = m->bounds_height;
  out->work_x = m->work_x;
  out->work_y = m->work_y;
  out->work_width = m->work_width;
  out->work_height = m->work_height;
  out->scale_factor = m->scale_factor;
  out->is_primary = m->raw.is_primary != 0u ? 1u : 0u;
}

void nve_as_win_convert_monitor_rect(
    int32_t mon_left, int32_t mon_top, int32_t mon_right, int32_t mon_bottom,
    int32_t work_left, int32_t work_top, int32_t work_right, int32_t work_bottom,
    uint32_t dpi, uint8_t is_primary, uint32_t display_id, NveAsWinDisplayInfo* out) {
  NveWinRawMonitor raw;
  NveWinLogicalMonitor logical;
  if (out == NULL) return;
  memset(&raw, 0, sizeof(raw));
  raw.mon_left = mon_left;
  raw.mon_top = mon_top;
  raw.mon_right = mon_right;
  raw.mon_bottom = mon_bottom;
  raw.work_left = work_left;
  raw.work_top = work_top;
  raw.work_right = work_right;
  raw.work_bottom = work_bottom;
  raw.dpi = dpi;
  raw.display_id = display_id != 0u ? display_id : 1u;
  raw.is_primary = is_primary != 0u ? 1u : 0u;
  nve_win_layout_monitors(&raw, 1u, &logical);
  nve_as_win_logical_to_display(&logical, out);
}

size_t nve_as_win_list_displays(
    const NveAsWinCore* core, NveAsWinDisplayInfo* out, size_t cap) {
  (void)core;
#ifdef _WIN32
  {
    NveWinLogicalMonitor logical[NVE_WIN_LAYOUT_MAX_MONITORS];
    size_t count = nve_as_win_collect_logical_monitors(logical, NVE_WIN_LAYOUT_MAX_MONITORS);
    size_t i;
    if (out != NULL && cap > 0u) {
      size_t n = count < cap ? count : cap;
      for (i = 0u; i < n; ++i) {
        nve_as_win_logical_to_display(&logical[i], &out[i]);
      }
    }
    return count;
  }
#else
  if (out != NULL && cap > 0u) {
    nve_as_win_convert_monitor_rect(0, 0, 1920, 1080, 0, 0, 1920, 1040, 96u, 1u, 1u, &out[0]);
  }
  return 1u;
#endif
}

void nve_as_win_logical_rect_to_physical(
    float lx, float ly, float lw, float lh,
    int32_t* out_x, int32_t* out_y, int32_t* out_w, int32_t* out_h, uint32_t* out_dpi) {
#ifdef _WIN32
  NveWinLogicalMonitor logical[NVE_WIN_LAYOUT_MAX_MONITORS];
  size_t count = nve_as_win_collect_logical_monitors(logical, NVE_WIN_LAYOUT_MAX_MONITORS);
  nve_win_logical_rect_to_phys(logical, count, lx, ly, lw, lh, out_x, out_y, out_w, out_h, out_dpi);
#else
  NveWinRawMonitor raw;
  NveWinLogicalMonitor logical;
  memset(&raw, 0, sizeof(raw));
  raw.mon_right = 1920;
  raw.mon_bottom = 1080;
  raw.work_right = 1920;
  raw.work_bottom = 1040;
  raw.dpi = 96u;
  raw.display_id = 1u;
  raw.is_primary = 1u;
  nve_win_layout_monitors(&raw, 1u, &logical);
  nve_win_logical_rect_to_phys(&logical, 1u, lx, ly, lw, lh, out_x, out_y, out_w, out_h, out_dpi);
#endif
}

int32_t nve_as_win_apply_flyout_style(
    void* hwnd_ptr, uint8_t material, uint8_t always_on_top, uint8_t rounded) {
#ifdef _WIN32
  HWND hwnd = (HWND)hwnd_ptr;
  LONG_PTR style;
  DWORD backdrop = (DWORD)DWMSBT_NONE;
  if (hwnd == NULL || !IsWindow(hwnd)) return NVE_AS_WIN_INVALID_ARG;
  style = GetWindowLongPtrW(hwnd, GWL_STYLE);
  style &= ~(LONG_PTR)(WS_OVERLAPPEDWINDOW);
  style |= (LONG_PTR)(WS_POPUP | WS_CLIPCHILDREN);
  SetWindowLongPtrW(hwnd, GWL_STYLE, style);
  nve_as_win_apply_ex_tool_topmost(hwnd, always_on_top);
  if (rounded != 0u) {
    DWORD pref = (DWORD)DWMWCP_ROUND;
    (void)DwmSetWindowAttribute(hwnd, (DWORD)DWMWA_WINDOW_CORNER_PREFERENCE, &pref, (DWORD)sizeof(pref));
  }
  if (material == NVE_AS_WIN_MATERIAL_POPOVER_VIBRANCY) {
    backdrop = (DWORD)DWMSBT_TRANSIENTWINDOW;
  } else if (material == NVE_AS_WIN_MATERIAL_WINDOW_BACKDROP) {
    backdrop = (DWORD)DWMSBT_MAINWINDOW;
  }
  (void)DwmSetWindowAttribute(hwnd, (DWORD)DWMWA_SYSTEMBACKDROP_TYPE, &backdrop, (DWORD)sizeof(backdrop));
  return NVE_AS_WIN_OK;
#else
  (void)hwnd_ptr;
  (void)material;
  (void)always_on_top;
  (void)rounded;
  return NVE_AS_WIN_UNSUPPORTED;
#endif
}

int32_t nve_as_win_apply_tool_window_style(void* hwnd_ptr, uint8_t always_on_top) {
#ifdef _WIN32
  HWND hwnd = (HWND)hwnd_ptr;
  if (hwnd == NULL || !IsWindow(hwnd)) return NVE_AS_WIN_INVALID_ARG;
  nve_as_win_apply_ex_tool_topmost(hwnd, always_on_top);
  return NVE_AS_WIN_OK;
#else
  (void)hwnd_ptr;
  (void)always_on_top;
  return NVE_AS_WIN_UNSUPPORTED;
#endif
}
