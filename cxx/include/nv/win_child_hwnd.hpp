// Shared header-only Win32 child-HWND DPI scaling, focus, and clipped placement helpers for
// desktop `WinNativeViewComponent` leaves (e.g. `text-input/windows`, `button/windows`).
#pragma once

#if defined(_WIN32)

#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <nv/host/scene_reader.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <string>
#include <utility>

namespace nv::win_child {

/// Tracks last-applied Win32 child-HWND bounds and clip region to avoid redundant `SetWindowPos`
/// / `SetWindowRgn` calls across frames.
struct PlacementState {
  bool visible = false;
  bool clipped = false;
  RECT placed{};
  RECT region{};

  void reset() noexcept {
    visible = false;
    clipped = false;
    placed = RECT{};
    region = RECT{};
  }
};

/// Key identifying a cached Win32 GDI `HFONT` for a native child control.
struct FontKey {
  std::string family;
  LONG height = 0;
  uint16_t weight = 0u;
  bool valid = false;
  friend bool operator==(const FontKey&, const FontKey&) noexcept = default;
};

/// Scoped re-entrancy / programmatic-sync guard for Win32 control message handlers.
struct BusyGuard {
  bool& flag;
  bool prev;
  explicit BusyGuard(bool& f) noexcept : flag(f), prev(std::exchange(f, true)) {}
  ~BusyGuard() { flag = prev; }
};

[[nodiscard]] inline COLORREF to_colorref(host::Rgba c) noexcept { return RGB(c.r(), c.g(), c.b()); }

[[nodiscard]] inline LONG dip_to_px(float dip, float scale) noexcept {
  const float v = std::round(dip * scale);
  return std::isfinite(v) ? static_cast<LONG>(std::clamp(v, -1.0e6f, 1.0e6f)) : 0;
}

[[nodiscard]] inline bool focus_hwnd(void* raw_hwnd) noexcept {
  auto* hwnd = static_cast<HWND>(raw_hwnd);
  if (hwnd != nullptr && ::IsWindow(hwnd)) {
    ::SetFocus(hwnd);
    return true;
  }
  return false;
}

/// Positions, shows/hides, and clips a Win32 child `HWND` to its painted frame rect and visible
/// clip rect (`shown`), updating `state` in place.
inline void place_hwnd(HWND hwnd, PlacementState& state, float rx, float ry, float rright, float rbottom, float sx,
                       float sy, float sright, float sbottom, bool shown_empty, bool same_as_rect, bool visible,
                       float scale) noexcept {
  const RECT placed{dip_to_px(rx, scale), dip_to_px(ry, scale), dip_to_px(rright, scale), dip_to_px(rbottom, scale)};
  if (visible != state.visible || !::EqualRect(&placed, &state.placed)) {
    const int pw = (std::max)<int>(0, static_cast<int>(placed.right - placed.left));
    const int ph = (std::max)<int>(0, static_cast<int>(placed.bottom - placed.top));
    ::SetWindowPos(hwnd, nullptr, placed.left, placed.top, pw, ph,
                   SWP_NOZORDER | SWP_NOACTIVATE | (visible ? SWP_SHOWWINDOW : SWP_HIDEWINDOW));
    state.placed = placed;
    state.visible = visible;
  }
  const bool clipped = visible && !same_as_rect;
  const RECT region = shown_empty
                          ? RECT{0, 0, 0, 0}
                          : RECT{dip_to_px(sx, scale) - placed.left, dip_to_px(sy, scale) - placed.top,
                                 dip_to_px(sright, scale) - placed.left, dip_to_px(sbottom, scale) - placed.top};
  if (clipped) {
    if (!state.clipped || !::EqualRect(&region, &state.region)) {
      HRGN rgn = ::CreateRectRgnIndirect(&region);
      if (rgn != nullptr) {
        if (::SetWindowRgn(hwnd, rgn, TRUE) != 0) {
          state.region = region;
          state.clipped = true;
        } else {
          ::DeleteObject(rgn);
        }
      }
    }
  } else if (state.clipped) {
    ::SetWindowRgn(hwnd, nullptr, TRUE);
    state.clipped = false;
  }
}

}  // namespace nv::win_child

#endif  // defined(_WIN32)
