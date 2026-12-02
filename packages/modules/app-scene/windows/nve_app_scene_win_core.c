/* Canonical Win32 + portable C11 app-scene OS core.
 * Strictly C11 (`/std:c11` MSVC `/W4 /WX` + MinGW `-std=gnu11 -Wall -Wextra -Werror` clean). */
#include "nve_app_scene_win_core.h"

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
typedef HRESULT(WINAPI* NveDwmSetWindowAttributeFn)(HWND, DWORD, LPCVOID, DWORD);
#endif

#define NVE_AS_WIN_MAX_BADGE_BYTES 64u

struct NveAsWinCore {
  void* owner_hwnd;
  uint8_t presence;
  uint8_t has_badge;
  size_t badge_len;
  uint8_t badge_utf8[NVE_AS_WIN_MAX_BADGE_BYTES + 1u];
  nve_as_win_realize_cb realize_cb;
  void* realize_ctx;
#ifdef _WIN32
  HWND residency_hwnd;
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
static const wchar_t kNveAsResidencyClass[] = L"NveAppSceneWinResidency";

static LRESULT CALLBACK nve_as_win_residency_proc(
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
  if (msg == NVE_AS_WIN_WM_REALIZE && core != NULL && core->realize_cb != NULL) {
    core->realize_cb(core->realize_ctx);
    return 0;
  }
  return DefWindowProcW(hwnd, msg, wparam, lparam);
}

static void nve_as_win_destroy_residency_hwnd(NveAsWinCore* core) {
  if (core != NULL && core->residency_hwnd != NULL) {
    if (IsWindow(core->residency_hwnd)) {
      SetWindowLongPtrW(core->residency_hwnd, GWLP_USERDATA, 0);
      DestroyWindow(core->residency_hwnd);
    }
    core->residency_hwnd = NULL;
  }
}

static uint8_t nve_as_win_ensure_residency_hwnd(NveAsWinCore* core) {
  WNDCLASSEXW wc;
  HINSTANCE hinst;
  if (core == NULL) return 0u;
  if (core->residency_hwnd != NULL && IsWindow(core->residency_hwnd)) return 1u;
  hinst = GetModuleHandleW(NULL);
  memset(&wc, 0, sizeof(wc));
  wc.cbSize = (UINT)sizeof(wc);
  wc.lpfnWndProc = nve_as_win_residency_proc;
  wc.hInstance = hinst;
  wc.lpszClassName = kNveAsResidencyClass;
  (void)RegisterClassExW(&wc);
  core->residency_hwnd = CreateWindowExW(
      0, kNveAsResidencyClass, L"", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, hinst, core);
  return core->residency_hwnd != NULL ? 1u : 0u;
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

  color_bmp = CreateDIBSection(screen_dc, (const BITMAPINFO*)&bi, DIB_RGB_COLORS, &bits, NULL, 0);
  mask_bmp = CreateBitmap(16, 16, 1, 1, NULL);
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

typedef struct NveAsWinEnumCtx {
  NveAsWinDisplayInfo* out;
  size_t cap;
  size_t count;
  NveGetDpiForMonitorFn get_dpi;
} NveAsWinEnumCtx;

static BOOL CALLBACK nve_as_win_enum_monitor_proc(
    HMONITOR hmon, HDC hdc, LPRECT lprc, LPARAM data) {
  NveAsWinEnumCtx* ctx = (NveAsWinEnumCtx*)data;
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
    const uint8_t is_primary = (mi.dwFlags & MONITORINFOF_PRIMARY) != 0 ? 1u : 0u;
    nve_as_win_convert_monitor_rect(
        (int32_t)mi.rcMonitor.left, (int32_t)mi.rcMonitor.top,
        (int32_t)mi.rcMonitor.right, (int32_t)mi.rcMonitor.bottom,
        (int32_t)mi.rcWork.left, (int32_t)mi.rcWork.top,
        (int32_t)mi.rcWork.right, (int32_t)mi.rcWork.bottom,
        (uint32_t)dpi_x, is_primary, (uint32_t)(ctx->count + 1u), &ctx->out[ctx->count]);
  }
  ctx->count += 1u;
  return TRUE;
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
  return core;
}

void nve_as_win_core_destroy(NveAsWinCore* core) {
  if (core == NULL) return;
#ifdef _WIN32
  if (core->overlay_icon != NULL) {
    DestroyIcon(core->overlay_icon);
    core->overlay_icon = NULL;
  }
  nve_as_win_destroy_residency_hwnd(core);
  if (core->com_initialized != 0u) {
    CoUninitialize();
    core->com_initialized = 0u;
  }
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
  out->supports_backdrop_material = 1u;
  out->supports_app_badge = 1u;
}

void nve_as_win_set_owner_hwnd(NveAsWinCore* core, void* hwnd) {
  if (core != NULL) core->owner_hwnd = hwnd;
}

void* nve_as_win_owner_hwnd(const NveAsWinCore* core) {
  return core != NULL ? core->owner_hwnd : NULL;
}

int32_t nve_as_win_set_presence(NveAsWinCore* core, uint8_t presence) {
  if (core == NULL) return NVE_AS_WIN_INVALID_ARG;
  if (presence != NVE_AS_WIN_PRESENCE_STANDARD &&
      presence != NVE_AS_WIN_PRESENCE_ACCESSORY &&
      presence != NVE_AS_WIN_PRESENCE_ADAPTIVE) {
    return NVE_AS_WIN_INVALID_ARG;
  }
  core->presence = presence;
#ifdef _WIN32
  if (presence == NVE_AS_WIN_PRESENCE_ACCESSORY || presence == NVE_AS_WIN_PRESENCE_ADAPTIVE) {
    if (nve_as_win_ensure_residency_hwnd(core) == 0u) return NVE_AS_WIN_INTERNAL_ERROR;
  } else {
    nve_as_win_destroy_residency_hwnd(core);
  }
#endif
  return NVE_AS_WIN_OK;
}

uint8_t nve_as_win_presence(const NveAsWinCore* core) {
  return core != NULL ? core->presence : NVE_AS_WIN_PRESENCE_STANDARD;
}

void* nve_as_win_residency_hwnd(const NveAsWinCore* core) {
#ifdef _WIN32
  return core != NULL ? (void*)core->residency_hwnd : NULL;
#else
  (void)core;
  return NULL;
#endif
}

void nve_as_win_set_realize_callback(NveAsWinCore* core, nve_as_win_realize_cb cb, void* ctx) {
  if (core == NULL) return;
  core->realize_cb = cb;
  core->realize_ctx = ctx;
}

uint8_t nve_as_win_post_realize(NveAsWinCore* core) {
  if (core == NULL) return 0u;
#ifdef _WIN32
  HWND target = core->residency_hwnd;
  if ((target == NULL || !IsWindow(target)) && nve_as_win_ensure_residency_hwnd(core) != 0u) {
    target = core->residency_hwnd;
  }
  if (target != NULL && IsWindow(target)) {
    return PostMessageW(target, NVE_AS_WIN_WM_REALIZE, 0, 0) != FALSE ? 1u : 0u;
  }
#endif
  return 0u;
}

int32_t nve_as_win_set_app_badge(
    NveAsWinCore* core, const uint8_t* utf8_label, size_t label_len, uint8_t has_label) {
  if (core == NULL) return NVE_AS_WIN_INVALID_ARG;
  if (has_label != 0u && nve_as_win_validate_badge(utf8_label, label_len) == 0u) {
    return NVE_AS_WIN_INVALID_ARG;
  }
#ifdef _WIN32
  {
    HWND hwnd = (HWND)core->owner_hwnd;
    ITaskbarList3* taskbar = NULL;
    HRESULT hr;
    HICON next_icon = NULL;
    wchar_t wide[128];
    if (hwnd == NULL || !IsWindow(hwnd)) return NVE_AS_WIN_UNSUPPORTED;
    if (core->com_initialized == 0u) {
      const HRESULT com_hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
      if (com_hr == S_OK || com_hr == S_FALSE) core->com_initialized = 1u;
    }
    hr = CoCreateInstance(&CLSID_TaskbarList, NULL, CLSCTX_INPROC_SERVER,
                          &IID_ITaskbarList3, (void**)&taskbar);
    if (FAILED(hr) || taskbar == NULL) return NVE_AS_WIN_UNSUPPORTED;
    hr = taskbar->lpVtbl->HrInit(taskbar);
    if (FAILED(hr)) {
      taskbar->lpVtbl->Release(taskbar);
      return NVE_AS_WIN_UNSUPPORTED;
    }
    memset(wide, 0, sizeof(wide));
    if (has_label != 0u && label_len > 0u) {
      int wlen = MultiByteToWideChar(CP_UTF8, 0, (const char*)utf8_label, (int)label_len, wide, 127);
      if (wlen > 0 && wlen < 128) wide[wlen] = L'\0';
      next_icon = nve_as_win_create_badge_icon(wide);
      hr = taskbar->lpVtbl->SetOverlayIcon(taskbar, hwnd, next_icon, wide);
    } else {
      hr = taskbar->lpVtbl->SetOverlayIcon(taskbar, hwnd, NULL, L"");
    }
    taskbar->lpVtbl->Release(taskbar);
    if (FAILED(hr)) {
      if (next_icon != NULL) DestroyIcon(next_icon);
      return NVE_AS_WIN_UNSUPPORTED;
    }
    if (core->overlay_icon != NULL) DestroyIcon(core->overlay_icon);
    core->overlay_icon = next_icon;
  }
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
  return NVE_AS_WIN_OK;
}

size_t nve_as_win_badge_copy(const NveAsWinCore* core, uint8_t* out_buf, size_t cap) {
  size_t n;
  if (core == NULL || core->has_badge == 0u || core->badge_len == 0u) return 0u;
  if (out_buf != NULL && cap > 0u) {
    n = core->badge_len < cap ? core->badge_len : cap;
    memcpy(out_buf, core->badge_utf8, n);
  }
  return core->badge_len;
}

void nve_as_win_convert_monitor_rect(
    int32_t mon_left, int32_t mon_top, int32_t mon_right, int32_t mon_bottom,
    int32_t work_left, int32_t work_top, int32_t work_right, int32_t work_bottom,
    uint32_t dpi, uint8_t is_primary, uint32_t display_id, NveAsWinDisplayInfo* out) {
  float scale;
  int32_t mw, mh, ww, wh;
  if (out == NULL) return;
  memset(out, 0, sizeof(*out));
  scale = dpi > 0u ? ((float)dpi / 96.0f) : 1.0f;
  if (!(scale > 0.0f)) scale = 1.0f;
  mw = mon_right - mon_left;
  mh = mon_bottom - mon_top;
  ww = work_right - work_left;
  wh = work_bottom - work_top;
  if (mw < 1) mw = 1;
  if (mh < 1) mh = 1;
  if (ww < 1) ww = 1;
  if (wh < 1) wh = 1;
  out->display_id = display_id != 0u ? display_id : 1u;
  out->bounds_x = (float)mon_left / scale;
  out->bounds_y = (float)mon_top / scale;
  out->bounds_width = (float)mw / scale;
  out->bounds_height = (float)mh / scale;
  out->work_x = (float)work_left / scale;
  out->work_y = (float)work_top / scale;
  out->work_width = (float)ww / scale;
  out->work_height = (float)wh / scale;
  out->scale_factor = scale;
  out->is_primary = is_primary != 0u ? 1u : 0u;
}

size_t nve_as_win_list_displays(
    const NveAsWinCore* core, NveAsWinDisplayInfo* out, size_t cap) {
  (void)core;
#ifdef _WIN32
  {
    NveAsWinEnumCtx ctx;
    HMODULE shcore = LoadLibraryW(L"Shcore.dll");
    memset(&ctx, 0, sizeof(ctx));
    ctx.out = out;
    ctx.cap = cap;
    if (shcore != NULL) {
      FARPROC proc = GetProcAddress(shcore, "GetDpiForMonitor");
      if (proc != NULL) memcpy(&ctx.get_dpi, &proc, sizeof(ctx.get_dpi));
    }
    (void)EnumDisplayMonitors(NULL, NULL, nve_as_win_enum_monitor_proc, (LPARAM)&ctx);
    if (shcore != NULL) FreeLibrary(shcore);
    return ctx.count;
  }
#else
  if (out != NULL && cap > 0u) {
    nve_as_win_convert_monitor_rect(0, 0, 1920, 1080, 0, 0, 1920, 1040, 96u, 1u, 1u, &out[0]);
  }
  return 1u;
#endif
}

int32_t nve_as_win_apply_flyout_style(
    void* hwnd_ptr, uint8_t material, uint8_t always_on_top, uint8_t rounded) {
#ifdef _WIN32
  HWND hwnd = (HWND)hwnd_ptr;
  LONG_PTR style;
  HMODULE dwm;
  if (hwnd == NULL || !IsWindow(hwnd)) return NVE_AS_WIN_INVALID_ARG;
  style = GetWindowLongPtrW(hwnd, GWL_STYLE);
  style &= ~(LONG_PTR)(WS_OVERLAPPEDWINDOW);
  style |= (LONG_PTR)(WS_POPUP | WS_CLIPCHILDREN);
  SetWindowLongPtrW(hwnd, GWL_STYLE, style);
  nve_as_win_apply_ex_tool_topmost(hwnd, always_on_top);

  dwm = LoadLibraryW(L"dwmapi.dll");
  if (dwm != NULL) {
    NveDwmSetWindowAttributeFn set_attr = NULL;
    FARPROC proc = GetProcAddress(dwm, "DwmSetWindowAttribute");
    if (proc != NULL) memcpy(&set_attr, &proc, sizeof(set_attr));
    if (set_attr != NULL) {
      DWORD backdrop = (DWORD)DWMSBT_NONE;
      if (rounded != 0u) {
        DWORD pref = (DWORD)DWMWCP_ROUND;
        (void)set_attr(hwnd, (DWORD)DWMWA_WINDOW_CORNER_PREFERENCE, &pref, (DWORD)sizeof(pref));
      }
      if (material == NVE_AS_WIN_MATERIAL_POPOVER_VIBRANCY) {
        backdrop = (DWORD)DWMSBT_TRANSIENTWINDOW;
      } else if (material == NVE_AS_WIN_MATERIAL_WINDOW_BACKDROP) {
        backdrop = (DWORD)DWMSBT_MAINWINDOW;
      }
      (void)set_attr(hwnd, (DWORD)DWMWA_SYSTEMBACKDROP_TYPE, &backdrop, (DWORD)sizeof(backdrop));
    }
    FreeLibrary(dwm);
  }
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
