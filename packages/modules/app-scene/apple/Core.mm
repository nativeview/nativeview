#include "Internal.hpp"
#include <nv/app_scene/progress.hpp>

#include <algorithm>
#include <cstring>
#include <utility>

namespace nv::app_scene {

using nv::hybrid::AppPresence;
using nv::hybrid::AppSceneHostRegistration;
using nv::hybrid::DisplayInfo;
using nv::hybrid::FlyoutAnchorKind;
using nv::hybrid::SceneState;
using nv::hybrid::ScreenRect;
using nv::hybrid::SurfaceBoundsUpdate;
using nv::hybrid::SurfaceLifecycleKind;
using nv::hybrid::SurfaceOpenSpec;
using nv::hybrid::SurfaceRole;

std::optional<AppPresence> parse_presence_flag(const char* raw) noexcept {
  if (raw == nullptr) return std::nullopt;
  if (std::strcmp(raw, "standard") == 0) return AppPresence::Standard;
  if (std::strcmp(raw, "accessory") == 0) return AppPresence::Accessory;
  if (std::strcmp(raw, "adaptive") == 0) return AppPresence::Adaptive;
  return std::nullopt;
}

namespace detail {

void validate_rect(const ScreenRect& r, bool allow_zero) {
  const bool ok_fin =
      std::isfinite(r.x) && std::isfinite(r.y) && std::isfinite(r.width) && std::isfinite(r.height);
  const bool ok_dim = allow_zero ? (r.width >= 0.0f && r.height >= 0.0f)
                                 : (r.width > 0.0f && r.height > 0.0f);
  if (!ok_fin || !ok_dim) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid ScreenRect");
  }
}

void validate_open_spec(const SurfaceOpenSpec& spec) {
  if (spec.surfaceKey.empty() || spec.surfaceKey.size() > nv_app_scene_max_surface_key_bytes() ||
      nv::host::ascii_has_nul(spec.surfaceKey)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid surface_key");
  }
  if (spec.title.size() > nv_app_scene_max_window_title_bytes() ||
      nv::host::ascii_has_nul(spec.title)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid surface title");
  }
  validate_rect(spec.initialBounds, false);
  if (spec.role == SurfaceRole::Sheet && spec.parentSurfaceId == 0u) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "Sheet requires parent_surface_id");
  }
  if (spec.role == SurfaceRole::AnchoredFlyout && spec.anchorKind == FlyoutAnchorKind::None) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "AnchoredFlyout requires anchor_kind");
  }
  if (spec.anchorRect.has_value()) validate_rect(*spec.anchorRect, true);
}

static uint8_t role_to_wm_pres(SurfaceRole role) noexcept {
  switch (role) {
    case SurfaceRole::Primary: return NV_WM_PRES_PRIMARY;
    case SurfaceRole::Secondary: return NV_WM_PRES_SECONDARY;
    case SurfaceRole::FloatingPanel: return NV_WM_PRES_FLOATING_PANEL;
    case SurfaceRole::PictureInPicture: return NV_WM_PRES_PIP;
    case SurfaceRole::AnchoredFlyout: return NV_WM_PRES_ANCHORED_FLYOUT;
    case SurfaceRole::Sheet: return NV_WM_PRES_SHEET;
  }
  return NV_WM_PRES_SECONDARY;
}

NvWmOpenDesc spec_to_wm_desc(const SurfaceOpenSpec& spec, const ScreenRect& bounds) noexcept {
  NvWmOpenDesc desc{};
  desc.presentation_kind = role_to_wm_pres(spec.role);
  desc.modal = (spec.role == SurfaceRole::Sheet || (spec.flags & (1u << 4u)) != 0u) ? 1u : 0u;
  desc.always_on_top = ((spec.flags & (1u << 3u)) != 0u) ? 1u : 0u;
  desc.follow_active_space = spec.followActiveSpace ? 1u : 0u;
  desc.parent_surface_id = spec.parentSurfaceId;
  desc.flags = spec.flags;
  desc.state = static_cast<uint8_t>(SceneState::Normal);
  desc.anchor_kind = static_cast<uint8_t>(spec.anchorKind);
  desc.preferred_edge = static_cast<uint8_t>(spec.preferredEdge);
  desc.chrome = static_cast<uint8_t>(spec.chrome);
  desc.sizing = static_cast<uint8_t>(spec.sizing);
  desc.dismiss = static_cast<uint8_t>(spec.dismiss);
  desc.material = static_cast<uint8_t>(spec.material);
  desc.has_anchor_rect = spec.anchorRect.has_value() ? 1u : 0u;
  desc.anchor_id = spec.anchorId;
  desc.bounds = NvWmRect{bounds.x, bounds.y, bounds.width, bounds.height};
  if (spec.anchorRect.has_value()) {
    desc.anchor_rect = NvWmRect{spec.anchorRect->x, spec.anchorRect->y, spec.anchorRect->width,
                                 spec.anchorRect->height};
  }
  if (spec.minSize.has_value()) {
    desc.has_min_size = 1u;
    desc.min_width = spec.minSize->width;
    desc.min_height = spec.minSize->height;
  }
  if (spec.maxSize.has_value()) {
    desc.has_max_size = 1u;
    desc.max_width = spec.maxSize->width;
    desc.max_height = spec.maxSize->height;
  }
  return desc;
}

DisplayInfo display_from_c(const NvAsAppleDisplayInfo& raw) noexcept {
  DisplayInfo d{};
  d.displayId = raw.display_id;
  d.boundsX = raw.bounds_x;
  d.boundsY = raw.bounds_y;
  d.boundsWidth = raw.bounds_width;
  d.boundsHeight = raw.bounds_height;
  d.workX = raw.work_x;
  d.workY = raw.work_y;
  d.workWidth = raw.work_width;
  d.workHeight = raw.work_height;
  d.scaleFactor = raw.scale_factor;
  d.isPrimary = raw.is_primary != 0u;
  return d;
}

std::vector<DisplayInfo> query_displays_vec() {
  std::vector<NvAsAppleDisplayInfo> raw(16u);
  size_t total = nv_as_apple_list_displays(raw.data(), raw.size());
  if (total > raw.size()) {
    raw.resize(total);
    total = nv_as_apple_list_displays(raw.data(), raw.size());
  }
  const size_t n = std::min(total, raw.size());
  std::vector<DisplayInfo> out;
  out.reserve(n);
  for (size_t i = 0u; i < n; ++i) out.push_back(display_from_c(raw[i]));
  return out;
}

std::pair<NvWmRect, float> pick_work_area(const std::vector<DisplayInfo>& displays,
                                           const ScreenRect& anchor) noexcept {
  const float cx = anchor.x + anchor.width * 0.5f;
  const float cy = anchor.y + anchor.height * 0.5f;
  const DisplayInfo* chosen = nullptr;
  for (const auto& d : displays) {
    if (cx >= d.boundsX && cx <= d.boundsX + d.boundsWidth && cy >= d.boundsY &&
        cy <= d.boundsY + d.boundsHeight) {
      chosen = &d;
      break;
    }
  }
  if (chosen == nullptr) {
    for (const auto& d : displays) {
      if (d.isPrimary) { chosen = &d; break; }
    }
  }
  if (chosen == nullptr && !displays.empty()) chosen = &displays[0];
  if (chosen == nullptr) return {NvWmRect{0.0f, 25.0f, 1440.0f, 875.0f}, 1.0f};
  const float scale = (std::isfinite(chosen->scaleFactor) && chosen->scaleFactor > 0.0f)
                          ? chosen->scaleFactor
                          : 1.0f;
  return {NvWmRect{chosen->workX, chosen->workY, chosen->workWidth, chosen->workHeight}, scale};
}

}  // namespace detail

void AppleAppSceneHost::Impl::on_flyout_dismissed_trampoline(void* ctx, uint32_t surface_id,
                                                             uint8_t has_point, float click_x,
                                                             float click_y) {
  auto* self = static_cast<Impl*>(ctx);
  if (self == nullptr || self->owner == nullptr) return;
  std::optional<std::pair<float, float>> pt;
  if (has_point != 0u) pt = std::make_pair(click_x, click_y);
  self->owner->handle_transient_dismiss(surface_id, false, pt);
}

void AppleAppSceneHost::Impl::on_displays_changed_trampoline(void* ctx,
                                                             const NvAsAppleDisplayInfo* raw,
                                                             size_t count) {
  auto* self = static_cast<Impl*>(ctx);
  if (self == nullptr) return;
  NvDirectEventSink s{};
  {
    std::lock_guard<std::mutex> lock(self->mu);
    if (!self->alive || self->sink.emit_fn == nullptr) return;
    s = self->sink;
  }
  std::vector<DisplayInfo> list;
  list.reserve(count);
  for (size_t i = 0u; i < count; ++i) list.push_back(detail::display_from_c(raw[i]));
  (void)AppSceneHostRegistration::pushDisplaysChanged(s, NvSurfaceToken{0u, 0u}, list);
}

AppleAppSceneHost::Impl::Impl(AppleAppSceneHost* host_owner, NvDirectEventSink initial_sink)
    : sink(initial_sink), owner(host_owner) {}

NativeViewAsAppleCore* AppleAppSceneHost::Impl::ensure_core() noexcept {
  if (auto* c = core.load(std::memory_order_acquire); c != nullptr) return c;
  std::lock_guard<std::mutex> lock(core_init_mu);
  if (auto* c = core.load(std::memory_order_relaxed); c != nullptr) return c;
  bool is_alive = true;
  {
    std::lock_guard<std::mutex> mlock(mu);
    is_alive = alive;
  }
  if (!is_alive) return nullptr;
  NativeViewAsAppleCore* created = nv_as_apple_core_create(NvAsAppleCallbacks{
      .ctx = this,
      .on_displays_changed = &Impl::on_displays_changed_trampoline,
      .on_flyout_dismissed = &Impl::on_flyout_dismissed_trampoline,
  });
  core.store(created, std::memory_order_release);
  return created;
}

AppleAppSceneHost::Impl::~Impl() {
  shutdown();
  if (auto* c = core.exchange(nullptr, std::memory_order_acq_rel); c != nullptr) {
    nv_as_apple_core_destroy(c);
  }
}

void AppleAppSceneHost::Impl::shutdown() noexcept {
  {
    std::lock_guard<std::mutex> lock(mu);
    alive = false;
    sink = NvDirectEventSink{nullptr, nullptr};
    delegate = HostDelegate{};
  }
  std::lock_guard<std::mutex> clock(core_init_mu);
  if (auto* c = core.load(std::memory_order_acquire); c != nullptr) {
    nv_as_apple_core_shutdown(c);
  }
}

uint64_t AppleAppSceneHost::Impl::now_ns_locked() const noexcept {
  if (synthetic_now_ns.has_value()) return *synthetic_now_ns;
  const auto now = std::chrono::steady_clock::now().time_since_epoch();
  return static_cast<uint64_t>(
      std::chrono::duration_cast<std::chrono::nanoseconds>(now).count());
}

NvDirectEventSink AppleAppSceneHost::Impl::snapshot_sink() {
  std::lock_guard<std::mutex> lock(mu);
  return alive ? sink : NvDirectEventSink{nullptr, nullptr};
}

void AppleAppSceneHost::Impl::drain_wm_events_locked() noexcept {
  NvWmEvent scratch[32];
  size_t count = 0u;
  while (wm.drain_events(scratch, count) == NV_WM_OK && count > 0u) {
    if (count < 32u) break;
  }
}

PresenceSyncArgs AppleAppSceneHost::Impl::presence_sync_args_locked() const noexcept {
  const uint8_t eff = wm.effective_presence();
  return PresenceSyncArgs{
      .requested = requested_presence,
      .has_promoting = (eff == static_cast<uint8_t>(AppPresence::Standard)) ? uint8_t{1u}
                                                                            : uint8_t{0u},
  };
}

int32_t AppleAppSceneHost::Impl::apply_presence_unlocked(PresenceSyncArgs args) noexcept {
  auto* c = core.load(std::memory_order_acquire);
  if (args.clear_progress) nv_as_apple_set_progress(c, 0, 0, 0, 0, 0);
  return nv_as_apple_set_presence(c, static_cast<uint8_t>(args.requested), args.has_promoting);
}

void AppleAppSceneHost::setAppProgress(NvSurfaceToken, const nv::hybrid::AppProgress& progress) {
  const detail::Progress p(progress);
  nv_as_apple_set_progress(impl_->ensure_core(), p.visible, p.busy, p.failed, p.paused, p.percent);
}

PresenceSyncArgs AppleAppSceneHost::Impl::record_closed_locked(const std::vector<uint32_t>& closed) {
  for (uint32_t cid : closed) {
    if (const auto cit = surfaces.find(cid); cit != surfaces.end()) {
      if (cit->second.spec.singleton && !cit->second.is_headless) {
        singletons.erase(cit->second.spec.surfaceKey);
      }
      surfaces.erase(cit);
    }
  }
  drain_wm_events_locked();
  auto args = presence_sync_args_locked();
  args.clear_progress = !closed.empty() && surfaces.empty();
  return args;
}

void AppleAppSceneHost::Impl::emit_lifecycle(uint32_t sid, SurfaceLifecycleKind kind) {
  const auto s = snapshot_sink();
  if (s.emit_fn != nullptr) {
    (void)AppSceneHostRegistration::pushSurfaceLifecycle(s, NvSurfaceToken{0u, 0u}, sid, kind);
  }
}

void AppleAppSceneHost::Impl::emit_state(uint32_t sid, SceneState state) {
  const auto s = snapshot_sink();
  if (s.emit_fn != nullptr) {
    (void)AppSceneHostRegistration::pushSurfaceStateChanged(s, NvSurfaceToken{0u, 0u}, sid,
                                                            state);
  }
}

void AppleAppSceneHost::Impl::emit_bounds(const SurfaceBoundsUpdate& update) {
  const auto s = snapshot_sink();
  if (s.emit_fn != nullptr) {
    (void)AppSceneHostRegistration::pushSurfaceBoundsChanged(s, NvSurfaceToken{0u, 0u}, update);
  }
}

void AppleAppSceneHost::Impl::emit_presence(AppPresence p) {
  const auto s = snapshot_sink();
  if (s.emit_fn != nullptr) {
    (void)AppSceneHostRegistration::pushPresenceChanged(s, NvSurfaceToken{0u, 0u}, p);
  }
}

AppleAppSceneHost::Impl::ResolvedFlyout AppleAppSceneHost::Impl::resolve_flyout(
    const SurfaceOpenSpec& spec, float width, float height) {
  ResolvedFlyout out{};
  out.bounds = ScreenRect{spec.initialBounds.x, spec.initialBounds.y, width, height};
  const auto displays = detail::query_displays_vec();
  if (spec.role != SurfaceRole::AnchoredFlyout) {
    out.anchor_rect = spec.anchorRect;
    out.scale_factor = detail::pick_work_area(displays, out.bounds).second;
    return out;
  }

  uint8_t bar_edge = detail::kWmBarEdgeUnknown;
  if (spec.anchorKind == FlyoutAnchorKind::StatusItem) {
    bar_edge = detail::kWmBarEdgeTop;
    std::function<std::optional<StatusItemAnchor>(uint32_t)> resolver;
    {
      std::lock_guard<std::mutex> lock(mu);
      resolver = delegate.resolve_status_item;
    }
    if (resolver) {
      if (const auto resolved = resolver(spec.anchorId); resolved.has_value()) {
        out.anchor_rect = resolved->rect;
        bar_edge = resolved->bar_edge;
        out.status_item = resolved->ns_status_item;
      }
    }
    if (!out.anchor_rect.has_value()) out.anchor_rect = spec.anchorRect;
  } else if (spec.anchorKind == FlyoutAnchorKind::ScreenRect ||
             spec.anchorKind == FlyoutAnchorKind::SurfaceRect) {
    out.anchor_rect = spec.anchorRect;
  }

  if (!out.anchor_rect.has_value()) {
    out.scale_factor = detail::pick_work_area(displays, out.bounds).second;
    return out;
  }
  const auto [work, scale] = detail::pick_work_area(displays, *out.anchor_rect);
  out.scale_factor = scale;
  const NvWmRect anchor_wm{out.anchor_rect->x, out.anchor_rect->y, out.anchor_rect->width,
                            out.anchor_rect->height};
  const auto placed = nv::host::compute_flyout_rect(
      anchor_wm, width, height, work, static_cast<uint8_t>(spec.preferredEdge), bar_edge,
      static_cast<float>(nv_app_scene_flyout_anchor_gap_px()),
      static_cast<float>(nv_app_scene_flyout_screen_margin_px()));
  const NvWmRect snapped = nv::host::snap_rect_to_scale(placed.rect, work, scale);
  out.bounds = ScreenRect{snapped.x, snapped.y, snapped.width, snapped.height};
  return out;
}

uint32_t AppleAppSceneHost::Impl::open_or_reuse(const SurfaceOpenSpec& spec) {
  detail::validate_open_spec(spec);
  const auto resolved = resolve_flyout(spec, spec.initialBounds.width, spec.initialBounds.height);

  uint32_t existing_id = 0u;
  uint32_t new_id = 0u;
  bool was_hibernated = false;
  bool bounds_changed = false;
  PresenceSyncArgs presence_args{};
  HostDelegate del_copy{};
  SurfaceOpenSpec stored_spec = spec;
  stored_spec.initialBounds = resolved.bounds;

  {
    std::lock_guard<std::mutex> lock(mu);
    del_copy = delegate;
    if (spec.singleton) {
      if (const auto it = singletons.find(spec.surfaceKey); it != singletons.end()) {
        const auto sit = surfaces.find(it->second);
        if (sit != surfaces.end() && !sit->second.is_headless) {
          existing_id = it->second;
          was_hibernated = sit->second.hibernated;
          bounds_changed = !detail::same_rect(sit->second.spec.initialBounds, resolved.bounds);
          sit->second.spec = stored_spec;
          sit->second.hibernated = false;
          sit->second.scale_factor = resolved.scale_factor;
          sit->second.last_anchor = resolved.anchor_rect;
          sit->second.last_status_item = resolved.status_item;
          if (was_hibernated) {
            (void)wm.set_scene_state(existing_id, static_cast<uint8_t>(SceneState::Normal));
          }
          (void)wm.set_bounds(
              existing_id,
              NvWmRect{resolved.bounds.x, resolved.bounds.y, resolved.bounds.width,
                        resolved.bounds.height},
              resolved.scale_factor);
          (void)wm.focus_window(existing_id);
          drain_wm_events_locked();
          presence_args = presence_sync_args_locked();
        }
      }
    }
    if (existing_id == 0u) {
      while (new_id == 0u) {
        const uint32_t candidate = next_surface_id++;
        if (candidate != 0u && surfaces.find(candidate) == surfaces.end()) new_id = candidate;
      }
      const NvWmOpenDesc desc = detail::spec_to_wm_desc(stored_spec, resolved.bounds);
      if (wm.open_window(new_id, desc, stored_spec.title) != NV_WM_OK) {
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "nv_wm_open_window failed");
      }
      surfaces.emplace(new_id, ManagedEntry{
                                   .spec = stored_spec,
                                   .is_headless = false,
                                   .hibernated = false,
                                   .scale_factor = resolved.scale_factor,
                                   .last_anchor = resolved.anchor_rect,
                                   .last_status_item = resolved.status_item,
                               });
      if (stored_spec.singleton) singletons[stored_spec.surfaceKey] = new_id;
      drain_wm_events_locked();
      presence_args = presence_sync_args_locked();
    }
  }

  (void)apply_presence_unlocked(presence_args);

  if (existing_id != 0u) {
    if (was_hibernated) {
      if (del_copy.on_show_surface) {
        del_copy.on_show_surface(existing_id, stored_spec, resolved.bounds, resolved.status_item);
      }
      emit_state(existing_id, SceneState::Normal);
      emit_lifecycle(existing_id, SurfaceLifecycleKind::Shown);
    } else {
      if (bounds_changed && del_copy.on_set_bounds) {
        del_copy.on_set_bounds(existing_id, resolved.bounds);
      }
      if (del_copy.on_focus_surface) del_copy.on_focus_surface(existing_id);
    }
    emit_lifecycle(existing_id, SurfaceLifecycleKind::Focused);
    return existing_id;
  }

  if (del_copy.on_open_surface) {
    del_copy.on_open_surface(new_id, stored_spec, resolved.bounds, resolved.status_item);
  }
  emit_lifecycle(new_id, SurfaceLifecycleKind::Opened);
  return new_id;
}

void AppleAppSceneHost::Impl::close_or_hibernate(uint32_t sid, bool force) {
  HostDelegate del_copy{};
  bool hibernate = false;
  bool already_hibernated = false;
  std::vector<uint32_t> closed;
  bool emitted_close_req = false;
  std::optional<PresenceSyncArgs> presence_args;
  {
    std::lock_guard<std::mutex> lock(mu);
    const auto it = surfaces.find(sid);
    if (it == surfaces.end()) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface not found");
    }
    del_copy = delegate;
    if (!force && it->second.spec.hibernateOnDismiss) {
      hibernate = true;
      already_hibernated = it->second.hibernated;
      if (!already_hibernated) {
        it->second.hibernated = true;
        (void)wm.set_scene_state(sid, static_cast<uint8_t>(SceneState::Hibernated));
        drain_wm_events_locked();
        presence_args = presence_sync_args_locked();
      }
    } else if (!force) {
      if (wm.request_close(sid, emitted_close_req) != NV_WM_OK) {
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "request_close failed");
      }
      drain_wm_events_locked();
    } else {
      if (wm.close_window(sid, closed) != NV_WM_OK) {
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "close_window failed");
      }
      presence_args = record_closed_locked(closed);
    }
  }

  if (presence_args.has_value()) (void)apply_presence_unlocked(*presence_args);

  if (hibernate) {
    if (!already_hibernated) {
      if (del_copy.on_hibernate_surface) del_copy.on_hibernate_surface(sid);
      emit_state(sid, SceneState::Hibernated);
      emit_lifecycle(sid, SurfaceLifecycleKind::Hibernated);
    }
    return;
  }
  if (!force) {
    if (emitted_close_req) emit_lifecycle(sid, SurfaceLifecycleKind::CloseRequested);
    return;
  }
  if (del_copy.on_close_surfaces && !closed.empty()) del_copy.on_close_surfaces(closed);
  for (uint32_t cid : closed) emit_lifecycle(cid, SurfaceLifecycleKind::Closed);
}

AppleFlyoutWindow::~AppleFlyoutWindow() noexcept { reset(); }

AppleFlyoutWindow::AppleFlyoutWindow(AppleFlyoutWindow&& other) noexcept : handle_(other.handle_) {
  other.handle_ = nullptr;
}

AppleFlyoutWindow& AppleFlyoutWindow::operator=(AppleFlyoutWindow&& other) noexcept {
  if (this != &other) {
    reset();
    handle_ = other.handle_;
    other.handle_ = nullptr;
  }
  return *this;
}

AppleFlyoutWindow AppleFlyoutWindow::create(
    void* raw_apple_core, uint32_t surface_id, const SurfaceOpenSpec& spec,
    const ScreenRect& bounds, void* content_nsview, void* ns_status_item_or_window) noexcept {
  const NvAsAppleFlyoutConfig cfg{
      .x = bounds.x,
      .y = bounds.y,
      .width = bounds.width,
      .height = bounds.height,
      .chrome = static_cast<uint8_t>(spec.chrome),
      .material = static_cast<uint8_t>(spec.material),
      .dismiss_policy = static_cast<uint8_t>(spec.dismiss),
      .follow_active_space = static_cast<uint8_t>(spec.followActiveSpace ? 1u : 0u),
      .always_on_top = 1u,
      .reserved0 = 0u,
      .reserved1 = 0u,
      .reserved2 = 0u,
      .corner_radius = 10.0f,
  };
  void* ignored_win = ns_status_item_or_window != nullptr
                          ? nv_as_apple_status_item_button_window(ns_status_item_or_window)
                          : nullptr;
  return AppleFlyoutWindow(nv_as_apple_flyout_create(
      static_cast<NativeViewAsAppleCore*>(raw_apple_core), surface_id, &cfg, content_nsview, ignored_win));
}

void AppleFlyoutWindow::reset() noexcept {
  if (handle_ != nullptr) {
    nv_as_apple_flyout_destroy(static_cast<NvAsAppleFlyout*>(handle_));
    handle_ = nullptr;
  }
}

void AppleFlyoutWindow::set_ignored_status_item(void* ns_status_item) noexcept {
  if (handle_ == nullptr) return;
  void* win =
      ns_status_item != nullptr ? nv_as_apple_status_item_button_window(ns_status_item) : nullptr;
  nv_as_apple_flyout_set_ignored_window(static_cast<NvAsAppleFlyout*>(handle_), win);
}

void AppleFlyoutWindow::set_frame(const ScreenRect& r) noexcept {
  if (handle_ != nullptr) {
    nv_as_apple_flyout_set_frame(static_cast<NvAsAppleFlyout*>(handle_), r.x, r.y, r.width,
                                  r.height);
  }
}

bool AppleFlyoutWindow::show(void* ns_status_item_or_view, uint8_t preferred_edge,
                             const ScreenRect* relative_rect) noexcept {
  if (handle_ == nullptr) return false;
  void* view = ns_status_item_or_view != nullptr
                   ? nv_as_apple_status_item_button_view(ns_status_item_or_view)
                   : nullptr;
  const float rx = relative_rect != nullptr ? relative_rect->x : 0.0f;
  const float ry = relative_rect != nullptr ? relative_rect->y : 0.0f;
  const float rw = relative_rect != nullptr ? relative_rect->width : 0.0f;
  const float rh = relative_rect != nullptr ? relative_rect->height : 0.0f;
  return nv_as_apple_flyout_show(static_cast<NvAsAppleFlyout*>(handle_), view, rx, ry, rw, rh,
                                  preferred_edge) == NV_AS_APPLE_OK;
}

void AppleFlyoutWindow::hide() noexcept {
  if (handle_ != nullptr) nv_as_apple_flyout_hide(static_cast<NvAsAppleFlyout*>(handle_));
}

void* AppleFlyoutWindow::nswindow() const noexcept {
  return handle_ != nullptr ? nv_as_apple_flyout_nswindow(static_cast<NvAsAppleFlyout*>(handle_))
                            : nullptr;
}

void* AppleFlyoutWindow::visual_effect_view() const noexcept {
  return handle_ != nullptr
             ? nv_as_apple_flyout_visual_effect_view(static_cast<NvAsAppleFlyout*>(handle_))
             : nullptr;
}

void* AppleFlyoutWindow::nspopover() const noexcept {
  return handle_ != nullptr ? nv_as_apple_flyout_nspopover(static_cast<NvAsAppleFlyout*>(handle_))
                            : nullptr;
}

bool AppleFlyoutWindow::is_visible() const noexcept {
  return handle_ != nullptr &&
         nv_as_apple_flyout_is_visible(static_cast<NvAsAppleFlyout*>(handle_)) != 0u;
}

bool AppleFlyoutWindow::simulate_outside_click_for_test(float x, float y,
                                                        void* clicked_nswindow) noexcept {
  return handle_ != nullptr &&
         nv_as_apple_flyout_simulate_outside_click_for_test(static_cast<NvAsAppleFlyout*>(handle_),
                                                             x, y, clicked_nswindow) != 0u;
}

bool AppleFlyoutWindow::simulate_resign_key_for_test() noexcept {
  return handle_ != nullptr &&
         nv_as_apple_flyout_simulate_resign_key_for_test(static_cast<NvAsAppleFlyout*>(handle_)) !=
             0u;
}

void* AppleFlyoutWindow::status_item_button_window(void* ns_anchor_obj) noexcept {
  return nv_as_apple_status_item_button_window(ns_anchor_obj);
}

ScreenRect AppleFlyoutWindow::top_left_to_cocoa_frame(const ScreenRect& r) noexcept {
  const double ph = nv_as_apple_primary_screen_height();
  if (ph <= 0.0) return r;
  double cx = 0.0, cy = 0.0, cw = 0.0, ch = 0.0;
  nv_as_apple_top_left_to_cocoa_rect(r.x, r.y, r.width, r.height, ph, &cx, &cy, &cw, &ch);
  return ScreenRect{static_cast<float>(cx), static_cast<float>(cy), static_cast<float>(cw),
                    static_cast<float>(ch)};
}

}  // namespace nv::app_scene
