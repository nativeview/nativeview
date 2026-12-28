// Shared C++20 ingress validation, single-source `WindowManagerHost` (`nv_wm_*`),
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

#include "validation.hpp"
#include "progress.hpp"

#include <nv/host/clock.hpp>

namespace nv::app_scene {

/// Platform-agnostic `AppSceneProvider` controller shared by Windows, GTK4, and Qt 6 leaves.
/// Supports binding a shell's single shared `WindowManagerHost` + `ToggleDebounce` so zero hosts
/// run duplicate window-graph / toggle-debounce state machines.
class AppSceneHostBase : public nv::hybrid::AppSceneProvider {
 public:
  explicit AppSceneHostBase(NvDirectEventSink sink = {nullptr, nullptr})
      : sink_(std::make_shared<AppSceneSinkGuard>(sink)),
        owned_debounce_(nv_app_scene_tray_toggle_debounce_ms()) {}

  ~AppSceneHostBase() override { shutdown(); }

  /// Binds a shell's single-source `WindowManagerHost` and `ToggleDebounce` (pass `nullptr` to
  /// revert to the internal standalone instances). Caller must ensure bound objects outlive hooks.
  void bind_window_manager(nv::host::WindowManagerHost* wm,
                           nv::host::ToggleDebounce* debounce) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    wm_ptr_ = wm != nullptr ? wm : &owned_wm_;
    debounce_ptr_ = debounce != nullptr ? debounce : &owned_debounce_;
  }

  void set_event_sink(NvDirectEventSink sink) noexcept {
    sink_->set_sink(sink);
    if (sink.emit_fn != nullptr) push_retained_snapshots();
  }

  void set_target_surface(NvSurfaceToken token) noexcept { sink_->set_target_surface(token); }

  void set_callbacks(SceneHostCallbacks callbacks) {
    std::lock_guard<std::mutex> lock(mu_);
    callbacks_ = std::move(callbacks);
  }

  void shutdown() noexcept {
    sink_->invalidate();
    clear_progress();
  }

  void setAppProgress(NvSurfaceToken, const nv::hybrid::AppProgress& progress) override {
    std::lock_guard<std::mutex> lock(progress_mu_);
    const detail::Progress state(progress);
    apply_progress(state);
    progress_active_ = state.visible;
  }

  /// Registers a pre-existing surface (e.g. `SurfaceId(1)` controller or primary window).
  /// Pass `open_in_wm = false` when the bound shell WM already opened `surface_id` in `wm()`.
  bool register_existing_surface(uint32_t surface_id, std::string surface_key,
                                 const NvWmOpenDesc& desc, std::string_view title = {},
                                 bool singleton = true, bool hibernate_on_dismiss = false,
                                 nv::hybrid::SurfaceRole role = nv::hybrid::SurfaceRole::Primary,
                                 bool close_veto = false, bool open_in_wm = true) {
    std::lock_guard<std::mutex> lock(mu_);
    if (open_in_wm) {
      if (wm().open_window(surface_id, desc, title) != NV_WM_OK) return false;
      wm().drain_discard();
    }
    SurfaceRecord rec{};
    rec.key = std::move(surface_key);
    rec.singleton = singleton;
    rec.hibernate_on_dismiss = hibernate_on_dismiss;
    rec.close_veto = close_veto;
    rec.role = role;
    rec.bounds = detail::from_wm_rect(desc.bounds);
    rec.state = static_cast<nv::hybrid::SceneState>(desc.state);
    if (singleton && !rec.key.empty()) singletons_[rec.key] = surface_id;
    surfaces_.insert_or_assign(surface_id, std::move(rec));
    if (next_surface_id_ <= surface_id) next_surface_id_ = surface_id + 1u;
    return true;
  }

  /// Registers Surface 1 (`controller` for Accessory/Adaptive, `main` for Standard).
  void register_root_surface(uint8_t presence, int width, int height, std::string_view title,
                             bool open_in_wm = false, bool close_veto = false) {
    NvWmOpenDesc desc{};
    const bool headless = (presence == 2u || presence == 3u);
    desc.presentation_kind = headless ? NV_WM_PRES_HEADLESS : NV_WM_PRES_PRIMARY;
    if (!headless) {
      desc.bounds = NvWmRect{0.0f, 0.0f, static_cast<float>(width), static_cast<float>(height)};
    }
    (void)register_existing_surface(
        1u, headless ? "controller" : "main", desc, headless ? "controller" : title, true, false,
        nv::hybrid::SurfaceRole::Primary, close_veto, open_in_wm);
  }

  /// Handles an OS window close button (`WM_CLOSE` / GTK `close-request` / Qt `QEvent::Close`).
  /// Returns `true` if `AppScene` took ownership (hibernated or emitted `CloseRequested` awaiting
  /// `respondCloseRequest`), or `false` to let the shell close immediately.
  bool handle_os_close_request(uint32_t surface_id);

  /// Records a transient flyout dismissal (`WM_ACTIVATE(WA_INACTIVE)` / `notify::is-active` /
  /// `QEvent::WindowDeactivate`) in the single `ToggleDebounce`, emits `DismissedOutside` BEFORE
  /// teardown, and hibernates or closes the surface. No-ops if missing or already hibernated.
  void notify_flyout_dismissed(uint32_t surface_id, nv::hybrid::SurfaceLifecycleKind kind,
                               std::optional<nv::hybrid::ScreenRect> anchor_rect = std::nullopt,
                               uint64_t now_ns = 0u);

  /// Notifies `AppScene` that `surface_id` was closed externally by the host shell.
  void notify_surface_closed_external(uint32_t surface_id) {
    std::vector<uint32_t> closed_ids;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (!surfaces_.contains(surface_id)) return;
      if (wm().close_window(surface_id, closed_ids) == NV_WM_OK) {
        wm().drain_discard();
      } else {
        closed_ids.push_back(surface_id);
      }
      erase_closed_locked(closed_ids);
    }
    for (uint32_t cid : closed_ids) {
      emit_lifecycle(cid, nv::hybrid::SurfaceLifecycleKind::Closed);
    }
  }

  /// Re-computes anchored placement for an intrinsic-sized flyout on its actual target display
  /// (so bottom/right-edge flyouts grow upward/leftward without gaps or clipping), updates `wm()`,
  /// and emits `SurfaceBoundsChanged` with the display's actual `scaleFactor`.
  std::optional<nv::hybrid::ScreenRect> reposition_intrinsic_flyout(uint32_t surface_id,
                                                                     float measured_w,
                                                                     float measured_h);

  /// Resolves the work area of the display containing `surface_id` (fallback: primary display).
  [[nodiscard]] NvWmRect work_area_for_surface(uint32_t surface_id) {
    const auto displays = listDisplays(NvSurfaceToken{0u, 0u});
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
      if (d.isPrimary) return NvWmRect{d.workX, d.workY, d.workWidth, d.workHeight};
    }
    if (!displays.empty()) {
      const auto& d = displays.front();
      return NvWmRect{d.workX, d.workY, d.workWidth, d.workHeight};
    }
    return NvWmRect{0.0f, 0.0f, 1920.0f, 1040.0f};
  }

  void notify_displays_changed(const std::vector<nv::hybrid::DisplayInfo>& displays) noexcept {
    NvDirectEventSink s{};
    NvSurfaceToken tok{};
    if (sink_->snapshot(s, tok)) {
      (void)nv::hybrid::AppSceneHostRegistration::pushDisplaysChanged(s, tok, displays);
    }
  }

  void set_clock_override_ns(std::optional<uint64_t> now_ns) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    clock_override_ns_ = now_ns;
  }

  [[nodiscard]] nv::hybrid::AppPresence effective_presence() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return static_cast<nv::hybrid::AppPresence>(wm().effective_presence());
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

  // --- AppSceneProvider overrides ---
  void setAppPresence(NvSurfaceToken, nv::hybrid::AppPresence presence) override {
    const int32_t os_rc = apply_os_presence(presence);
    if (os_rc < 0) throw nv::host::DirectError(os_rc, "failed to apply app presence");
    std::function<void(nv::hybrid::AppPresence)> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      (void)wm().set_presence(static_cast<uint8_t>(presence));
      wm().drain_discard();
      cb = callbacks_.on_presence_changed;
    }
    if (cb) dispatch_ui_sync([cb = std::move(cb), presence] { cb(presence); });
    emit_presence_changed(presence);
  }

  void requestAppQuit(NvSurfaceToken) override {
    std::function<void()> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      ++quit_requests_;
      cb = callbacks_.on_quit_requested;
    }
    if (cb) dispatch_ui_sync(std::move(cb));
  }

  uint32_t openSurface(NvSurfaceToken, const nv::hybrid::SurfaceOpenSpec& spec) override {
    detail::validate_open_spec(spec);
    return open_or_reuse_surface(spec);
  }

  std::optional<uint32_t> toggleSurface(NvSurfaceToken, const nv::hybrid::SurfaceOpenSpec& spec) override;

  void closeSurface(NvSurfaceToken, uint32_t surface_id, bool force) override;

  void focusSurface(NvSurfaceToken, uint32_t surface_id) override {
    detail::validate_surface_id(surface_id);
    std::function<void(uint32_t)> focus_cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const int32_t rc = wm().focus_window(surface_id);
      wm().drain_discard();
      if (rc != NV_WM_OK) throw nv::host::DirectError(detail::map_wm_status(rc), "focus_window failed");
      focus_cb = callbacks_.on_focus_surface;
    }
    if (focus_cb) dispatch_ui_sync([cb = std::move(focus_cb), surface_id] { cb(surface_id); });
    emit_lifecycle(surface_id, nv::hybrid::SurfaceLifecycleKind::Focused);
  }

  void setSurfaceTitle(NvSurfaceToken, uint32_t surface_id, std::string_view title) override {
    detail::validate_surface_id(surface_id);
    detail::validate_title(title);
    std::function<void(uint32_t, std::string_view)> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const int32_t rc = wm().set_title(surface_id, title);
      wm().drain_discard();
      if (rc != NV_WM_OK) throw nv::host::DirectError(detail::map_wm_status(rc), "set_title failed");
      cb = callbacks_.on_set_title;
    }
    if (cb) {
      std::string title_copy(title);
      dispatch_ui_sync([cb = std::move(cb), surface_id, title_copy = std::move(title_copy)] {
        cb(surface_id, title_copy);
      });
    }
  }

  void setSurfaceBounds(NvSurfaceToken surface, uint32_t surface_id,
                        const nv::hybrid::ScreenRect& bounds) override {
    detail::validate_surface_id(surface_id);
    detail::validate_rect(bounds, true);
    const auto displays = listDisplays(surface);
    const float scale = resolve_display_for_point(
                            displays, bounds.x + bounds.width * 0.5f, bounds.y + bounds.height * 0.5f)
                            .second;
    std::function<void(uint32_t, const nv::hybrid::ScreenRect&)> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const int32_t rc = wm().set_bounds(surface_id, detail::to_wm_rect(bounds), scale);
      wm().drain_discard();
      if (rc != NV_WM_OK) throw nv::host::DirectError(detail::map_wm_status(rc), "set_bounds failed");
      if (auto it = surfaces_.find(surface_id); it != surfaces_.end()) {
        it->second.bounds = bounds;
        it->second.scale_factor = scale;
      }
      cb = callbacks_.on_set_bounds;
    }
    if (cb) dispatch_ui_sync([cb = std::move(cb), surface_id, bounds] { cb(surface_id, bounds); });
    emit_bounds_changed(nv::hybrid::SurfaceBoundsUpdate{
        surface_id, bounds.x, bounds.y, bounds.width, bounds.height, scale});
  }

  void setSurfaceState(NvSurfaceToken, uint32_t surface_id, nv::hybrid::SceneState state) override;

  void reanchorFlyout(NvSurfaceToken surface, const nv::hybrid::FlyoutReanchorSpec& spec) override;

  void respondCloseRequest(NvSurfaceToken, uint32_t surface_id, bool allow) override {
    detail::validate_surface_id(surface_id);
    std::vector<uint32_t> closed_ids;
    std::function<void(uint32_t)> close_cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const int32_t rc = wm().respond_close_request(surface_id, allow, closed_ids);
      wm().drain_discard();
      if (rc != NV_WM_OK) throw nv::host::DirectError(detail::map_wm_status(rc), "respond_close_request failed");
      erase_closed_locked(closed_ids);
      close_cb = callbacks_.on_close_surface;
    }
    for (uint32_t cid : closed_ids) {
      if (close_cb) dispatch_ui_sync([cb = close_cb, cid] { cb(cid); });
      emit_lifecycle(cid, nv::hybrid::SurfaceLifecycleKind::Closed);
    }
  }

 protected:
  virtual void apply_progress(const detail::Progress&) noexcept {}
  void clear_progress() noexcept {
    std::lock_guard<std::mutex> lock(progress_mu_);
    if (progress_active_) {
      apply_progress(detail::Progress(nv::hybrid::AppProgress::Clear{}));
      progress_active_ = false;
    }
  }
  std::mutex progress_mu_;
  bool progress_active_ = false;

  /// Subclasses apply OS-specific process presence (Win32 `HWND_MESSAGE`, GTK `g_application_hold`,
  /// Qt `QApplication::setQuitOnLastWindowClosed`). Default is a no-op returning `NV_MOD_OK`.
  virtual int32_t apply_os_presence(nv::hybrid::AppPresence) noexcept { return NV_MOD_OK; }

  /// Subclasses marshal UI-thread realization hooks onto the native UI thread (running inline if
  /// already on the UI thread to prevent self-deadlock).
  virtual void dispatch_ui_sync(std::function<void()> fn) {
    if (fn) fn();
  }

  void push_retained_snapshots() noexcept {
    try {
      const auto displays = listDisplays(NvSurfaceToken{0u, 0u});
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
    nv::hybrid::SurfaceRole role = nv::hybrid::SurfaceRole::Primary;
    nv::hybrid::ScreenRect bounds{};
    float scale_factor = 1.0f;
    nv::hybrid::SceneState state = nv::hybrid::SceneState::Normal;
    nv::hybrid::FlyoutAnchorKind anchor_kind = nv::hybrid::FlyoutAnchorKind::None;
    uint32_t anchor_ref = 0u;
    nv::hybrid::FlyoutEdge preferred_edge = nv::hybrid::FlyoutEdge::Auto;
    std::optional<ResolvedAnchor> last_anchor{};
  };

  [[nodiscard]] nv::host::WindowManagerHost& wm() noexcept { return *wm_ptr_; }
  [[nodiscard]] const nv::host::WindowManagerHost& wm() const noexcept { return *wm_ptr_; }
  [[nodiscard]] nv::host::ToggleDebounce& debounce() noexcept { return *debounce_ptr_; }

  [[nodiscard]] std::optional<ResolvedAnchor> resolve_status_item_anchor_unlocked(uint32_t tray_id) const {
    std::function<std::optional<ResolvedAnchor>(uint32_t)> cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      cb = callbacks_.resolve_status_item_anchor;
    }
    return cb ? cb(tray_id) : std::nullopt;
  }

  [[nodiscard]] static std::pair<NvWmRect, float> resolve_display_for_point(
      const std::vector<nv::hybrid::DisplayInfo>& displays, float cx, float cy) noexcept {
    const nv::hybrid::DisplayInfo* best = nullptr;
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
      return {NvWmRect{best->workX, best->workY, best->workWidth, best->workHeight}, scale};
    }
    return {NvWmRect{0.0f, 0.0f, 1920.0f, 1080.0f}, 1.0f};
  }

  void erase_closed_locked(const std::vector<uint32_t>& closed_ids) {
    for (uint32_t cid : closed_ids) {
      auto it = surfaces_.find(cid);
      if (it != surfaces_.end()) {
        if (it->second.singleton) singletons_.erase(it->second.key);
        surfaces_.erase(it);
      }
    }
    if (!closed_ids.empty() && surfaces_.empty()) clear_progress();
  }

  [[nodiscard]] std::pair<nv::hybrid::ScreenRect, float> compute_anchored_bounds_locked(
      nv::hybrid::FlyoutAnchorKind anchor_kind, uint32_t anchor_id,
      const std::optional<nv::hybrid::ScreenRect>& anchor_rect,
      const std::optional<ResolvedAnchor>& pre_status_anchor, nv::hybrid::FlyoutEdge preferred_edge,
      float content_w, float content_h, const std::vector<nv::hybrid::DisplayInfo>& displays,
      std::optional<ResolvedAnchor>* out_anchor) const;

  uint32_t open_or_reuse_surface(const nv::hybrid::SurfaceOpenSpec& spec,
                                 std::optional<ResolvedAnchor> pre_anchor = std::nullopt);

  void emit_lifecycle(uint32_t sid, nv::hybrid::SurfaceLifecycleKind kind) noexcept {
    NvDirectEventSink s{};
    NvSurfaceToken tok{};
    if (sink_->snapshot(s, tok)) {
      (void)nv::hybrid::AppSceneHostRegistration::pushSurfaceLifecycle(s, tok, sid, kind);
    }
  }

  void emit_bounds_changed(const nv::hybrid::SurfaceBoundsUpdate& upd) noexcept {
    NvDirectEventSink s{};
    NvSurfaceToken tok{};
    if (sink_->snapshot(s, tok)) {
      (void)nv::hybrid::AppSceneHostRegistration::pushSurfaceBoundsChanged(s, tok, upd);
    }
  }

  void emit_state_changed(uint32_t sid, nv::hybrid::SceneState state) noexcept {
    NvDirectEventSink s{};
    NvSurfaceToken tok{};
    if (sink_->snapshot(s, tok)) {
      (void)nv::hybrid::AppSceneHostRegistration::pushSurfaceStateChanged(s, tok, sid, state);
    }
  }

  void emit_presence_changed(nv::hybrid::AppPresence presence) noexcept {
    NvDirectEventSink s{};
    NvSurfaceToken tok{};
    if (sink_->snapshot(s, tok)) {
      (void)nv::hybrid::AppSceneHostRegistration::pushPresenceChanged(s, tok, presence);
    }
  }

  mutable std::mutex mu_;
  std::shared_ptr<AppSceneSinkGuard> sink_;
  nv::host::WindowManagerHost owned_wm_;
  nv::host::ToggleDebounce owned_debounce_;
  nv::host::WindowManagerHost* wm_ptr_ = &owned_wm_;
  nv::host::ToggleDebounce* debounce_ptr_ = &owned_debounce_;
  std::optional<uint64_t> clock_override_ns_;
  uint32_t next_surface_id_ = 2u;  // reserves SurfaceId(1) for root/controller by default
  std::unordered_map<uint32_t, SurfaceRecord> surfaces_;
  std::unordered_map<std::string, uint32_t> singletons_;
  SceneHostCallbacks callbacks_;
  size_t quit_requests_ = 0u;
};

}  // namespace nv::app_scene

#include "host_ops.hpp"
