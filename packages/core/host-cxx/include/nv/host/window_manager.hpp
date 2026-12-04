// Thin move-only C++20 RAII wrapper over the single-source `nv_wm_*` C ABI
// (`packages/core/runtime/src/wm_c_api/`), consumed by `macos-shell`, `windows-shell`,
// `gtk-shell`, and `qt-shell` so zero hosts duplicate window-graph / modal / cascade-close /
// flyout-placement / toggle-debounce policy (`[INV:window-manager-single-source]`).
#pragma once

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <limits>
#include <optional>
#include <span>
#include <string_view>
#include <utility>
#include <vector>

#include "window_manager_abi.h"

namespace nv::host {

struct FlyoutPlacementResult {
  NvWmRect rect{};
  uint8_t resolved_edge = 0;
  bool flipped = false;
};

[[nodiscard]] inline FlyoutPlacementResult compute_flyout_rect(
    NvWmRect anchor,
    float content_width,
    float content_height,
    NvWmRect work_area,
    uint8_t preferred_edge,
    uint8_t bar_edge,
    float anchor_gap,
    float clamp_margin) noexcept {
  FlyoutPlacementResult out{};
  uint8_t flipped = 0;
  nv_wm_compute_flyout_rect(
      anchor,
      content_width,
      content_height,
      work_area,
      preferred_edge,
      bar_edge,
      anchor_gap,
      clamp_margin,
      &out.rect,
      &out.resolved_edge,
      &flipped);
  out.flipped = flipped != 0;
  return out;
}

[[nodiscard]] inline NvWmRect snap_rect_to_scale(
    NvWmRect rect,
    NvWmRect work_area,
    float scale_factor) noexcept {
  NvWmRect out{};
  if (nv_wm_snap_rect_to_scale(rect, work_area, scale_factor, &out) == 0) {
    return rect;
  }
  return out;
}

class ToggleDebounce {
 public:
  /// `window_ms == 0` uses the runtime default (`DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS`).
  explicit ToggleDebounce(uint64_t window_ms = 0) noexcept {
    nv_wm_toggle_debounce_init(&raw_, window_ms);
  }

  void record_dismissal(uint64_t now_ns, std::optional<NvWmRect> anchor = std::nullopt) noexcept {
    nv_wm_toggle_debounce_record(
        &raw_,
        now_ns,
        anchor.has_value() ? 1u : 0u,
        anchor.value_or(NvWmRect{}));
  }

  [[nodiscard]] bool should_suppress_reopen(
      uint64_t now_ns,
      std::optional<std::pair<float, float>> point = std::nullopt,
      bool consume = true) noexcept {
    return nv_wm_toggle_debounce_should_suppress(
               &raw_,
               now_ns,
               point.has_value() ? 1u : 0u,
               point ? point->first : 0.0f,
               point ? point->second : 0.0f,
               consume ? 1u : 0u) != 0;
  }

  void clear() noexcept { nv_wm_toggle_debounce_clear(&raw_); }

  [[nodiscard]] const NvWmToggleDebounce& raw() const noexcept { return raw_; }

 private:
  NvWmToggleDebounce raw_{};
};

class WindowManagerHost {
 public:
  WindowManagerHost() noexcept : handle_(nv_wm_create()) {}

  ~WindowManagerHost() noexcept { reset(); }

  WindowManagerHost(const WindowManagerHost&) = delete;
  WindowManagerHost& operator=(const WindowManagerHost&) = delete;

  WindowManagerHost(WindowManagerHost&& other) noexcept : handle_(other.handle_) {
    other.handle_ = nullptr;
  }

  WindowManagerHost& operator=(WindowManagerHost&& other) noexcept {
    if (this != &other) {
      reset();
      handle_ = other.handle_;
      other.handle_ = nullptr;
    }
    return *this;
  }

  void reset() noexcept {
    if (handle_ != nullptr) {
      nv_wm_destroy(handle_);
      handle_ = nullptr;
    }
  }

  [[nodiscard]] bool valid() const noexcept { return handle_ != nullptr; }
  [[nodiscard]] NvWindowManager* raw() const noexcept { return handle_; }

  int32_t set_presence(uint8_t presence) noexcept {
    return nv_wm_set_presence(handle_, presence);
  }

  [[nodiscard]] uint8_t effective_presence() const noexcept {
    return nv_wm_effective_presence(handle_);
  }

  [[nodiscard]] bool should_exit_on_last_window_closed() const noexcept {
    return nv_wm_should_exit_on_last_window_closed(handle_) != 0;
  }

  int32_t open_window(
      uint32_t surface_id,
      const NvWmOpenDesc& desc,
      std::string_view title = {}) noexcept {
    return nv_wm_open_window(
        handle_,
        surface_id,
        &desc,
        reinterpret_cast<const uint8_t*>(title.data()),
        title.size());
  }

  int32_t close_window(uint32_t surface_id, std::vector<uint32_t>& closed_ids) {
    closed_ids.resize(open_count() + 16);
    size_t count = 0;
    const int32_t rc =
        nv_wm_close_window(handle_, surface_id, closed_ids.data(), closed_ids.size(), &count);
    closed_ids.resize(count <= closed_ids.size() ? count : closed_ids.size());
    return rc;
  }

  int32_t request_close(uint32_t surface_id, bool& emitted) noexcept {
    uint8_t raw_emitted = 0;
    const int32_t rc = nv_wm_request_close(handle_, surface_id, &raw_emitted);
    emitted = raw_emitted != 0;
    return rc;
  }

  int32_t respond_close_request(
      uint32_t surface_id,
      bool allow,
      std::vector<uint32_t>& closed_ids) {
    closed_ids.resize(open_count() + 16);
    size_t count = 0;
    const int32_t rc = nv_wm_respond_close_request(
        handle_,
        surface_id,
        allow ? 1u : 0u,
        closed_ids.data(),
        closed_ids.size(),
        &count);
    closed_ids.resize(count <= closed_ids.size() ? count : closed_ids.size());
    return rc;
  }

  int32_t focus_window(uint32_t surface_id, uint32_t* modal_blocker = nullptr) noexcept {
    return nv_wm_focus_window(handle_, surface_id, modal_blocker);
  }

  [[nodiscard]] uint32_t active_modal_blocker(uint32_t surface_id) const noexcept {
    return nv_wm_active_modal_blocker(handle_, surface_id);
  }

  int32_t set_bounds(uint32_t surface_id, NvWmRect rect, float scale = 1.0f) noexcept {
    return nv_wm_set_bounds(handle_, surface_id, rect, scale);
  }

  int32_t set_title(uint32_t surface_id, std::string_view title) noexcept {
    return nv_wm_set_title(
        handle_,
        surface_id,
        reinterpret_cast<const uint8_t*>(title.data()),
        title.size());
  }

  int32_t set_scene_state(uint32_t surface_id, uint8_t state) noexcept {
    return nv_wm_set_scene_state(handle_, surface_id, state);
  }

  [[nodiscard]] uint32_t focused_window() const noexcept { return nv_wm_focused_window(handle_); }
  [[nodiscard]] uint32_t primary_window() const noexcept { return nv_wm_primary_window(handle_); }
  [[nodiscard]] size_t open_count() const noexcept { return nv_wm_open_count(handle_); }
  [[nodiscard]] size_t visible_count() const noexcept { return nv_wm_visible_count(handle_); }

  [[nodiscard]] size_t pending_event_count() const noexcept {
    size_t count = 0;
    nv_wm_drain_events(handle_, nullptr, 0, &count);
    return count;
  }

  int32_t drain_events(std::span<NvWmEvent> buf, size_t& out_count) noexcept {
    return nv_wm_drain_events(handle_, buf.data(), buf.size(), &out_count);
  }

  /// Drains and discards all queued `WindowManager` lifecycle events with zero heap allocation
  /// so long-running hosts that emit Direct-FFI events directly never leak `WindowManager::events`.
  void drain_discard() noexcept {
    NvWmEvent buf[32]{};
    size_t count = 0u;
    while (nv_wm_drain_events(handle_, buf, 32u, &count) == NV_WM_OK && count == 32u) {
    }
  }

  /// Runs single-source `request_close` + host veto predicate + `respond_close_request`.
  /// Returns `true` when the close was allowed (filling `closed_ids` bottom-up).
  template <class VetoFn>
  bool request_close_with_veto(
      uint32_t surface_id,
      const VetoFn& allow_fn,
      std::vector<uint32_t>& closed_ids) {
    closed_ids.clear();
    bool emitted = false;
    if (request_close(surface_id, emitted) != NV_WM_OK) {
      return false;
    }
    const bool allow = !allow_fn || allow_fn(surface_id);
    if (respond_close_request(surface_id, allow, closed_ids) != NV_WM_OK) {
      closed_ids.clear();
      return false;
    }
    return allow;
  }

  template <class VetoFn, class TeardownFn>
  bool request_close_and_teardown(uint32_t surface_id, const VetoFn& allow_fn, TeardownFn&& teardown) {
    std::vector<uint32_t> closed_ids;
    if (!request_close_with_veto(surface_id, allow_fn, closed_ids)) return false;
    teardown(closed_ids);
    return true;
  }

  template <class TeardownFn>
  bool close_and_teardown(uint32_t surface_id, TeardownFn&& teardown) {
    std::vector<uint32_t> closed_ids;
    if (close_window(surface_id, closed_ids) != NV_WM_OK) return false;
    teardown(closed_ids);
    return true;
  }

 private:
  NvWindowManager* handle_ = nullptr;
};

/// Collects all keys from a `surface_id`-keyed host entry map in sorted order.
template <class Map>
[[nodiscard]] inline std::vector<uint32_t> sorted_surface_ids(const Map& entries) {
  std::vector<uint32_t> ids;
  ids.reserve(entries.size());
  for (const auto& [sid, _] : entries) {
    ids.push_back(sid);
  }
  return ids;
}

/// Looks up `&entry.spec` for `surface_id` in a host WindowManager entry map.
template <class Map>
[[nodiscard]] inline auto find_surface_spec(const Map& entries, uint32_t surface_id) noexcept
    -> const decltype(entries.begin()->second.spec)* {
  const auto it = entries.find(surface_id);
  return it != entries.end() ? &it->second.spec : nullptr;
}

/// Closes every remaining surface in `entries` via `close_fn(surface_id)`.
template <class Map, class CloseFn>
inline void close_all_surfaces(const Map& entries, CloseFn&& close_fn) {
  const auto ids = sorted_surface_ids(entries);
  for (uint32_t sid : ids) {
    if (entries.contains(sid)) (void)close_fn(sid);
  }
}

}  // namespace nv::host
