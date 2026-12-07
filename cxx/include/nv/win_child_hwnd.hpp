// Shared header-only Win32 child-HWND lifecycle, DPI scaling, focus, message routing, and clipped
// placement helpers for desktop `WinNativeViewComponent` leaves (`text-input`, `button`, `toggle`, `progress`).
#pragma once

#include <nv/host/component_registry.hpp>
#include <nv/host/scene_reader.hpp>
#include <nv/windows/component.hpp>

#include <cstdint>
#include <span>

#if defined(_WIN32)

#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <algorithm>
#include <cmath>
#include <string>
#include <utility>

#endif

namespace nv::win_child {

/// Portable entry-map helpers shared by `WinNativeViewComponent` leaves.
template <class Map>
inline void mount_entries(Map& entries, std::span<host::MountItem<nv::win::WinNativeViewHandle>> items) {
  for (auto& it : items) {
    entries[it.id];
    *it.handle = nv::win::WinNativeViewHandle{nullptr};
  }
}

template <class Map, class Owner>
inline void erase_entry(Map& entries, uint32_t id, Owner& owner) {
  const auto it = entries.find(id);
  if (it == entries.end()) return;
#if defined(_WIN32)
  owner.destroy_hwnd(it->second);
#else
  (void)owner;
#endif
  entries.erase(it);
}

template <class Map>
[[nodiscard]] inline auto state_for_node(const Map& entries, uint32_t node_id) noexcept
    -> const decltype(entries.begin()->second.state)* {
  const auto it = entries.find(node_id);
  return it != entries.end() ? &it->second.state : nullptr;
}

#if defined(_WIN32)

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

template <class Map>
[[nodiscard]] inline HWND hwnd_for_node(const Map& entries, uint32_t node_id) noexcept {
  const auto it = entries.find(node_id);
  return it != entries.end() ? it->second.hwnd : nullptr;
}

template <class Map, class HwndMap, class Owner>
inline void clear_entries(bool& busy, Map& entries, HwndMap& by_hwnd, Owner& owner) noexcept {
  const BusyGuard guard(busy);
  for (auto& [id, e] : entries) owner.destroy_hwnd(e);
  by_hwnd.clear();
  entries.clear();
}

template <class Map, class HwndMap, class Owner>
inline void detach_children(bool& busy, Map& entries, HwndMap& by_hwnd, HWND& parent, void (*&on_tab)(void*, bool),
                            void*& window_user, Owner& owner) noexcept {
  const BusyGuard guard(busy);
  for (auto& [id, e] : entries) owner.destroy_hwnd(e);
  by_hwnd.clear();
  parent = nullptr;
  on_tab = nullptr;
  window_user = nullptr;
}

template <class Host, class Map>
inline bool handle_click_a11y(Host* host, const Map& entries, uint32_t node_id,
                              const nv::win::WinNativeA11yAction& action) {
  if (host == nullptr) return false;
  const auto it = entries.find(node_id);
  if (it == entries.end()) return false;
  if (action.kind == nv::win::WinA11yActionKind::Click) {
    if (!it->second.state.effective_disabled()) {
      (void)host->simulate_press(node_id);
    }
    return true;
  }
  return false;
}

template <class Host, class HwndMap, class Map>
inline bool handle_bn_clicked(Host* host, bool busy, const HwndMap& by_hwnd, const Map& entries, WPARAM wparam,
                              LPARAM lparam) {
  const auto control = reinterpret_cast<HWND>(lparam);
  const auto hit = control != nullptr ? by_hwnd.find(control) : by_hwnd.end();
  const uint32_t id = hit != by_hwnd.end() ? hit->second : 0u;
  if (id == 0u || host == nullptr) return false;
  if (busy) return true;
  if (HIWORD(wparam) != BN_CLICKED) return false;
  const auto it = entries.find(id);
  if (it == entries.end() || it->second.state.effective_disabled()) return true;
  (void)host->simulate_press(id);
  return true;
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

#endif  // defined(_WIN32)

}  // namespace nv::win_child
