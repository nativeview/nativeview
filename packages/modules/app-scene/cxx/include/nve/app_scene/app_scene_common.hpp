// Shared C++20 ingress validation, single-source `WindowManagerHost` (`nve_wm_*`),
// `ToggleDebounce`, `compute_flyout_rect`, and thread-safe event-sink controller for
// `packages/modules/app-scene` native leaves (`windows/`, `gtk/`, `qt/`).
#pragma once

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <functional>
#include <limits>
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
/// Owns ingress validation, `WindowManagerHost` (`nve_wm_*`), `ToggleDebounce`, singleton lookup,
/// flyout anchor clamping (`compute_flyout_rect`), and retained/push `AppScene` event emission.
class AppSceneHostBase : public nve::hybrid::HybridAppSceneHost {
 public:
  explicit AppSceneHostBase(NveDirectEventSink sink = {nullptr, nullptr})
      : sink_(std::make_shared<AppSceneSinkGuard>(sink)),
        debounce_(nve_app_scene_tray_toggle_debounce_ms()) {}

  ~AppSceneHostBase() override { shutdown(); }

  void set_event_sink(NveDirectEventSink sink) noexcept {
    sink_->set_sink(sink);
    if (sink.emit_fn != nullptr) {
      push_retained_snapshots();
    }
  }

  void set_target_surface(NveSurfaceToken token) noexcept { sink_->set_target_surface(token); }

  void set_callbacks(SceneHostCallbacks callbacks) {
    std::lock_guard<std::mutex> lock(mu_);
    callbacks_ = std::move(callbacks);
  }

  void shutdown() noexcept { sink_->invalidate(); }

  /// Reserves a pre-existing surface (e.g. `SurfaceId(1)` controller or primary window) in `wm_`.
  bool register_existing_surface(uint32_t surface_id, std::string surface_key,
                                 const NveWmOpenDesc& desc, std::string_view title = {},
                                 bool singleton = true, bool hibernate_on_dismiss = false,
                                 nve::hybrid::SurfaceRole role = nve::hybrid::SurfaceRole::Primary) {
    std::lock_guard<std::mutex> lock(mu_);
    if (wm_.open_window(surface_id, desc, title) != NVE_WM_OK) return false;
    SurfaceRecord rec{};
    rec.key = std::move(surface_key);
    rec.singleton = singleton;
    rec.hibernate_on_dismiss = hibernate_on_dismiss;
    rec.role = role;
    rec.bounds = detail::from_wm_rect(desc.bounds);
    rec.state = static_cast<nve::hybrid::SceneState>(desc.state);
    if (singleton && !rec.key.empty()) singletons_[rec.key] = surface_id;
    surfaces_.emplace(surface_id, std::move(rec));
    if (next_surface_id_ <= surface_id) next_surface_id_ = surface_id + 1u;
    return true;
  }

  /// Records a flyout dismissal (e.g. from `WM_ACTIVATE(WA_INACTIVE)` / `notify::is-active` /
  /// `QEvent::WindowDeactivate`) into the single-source `ToggleDebounce` and emits lifecycle events.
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
      std::optional<NveWmRect> wm_anchor;
      if (anchor_rect.has_value()) wm_anchor = detail::to_wm_rect(*anchor_rect);
      debounce_.record_dismissal(ts, wm_anchor);
      auto it = surfaces_.find(surface_id);
      if (it == surfaces_.end()) return;
      if (it->second.hibernate_on_dismiss) {
        if (it->second.state != nve::hybrid::SceneState::Hibernated) {
          (void)wm_.set_scene_state(surface_id, static_cast<uint8_t>(nve::hybrid::SceneState::Hibernated));
          it->second.state = nve::hybrid::SceneState::Hibernated;
          hibernated = true;
          hibernate_cb = callbacks_.on_hibernate_surface;
        }
      } else {
        if (wm_.close_window(surface_id, closed_ids) == NVE_WM_OK) {
          erase_closed_locked(closed_ids);
          close_cb = callbacks_.on_close_surface;
        }
      }
    }
    emit_lifecycle(surface_id, kind);
    if (hibernated) {
      if (hibernate_cb) hibernate_cb(surface_id);
      emit_state_changed(surface_id, nve::hybrid::SceneState::Hibernated);
      emit_lifecycle(surface_id, nve::hybrid::SurfaceLifecycleKind::Hibernated);
    } else {
      for (uint32_t cid : closed_ids) {
        if (close_cb) close_cb(cid);
        emit_lifecycle(cid, nve::hybrid::SurfaceLifecycleKind::Closed);
      }
    }
  }

  /// Notifies the app that a host surface closed externally (e.g. user clicked window close).
  void notify_surface_closed_external(uint32_t surface_id) {
    std::vector<uint32_t> closed_ids;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (!surfaces_.contains(surface_id)) return;
      if (wm_.close_window(surface_id, closed_ids) == NVE_WM_OK) {
        erase_closed_locked(closed_ids);
      }
    }
    for (uint32_t cid : closed_ids) {
      emit_lifecycle(cid, nve::hybrid::SurfaceLifecycleKind::Closed);
    }
  }

  /// Notifies the app of updated display geometry (`displays_changed` retained event).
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
    return static_cast<nve::hybrid::AppPresence>(wm_.effective_presence());
  }

  [[nodiscard]] bool should_exit_on_last_window_closed() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return wm_.should_exit_on_last_window_closed();
  }

  [[nodiscard]] size_t open_surface_count() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return wm_.open_count();
  }

  [[nodiscard]] size_t visible_surface_count() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return wm_.visible_count();
  }

  // --- HybridAppSceneHost overrides ---
  void setAppPresence(NveSurfaceToken, nve::hybrid::AppPresence presence) override {
    const int32_t os_rc = apply_os_presence(presence);
    if (os_rc < 0) throw nve::host::DirectError(os_rc, "failed to apply app presence");
    std::function<void(nve::hybrid::AppPresence)> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      (void)wm_.set_presence(static_cast<uint8_t>(presence));
      cb = callbacks_.on_presence_changed;
    }
    if (cb) cb(presence);
    emit_presence_changed(presence);
  }

  void requestAppQuit(NveSurfaceToken) override {
    std::function<void()> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      ++quit_requests_;
      cb = callbacks_.on_quit_requested;
    }
    if (cb) cb();
  }

  uint32_t openSurface(NveSurfaceToken, const nve::hybrid::SurfaceOpenSpec& spec) override {
    detail::validate_open_spec(spec);
    return open_or_reuse_surface(spec);
  }

  std::optional<uint32_t> toggleSurface(NveSurfaceToken, const nve::hybrid::SurfaceOpenSpec& spec) override {
    detail::validate_open_spec(spec);
    uint32_t existing_to_hide = 0u;
    bool force_close = false;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout &&
          spec.anchorKind == nve::hybrid::FlyoutAnchorKind::StatusItem) {
        std::optional<std::pair<float, float>> pt;
        if (spec.anchorRect.has_value()) {
          pt = std::make_pair(spec.anchorRect->x + spec.anchorRect->width * 0.5f,
                              spec.anchorRect->y + spec.anchorRect->height * 0.5f);
        }
        const uint64_t now_ns =
            clock_override_ns_.has_value() ? *clock_override_ns_ : (nve::host::steady_now_us() * 1000u);
        if (debounce_.should_suppress_reopen(now_ns, pt, true)) {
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
    return open_or_reuse_surface(singleton_spec);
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
        const int32_t rc = wm_.set_scene_state(surface_id, static_cast<uint8_t>(nve::hybrid::SceneState::Hibernated));
        if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "set_scene_state failed");
        it->second.state = nve::hybrid::SceneState::Hibernated;
        did_hibernate = true;
        hibernate_cb = callbacks_.on_hibernate_surface;
      } else if (!force) {
        const int32_t rc = wm_.request_close(surface_id, emitted_close_req);
        if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "request_close failed");
      } else {
        const int32_t rc = wm_.close_window(surface_id, closed_ids);
        if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "close_window failed");
        erase_closed_locked(closed_ids);
        close_cb = callbacks_.on_close_surface;
      }
    }
    if (did_hibernate) {
      if (hibernate_cb) hibernate_cb(surface_id);
      emit_state_changed(surface_id, nve::hybrid::SceneState::Hibernated);
      emit_lifecycle(surface_id, nve::hybrid::SurfaceLifecycleKind::Hibernated);
      return;
    }
    if (emitted_close_req) {
      emit_lifecycle(surface_id, nve::hybrid::SurfaceLifecycleKind::CloseRequested);
      return;
    }
    for (uint32_t cid : closed_ids) {
      if (close_cb) close_cb(cid);
      emit_lifecycle(cid, nve::hybrid::SurfaceLifecycleKind::Closed);
    }
  }

  void focusSurface(NveSurfaceToken, uint32_t surface_id) override {
    detail::validate_surface_id(surface_id);
    std::function<void(uint32_t)> focus_cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const int32_t rc = wm_.focus_window(surface_id);
      if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "focus_window failed");
      focus_cb = callbacks_.on_focus_surface;
    }
    if (focus_cb) focus_cb(surface_id);
    emit_lifecycle(surface_id, nve::hybrid::SurfaceLifecycleKind::Focused);
  }

  void setSurfaceTitle(NveSurfaceToken, uint32_t surface_id, std::string_view title) override {
    detail::validate_surface_id(surface_id);
    detail::validate_title(title);
    std::function<void(uint32_t, std::string_view)> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const int32_t rc = wm_.set_title(surface_id, title);
      if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "set_title failed");
      cb = callbacks_.on_set_title;
    }
    if (cb) cb(surface_id, title);
  }

  void setSurfaceBounds(NveSurfaceToken, uint32_t surface_id, const nve::hybrid::ScreenRect& bounds) override {
    detail::validate_surface_id(surface_id);
    detail::validate_rect(bounds, true);
    std::function<void(uint32_t, const nve::hybrid::ScreenRect&)> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const int32_t rc = wm_.set_bounds(surface_id, detail::to_wm_rect(bounds), 1.0f);
      if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "set_bounds failed");
      if (auto it = surfaces_.find(surface_id); it != surfaces_.end()) it->second.bounds = bounds;
      cb = callbacks_.on_set_bounds;
    }
    if (cb) cb(surface_id, bounds);
    emit_bounds_changed(nve::hybrid::SurfaceBoundsUpdate{
        surface_id, bounds.x, bounds.y, bounds.width, bounds.height, 1.0f});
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
      const int32_t rc = wm_.set_scene_state(surface_id, static_cast<uint8_t>(state));
      if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "set_scene_state failed");
      it->second.state = state;
      cur_bounds = it->second.bounds;
      state_cb = callbacks_.on_set_state;
      hibernate_cb = callbacks_.on_hibernate_surface;
      show_cb = callbacks_.on_show_surface;
    }
    if (!changed) return;
    if (state == nve::hybrid::SceneState::Hibernated && hibernate_cb) {
      hibernate_cb(surface_id);
    } else if (was_hibernated && state != nve::hybrid::SceneState::Hibernated && show_cb) {
      show_cb(surface_id, cur_bounds);
    } else if (state_cb) {
      state_cb(surface_id, state);
    }
    emit_state_changed(surface_id, state);
  }

  void reanchorFlyout(NveSurfaceToken surface, const nve::hybrid::FlyoutReanchorSpec& spec) override {
    detail::validate_reanchor_spec(spec);
    const auto displays = listDisplays(surface);
    nve::hybrid::ScreenRect placed{};
    std::function<void(uint32_t, const nve::hybrid::ScreenRect&)> bounds_cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      auto it = surfaces_.find(spec.surfaceId);
      if (it == surfaces_.end()) throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "surface not found");
      if (it->second.role != nve::hybrid::SurfaceRole::AnchoredFlyout) {
        throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface is not an AnchoredFlyout");
      }
      placed = compute_anchored_bounds_locked(
          spec.anchorKind, spec.anchorId, spec.anchorRect, spec.preferredEdge,
          it->second.bounds.width, it->second.bounds.height, displays);
      const int32_t rc = wm_.set_bounds(spec.surfaceId, detail::to_wm_rect(placed), 1.0f);
      if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "set_bounds failed");
      it->second.bounds = placed;
      bounds_cb = callbacks_.on_set_bounds;
    }
    if (bounds_cb) bounds_cb(spec.surfaceId, placed);
    emit_bounds_changed(nve::hybrid::SurfaceBoundsUpdate{
        spec.surfaceId, placed.x, placed.y, placed.width, placed.height, 1.0f});
  }

  void respondCloseRequest(NveSurfaceToken, uint32_t surface_id, bool allow) override {
    detail::validate_surface_id(surface_id);
    std::vector<uint32_t> closed_ids;
    std::function<void(uint32_t)> close_cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const int32_t rc = wm_.respond_close_request(surface_id, allow, closed_ids);
      if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "respond_close_request failed");
      erase_closed_locked(closed_ids);
      close_cb = callbacks_.on_close_surface;
    }
    for (uint32_t cid : closed_ids) {
      if (close_cb) close_cb(cid);
      emit_lifecycle(cid, nve::hybrid::SurfaceLifecycleKind::Closed);
    }
  }

  [[nodiscard]] size_t quit_request_count() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return quit_requests_;
  }

 protected:
  /// Subclasses apply OS-specific process presence (e.g. `HWND_MESSAGE`, `g_application_hold`,
  /// `QApplication::setQuitOnLastWindowClosed`). Default is a no-op returning `NVE_MOD_OK`.
  virtual int32_t apply_os_presence(nve::hybrid::AppPresence) noexcept { return NVE_MOD_OK; }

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
    nve::hybrid::SurfaceRole role = nve::hybrid::SurfaceRole::Primary;
    nve::hybrid::ScreenRect bounds{};
    nve::hybrid::SceneState state = nve::hybrid::SceneState::Normal;
  };

  void erase_closed_locked(const std::vector<uint32_t>& closed_ids) {
    for (uint32_t cid : closed_ids) {
      auto it = surfaces_.find(cid);
      if (it != surfaces_.end()) {
        if (it->second.singleton) singletons_.erase(it->second.key);
        surfaces_.erase(it);
      }
    }
  }

  [[nodiscard]] nve::hybrid::ScreenRect compute_anchored_bounds_locked(
      nve::hybrid::FlyoutAnchorKind anchor_kind, uint32_t anchor_id,
      const std::optional<nve::hybrid::ScreenRect>& anchor_rect, nve::hybrid::FlyoutEdge preferred_edge,
      float content_w, float content_h, const std::vector<nve::hybrid::DisplayInfo>& displays) const {
    std::optional<ResolvedAnchor> resolved;
    if (anchor_kind == nve::hybrid::FlyoutAnchorKind::StatusItem) {
      if (callbacks_.resolve_status_item_anchor) {
        resolved = callbacks_.resolve_status_item_anchor(anchor_id);
      }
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
    if (!resolved.has_value()) {
      return nve::hybrid::ScreenRect{0.0f, 0.0f, content_w, content_h};
    }
    // Select display containing the anchor center (fallback: primary or first display).
    const float cx = resolved->rect.x + resolved->rect.width * 0.5f;
    const float cy = resolved->rect.y + resolved->rect.height * 0.5f;
    NveWmRect work{0.0f, 0.0f, 1920.0f, 1080.0f};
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
      work = NveWmRect{best->workX, best->workY, best->workWidth, best->workHeight};
    }
    const auto placed = nve::host::compute_flyout_rect(
        detail::to_wm_rect(resolved->rect), content_w, content_h, work,
        static_cast<uint8_t>(preferred_edge), resolved->bar_edge,
        static_cast<float>(nve_app_scene_flyout_anchor_gap_px()),
        static_cast<float>(nve_app_scene_flyout_screen_margin_px()));
    return detail::from_wm_rect(placed.rect);
  }

  uint32_t open_or_reuse_surface(const nve::hybrid::SurfaceOpenSpec& spec) {
    const auto displays = (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout)
                              ? listDisplays(NveSurfaceToken{0u, 0u})
                              : std::vector<nve::hybrid::DisplayInfo>{};
    uint32_t sid = 0u;
    bool reused = false;
    bool woke_from_hibernation = false;
    nve::hybrid::ScreenRect resolved_bounds = spec.initialBounds;
    std::function<void(uint32_t, const nve::hybrid::SurfaceOpenSpec&, const nve::hybrid::ScreenRect&)> realize_cb;
    std::function<void(uint32_t, const nve::hybrid::ScreenRect&)> show_cb;
    std::function<void(uint32_t)> focus_cb;

    {
      std::lock_guard<std::mutex> lock(mu_);
      if (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout) {
        const uint32_t anchor_ref =
            spec.anchorKind == nve::hybrid::FlyoutAnchorKind::SurfaceRect ? spec.parentSurfaceId : spec.anchorId;
        resolved_bounds = compute_anchored_bounds_locked(
            spec.anchorKind, anchor_ref, spec.anchorRect, spec.preferredEdge,
            spec.initialBounds.width, spec.initialBounds.height, displays);
      }
      if (spec.singleton) {
        if (auto sit = singletons_.find(spec.surfaceKey); sit != singletons_.end()) {
          if (auto it = surfaces_.find(sit->second); it != surfaces_.end()) {
            sid = sit->second;
            reused = true;
            if (it->second.state == nve::hybrid::SceneState::Hibernated) {
              const int32_t s_rc = wm_.set_scene_state(sid, static_cast<uint8_t>(nve::hybrid::SceneState::Normal));
              if (s_rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(s_rc), "wake failed");
              it->second.state = nve::hybrid::SceneState::Normal;
              woke_from_hibernation = true;
            }
            if (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout) {
              (void)wm_.set_bounds(sid, detail::to_wm_rect(resolved_bounds), 1.0f);
              it->second.bounds = resolved_bounds;
            }
            const int32_t f_rc = wm_.focus_window(sid);
            if (f_rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(f_rc), "focus failed");
            show_cb = callbacks_.on_show_surface;
            focus_cb = callbacks_.on_focus_surface;
          }
        }
      }
      if (!reused) {
        while (surfaces_.contains(next_surface_id_) || next_surface_id_ == 0u) ++next_surface_id_;
        sid = next_surface_id_++;
        const NveWmOpenDesc desc = detail::to_wm_open_desc(spec, resolved_bounds);
        const int32_t rc = wm_.open_window(sid, desc, spec.title);
        if (rc != NVE_WM_OK) throw nve::host::DirectError(detail::map_wm_status(rc), "open_window failed");
        SurfaceRecord rec{};
        rec.key = spec.surfaceKey;
        rec.singleton = spec.singleton;
        rec.hibernate_on_dismiss = spec.hibernateOnDismiss;
        rec.role = spec.role;
        rec.bounds = resolved_bounds;
        rec.state = nve::hybrid::SceneState::Normal;
        if (spec.singleton) singletons_[spec.surfaceKey] = sid;
        surfaces_.emplace(sid, std::move(rec));
        realize_cb = callbacks_.on_realize_surface;
      }
    }

    if (reused) {
      if (woke_from_hibernation) {
        if (show_cb) show_cb(sid, resolved_bounds);
        emit_state_changed(sid, nve::hybrid::SceneState::Normal);
        emit_lifecycle(sid, nve::hybrid::SurfaceLifecycleKind::Shown);
      }
      if (focus_cb) focus_cb(sid);
      emit_lifecycle(sid, nve::hybrid::SurfaceLifecycleKind::Focused);
      return sid;
    }

    if (realize_cb) realize_cb(sid, spec, resolved_bounds);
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
  nve::host::WindowManagerHost wm_;
  nve::host::ToggleDebounce debounce_;
  std::optional<uint64_t> clock_override_ns_;
  uint32_t next_surface_id_ = 2u;  // reserves SurfaceId(1) for root/controller by default
  std::unordered_map<uint32_t, SurfaceRecord> surfaces_;
  std::unordered_map<std::string, uint32_t> singletons_;
  SceneHostCallbacks callbacks_;
  size_t quit_requests_ = 0u;
};

}  // namespace nve::app_scene
