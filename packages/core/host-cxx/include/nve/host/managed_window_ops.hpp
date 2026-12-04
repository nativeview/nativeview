// Shared C++20 managed-window operations over `nve::host::WindowManagerHost` +
// `nve::host::ToggleDebounce` (module-free: optional flyout placement hooks are injected by host
// shells wiring `app-scene`).
#pragma once

#include <nve/host/clock.hpp>
#include <nve/host/runtime_session.hpp>
#include <nve/host/window_manager.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <functional>
#include <map>
#include <optional>
#include <string_view>
#include <utility>
#include <vector>

namespace nve::host {

/// Unified window creation spec shared by GTK, Win32, and Qt backends (preserving C++20 designated
/// initializer field order across all three backends).
template <class TitleStr>
struct ManagedWindowSpec {
  uint32_t surface_id{1};
  TitleStr title{};
  int x{0};
  int y{0};
  int width{640};
  int height{420};
  uint32_t parent_surface_id{0};
  bool modal{false};
  bool always_on_top{false};
  bool cascade_close{false};
  bool borderless_flyout{false};
  bool tool_window{false};
  bool transient_dismiss{false};
  bool hibernate_on_dismiss{false};
  bool intrinsic_sizing{false};
  uint8_t material{0u};
  uint8_t preferred_edge{0u};
  float min_width{0.0f};
  float min_height{0.0f};
  float max_width{0.0f};
  float max_height{0.0f};
  std::optional<NveWmRect> anchor_rect{};
};

/// Optional host-shell hooks injected into `ManagedWindowManagerBase` when `app-scene` manages
/// multi-monitor display work areas and anchored flyout repositioning.
struct FlyoutPlacementHooks {
  std::function<NveWmRect(uint32_t surface_id)> work_area_for_surface;
  std::function<std::optional<NveWmRect>(uint32_t surface_id, float width, float height)>
      reposition_intrinsic_flyout;
  float anchor_gap_px{0.0f};
  float screen_margin_px{0.0f};
};

/// Translates any backend window spec (with standard geometry/role fields) into `NveWmOpenDesc`.
template <class Spec>
[[nodiscard]] inline NveWmOpenDesc build_wm_open_desc(
    const Spec& s, bool is_first_primary, bool floating_panel = false,
    bool always_on_top = false, uint8_t material = 0u, uint8_t preferred_edge = 0u) noexcept {
  NveWmOpenDesc d{};
  d.parent_surface_id = s.parent_surface_id;
  d.modal = s.modal ? 1u : 0u;
  d.always_on_top = always_on_top ? 1u : 0u;
  d.bounds = NveWmRect{static_cast<float>(s.x), static_cast<float>(s.y),
                       static_cast<float>(s.width), static_cast<float>(s.height)};
  d.material = material;
  d.dismiss = s.transient_dismiss ? 1u : 0u;
  d.sizing = s.intrinsic_sizing ? 2u : 1u;
  if (s.min_width > 0.0f && s.min_height > 0.0f) {
    d.has_min_size = 1u;
    d.min_width = s.min_width;
    d.min_height = s.min_height;
  }
  if (s.max_width > 0.0f && s.max_height > 0.0f) {
    d.has_max_size = 1u;
    d.max_width = s.max_width;
    d.max_height = s.max_height;
  }
  if (s.borderless_flyout) {
    d.presentation_kind = NVE_WM_PRES_ANCHORED_FLYOUT;
    d.anchor_kind = NVE_WM_ANCHOR_SCREEN_RECT;
    d.preferred_edge = preferred_edge;
    d.chrome = 1u;
    d.anchor_rect = s.anchor_rect.value_or(d.bounds);
    d.has_anchor_rect = 1u;
  } else if (s.modal) {
    d.presentation_kind = NVE_WM_PRES_SECONDARY;
  } else if ((s.parent_surface_id != 0u && s.cascade_close) || floating_panel) {
    d.presentation_kind = NVE_WM_PRES_FLOATING_PANEL;
  } else {
    d.presentation_kind = (s.parent_surface_id == 0u && is_first_primary)
                              ? NVE_WM_PRES_PRIMARY
                              : NVE_WM_PRES_SECONDARY;
  }
  return d;
}

/// Measures a surface's ideal intrinsic flyout size via `NVE_IFACE_LAYOUT` (`measure_surface`),
/// clamped to `[min, max]` and `work_area`.
template <class SessionLike, class Spec>
[[nodiscard]] inline std::pair<int, int> measure_intrinsic_flyout_px(
    SessionLike& session, const Spec& spec, NveWmRect work_area) noexcept {
  const float fb_w = static_cast<float>(spec.width);
  const float fb_h = static_cast<float>(spec.height);
  const float aw = (std::isfinite(work_area.width) && work_area.width > 0.0f) ? work_area.width : fb_w;
  const float ah = (std::isfinite(work_area.height) && work_area.height > 0.0f) ? work_area.height : fb_h;
  const float hi_w = (std::isfinite(spec.max_width) && spec.max_width > 0.0f) ? std::min(spec.max_width, aw) : aw;
  const float hi_h = (std::isfinite(spec.max_height) && spec.max_height > 0.0f) ? std::min(spec.max_height, ah) : ah;
  const float lo_w = (std::isfinite(spec.min_width) && spec.min_width > 0.0f) ? std::min(spec.min_width, hi_w) : 1.0f;
  const float lo_h = (std::isfinite(spec.min_height) && spec.min_height > 0.0f) ? std::min(spec.min_height, hi_h) : 1.0f;
  NveSurfaceMeasure m{};
  float w = fb_w;
  float h = fb_h;
  if (session.measure_surface(NveSizeConstraints{.min_w = lo_w, .min_h = lo_h, .max_w = hi_w, .max_h = hi_h},
                              NVE_MEASURE_FLAG_DRY_RUN | NVE_MEASURE_FLAG_IDEAL, &m) == NVE_RUNTIME_OK) {
    if (std::isfinite(m.width) && m.width > 0.0f) w = m.width;
    if (std::isfinite(m.height) && m.height > 0.0f) h = m.height;
  }
  return {std::max(1, static_cast<int>(std::lround(std::clamp(w, lo_w, hi_w)))),
          std::max(1, static_cast<int>(std::lround(std::clamp(h, lo_h, hi_h))))};
}

/// Shared `focus_window` over a backend window map with optional `wm` sync + draining.
template <class Map, class NativeFocusFn>
inline bool focus_managed(
    WindowManagerHost& wm, Map& entries, uint32_t sid, bool sync_wm,
    NativeFocusFn&& native_focus) {
  auto it = entries.find(sid);
  if (it == entries.end()) return false;
  if (sync_wm) {
    if (wm.focus_window(sid) != NVE_WM_OK) return false;
    wm.drain_discard();
  }
  native_focus(it->second);
  return true;
}

/// Shared `set_title` over a backend window map with optional `wm` sync + draining.
template <class Map, class NativeTitleFn>
inline bool set_title_managed(
    WindowManagerHost& wm, Map& entries, uint32_t sid, std::string_view title_utf8,
    bool sync_wm, NativeTitleFn&& apply_title) {
  auto it = entries.find(sid);
  if (it == entries.end()) return false;
  if (sync_wm) {
    if (wm.set_title(sid, title_utf8) != NVE_WM_OK) return false;
    wm.drain_discard();
  }
  return apply_title(it->second);
}

/// Shared `set_bounds` over a backend window map with optional `wm` sync + draining.
template <class Map, class NativeBoundsFn>
inline bool set_bounds_managed(
    WindowManagerHost& wm, Map& entries, uint32_t sid,
    int x, int y, int width, int height, bool sync_wm, NativeBoundsFn&& apply_bounds) {
  auto it = entries.find(sid);
  if (it == entries.end() || width <= 0 || height <= 0) return false;
  if (sync_wm) {
    const NveWmRect rect{static_cast<float>(x), static_cast<float>(y),
                         static_cast<float>(width), static_cast<float>(height)};
    if (wm.set_bounds(sid, rect, 1.0f) != NVE_WM_OK) return false;
    wm.drain_discard();
  }
  it->second.spec.x = x;
  it->second.spec.y = y;
  it->second.spec.width = width;
  it->second.spec.height = height;
  apply_bounds(it->second);
  return true;
}

/// Shared `request_close` with optional OS-close veto delegation + event draining.
template <class OsCloseFn, class VetoFn, class TeardownFn>
inline bool request_close_managed(
    WindowManagerHost& wm, uint32_t surface_id,
    const OsCloseFn& os_close_handler, const VetoFn& should_close, TeardownFn&& teardown) {
  if (os_close_handler && os_close_handler(surface_id)) return false;
  const bool closed = wm.request_close_and_teardown(surface_id, should_close, teardown);
  wm.drain_discard();
  return closed;
}

/// Shared force-close + event draining.
template <class TeardownFn>
inline bool close_managed(
    WindowManagerHost& wm, uint32_t surface_id, TeardownFn&& teardown) {
  const bool closed = wm.close_and_teardown(surface_id, teardown);
  wm.drain_discard();
  return closed;
}

/// Shared transient-flyout deactivation: delegates to an injected handler when bound, else updates
/// `ToggleDebounce`, notifies `on_dismissed`, and hibernates or closes the surface.
template <class Map, class DismissHandlerFn, class DismissedCb, class HibFn, class CloseFn>
inline void handle_transient_deactivate_managed(
    Map& entries, ToggleDebounce& debounce, uint32_t sid,
    const DismissHandlerFn& dismiss_handler, const DismissedCb& on_dismissed,
    HibFn&& hibernate_fn, CloseFn&& close_fn) {
  auto it = entries.find(sid);
  if (it == entries.end() || !it->second.spec.transient_dismiss || it->second.hibernated) return;
  if (dismiss_handler && dismiss_handler(sid)) return;
  debounce.record_dismissal(steady_now_us() * 1000u, it->second.spec.anchor_rect);
  const bool hib = it->second.spec.hibernate_on_dismiss;
  if (on_dismissed) on_dismissed(sid);
  if (hib) {
    (void)hibernate_fn(sid);
  } else {
    (void)close_fn(sid);
  }
}

/// Shared hibernation transition over a backend window map.
template <class Map, class NativeHideFn>
inline bool hibernate_managed(
    WindowManagerHost& wm, Map& entries, uint32_t sid, bool sync_wm,
    NativeHideFn&& native_hide) {
  auto it = entries.find(sid);
  if (it == entries.end() || it->second.headless_controller) return false;
  if (it->second.hibernated) return true;
  if (sync_wm) {
    if (wm.set_scene_state(sid, 4u /* Hibernated */) != NVE_WM_OK) return false;
    wm.drain_discard();
  }
  it->second.hibernated = true;
  native_hide(it->second);
  return true;
}

/// Shared show / wake transition over a backend window map.
template <class Map, class ApplyBoundsFn, class NativeShowFn>
inline bool show_managed(
    WindowManagerHost& wm, Map& entries, uint32_t sid,
    std::optional<NveWmRect> bounds, bool sync_wm,
    ApplyBoundsFn&& apply_bounds, NativeShowFn&& native_show) {
  auto it = entries.find(sid);
  if (it == entries.end() || it->second.headless_controller) return false;
  if (bounds.has_value()) apply_bounds(*bounds, sync_wm);
  if (it->second.hibernated) {
    if (sync_wm) {
      (void)wm.set_scene_state(sid, 0u /* Normal */);
      wm.drain_discard();
    }
    it->second.hibernated = false;
  }
  native_show(it->second);
  return true;
}

/// Shared intrinsic flyout measurement + bottom/non-primary re-anchoring.
template <class Map, class SessionFn, class ApplyBoundsFn>
inline bool measure_and_resize_managed_flyout(
    Map& entries, uint32_t sid, NveWmRect work_area, const FlyoutPlacementHooks* hooks,
    SessionFn&& get_session, ApplyBoundsFn&& apply_bounds) {
  auto it = entries.find(sid);
  if (it == entries.end()) return false;
  auto* session = get_session(it->second);
  if (session == nullptr) return false;
  const NveWmRect eff_work =
      (hooks != nullptr && hooks->work_area_for_surface)
          ? hooks->work_area_for_surface(sid)
          : work_area;
  const auto [w, h] = measure_intrinsic_flyout_px(*session, it->second.spec, eff_work);
  if (hooks != nullptr && hooks->reposition_intrinsic_flyout) {
    if (const auto placed = hooks->reposition_intrinsic_flyout(
            sid, static_cast<float>(w), static_cast<float>(h));
        placed.has_value()) {
      return apply_bounds(
          static_cast<int>(std::lround(placed->x)),
          static_cast<int>(std::lround(placed->y)),
          std::max(1, static_cast<int>(std::lround(placed->width))),
          std::max(1, static_cast<int>(std::lround(placed->height))),
          false);
    }
  }
  int next_x = it->second.spec.x;
  int next_y = it->second.spec.y;
  if (it->second.spec.borderless_flyout && it->second.spec.anchor_rect.has_value()) {
    const float gap = hooks != nullptr ? hooks->anchor_gap_px : 0.0f;
    const float margin = hooks != nullptr ? hooks->screen_margin_px : 0.0f;
    const auto placed = compute_flyout_rect(
        *it->second.spec.anchor_rect, static_cast<float>(w), static_cast<float>(h), eff_work,
        it->second.spec.preferred_edge, 0u, gap, margin);
    next_x = static_cast<int>(std::lround(placed.rect.x));
    next_y = static_cast<int>(std::lround(placed.rect.y));
  }
  return apply_bounds(next_x, next_y, w, h, true);
}

/// Shared CRTP base implementing the single `WindowManagerHost` + `ToggleDebounce` + `entries_`
/// lifecycle operations across GTK4, Win32, and Qt backends.
template <class Derived, class Entry, class Spec>
class ManagedWindowManagerBase {
 public:
  using CloseVetoCallback = std::function<bool(uint32_t)>;
  using WindowClosedCallback = std::function<void(uint32_t)>;
  using AllWindowsClosedCallback = std::function<void()>;
  using FlyoutDismissedCallback = std::function<void(uint32_t)>;
  using OsCloseHandler = std::function<bool(uint32_t)>;
  using TransientDismissHandler = std::function<bool(uint32_t)>;

  void set_presence(uint8_t presence) noexcept {
    (void)wm_.set_presence(presence);
    wm_.drain_discard();
  }
  [[nodiscard]] uint8_t effective_presence() const noexcept { return wm_.effective_presence(); }
  [[nodiscard]] bool should_exit_on_last_window_closed() const noexcept {
    return wm_.should_exit_on_last_window_closed();
  }
  [[nodiscard]] ToggleDebounce& toggle_debounce() noexcept { return toggle_debounce_; }
  [[nodiscard]] WindowManagerHost& wm() noexcept { return wm_; }
  [[nodiscard]] const Spec* spec_for_surface(uint32_t surface_id) const noexcept {
    return find_surface_spec(entries_, surface_id);
  }
  [[nodiscard]] uint32_t active_modal_blocker(uint32_t surface_id) const noexcept {
    return wm_.active_modal_blocker(surface_id);
  }
  [[nodiscard]] size_t window_count() const noexcept { return entries_.size(); }
  [[nodiscard]] size_t visible_window_count() const noexcept { return wm_.visible_count(); }
  [[nodiscard]] uint32_t focused_surface_id() const noexcept { return wm_.focused_window(); }
  [[nodiscard]] std::vector<uint32_t> active_surface_ids() const {
    return sorted_surface_ids(entries_);
  }

  bool hibernate_window(uint32_t surface_id, bool sync_wm = true) {
    return hibernate_managed(wm_, entries_, surface_id, sync_wm,
                             [this](Entry& e) { derived().native_hibernate(e); });
  }
  bool show_window(uint32_t surface_id, std::optional<NveWmRect> bounds = std::nullopt,
                   bool sync_wm = true) {
    return show_managed(
        wm_, entries_, surface_id, bounds, sync_wm,
        [this, surface_id](NveWmRect b, bool sync) {
          (void)derived().apply_managed_bounds(
              surface_id, static_cast<int>(std::lround(b.x)), static_cast<int>(std::lround(b.y)),
              std::max(1, static_cast<int>(std::lround(b.width))),
              std::max(1, static_cast<int>(std::lround(b.height))), sync);
        },
        [this](Entry& e) { derived().native_show(e); });
  }
  bool measure_and_resize_flyout(uint32_t surface_id, NveWmRect work_area,
                                 const FlyoutPlacementHooks* hooks = nullptr) {
    const FlyoutPlacementHooks* eff_hooks = hooks != nullptr ? hooks : &flyout_placement_hooks_;
    return measure_and_resize_managed_flyout(
        entries_, surface_id, work_area, eff_hooks,
        [this](Entry& e) { return derived().session_for_entry(e); },
        [this, surface_id](int x, int y, int w, int h, bool sync) {
          return derived().apply_managed_bounds(surface_id, x, y, w, h, sync);
        });
  }
  bool focus_window(uint32_t surface_id, bool sync_wm = true) {
    return focus_managed(wm_, entries_, surface_id, sync_wm,
                         [this](Entry& e) { derived().native_focus(e); });
  }
  bool set_title(uint32_t surface_id, std::string_view title, bool sync_wm = true) {
    return set_title_managed(wm_, entries_, surface_id, title, sync_wm,
                             [this, title](Entry& e) { return derived().native_set_title(e, title); });
  }
  void teardown_managed_surface(uint32_t surface_id) {
    derived().teardown_closed_ids({surface_id}, false);
  }
  bool request_close(uint32_t surface_id) {
    return request_close_managed(
        wm_, surface_id, os_close_handler_, should_close_,
        [this](const auto& ids) { derived().teardown_closed_ids(ids, true); });
  }
  bool close_window(uint32_t surface_id) {
    return close_managed(wm_, surface_id,
                         [this](const auto& ids) { derived().teardown_closed_ids(ids, true); });
  }
  void close_all() {
    close_all_surfaces(entries_, [this](uint32_t sid) { return close_window(sid); });
  }

  void set_should_close_callback(CloseVetoCallback cb) { should_close_ = std::move(cb); }
  void set_on_window_closed_callback(WindowClosedCallback cb) { on_window_closed_ = std::move(cb); }
  void set_on_all_windows_closed_callback(AllWindowsClosedCallback cb) {
    on_all_closed_ = std::move(cb);
  }
  void set_on_flyout_dismissed_callback(FlyoutDismissedCallback cb) {
    on_flyout_dismissed_ = std::move(cb);
  }
  void set_os_close_handler(OsCloseHandler cb) { os_close_handler_ = std::move(cb); }
  void set_transient_dismiss_handler(TransientDismissHandler cb) {
    transient_dismiss_handler_ = std::move(cb);
  }
  void set_flyout_placement_hooks(FlyoutPlacementHooks hooks) {
    flyout_placement_hooks_ = std::move(hooks);
  }

 protected:
  Derived& derived() noexcept { return static_cast<Derived&>(*this); }
  const Derived& derived() const noexcept { return static_cast<const Derived&>(*this); }

  bool begin_headless_controller_wm(uint32_t surface_id, bool sync_wm) {
    if (surface_id == 0u || entries_.contains(surface_id)) return false;
    if (sync_wm) {
      NveWmOpenDesc desc{};
      desc.presentation_kind = NVE_WM_PRES_HEADLESS;
      if (wm_.open_window(surface_id, desc, "controller") != NVE_WM_OK) return false;
      wm_.drain_discard();
    }
    return true;
  }

  void rollback_wm_open(uint32_t surface_id) {
    std::vector<uint32_t> tmp;
    (void)wm_.close_window(surface_id, tmp);
    wm_.drain_discard();
  }

  void handle_transient_deactivate(uint32_t surface_id) {
    handle_transient_deactivate_managed(
        entries_, toggle_debounce_, surface_id, transient_dismiss_handler_, on_flyout_dismissed_,
        [this](uint32_t id) { return hibernate_window(id); },
        [this](uint32_t id) { return close_window(id); });
  }

  WindowManagerHost wm_;
  ToggleDebounce toggle_debounce_;
  std::map<uint32_t, Entry> entries_;
  CloseVetoCallback should_close_;
  WindowClosedCallback on_window_closed_;
  AllWindowsClosedCallback on_all_closed_;
  FlyoutDismissedCallback on_flyout_dismissed_;
  OsCloseHandler os_close_handler_;
  TransientDismissHandler transient_dismiss_handler_;
  FlyoutPlacementHooks flyout_placement_hooks_;
};

}  // namespace nve::host
