// Shared Win32 DWM display-corner query for Windows and Qt-on-Windows hosts.
#pragma once

#include <nv/host/environment.hpp>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <dwmapi.h>

#include <cmath>
#include <cstdint>

namespace nv::host {

/// Queries a Win32 window's Windows 11 DWM rounded corner radii masked onto either the full
/// client area (when `surface_width_dip < 0.0f` or `surface_height_dip < 0.0f`) or a
/// client-relative sub-rect `(surface_offset_x_dip, surface_offset_y_dip, surface_width_dip,
/// surface_height_dip)` in DIPs. Returns all zeros for maximized, borderless-fullscreen,
/// borderless-default, or Windows 10 windows.
[[nodiscard]] inline NvDisplayCornerRadii query_win32_window_display_corners(
    HWND hwnd, float dpi_scale,
    float surface_offset_x_dip = 0.0f, float surface_offset_y_dip = 0.0f,
    float surface_width_dip = -1.0f, float surface_height_dip = -1.0f) noexcept {
  constexpr NvDisplayCornerRadii kZero{0.0f, 0.0f, 0.0f, 0.0f, 0u};
  if (hwnd == nullptr || !::IsWindow(hwnd)) return kZero;
  const bool is_maximized = ::IsZoomed(hwnd) != FALSE;
  if (is_maximized) return kZero;

  // DWMWA_EXTENDED_FRAME_BOUNDS (9) excludes invisible resize borders around the visible frame.
  RECT frame{};
  if (FAILED(::DwmGetWindowAttribute(hwnd, static_cast<DWMWINDOWATTRIBUTE>(9u), &frame, sizeof(frame))) &&
      !::GetWindowRect(hwnd, &frame)) {
    return kZero;
  }

  const LONG style = ::GetWindowLongW(hwnd, GWL_STYLE);
  const bool has_caption_or_thickframe = (style & (WS_CAPTION | WS_THICKFRAME)) != 0;

  bool is_fullscreen = false;
  if ((style & WS_CAPTION) == 0) {
    MONITORINFO mi{};
    mi.cbSize = sizeof(mi);
    if (HMONITOR mon = ::MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        mon != nullptr && ::GetMonitorInfoW(mon, &mi) != FALSE &&
        frame.left <= mi.rcMonitor.left && frame.top <= mi.rcMonitor.top &&
        frame.right >= mi.rcMonitor.right && frame.bottom >= mi.rcMonitor.bottom) {
      is_fullscreen = true;
    }
  }

  // DWMWA_WINDOW_CORNER_PREFERENCE (33, Windows 11+); fails on Windows 10 -> 0 DIPs.
  DWORD pref = 0u;
  const bool dwm_ok =
      SUCCEEDED(::DwmGetWindowAttribute(hwnd, static_cast<DWMWINDOWATTRIBUTE>(33u), &pref, sizeof(pref)));
  const float r = resolve_win32_corner_radius(
      static_cast<uint32_t>(pref), dwm_ok, has_caption_or_thickframe, is_maximized, is_fullscreen);
  if (r <= 0.0f) return kZero;

  RECT client_rc{};
  if (!::GetClientRect(hwnd, &client_rc)) return kZero;
  POINT tl{client_rc.left, client_rc.top};
  POINT br{client_rc.right, client_rc.bottom};
  if (!::ClientToScreen(hwnd, &tl) || !::ClientToScreen(hwnd, &br)) return kZero;

  float scale = dpi_scale;
  if (!std::isfinite(scale) || scale <= 0.0f) {
    const UINT dpi = ::GetDpiForWindow(hwnd);
    scale = dpi > 0u ? static_cast<float>(dpi) / 96.0f : 1.0f;
  }
  const float inv = (std::isfinite(scale) && scale > 0.0f) ? (1.0f / scale) : 1.0f;

  const float win_w = static_cast<float>(frame.right - frame.left) * inv;
  const float win_h = static_cast<float>(frame.bottom - frame.top) * inv;
  const float client_x = static_cast<float>(tl.x - frame.left) * inv;
  const float client_y = static_cast<float>(tl.y - frame.top) * inv;
  const float client_w = static_cast<float>(br.x - tl.x) * inv;
  const float client_h = static_cast<float>(br.y - tl.y) * inv;

  const bool use_subrect = surface_width_dip >= 0.0f && surface_height_dip >= 0.0f;
  const float sx = use_subrect ? (client_x + surface_offset_x_dip) : client_x;
  const float sy = use_subrect ? (client_y + surface_offset_y_dip) : client_y;
  const float sw = use_subrect ? surface_width_dip : client_w;
  const float sh = use_subrect ? surface_height_dip : client_h;

  return mask_display_corners_for_surface(NvDisplayCornerRadii{r, r, r, r, 0u}, win_w, win_h, sx, sy, sw, sh);
}

}  // namespace nv::host
#endif
