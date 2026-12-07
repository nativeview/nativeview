/* Win32 taskbar overlay badge synthesis (GDI 32bpp DIB + ITaskbarList3::SetOverlayIcon) and
 * portable badge state storage for the Win32 app-scene OS core. */
#include "internal.h"

#include <string.h>

#ifdef _WIN32
#include <objbase.h>
#include <shobjidl.h>
#endif

static uint8_t nv_as_win_validate_badge(const uint8_t* ptr, size_t len) {
  size_t i;
  if (len > NV_AS_WIN_MAX_BADGE_BYTES || (len > 0u && ptr == NULL)) return 0u;
  for (i = 0u; i < len; ++i) {
    if (ptr[i] < 0x20u || ptr[i] == 0x7Fu) return 0u;
  }
  return 1u;
}

#ifdef _WIN32
static void nv_as_win_fill_opaque_alpha(uint32_t* pixels, size_t count) {
  size_t i;
  GdiFlush();
  for (i = 0u; i < count; ++i) {
    if ((pixels[i] & 0x00FFFFFFu) != 0u) pixels[i] |= 0xFF000000u;
  }
}

static HICON nv_as_win_create_badge_icon(const wchar_t* text) {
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
  nv_as_win_fill_opaque_alpha(pixels, 16u * 16u);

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
    nv_as_win_fill_opaque_alpha(pixels, 16u * 16u);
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

typedef struct NvAsWinBadgeCall {
  NvAsWinCore* core;
  HWND hwnd;
  const uint8_t* utf8_label;
  size_t label_len;
  uint8_t has_label;
  int32_t status;
} NvAsWinBadgeCall;

static void nv_as_win_apply_badge_on_ui(void* ctx) {
  NvAsWinBadgeCall* call = (NvAsWinBadgeCall*)ctx;
  NvAsWinCore* core = call->core;
  ITaskbarList3* taskbar = NULL;
  HRESULT hr;
  HICON next_icon = NULL;
  wchar_t wide[128];

  if (call->hwnd == NULL || !IsWindow(call->hwnd)) {
    call->status = NV_AS_WIN_UNSUPPORTED;
    return;
  }
  if (core->com_initialized == 0u) {
    const HRESULT com_hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    if (com_hr == S_OK || com_hr == S_FALSE) core->com_initialized = 1u;
  }
  hr = CoCreateInstance(&CLSID_TaskbarList, NULL, CLSCTX_INPROC_SERVER,
                        &IID_ITaskbarList3, (void**)&taskbar);
  if (FAILED(hr) || taskbar == NULL) {
    call->status = NV_AS_WIN_UNSUPPORTED;
    return;
  }
  hr = taskbar->lpVtbl->HrInit(taskbar);
  if (FAILED(hr)) {
    taskbar->lpVtbl->Release(taskbar);
    call->status = NV_AS_WIN_UNSUPPORTED;
    return;
  }
  memset(wide, 0, sizeof(wide));
  if (call->has_label != 0u && call->label_len > 0u) {
    int wlen = MultiByteToWideChar(
        CP_UTF8, 0, (const char*)call->utf8_label, (int)call->label_len, wide, 127);
    if (wlen > 0 && wlen < 128) wide[wlen] = L'\0';
    next_icon = nv_as_win_create_badge_icon(wide);
    if (next_icon == NULL) {
      taskbar->lpVtbl->Release(taskbar);
      call->status = NV_AS_WIN_INTERNAL_ERROR;
      return;
    }
    hr = taskbar->lpVtbl->SetOverlayIcon(taskbar, call->hwnd, next_icon, wide);
  } else {
    hr = taskbar->lpVtbl->SetOverlayIcon(taskbar, call->hwnd, NULL, L"");
  }
  taskbar->lpVtbl->Release(taskbar);
  if (FAILED(hr)) {
    if (next_icon != NULL) DestroyIcon(next_icon);
    call->status = NV_AS_WIN_UNSUPPORTED;
    return;
  }
  if (core->overlay_icon != NULL) DestroyIcon(core->overlay_icon);
  core->overlay_icon = next_icon;
  call->status = NV_AS_WIN_OK;
}
#endif

int32_t nv_as_win_set_app_badge(
    NvAsWinCore* core, const uint8_t* utf8_label, size_t label_len, uint8_t has_label) {
  if (core == NULL) return NV_AS_WIN_INVALID_ARG;
  if (has_label != 0u && nv_as_win_validate_badge(utf8_label, label_len) == 0u) {
    return NV_AS_WIN_INVALID_ARG;
  }
#ifdef _WIN32
  {
    NvAsWinBadgeCall call;
    int32_t invoke_rc;
    memset(&call, 0, sizeof(call));
    call.core = core;
    call.hwnd = (HWND)nv_as_win_owner_hwnd(core);
    call.utf8_label = utf8_label;
    call.label_len = label_len;
    call.has_label = has_label;
    call.status = NV_AS_WIN_UNSUPPORTED;
    invoke_rc = nv_as_win_invoke_on_ui(core, nv_as_win_apply_badge_on_ui, &call);
    if (invoke_rc != NV_AS_WIN_OK) return invoke_rc;
    if (call.status != NV_AS_WIN_OK) return call.status;
  }
  nv_as_win_lock(core);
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
  nv_as_win_unlock(core);
#endif
  return NV_AS_WIN_OK;
}

size_t nv_as_win_badge_copy(const NvAsWinCore* core, uint8_t* out_buf, size_t cap) {
  size_t len = 0u;
  if (core == NULL) return 0u;
#ifdef _WIN32
  nv_as_win_lock(core);
#endif
  if (core->has_badge != 0u && core->badge_len > 0u) {
    len = core->badge_len;
    if (out_buf != NULL && cap > 0u) {
      size_t n = len < cap ? len : cap;
      memcpy(out_buf, core->badge_utf8, n);
    }
  }
#ifdef _WIN32
  nv_as_win_unlock(core);
#endif
  return len;
}
