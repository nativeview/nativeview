// Shared C++20 ingress validation, single-source `WindowManagerHost` (`nve_wm_*`),
// `ToggleDebounce`, `compute_flyout_rect`, UI-thread callback marshaling, and thread-safe
// event-sink controller for `packages/modules/app-scene` native leaves (`windows/`, `gtk/`, `qt/`).
#pragma once

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <functional>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

#include "app_scene_validation.hpp"

#include <nve/host/clock.hpp>

namespace nve::app_scene {

/// Platform-agnostic `HybridAppSceneHost` controller shared by Windows, GTK4, and Qt 6 leaves.
/// Supports binding a shell's single shared `WindowManagerHost` + `ToggleDebounce` so zero hosts
/// run duplicate window-graph / toggle-debounce state machines.
class AppSceneHostBase : public nve::hybrid::HybridAppSceneHost {
 public:
  explicit AppSceneHostBase(NveDirectEventSink sink = {nullptr, nullptr})
      : sink_(std::make_shared<AppSceneSinkGuard>(sink)),
        owned_debounce_(nve_app_scene_tray_toggle_debounce_ms()) {}

  ~AppSceneHostBase() override { shutdown(); }

  /// Binds a shell's single-source `WindowManagerHost` and `ToggleDebounce` (pass `nullptr` to
  /// revert to the internal standalone instances). Caller must ensure bound objects outlive hooks.
  void bind_window_manager(nve::host::WindowManagerHost* wm,
                           nve::host::ToggleDebounce* debounce) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    wm_ptr_ = wm != nullptr ? wm : &owned_wm_;
    debounce_ptr_ = debounce != nullptr ? debounce : &owned_debounce_;
  }

  void set_event_sink(NveDirectEventSink sink) noexcept {
    sink_->set_sink(sink);
    if (sink.emit_fn != nullptr) push_retained_snapshots();
  }

  void set_target_surface(NveSurfaceToken token) noexcept { sink_->set_target_surface(token); }

  void set_callbacks(SceneHostCallbacks callbacks) {
    std::lock_guard<std::mutex> lock(mu_);
    callbacks_ = std::move(callbacks);
  }

  void shutdown() noexcept { sink_->invalidate(); }

  /// Registers a pre-existing surface (e.g. `SurfaceId(1)` controller or primary window).
  /// Pass `open_in_wm = false` when the bound shell WM already opened `surface_id` in `wm()`.
  bool register_existing_surface(uint32_t surface_id, std::string surface_key,
                                 const NveWmOpenDesc& desc, std::string_view title = {},
                                 bool singleton = true, bool hibernate_on_dismiss = false,
                                 nve::hybrid::SurfaceRole role = nve::hybrid::SurfaceRole::Primary,
                                 bool close_veto = false, bool open_in_wm = true) {
    std::lock_guard<std::mutex> lock(mu_);
    if (open_in_wm) {
      if (wm().open_window(surface_id, desc, title) != NVE_WM_OK) return false;
      wm().drain_discard();
    }
    SurfaceRecord rec{};
    rec.key = std::move(surface_key);
    rec.singleton = singleton;
    rec.hibernate_on_dismiss = hibernate_on_dismiss;
    rec.close_veto = close_veto;
    rec.role = role;
    rec.bounds = detail::from_wm_rect(desc.bounds);
    rec.state = static_cast<nve::hybrid::SceneState>(desc.state);
    if (singleton && !rec.key.empty()) singletons_[rec.key] = surface_id;
    surfaces_.insert_or_assign(surface_id, std::move(rec));
    if (next_surface_id_ <= surface_id) next_surface_id_ = surface_id + 1u;
    return true;
  }

  /// Registers Surface 1 (`controller` for Accessory/Adaptive, `main` for Standard).
  void register_root_surface(uint8_t presence, int width, int height, std::string_view title,
                             bool open_in_wm = false, bool close_veto = false) {
    NveWmOpenDesc desc{};
    const bool headless = (presence == 2u || presence == 3u);
    desc.presentation_kind = headless ? NVE_WM_PRES_HEADLESS : NVE_WM_PRES_PRIMARY;
    if (!headless) {
      desc.bounds = NveWmRect{0.0f, 0.0f, static_cast<float>(width), static_cast<float>(height)};
    }
    (void)register_existing_surface(
        1u, headless ? "controller" : "main", desc, headless ? "controller" : title, true, false,
        nve::hybrid::SurfaceRole::Primary, close_veto, open_in_wm);
  }

  /// Handles an OS window close button (`WM_CLOSE` / GTK `close-request` / Qt `QEvent::Close`).
  /// Returns `true` if `AppScene` took ownership (hibernated or emitted `CloseRequested` awaiting
  /// `respondCloseRequest`), or `false` to let the shell close immediately.
  bool handle_os_close_request(uint32_t surface_id) {
    std::function<void(uint32_t)> hibernate_cb;
    bool did_hibernate = false;
    bool emitted_close_req = false;
    bool handled = false;
    const bool has_sink = sink_->has_sink();
    {
      std::lock_guard<std::mutex> lock(mu_);
      auto it = surfaces_.find(surface_id);
      if (it == surfaces_.end()) return false;
      if (it->second.hibernate_on_dismiss) {
        handled = true;
        if (it->second.state != nve::hybrid::SceneState::Hibernated) {
          if (wm().set_scene_state(surface_id, static_cast<uint8_t>(nve::hybrid::SceneState::Hibernated)) == NVE_WM_OK) {
            wm().drain_discard();
            it->second.state = nve::hybrid::SceneState::Hibernated;
            did_hibernate = true;
            hibernate_cb = callbacks_.on_hibernate_surface;
          }
        }
      } else if (it->second.close_veto && has_sink) {
        if (wm().request_close(surface_id, emitted_close_req) == NVE_WM_OK) {
          wm().drain_discard();
          handled = true;
        }
      }
    }
    if (did_hibernate) {
      if (hibernate_cb) dispatch_ui_sync([cb = std::move(hibernate_cb), surface_id] { cb(surface_id); });
      emit_state_changed(surface_id, nve::hybrid::SceneState::Hibernated);
      emit_lifecycle(surface_id, nve::hybrid::SurfaceLifecycleKind::Hibernated);
    } else if (emitted_close_req) {
      emit_lifecycle(surface_id, nve::hybrid::SurfaceLifecycleKind::CloseRequested);
    }
    return handled;
  }

  /// Records a transient flyout dismissal (`WM_ACTIVATE(WA_INACTIVE)` / `notify::is-active` /
  /// `QEvent::WindowDeactivate`) in the single `ToggleDebounce`, emits `DismissedOutside` BEFORE
  /// teardown, and hibernates or closes the surface. No-ops if missing or already hibernated.
  void notify_flyout_dismissed(uint32_t surface_id, nve::hybrid::SurfaceLifecycleKind kind,
                               std::optional<nve::hybrid::ScreenRect> anchor_rect = std::nullopt,
                               uint64_t now_ns = 0u) {
    const uint64_t ts = now_ns != 0u ? now_ns : (nve::host::steady_now_us() * 1000u);
    std::function<void(uint32_t)> hibernate_cb;
    std::function<void(uint32_t)> close_cb;
    bool hibernated = false;
    std::vector<uint32_t> closed_ids;
    {
      std::lock_guard<std::mutex> lock(mu_);
      auto it = surfaces_.find(surface_id);
      if (it == surfaces_.end() || it->second.state == nve::hybrid::SceneState::Hibernated) return;
      std::optional<NveWmRect> wm_anchor;
      if (anchor_rect.has_value()) {
        wm_anchor = detail::to_wm_rect(*anchor_rect);
      } else if (it->second.last_anchor.has_value()) {
        wm_anchor = detail::to_wm_rect(it->second.last_anchor->rect);
      }
      debounce().record_dismissal(ts, wm_anchor);
      if (it->second.hibernate_on_dismiss) {
        (void)wm().set_scene_state(surface_id, static_cast<uint8_t>(nve::hybrid::SceneState::Hibernated));
        wm().drain_discard();
        it->second.state = nve::hybrid::SceneState::Hibernated;
        hibernated = true;
        hibernate_cb = callbacks_.on_hibernate_surface;
      } else {
        if (wm().close_window(surface_id, closed_ids) == NVE_WM_OK) {
          wm().drain_discard();
          erase_closed_locked(closed_ids);
          close_cb = callbacks_.on_close_surface;
        }
      }
    }
    emit_lifecycle(surface_id, kind);
    if (hibernated) {
      if (hibernate_cb) dispatch_ui_sync([cb = std::move(hibernate_cb), surface_id] { cb(surface_id); });
      emit_state_changed(surface_id, nve::hybrid::SceneState::Hibernated);
      emit_lifecycle(surface_id, nve::hybrid::SurfaceLifecycleKind::Hibernated);
    } else {
      for (uint32_t cid : closed_ids) {
        if (close_cb) dispatch_ui_sync([cb = close_cb, cid] { cb(cid); });
        emit_lifecycle(cid, nve::hybrid::SurfaceLifecycleKind::Closed);
      }
    }
  }

  /// Notifies `AppScene` that `surface_id` was closed externally by the host shell.
  void notify_surface_closed_external(uint32_t surface_id) {
    std::vector<uint32_t> closed_ids;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (!surfaces_.contains(surface_id)) return;
      if (wm().close_window(surface_id, closed_ids) == NVE_WM_OK) {
        wm().drain_discard();
      } else {
        closed_ids.push_back(surface_id);
      }
      erase_closed_locked(closed_ids);
    }
    for (uint32_t cid : closed_ids) {
      emit_lifecycle(cid, nve::hybrid::SurfaceLifecycleKind::Closed);
    }
  }

  /// Re-computes anchored placement for an intrinsic-sized flyout on its actual target display
  /// (so bottom/right-edge flyouts grow upward/leftward without gaps or clipping), updates `wm()`,
  /// and emits `SurfaceBoundsChanged` with the display's actual `scaleFactor`.
  std::optional<nve::hybrid::ScreenRect> reposition_intrinsic_flyout(uint32_t surface_id,
                                                                     float measured_w,
                                                                     float measured_h) {
    if (!std::isfinite(measured_w) || !std::isfinite(measured_h) || measured_w <= 0.0f || measured_h <= 0.0f) {
      return std::nullopt;
    }
    const auto displays = listDisplays(NveSurfaceToken{0u, 0u});
    nve::hybrid::ScreenRect placed{};
    float scale = 1.0f;
    {
      std::lock_guard<std::mutex> lock(mu_);
      auto it = surfaces_.find(surface_id);
      if (it == surfaces_.end()) return std::nullopt;
      const nve::hybrid::ScreenRect ref =
          it->second.last_anchor.has_value() ? it->second.last_anchor->rect : it->second.bounds;
      const auto [work, disp_scale] = resolve_display_for_point(
          displays, ref.x + ref.width * 0.5f, ref.y + ref.height * 0.5f);
      scale = disp_scale;
      if (it->second.role == nve::hybrid::SurfaceRole::AnchoredFlyout &&
          it->second.last_anchor.has_value()) {
        const auto res = nve::host::compute_flyout_rect(
            detail::to_wm_rect(it->second.last_anchor->rect), measured_w, measured_h, work,
            static_cast<uint8_t>(it->second.preferred_edge), it->second.last_anchor->bar_edge,
            static_cast<float>(nve_app_scene_flyout_anchor_gap_px()),
            static_cast<float>(nve_app_scene_flyout_screen_margin_px()));
        placed = detail::from_wm_rect(res.rect);
      } else {
        const float max_x = std::max(work.x, work.x + work.width - measured_w);
        const float max_y = std::max(work.y, work.y + work.height - measured_h);
        placed = nve::hybrid::ScreenRect{
            std::clamp(it->second.bounds.x, work.x, max_x),
            std::clamp(it->second.bounds.y, work.y, max_y),
            measured_w,
            measured_h,
        };
      }
      if (wm().set_bounds(surface_id, detail::to_wm_rect(placed), scale) == NVE_WM_OK) {
        wm().drain_discard();
      }
      it->second.bounds = placed;
      it->second.scale_factor = scale;
    }
    emit_bounds_changed(nve::hybrid::SurfaceBoundsUpdate{
        surface_id, placed.x, placed.y, placed.width, placed.height, scale});
    return placed;
  }

  /// Resolves the work area of the display containing `surface_id` (fallback: primary display).
  [[nodiscard]] NveWmRect work_area_for_surface(uint32_t surface_id) {
    const auto displays = listDisplays(NveSurfaceToken{0u, 0u});
    std::optional<std::pair<float, float>> pt;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (auto it = surfaces_.find(surface_id); it != surfaces_.end()) {
        const auto& r = it->second.last_anchor.has_value() ? it->second.last_anchor->rect : it->second.bounds;
        pt = std::make_pair(r.x + r.width * 0.5f, r.y + r.height * 0.5f);
      }
    }
    if (pt.has_value()) {
      return resolve_display_for_point(displays, pt->first, pt->second).first;
    }
    for (const auto& d : displays) {
      if (d.isPrimary) return NveWmRect{d.workX, d.workY, d.workWidth, d.workHeight};
    }
    if (!displays.empty()) {
      const auto& d = displays.front();
      return NveWmRect{d.workX, d.workY, d.workWidth, d.workHeight};
    }
    return NveWmRect{0.0f, 0.0f, 1920.0f, 1040.0f};
  }

  void notify_displays_changed(const std::vector<nve::hybrid::DisplayInfo>& displays) noexcept {
    NveDirectEventSink s{};
    NveSurfaceToken tok{};
    if (sink_->snapshot(s, tok)) {
      (void)nve::hybrid::AppSceneHostRegistration::pushDisplaysChanged(s, tok, displays);
    }
  }

  void set_clock_override_ns(std::optional<uint64_t> now_ns) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    clock_override_ns_ = now_ns;
  }

  [[nodiscard]] nve::hybrid::AppPresence effective_presence() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return static_cast<nve::hybrid::AppPresence>(wm().effective_presence());
  }

  [[nodiscard]] bool should_exit_on_last_window_closed() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return wm().should_exit_on_last_window_closed();
  }

  [[nodiscard]] size_t open_surface_count() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return wm().open_count();
  }

  [[nodiscard]] size_t visible_surface_count() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return wm().visible_count();
  }

  [[nodiscard]] size_t pending_wm_event_count() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return wm().pending_event_count();
  }

  [[nodiscard]] size_t quit_request_count() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return quit_requests_;
  }

  // --- HybridAppSceneHost overrides ---
  void setAppPresence(NveSurfaceToken, nve::hybrid::AppPresence presence) override {
    const int32_t os_rc = apply_os_presence(presence);
    if (os_rc < 0) throw nve::host::DirectError(os_rc, "failed to apply app presence");
    std::function<void(nve::hybrid::AppPresence)> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      (void)wm().set_presence(static_cast<uint8_t>(presence));
      wm().drain_discard();
      cb = callbacks_.on_presence_changed;
    }
    if (cb) dispatch_ui_sync([cb = std::move(cb), presence] { cb(presence); });
    emit_presence_changed(presence);
  }

  void requestAppQuit(NveSurfaceToken) override {
    std::function<void()> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      ++quit_requests_;
      cb = callbacks_.on_quit_requested;
    }
    if (cb) dispatch_ui_sync(std::move(cb));
  }

  uint32_t openSurface(NveSurfaceToken, const nve::hybrid::SurfaceOpenSpec& spec) override {
    detail::validate_open_spec(spec);
    return open_or_reuse_surface(spec);
  }

  std::optional<uint32_t> toggleSurface(NveSurfaceToken, const nve::hybrid::SurfaceOpenSpec& spec) override {
    detail::validate_open_spec(spec);
    std::optional<ResolvedAnchor> pre_anchor;
    if (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout &&
        spec.anchorKind == nve::hybrid::FlyoutAnchorKind::StatusItem) {
      pre_anchor = resolve_status_item_anchor_unlocked(spec.anchorId);
    }
    uint32_t existing_to_hide = 0u;
    bool force_close = false;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout &&
          spec.anchorKind == nve::hybrid::FlyoutAnchorKind::StatusItem) {
        const std::optional<nve::hybrid::ScreenRect> rect =
            pre_anchor.has_value() ? std::optional<nve::hybrid::ScreenRect>(pre_anchor->rect) : spec.anchorRect;
        std::optional<std::pair<float, float>> pt;
        if (rect.has_value()) {
          pt = std::make_pair(rect->x + rect->width * 0.5f, rect->y + rect->height * 0.5f);
        }
        const uint64_t now_ns =
            clock_override_ns_.has_value() ? *clock_override_ns_ : (nve::host::steady_now_us() * 1000u);
        if (debounce().should_suppress_reopen(now_ns, pt, true)) {
          return std::nullopt;
        }
      }
      if (auto sit = singletons_.find(spec.surfaceKey); sit != singletons_.end()) {
        auto it = surfaces_.find(sit->second);
        if (it != surfaces_.end() && it->second.state != nve::hybrid::SceneState::Hibernated) {
          existing_to_hide = sit->second;
          force_close = !it->second.hibernate_on_dismiss;
        }
      }
    }
    if (existing_to_hide != 0u) {
      closeSurface(NveSurfaceToken{0u, 0u}, existing_to_hide, force_close);
      return std::nullopt;
    }
    nve::hybrid::SurfaceOpenSpec singleton_spec = spec;
    singleton_spec.singleton = true;
    return open_or_reuse_surface(singleton_spec, pre_anchor);
  }

  void closeSurface(NveSurfaceToken, uint32_t surface_id, bool force) override {
    detail::validate_surface_id(surface_id);
    std::function<void(uint32_t)> hibernate_cb;
    std::function<void(uint32_t)> close_cb;
    bool did_hibernate = false;
    bool emitted_close_req = false;
    std::vector<uint32_t> closed_ids;
    {
      std::lock_guard<std::mutex> lock(mu_);
      auto it = surfaces_.find(surface_id);
      if (it == surfaces_.end()) {
        throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "surface not found");
      }
      if (!force && it->second.hibernate_on_dismiss) {
        if (it->second.state == nve::hybrid::SceneState::Hibernated) return;
        const int32_t rc = wm().set_scene_state(surface_id, static_cast<uint8_t>(nve::hybrid::SceneState::Hibernated));
        wm().drain_discard();
        if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "set_scene_state failed");
        it->second.state = nve::hybrid::SceneState::Hibernated;
        did_hibernate = true;
        hibernate_cb = callbacks_.on_hibernate_surface;
      } else if (!force) {
        const int32_t rc = wm().request_close(surface_id, emitted_close_req);
        wm().drain_discard();
        if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "request_close failed");
      } else {
        const int32_t rc = wm().close_window(surface_id, closed_ids);
        wm().drain_discard();
        if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "close_window failed");
        erase_closed_locked(closed_ids);
        close_cb = callbacks_.on_close_surface;
      }
    }
    if (did_hibernate) {
      if (hibernate_cb) dispatch_ui_sync([cb = std::move(hibernate_cb), surface_id] { cb(surface_id); });
      emit_state_changed(surface_id, nve::hybrid::SceneState::Hibernated);
      emit_lifecycle(surface_id, nve::hybrid::SurfaceLifecycleKind::Hibernated);
      return;
    }
    if (emitted_close_req) {
      emit_lifecycle(surface_id, nve::hybrid::SurfaceLifecycleKind::CloseRequested);
      return;
    }
    for (uint32_t cid : closed_ids) {
      if (close_cb) dispatch_ui_sync([cb = close_cb, cid] { cb(cid); });
      emit_lifecycle(cid, nve::hybrid::SurfaceLifecycleKind::Closed);
    }
  }

  void focusSurface(NveSurfaceToken, uint32_t surface_id) override {
    detail::validate_surface_id(surface_id);
    std::function<void(uint32_t)> focus_cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const int32_t rc = wm().focus_window(surface_id);
      wm().drain_discard();
      if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "focus_window failed");
      focus_cb = callbacks_.on_focus_surface;
    }
    if (focus_cb) dispatch_ui_sync([cb = std::move(focus_cb), surface_id] { cb(surface_id); });
    emit_lifecycle(surface_id, nve::hybrid::SurfaceLifecycleKind::Focused);
  }

  void setSurfaceTitle(NveSurfaceToken, uint32_t surface_id, std::string_view title) override {
    detail::validate_surface_id(surface_id);
    detail::validate_title(title);
    std::function<void(uint32_t, std::string_view)> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const int32_t rc = wm().set_title(surface_id, title);
      wm().drain_discard();
      if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "set_title failed");
      cb = callbacks_.on_set_title;
    }
    if (cb) {
      std::string title_copy(title);
      dispatch_ui_sync([cb = std::move(cb), surface_id, title_copy = std::move(title_copy)] {
        cb(surface_id, title_copy);
      });
    }
  }

  void setSurfaceBounds(NveSurfaceToken surface, uint32_t surface_id,
                        const nve::hybrid::ScreenRect& bounds) override {
    detail::validate_surface_id(surface_id);
    detail::validate_rect(bounds, true);
    const auto displays = listDisplays(surface);
    const float scale = resolve_display_for_point(
                            displays, bounds.x + bounds.width * 0.5f, bounds.y + bounds.height * 0.5f)
                            .second;
    std::function<void(uint32_t, const nve::hybrid::ScreenRect&)> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const int32_t rc = wm().set_bounds(surface_id, detail::to_wm_rect(bounds), scale);
      wm().drain_discard();
      if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "set_bounds failed");
      if (auto it = surfaces_.find(surface_id); it != surfaces_.end()) {
        it->second.bounds = bounds;
        it->second.scale_factor = scale;
      }
      cb = callbacks_.on_set_bounds;
    }
    if (cb) dispatch_ui_sync([cb = std::move(cb), surface_id, bounds] { cb(surface_id, bounds); });
    emit_bounds_changed(nve::hybrid::SurfaceBoundsUpdate{
        surface_id, bounds.x, bounds.y, bounds.width, bounds.height, scale});
  }

  void setSurfaceState(NveSurfaceToken, uint32_t surface_id, nve::hybrid::SceneState state) override {
    detail::validate_surface_id(surface_id);
    std::function<void(uint32_t, nve::hybrid::SceneState)> state_cb;
    std::function<void(uint32_t)> hibernate_cb;
    std::function<void(uint32_t, const nve::hybrid::ScreenRect&)> show_cb;
    nve::hybrid::ScreenRect cur_bounds{};
    bool changed = false;
    bool was_hibernated = false;
    {
      std::lock_guard<std::mutex> lock(mu_);
      auto it = surfaces_.find(surface_id);
      if (it == surfaces_.end()) throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "surface not found");
      changed = (it->second.state != state);
      was_hibernated = (it->second.state == nve::hybrid::SceneState::Hibernated);
      const int32_t rc = wm().set_scene_state(surface_id, static_cast<uint8_t>(state));
      wm().drain_discard();
      if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "set_scene_state failed");
      it->second.state = state;
      cur_bounds = it->second.bounds;
      state_cb = callbacks_.on_set_state;
      hibernate_cb = callbacks_.on_hibernate_surface;
      show_cb = callbacks_.on_show_surface;
    }
    if (!changed) return;
    if (state == nve::hybrid::SceneState::Hibernated && hibernate_cb) {
      dispatch_ui_sync([cb = std::move(hibernate_cb), surface_id] { cb(surface_id); });
    } else if (was_hibernated && state != nve::hybrid::SceneState::Hibernated && show_cb) {
      dispatch_ui_sync([cb = std::move(show_cb), surface_id, cur_bounds] { cb(surface_id, cur_bounds); });
    } else if (state_cb) {
      dispatch_ui_sync([cb = std::move(state_cb), surface_id, state] { cb(surface_id, state); });
    }
    emit_state_changed(surface_id, state);
  }

  void reanchorFlyout(NveSurfaceToken surface, const nve::hybrid::FlyoutReanchorSpec& spec) override {
    detail::validate_reanchor_spec(spec);
    const auto displays = listDisplays(surface);
    std::optional<ResolvedAnchor> pre_anchor;
    if (spec.anchorKind == nve::hybrid::FlyoutAnchorKind::StatusItem) {
      pre_anchor = resolve_status_item_anchor_unlocked(spec.anchorId);
    }
    nve::hybrid::ScreenRect placed{};
    float scale = 1.0f;
    std::function<void(uint32_t, const nve::hybrid::ScreenRect&)> bounds_cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      auto it = surfaces_.find(spec.surfaceId);
      if (it == surfaces_.end()) throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "surface not found");
      if (it->second.role != nve::hybrid::SurfaceRole::AnchoredFlyout) {
        throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface is not an AnchoredFlyout");
      }
      std::optional<ResolvedAnchor> resolved_anchor;
      const auto computed = compute_anchored_bounds_locked(
          spec.anchorKind, spec.anchorId, spec.anchorRect, pre_anchor, spec.preferredEdge,
          it->second.bounds.width, it->second.bounds.height, displays, &resolved_anchor);
      placed = computed.first;
      scale = computed.second;
      const int32_t rc = wm().set_bounds(spec.surfaceId, detail::to_wm_rect(placed), scale);
      wm().drain_discard();
      if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "set_bounds failed");
      it->second.bounds = placed;
      it->second.scale_factor = scale;
      it->second.anchor_kind = spec.anchorKind;
      it->second.anchor_ref = spec.anchorId;
      it->second.preferred_edge = spec.preferredEdge;
      it->second.last_anchor = resolved_anchor;
      bounds_cb = callbacks_.on_set_bounds;
    }
    if (bounds_cb) dispatch_ui_sync([cb = std::move(bounds_cb), sid = spec.surfaceId, placed] { cb(sid, placed); });
    emit_bounds_changed(nve::hybrid::SurfaceBoundsUpdate{
        spec.surfaceId, placed.x, placed.y, placed.width, placed.height, scale});
  }

  void respondCloseRequest(NveSurfaceToken, uint32_t surface_id, bool allow) override {
    detail::validate_surface_id(surface_id);
    std::vector<uint32_t> closed_ids;
    std::function<void(uint32_t)> close_cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const int32_t rc = wm().respond_close_request(surface_id, allow, closed_ids);
      wm().drain_discard();
      if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "respond_close_request failed");
      erase_closed_locked(closed_ids);
      close_cb = callbacks_.on_close_surface;
    }
    for (uint32_t cid : closed_ids) {
      if (close_cb) dispatch_ui_sync([cb = close_cb, cid] { cb(cid); });
      emit_lifecycle(cid, nve::hybrid::SurfaceLifecycleKind::Closed);
    }
  }

 protected:
  /// Subclasses apply OS-specific process presence (Win32 `HWND_MESSAGE`, GTK `g_application_hold`,
  /// Qt `QApplication::setQuitOnLastWindowClosed`). Default is a no-op returning `NVE_MOD_OK`.
  virtual int32_t apply_os_presence(nve::hybrid::AppPresence) noexcept { return NVE_MOD_OK; }

  /// Subclasses marshal UI-thread realization hooks onto the native UI thread (running inline if
  /// already on the UI thread to prevent self-deadlock).
  virtual void dispatch_ui_sync(std::function<void()> fn) {
    if (fn) fn();
  }

  void push_retained_snapshots() noexcept {
    try {
      const auto displays = listDisplays(NveSurfaceToken{0u, 0u});
      notify_displays_changed(displays);
    } catch (...) {
    }
    emit_presence_changed(effective_presence());
  }

 private:
  struct SurfaceRecord {
    std::string key;
    bool singleton = false;
    bool hibernate_on_dismiss = false;
    bool close_veto = false;
    nve::hybrid::SurfaceRole role = nve::hybrid::SurfaceRole::Primary;
    nve::hybrid::ScreenRect bounds{};
    float scale_factor = 1.0f;
    nve::hybrid::SceneState state = nve::hybrid::SceneState::Normal;
    nve::hybrid::FlyoutAnchorKind anchor_kind = nve::hybrid::FlyoutAnchorKind::None;
    uint32_t anchor_ref = 0u;
    nve::hybrid::FlyoutEdge preferred_edge = nve::hybrid::FlyoutEdge::Auto;
    std::optional<ResolvedAnchor> last_anchor{};
  };

  [[nodiscard]] nve::host::WindowManagerHost& wm() noexcept { return *wm_ptr_; }
  [[nodiscard]] const nve::host::WindowManagerHost& wm() const noexcept { return *wm_ptr_; }
  [[nodiscard]] nve::host::ToggleDebounce& debounce() noexcept { return *debounce_ptr_; }

  [[nodiscard]] std::optional<ResolvedAnchor> resolve_status_item_anchor_unlocked(uint32_t tray_id) const {
    std::function<std::optional<ResolvedAnchor>(uint32_t)> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      cb = callbacks_.resolve_status_item_anchor;
    }
    return cb ? cb(tray_id) : std::nullopt;
  }

  [[nodiscard]] static std::pair<NveWmRect, float> resolve_display_for_point(
      const std::vector<nve::hybrid::DisplayInfo>& displays, float cx, float cy) noexcept {
    const nve::hybrid::DisplayInfo* best = nullptr;
    for (const auto& d : displays) {
      if (cx >= d.boundsX && cx <= d.boundsX + d.boundsWidth &&
          cy >= d.boundsY && cy <= d.boundsY + d.boundsHeight) {
        best = &d;
        break;
      }
      if (best == nullptr && d.isPrimary) best = &d;
    }
    if (best == nullptr && !displays.empty()) best = &displays.front();
    if (best != nullptr) {
      const float scale = (std::isfinite(best->scaleFactor) && best->scaleFactor > 0.0f) ? best->scaleFactor : 1.0f;
      return {NveWmRect{best->workX, best->workY, best->workWidth, best->workHeight}, scale};
    }
    return {NveWmRect{0.0f, 0.0f, 1920.0f, 1080.0f}, 1.0f};
  }

  void erase_closed_locked(const std::vector<uint32_t>& closed_ids) {
    for (uint32_t cid : closed_ids) {
      auto it = surfaces_.find(cid);
      if (it != surfaces_.end()) {
        if (it->second.singleton) singletons_.erase(it->second.key);
        surfaces_.erase(it);
      }
    }
  }

  [[nodiscard]] std::pair<nve::hybrid::ScreenRect, float> compute_anchored_bounds_locked(
      nve::hybrid::FlyoutAnchorKind anchor_kind, uint32_t anchor_id,
      const std::optional<nve::hybrid::ScreenRect>& anchor_rect,
      const std::optional<ResolvedAnchor>& pre_status_anchor, nve::hybrid::FlyoutEdge preferred_edge,
      float content_w, float content_h, const std::vector<nve::hybrid::DisplayInfo>& displays,
      std::optional<ResolvedAnchor>* out_anchor) const {
    std::optional<ResolvedAnchor> resolved;
    if (anchor_kind == nve::hybrid::FlyoutAnchorKind::StatusItem) {
      resolved = pre_status_anchor;
      if (!resolved.has_value() && anchor_rect.has_value()) {
        resolved = ResolvedAnchor{*anchor_rect, 0u, false};
      }
    } else if (anchor_kind == nve::hybrid::FlyoutAnchorKind::ScreenRect && anchor_rect.has_value()) {
      resolved = ResolvedAnchor{*anchor_rect, 0u, true};
    } else if (anchor_kind == nve::hybrid::FlyoutAnchorKind::SurfaceRect && anchor_rect.has_value()) {
      nve::hybrid::ScreenRect r = *anchor_rect;
      if (auto pit = surfaces_.find(anchor_id); pit != surfaces_.end()) {
        r.x += pit->second.bounds.x;
        r.y += pit->second.bounds.y;
      }
      resolved = ResolvedAnchor{r, 0u, true};
    }
    if (out_anchor != nullptr) *out_anchor = resolved;
    if (!resolved.has_value()) {
      return {nve::hybrid::ScreenRect{0.0f, 0.0f, content_w, content_h}, 1.0f};
    }
    const auto [work, scale] = resolve_display_for_point(
        displays, resolved->rect.x + resolved->rect.width * 0.5f,
        resolved->rect.y + resolved->rect.height * 0.5f);
    const auto placed = nve::host::compute_flyout_rect(
        detail::to_wm_rect(resolved->rect), content_w, content_h, work,
        static_cast<uint8_t>(preferred_edge), resolved->bar_edge,
        static_cast<float>(nve_app_scene_flyout_anchor_gap_px()),
        static_cast<float>(nve_app_scene_flyout_screen_margin_px()));
    return {detail::from_wm_rect(placed.rect), scale};
  }

  uint32_t open_or_reuse_surface(const nve::hybrid::SurfaceOpenSpec& spec,
                                 std::optional<ResolvedAnchor> pre_anchor = std::nullopt) {
    const auto displays = (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout)
                              ? listDisplays(NveSurfaceToken{0u, 0u})
                              : std::vector<nve::hybrid::DisplayInfo>{};
    if (!pre_anchor.has_value() && spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout &&
        spec.anchorKind == nve::hybrid::FlyoutAnchorKind::StatusItem) {
      pre_anchor = resolve_status_item_anchor_unlocked(spec.anchorId);
    }
    uint32_t sid = 0u;
    bool reused = false;
    bool woke_from_hibernation = false;
    bool bounds_changed = false;
    nve::hybrid::ScreenRect resolved_bounds = spec.initialBounds;
    float resolved_scale = 1.0f;
    std::function<void(uint32_t, const nve::hybrid::SurfaceOpenSpec&, const nve::hybrid::ScreenRect&)> realize_cb;
    std::function<void(uint32_t, const nve::hybrid::ScreenRect&)> show_cb;
    std::function<void(uint32_t, const nve::hybrid::ScreenRect&)> bounds_cb;
    std::function<void(uint32_t)> focus_cb;

    {
      std::lock_guard<std::mutex> lock(mu_);
      std::optional<ResolvedAnchor> resolved_anchor;
      const uint32_t anchor_ref =
          spec.anchorKind == nve::hybrid::FlyoutAnchorKind::SurfaceRect ? spec.parentSurfaceId : spec.anchorId;
      if (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout) {
        const auto computed = compute_anchored_bounds_locked(
            spec.anchorKind, anchor_ref, spec.anchorRect, pre_anchor, spec.preferredEdge,
            spec.initialBounds.width, spec.initialBounds.height, displays, &resolved_anchor);
        resolved_bounds = computed.first;
        resolved_scale = computed.second;
      }
      if (spec.singleton) {
        if (auto sit = singletons_.find(spec.surfaceKey); sit != singletons_.end()) {
          if (auto it = surfaces_.find(sit->second); it != surfaces_.end()) {
            sid = sit->second;
            reused = true;
            if (it->second.state == nve::hybrid::SceneState::Hibernated) {
              const int32_t s_rc = wm().set_scene_state(sid, static_cast<uint8_t>(nve::hybrid::SceneState::Normal));
              wm().drain_discard();
              if (s_rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(s_rc), "wake failed");
              it->second.state = nve::hybrid::SceneState::Normal;
              woke_from_hibernation = true;
            }
            if (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout) {
              bounds_changed = !detail::rects_equal(it->second.bounds, resolved_bounds) ||
                               std::abs(it->second.scale_factor - resolved_scale) > 0.001f;
              (void)wm().set_bounds(sid, detail::to_wm_rect(resolved_bounds), resolved_scale);
              wm().drain_discard();
              it->second.bounds = resolved_bounds;
              it->second.scale_factor = resolved_scale;
              it->second.anchor_kind = spec.anchorKind;
              it->second.anchor_ref = anchor_ref;
              it->second.preferred_edge = spec.preferredEdge;
              it->second.last_anchor = resolved_anchor;
            }
            const int32_t f_rc = wm().focus_window(sid);
            wm().drain_discard();
            if (f_rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(f_rc), "focus failed");
            show_cb = callbacks_.on_show_surface;
            bounds_cb = callbacks_.on_set_bounds;
            focus_cb = callbacks_.on_focus_surface;
          }
        }
      }
      if (!reused) {
        while (surfaces_.contains(next_surface_id_) || next_surface_id_ == 0u) ++next_surface_id_;
        sid = next_surface_id_++;
        const NveWmOpenDesc desc = detail::to_wm_open_desc(spec, resolved_bounds);
        const int32_t rc = wm().open_window(sid, desc, spec.title);
        wm().drain_discard();
        if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "open_window failed");
        SurfaceRecord rec{};
        rec.key = spec.surfaceKey;
        rec.singleton = spec.singleton;
        rec.hibernate_on_dismiss = spec.hibernateOnDismiss;
        rec.close_veto = true;
        rec.role = spec.role;
        rec.bounds = resolved_bounds;
        rec.scale_factor = resolved_scale;
        rec.state = nve::hybrid::SceneState::Normal;
        rec.anchor_kind = spec.anchorKind;
        rec.anchor_ref = anchor_ref;
        rec.preferred_edge = spec.preferredEdge;
        rec.last_anchor = resolved_anchor;
        if (spec.singleton) singletons_[spec.surfaceKey] = sid;
        surfaces_.emplace(sid, std::move(rec));
        realize_cb = callbacks_.on_realize_surface;
      }
    }

    if (reused) {
      if (woke_from_hibernation) {
        if (show_cb) dispatch_ui_sync([cb = std::move(show_cb), sid, resolved_bounds] { cb(sid, resolved_bounds); });
        emit_state_changed(sid, nve::hybrid::SceneState::Normal);
        emit_lifecycle(sid, nve::hybrid::SurfaceLifecycleKind::Shown);
        if (bounds_changed) {
          emit_bounds_changed(nve::hybrid::SurfaceBoundsUpdate{
              sid, resolved_bounds.x, resolved_bounds.y, resolved_bounds.width,
              resolved_bounds.height, resolved_scale});
        }
      } else if (bounds_changed) {
        if (bounds_cb) dispatch_ui_sync([cb = std::move(bounds_cb), sid, resolved_bounds] { cb(sid, resolved_bounds); });
        emit_bounds_changed(nve::hybrid::SurfaceBoundsUpdate{
            sid, resolved_bounds.x, resolved_bounds.y, resolved_bounds.width,
            resolved_bounds.height, resolved_scale});
      }
      if (focus_cb) dispatch_ui_sync([cb = std::move(focus_cb), sid] { cb(sid); });
      emit_lifecycle(sid, nve::hybrid::SurfaceLifecycleKind::Focused);
      return sid;
    }

    if (realize_cb) {
      dispatch_ui_sync([cb = std::move(realize_cb), sid, spec, resolved_bounds] {
        cb(sid, spec, resolved_bounds);
      });
    }
    emit_lifecycle(sid, nve::hybrid::SurfaceLifecycleKind::Opened);
    return sid;
  }

  void emit_lifecycle(uint32_t sid, nve::hybrid::SurfaceLifecycleKind kind) noexcept {
    NveDirectEventSink s{};
    NveSurfaceToken tok{};
    if (sink_->snapshot(s, tok)) {
      (void)nve::hybrid::AppSceneHostRegistration::pushSurfaceLifecycle(s, tok, sid, kind);
    }
  }

  void emit_bounds_changed(const nve::hybrid::SurfaceBoundsUpdate& upd) noexcept {
    NveDirectEventSink s{};
    NveSurfaceToken tok{};
    if (sink_->snapshot(s, tok)) {
      (void)nve::hybrid::AppSceneHostRegistration::pushSurfaceBoundsChanged(s, tok, upd);
    }
  }

  void emit_state_changed(uint32_t sid, nve::hybrid::SceneState state) noexcept {
    NveDirectEventSink s{};
    NveSurfaceToken tok{};
    if (sink_->snapshot(s, tok)) {
      (void)nve::hybrid::AppSceneHostRegistration::pushSurfaceStateChanged(s, tok, sid, state);
    }
  }

  void emit_presence_changed(nve::hybrid::AppPresence presence) noexcept {
    NveDirectEventSink s{};
    NveSurfaceToken tok{};
    if (sink_->snapshot(s, tok)) {
      (void)nve::hybrid::AppSceneHostRegistration::pushPresenceChanged(s, tok, presence);
    }
  }

  mutable std::mutex mu_;
  std::shared_ptr<AppSceneSinkGuard> sink_;
  nve::host::WindowManagerHost owned_wm_;
  nve::host::ToggleDebounce owned_debounce_;
  nve::host::WindowManagerHost* wm_ptr_ = &owned_wm_;
  nve::host::ToggleDebounce* debounce_ptr_ = &owned_debounce_;
  std::optional<uint64_t> clock_override_ns_;
  uint32_t next_surface_id_ = 2u;  // reserves SurfaceId(1) for root/controller by default
  std::unordered_map<uint32_t, SurfaceRecord> surfaces_;
  std::unordered_map<std::string, uint32_t> singletons_;
  SceneHostCallbacks callbacks_;
  size_t quit_requests_ = 0u;
};

}  // namespace nve::app_scene
