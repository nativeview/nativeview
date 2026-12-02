#include "NveAppSceneAppleInternal.hpp"

#include <algorithm>
#include <utility>

namespace nve::app_scene {

using nve::hybrid::AppPresence;
using nve::hybrid::AppSceneCapabilities;
using nve::hybrid::DisplayInfo;
using nve::hybrid::FlyoutAnchorKind;
using nve::hybrid::FlyoutReanchorSpec;
using nve::hybrid::SceneState;
using nve::hybrid::ScreenRect;
using nve::hybrid::SurfaceBoundsUpdate;
using nve::hybrid::SurfaceLifecycleKind;
using nve::hybrid::SurfaceOpenSpec;
using nve::hybrid::SurfaceRole;

AppleAppSceneHost::AppleAppSceneHost(NveDirectEventSink event_sink)
    : impl_(std::make_unique<Impl>(this, event_sink)) {}

AppleAppSceneHost::~AppleAppSceneHost() = default;

void AppleAppSceneHost::set_event_sink(NveDirectEventSink sink) noexcept {
  if (!impl_) return;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->alive) impl_->sink = sink;
  }
  if (sink.emit_fn != nullptr && impl_->core != nullptr) {
    nve_as_apple_core_set_callbacks(impl_->core, NveAsAppleCallbacks{
                                                     .ctx = impl_.get(),
                                                     .on_displays_changed =
                                                         &Impl::on_displays_changed_trampoline,
                                                     .on_flyout_dismissed =
                                                         &Impl::on_flyout_dismissed_trampoline,
                                                 });
  }
}

void AppleAppSceneHost::set_delegate(HostDelegate delegate) {
  if (!impl_) return;
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->delegate = std::move(delegate);
}

void AppleAppSceneHost::shutdown() noexcept {
  if (impl_) impl_->shutdown();
}

bool AppleAppSceneHost::register_initial_surface(uint32_t surface_id, std::string_view key,
                                                 uint8_t presentation_kind, AppPresence presence,
                                                 float width, float height) {
  if (!impl_ || surface_id == 0u) return false;
  PresenceSyncArgs presence_args{};
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    impl_->requested_presence = presence;
    (void)impl_->wm.set_presence(static_cast<uint8_t>(presence));
    NveWmOpenDesc desc{};
    desc.presentation_kind = presentation_kind;
    desc.bounds = NveWmRect{0.0f, 0.0f, width > 0.0f ? width : 640.0f,
                            height > 0.0f ? height : 420.0f};
    if (impl_->wm.open_window(surface_id, desc, key) != NVE_WM_OK) return false;
    const bool is_headless = (presentation_kind == NVE_WM_PRES_HEADLESS);
    SurfaceOpenSpec spec{};
    spec.surfaceKey = std::string(key);
    spec.singleton = !is_headless;
    spec.role = SurfaceRole::Primary;
    spec.initialBounds = ScreenRect{0.0f, 0.0f, desc.bounds.width, desc.bounds.height};
    impl_->surfaces[surface_id] = ManagedEntry{
        .spec = std::move(spec),
        .is_headless = is_headless,
        .hibernated = false,
        .scale_factor = 1.0f,
    };
    if (!is_headless) impl_->singletons[std::string(key)] = surface_id;
    if (impl_->next_surface_id <= surface_id) impl_->next_surface_id = surface_id + 1u;
    impl_->drain_wm_events_locked();
    presence_args = impl_->presence_sync_args_locked();
  }
  (void)impl_->apply_presence_unlocked(presence_args);
  impl_->emit_presence(presence);
  return true;
}

bool AppleAppSceneHost::register_host_surface(uint32_t surface_id, const NveWmOpenDesc& desc,
                                              std::string_view title) {
  if (!impl_ || surface_id == 0u) return false;
  PresenceSyncArgs presence_args{};
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->surfaces.find(surface_id) != impl_->surfaces.end()) return true;
    if (impl_->wm.open_window(surface_id, desc, title) != NVE_WM_OK) return false;
    const bool is_headless = (desc.presentation_kind == NVE_WM_PRES_HEADLESS);
    SurfaceOpenSpec spec{};
    spec.surfaceKey = std::string(title);
    spec.title = std::string(title);
    spec.role = desc.presentation_kind == NVE_WM_PRES_ANCHORED_FLYOUT
                    ? SurfaceRole::AnchoredFlyout
                    : (desc.presentation_kind == NVE_WM_PRES_SHEET ? SurfaceRole::Sheet
                                                                   : SurfaceRole::Secondary);
    spec.parentSurfaceId = desc.parent_surface_id;
    spec.flags = desc.flags;
    spec.initialBounds = ScreenRect{desc.bounds.x, desc.bounds.y, desc.bounds.width, desc.bounds.height};
    impl_->surfaces[surface_id] = ManagedEntry{
        .spec = std::move(spec),
        .is_headless = is_headless,
        .hibernated = false,
        .scale_factor = 1.0f,
    };
    if (impl_->next_surface_id <= surface_id) impl_->next_surface_id = surface_id + 1u;
    impl_->drain_wm_events_locked();
    presence_args = impl_->presence_sync_args_locked();
  }
  (void)impl_->apply_presence_unlocked(presence_args);
  return true;
}

std::optional<ScreenRect> AppleAppSceneHost::compute_flyout_bounds_for_size(uint32_t surface_id,
                                                                            float content_width,
                                                                            float content_height) {
  if (!impl_) return std::nullopt;
  SurfaceOpenSpec spec{};
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    const auto it = impl_->surfaces.find(surface_id);
    if (it == impl_->surfaces.end() || it->second.spec.role != SurfaceRole::AnchoredFlyout) {
      return std::nullopt;
    }
    spec = it->second.spec;
  }
  float w = (std::isfinite(content_width) && content_width > 0.0f) ? content_width
                                                                   : spec.initialBounds.width;
  float h = (std::isfinite(content_height) && content_height > 0.0f) ? content_height
                                                                     : spec.initialBounds.height;
  if (spec.minSize.has_value()) {
    w = std::max(w, spec.minSize->width);
    h = std::max(h, spec.minSize->height);
  }
  if (spec.maxSize.has_value()) {
    w = std::min(w, spec.maxSize->width);
    h = std::min(h, spec.maxSize->height);
  }
  return impl_->resolve_flyout(spec, w, h).bounds;
}

void AppleAppSceneHost::handle_transient_dismiss(uint32_t surface_id, bool by_escape,
                                                 std::optional<std::pair<float, float>> click_point) {
  if (!impl_) return;
  bool hibernate = false;
  HostDelegate del_copy{};
  std::vector<uint32_t> closed;
  PresenceSyncArgs presence_args{};
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    const auto it = impl_->surfaces.find(surface_id);
    if (it == impl_->surfaces.end()) return;
    del_copy = impl_->delegate;
    if (!by_escape) {
      const auto a = it->second.last_anchor.has_value() ? it->second.last_anchor
                                                        : it->second.spec.anchorRect;
      /* Only arm ToggleDebounce when focus-loss/popover-close occurred without an outside point
       * OR when the outside click landed inside the status-item anchor rect (M2). */
      const bool should_arm =
          !click_point.has_value() ||
          (a.has_value() &&
           detail::rect_contains_point(*a, click_point->first, click_point->second));
      if (should_arm) {
        std::optional<NveWmRect> anchor;
        if (a.has_value()) anchor = NveWmRect{a->x, a->y, a->width, a->height};
        impl_->debounce.record_dismissal(impl_->now_ns_locked(), anchor);
      }
    }
    hibernate = it->second.spec.hibernateOnDismiss;
    if (hibernate) {
      if (it->second.hibernated) return;
      it->second.hibernated = true;
      (void)impl_->wm.set_scene_state(surface_id, static_cast<uint8_t>(SceneState::Hibernated));
    } else {
      (void)impl_->wm.close_window(surface_id, closed);
      for (uint32_t cid : closed) {
        if (const auto cit = impl_->surfaces.find(cid); cit != impl_->surfaces.end()) {
          if (cit->second.spec.singleton && !cit->second.is_headless) {
            impl_->singletons.erase(cit->second.spec.surfaceKey);
          }
          impl_->surfaces.erase(cit);
        }
      }
    }
    impl_->drain_wm_events_locked();
    presence_args = impl_->presence_sync_args_locked();
  }
  (void)impl_->apply_presence_unlocked(presence_args);
  impl_->emit_lifecycle(
      surface_id,
      by_escape ? SurfaceLifecycleKind::DismissedEscape : SurfaceLifecycleKind::DismissedOutside);
  if (hibernate) {
    if (del_copy.on_hibernate_surface) del_copy.on_hibernate_surface(surface_id);
    impl_->emit_state(surface_id, SceneState::Hibernated);
    impl_->emit_lifecycle(surface_id, SurfaceLifecycleKind::Hibernated);
  } else {
    if (del_copy.on_close_surfaces && !closed.empty()) del_copy.on_close_surfaces(closed);
    for (uint32_t cid : closed) impl_->emit_lifecycle(cid, SurfaceLifecycleKind::Closed);
  }
}

bool AppleAppSceneHost::request_os_close(uint32_t surface_id) {
  if (!impl_ || surface_id == 0u) return false;
  bool emitted = false;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->surfaces.find(surface_id) == impl_->surfaces.end()) return false;
    if (impl_->wm.request_close(surface_id, emitted) != NVE_WM_OK) return false;
    impl_->drain_wm_events_locked();
  }
  if (emitted) impl_->emit_lifecycle(surface_id, SurfaceLifecycleKind::CloseRequested);
  return true;
}

std::vector<uint32_t> AppleAppSceneHost::on_os_surface_closed(uint32_t surface_id) {
  std::vector<uint32_t> closed;
  if (!impl_) return closed;
  PresenceSyncArgs presence_args{};
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    (void)impl_->wm.close_window(surface_id, closed);
    for (uint32_t cid : closed) {
      if (const auto cit = impl_->surfaces.find(cid); cit != impl_->surfaces.end()) {
        if (cit->second.spec.singleton && !cit->second.is_headless) {
          impl_->singletons.erase(cit->second.spec.surfaceKey);
        }
        impl_->surfaces.erase(cit);
      }
    }
    impl_->drain_wm_events_locked();
    presence_args = impl_->presence_sync_args_locked();
  }
  (void)impl_->apply_presence_unlocked(presence_args);
  for (uint32_t cid : closed) impl_->emit_lifecycle(cid, SurfaceLifecycleKind::Closed);
  return closed;
}

bool AppleAppSceneHost::on_os_surface_focused(uint32_t surface_id, bool focused,
                                              uint32_t* out_modal_blocker) {
  if (out_modal_blocker != nullptr) *out_modal_blocker = 0u;
  if (!impl_) return false;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->surfaces.find(surface_id) == impl_->surfaces.end()) return false;
    if (focused) {
      uint32_t blocker = 0u;
      const int32_t rc = impl_->wm.focus_window(surface_id, &blocker);
      impl_->drain_wm_events_locked();
      if (rc == NVE_WM_BLOCKED_BY_MODAL) {
        if (out_modal_blocker != nullptr) *out_modal_blocker = blocker;
        return false;
      }
    }
  }
  impl_->emit_lifecycle(
      surface_id, focused ? SurfaceLifecycleKind::Focused : SurfaceLifecycleKind::Blurred);
  return true;
}

void AppleAppSceneHost::on_os_surface_bounds_changed(uint32_t surface_id, const ScreenRect& bounds,
                                                     float scale_factor) {
  if (!impl_) return;
  const float scale = (std::isfinite(scale_factor) && scale_factor > 0.0f) ? scale_factor : 1.0f;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (const auto it = impl_->surfaces.find(surface_id); it != impl_->surfaces.end()) {
      it->second.spec.initialBounds = bounds;
      it->second.scale_factor = scale;
    } else {
      return;
    }
    (void)impl_->wm.set_bounds(
        surface_id, NveWmRect{bounds.x, bounds.y, bounds.width, bounds.height}, scale);
    impl_->drain_wm_events_locked();
  }
  impl_->emit_bounds(SurfaceBoundsUpdate{
      .surfaceId = surface_id,
      .x = bounds.x,
      .y = bounds.y,
      .width = bounds.width,
      .height = bounds.height,
      .scaleFactor = scale,
  });
}

bool AppleAppSceneHost::should_exit_on_last_window_closed() const noexcept {
  if (!impl_) return true;
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->wm.should_exit_on_last_window_closed();
}

AppPresence AppleAppSceneHost::effective_presence() const noexcept {
  if (!impl_) return AppPresence::Standard;
  std::lock_guard<std::mutex> lock(impl_->mu);
  return static_cast<AppPresence>(impl_->wm.effective_presence());
}

AppPresence AppleAppSceneHost::requested_presence() const noexcept {
  if (!impl_) return AppPresence::Standard;
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->requested_presence;
}

uint32_t AppleAppSceneHost::active_modal_blocker(uint32_t surface_id) const noexcept {
  if (!impl_) return 0u;
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->wm.active_modal_blocker(surface_id);
}

uint32_t AppleAppSceneHost::focused_surface_id() const noexcept {
  if (!impl_) return 0u;
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->wm.focused_window();
}

uint32_t AppleAppSceneHost::primary_surface_id() const noexcept {
  if (!impl_) return 0u;
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->wm.primary_window();
}

bool AppleAppSceneHost::is_surface_open(uint32_t surface_id) const noexcept {
  if (!impl_ || surface_id == 0u) return false;
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->surfaces.find(surface_id) != impl_->surfaces.end();
}

size_t AppleAppSceneHost::open_surface_count() const noexcept {
  if (!impl_) return 0u;
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->wm.open_count();
}

size_t AppleAppSceneHost::visible_surface_count() const noexcept {
  if (!impl_) return 0u;
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->wm.visible_count();
}

nve::host::WindowManagerHost& AppleAppSceneHost::window_manager() noexcept { return impl_->wm; }
void* AppleAppSceneHost::raw_apple_core() const noexcept { return impl_ ? impl_->core : nullptr; }

AppSceneCapabilities AppleAppSceneHost::capabilities(NveSurfaceToken) {
  NveAsAppleCapabilities raw{};
  nve_as_apple_capabilities(&raw);
  return AppSceneCapabilities{
      .supportsMultiSurface = raw.supports_multi_surface != 0u,
      .supportsAccessoryMode = raw.supports_accessory_mode != 0u,
      .supportsAnchoredFlyout = raw.supports_anchored_flyout != 0u,
      .supportsStatusItemAnchor = raw.supports_status_item_anchor != 0u,
      .supportsGlobalPositioning = raw.supports_global_positioning != 0u,
      .supportsSheet = raw.supports_sheet != 0u,
      .supportsPip = raw.supports_pip != 0u,
      .supportsBackdropMaterial = raw.supports_backdrop_material != 0u,
      .supportsAppBadge = raw.supports_app_badge != 0u,
  };
}

void AppleAppSceneHost::setAppPresence(NveSurfaceToken, AppPresence presence) {
  PresenceSyncArgs args{};
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    impl_->requested_presence = presence;
    (void)impl_->wm.set_presence(static_cast<uint8_t>(presence));
    impl_->drain_wm_events_locked();
    args = impl_->presence_sync_args_locked();
  }
  const int32_t rc = impl_->apply_presence_unlocked(args);
  if (rc != NVE_AS_APPLE_OK) throw nve::host::DirectError(rc, "setAppPresence failed");
  impl_->emit_presence(presence);
}

void AppleAppSceneHost::setAppBadge(NveSurfaceToken, const std::optional<std::string>& label) {
  if (label.has_value() && nve::host::ascii_has_nul(*label)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "badge label contains NUL");
  }
  const int32_t rc = nve_as_apple_set_badge(
      impl_->core, label.has_value() ? 1u : 0u,
      (label.has_value() && !label->empty()) ? reinterpret_cast<const uint8_t*>(label->data())
                                             : nullptr,
      label.has_value() ? label->size() : 0u);
  if (rc != NVE_AS_APPLE_OK) throw nve::host::DirectError(rc, "setAppBadge failed");
}

void AppleAppSceneHost::requestAppQuit(NveSurfaceToken) {
  std::function<void()> cb;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    cb = impl_->delegate.on_request_app_quit;
  }
  if (cb) cb();
}

uint32_t AppleAppSceneHost::openSurface(NveSurfaceToken, const SurfaceOpenSpec& spec) {
  return impl_->open_or_reuse(spec);
}

std::optional<uint32_t> AppleAppSceneHost::toggleSurface(NveSurfaceToken,
                                                         const SurfaceOpenSpec& spec) {
  detail::validate_open_spec(spec);
  std::optional<ScreenRect> resolved_rect = spec.anchorRect;
  if (spec.anchorKind == FlyoutAnchorKind::StatusItem && spec.anchorId != 0u) {
    decltype(HostDelegate::resolve_status_item) resolver;
    {
      std::lock_guard<std::mutex> lock(impl_->mu);
      resolver = impl_->delegate.resolve_status_item;
    }
    if (resolver) {
      if (const auto live = resolver(spec.anchorId); live.has_value()) resolved_rect = live->rect;
    }
  }
  std::optional<std::pair<float, float>> pt;
  if (resolved_rect.has_value()) {
    pt = std::make_pair(resolved_rect->x + resolved_rect->width * 0.5f,
                        resolved_rect->y + resolved_rect->height * 0.5f);
  }
  uint32_t visible_existing = 0u;
  bool force_close = true;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (spec.role == SurfaceRole::AnchoredFlyout &&
        spec.anchorKind == FlyoutAnchorKind::StatusItem &&
        impl_->debounce.should_suppress_reopen(impl_->now_ns_locked(), pt)) {
      impl_->debounce.clear();
      return std::nullopt;
    }
    if (const auto it = impl_->singletons.find(spec.surfaceKey); it != impl_->singletons.end()) {
      if (const auto sit = impl_->surfaces.find(it->second);
          sit != impl_->surfaces.end() && !sit->second.is_headless && !sit->second.hibernated) {
        visible_existing = it->second;
        force_close = !sit->second.spec.hibernateOnDismiss;
      }
    }
  }
  if (visible_existing != 0u) {
    impl_->close_or_hibernate(visible_existing, force_close);
    return std::nullopt;
  }
  SurfaceOpenSpec singleton_spec = spec;
  singleton_spec.singleton = true;
  return impl_->open_or_reuse(singleton_spec);
}

void AppleAppSceneHost::closeSurface(NveSurfaceToken, uint32_t surfaceId, bool force) {
  if (surfaceId == 0u) throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surfaceId must be > 0");
  impl_->close_or_hibernate(surfaceId, force);
}

void AppleAppSceneHost::focusSurface(NveSurfaceToken, uint32_t surfaceId) {
  if (surfaceId == 0u) throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surfaceId must be > 0");
  std::function<void(uint32_t)> cb;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->wm.focus_window(surfaceId) != NVE_WM_OK) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "focusSurface failed or modal-blocked");
    }
    impl_->drain_wm_events_locked();
    cb = impl_->delegate.on_focus_surface;
  }
  if (cb) cb(surfaceId);
  impl_->emit_lifecycle(surfaceId, SurfaceLifecycleKind::Focused);
}

void AppleAppSceneHost::setSurfaceTitle(NveSurfaceToken, uint32_t surfaceId,
                                        std::string_view title) {
  if (surfaceId == 0u || title.size() > nve_app_scene_max_window_title_bytes() ||
      nve::host::ascii_has_nul(title)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "invalid setSurfaceTitle");
  }
  std::function<void(uint32_t, std::string_view)> cb;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->wm.set_title(surfaceId, title) != NVE_WM_OK) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface not found");
    }
    impl_->drain_wm_events_locked();
    cb = impl_->delegate.on_set_title;
  }
  if (cb) cb(surfaceId, title);
}

void AppleAppSceneHost::setSurfaceBounds(NveSurfaceToken, uint32_t surfaceId,
                                         const ScreenRect& bounds) {
  if (surfaceId == 0u) throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surfaceId must be > 0");
  detail::validate_rect(bounds, true);
  const float scale = detail::pick_work_area(detail::query_displays_vec(), bounds).second;
  std::function<void(uint32_t, const ScreenRect&)> cb;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->wm.set_bounds(
            surfaceId, NveWmRect{bounds.x, bounds.y, bounds.width, bounds.height}, scale) !=
        NVE_WM_OK) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface not found");
    }
    if (const auto it = impl_->surfaces.find(surfaceId); it != impl_->surfaces.end()) {
      it->second.spec.initialBounds = bounds;
      it->second.scale_factor = scale;
    }
    impl_->drain_wm_events_locked();
    cb = impl_->delegate.on_set_bounds;
  }
  if (cb) cb(surfaceId, bounds);
  impl_->emit_bounds(SurfaceBoundsUpdate{
      .surfaceId = surfaceId,
      .x = bounds.x,
      .y = bounds.y,
      .width = bounds.width,
      .height = bounds.height,
      .scaleFactor = scale,
  });
}

void AppleAppSceneHost::setSurfaceState(NveSurfaceToken, uint32_t surfaceId, SceneState state) {
  if (surfaceId == 0u) throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surfaceId must be > 0");
  std::function<void(uint32_t, SceneState)> cb;
  PresenceSyncArgs presence_args{};
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->wm.set_scene_state(surfaceId, static_cast<uint8_t>(state)) != NVE_WM_OK) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface not found");
    }
    if (const auto it = impl_->surfaces.find(surfaceId); it != impl_->surfaces.end()) {
      it->second.hibernated = (state == SceneState::Hibernated);
    }
    impl_->drain_wm_events_locked();
    presence_args = impl_->presence_sync_args_locked();
    cb = impl_->delegate.on_set_state;
  }
  (void)impl_->apply_presence_unlocked(presence_args);
  if (cb) cb(surfaceId, state);
  impl_->emit_state(surfaceId, state);
}

void AppleAppSceneHost::reanchorFlyout(NveSurfaceToken, const FlyoutReanchorSpec& spec) {
  if (spec.surfaceId == 0u || spec.anchorKind == FlyoutAnchorKind::None) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "invalid FlyoutReanchorSpec");
  }
  if (spec.anchorRect.has_value()) detail::validate_rect(*spec.anchorRect, true);
  SurfaceOpenSpec candidate{};
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    const auto it = impl_->surfaces.find(spec.surfaceId);
    if (it == impl_->surfaces.end() || it->second.spec.role != SurfaceRole::AnchoredFlyout) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface is not an AnchoredFlyout");
    }
    candidate = it->second.spec;
    candidate.anchorKind = spec.anchorKind;
    candidate.anchorId = spec.anchorId;
    candidate.anchorRect = spec.anchorRect;
    candidate.preferredEdge = spec.preferredEdge;
  }
  const auto resolved =
      impl_->resolve_flyout(candidate, candidate.initialBounds.width, candidate.initialBounds.height);
  std::function<void(uint32_t, const ScreenRect&)> cb;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    const auto it = impl_->surfaces.find(spec.surfaceId);
    if (it == impl_->surfaces.end()) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface not found");
    }
    if (impl_->wm.set_bounds(
            spec.surfaceId,
            NveWmRect{resolved.bounds.x, resolved.bounds.y, resolved.bounds.width,
                      resolved.bounds.height},
            resolved.scale_factor) != NVE_WM_OK) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "reanchor set_bounds failed");
    }
    it->second.spec = candidate;
    it->second.spec.initialBounds = resolved.bounds;
    it->second.scale_factor = resolved.scale_factor;
    it->second.last_anchor = resolved.anchor_rect;
    it->second.last_status_item = resolved.status_item;
    impl_->drain_wm_events_locked();
    cb = impl_->delegate.on_reanchor_flyout;
  }
  if (cb) cb(spec.surfaceId, resolved.bounds);
  impl_->emit_bounds(SurfaceBoundsUpdate{
      .surfaceId = spec.surfaceId,
      .x = resolved.bounds.x,
      .y = resolved.bounds.y,
      .width = resolved.bounds.width,
      .height = resolved.bounds.height,
      .scaleFactor = resolved.scale_factor,
  });
}

void AppleAppSceneHost::respondCloseRequest(NveSurfaceToken, uint32_t surfaceId, bool allow) {
  if (surfaceId == 0u) throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surfaceId must be > 0");
  std::vector<uint32_t> closed;
  std::function<void(const std::vector<uint32_t>&)> cb;
  PresenceSyncArgs presence_args{};
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->wm.respond_close_request(surfaceId, allow, closed) != NVE_WM_OK) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "respondCloseRequest failed");
    }
    for (uint32_t cid : closed) {
      if (const auto cit = impl_->surfaces.find(cid); cit != impl_->surfaces.end()) {
        if (cit->second.spec.singleton && !cit->second.is_headless) {
          impl_->singletons.erase(cit->second.spec.surfaceKey);
        }
        impl_->surfaces.erase(cit);
      }
    }
    impl_->drain_wm_events_locked();
    presence_args = impl_->presence_sync_args_locked();
    cb = impl_->delegate.on_close_surfaces;
  }
  (void)impl_->apply_presence_unlocked(presence_args);
  if (cb && !closed.empty()) cb(closed);
  for (uint32_t cid : closed) impl_->emit_lifecycle(cid, SurfaceLifecycleKind::Closed);
}

std::vector<DisplayInfo> AppleAppSceneHost::listDisplays(NveSurfaceToken) { return detail::query_displays_vec(); }
uint8_t AppleAppSceneHost::activation_policy() const noexcept { return nve_as_apple_activation_policy(); }

std::optional<std::string> AppleAppSceneHost::badge_label() const {
  std::string out;
  auto cb = [](void* ctx, const uint8_t* ptr, size_t len) {
    if (ptr != nullptr && len > 0u) static_cast<std::string*>(ctx)->assign(reinterpret_cast<const char*>(ptr), len);
  };
  return (nve_as_apple_get_badge(cb, &out) == 0u || out.empty()) ? std::nullopt : std::optional<std::string>(std::move(out));
}

void AppleAppSceneHost::set_synthetic_clock_ns(std::optional<uint64_t> now_ns) noexcept {
  if (!impl_) return;
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->synthetic_now_ns = now_ns;
}

void AppleAppSceneHost::notify_screen_parameters_changed_for_test() noexcept {
  if (impl_ && impl_->core != nullptr) nve_as_apple_notify_screen_parameters_changed_for_test(impl_->core);
}

}  // namespace nve::app_scene
