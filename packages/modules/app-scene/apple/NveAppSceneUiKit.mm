#import "NveAppSceneUiKit.h"

#if !TARGET_OS_OSX

#include "nve_app_scene_uikit_core.h"

#include <cmath>
#include <vector>

static_assert(NVE_APP_SCENE_UIKIT_OK == NVE_MOD_OK);
static_assert(NVE_APP_SCENE_UIKIT_UNSUPPORTED == NVE_MOD_UNSUPPORTED);
static_assert(NVE_APP_SCENE_UIKIT_PERMISSION_DENIED == NVE_MOD_PERMISSION_DENIED);
static_assert(NVE_APP_SCENE_UIKIT_INVALID_ARG == NVE_MOD_INVALID_ARG);
static_assert(NVE_APP_SCENE_UIKIT_NOT_FOUND == NVE_MOD_NOT_FOUND);
static_assert(NVE_APP_SCENE_UIKIT_IO_ERROR == NVE_MOD_IO_ERROR);
static_assert(NVE_APP_SCENE_UIKIT_INTERNAL_ERROR == NVE_MOD_INTERNAL_ERROR);
static_assert(static_cast<uint8_t>(nve::hybrid::FlyoutEdge::Auto) == NVE_APP_SCENE_EDGE_AUTO);
static_assert(static_cast<uint8_t>(nve::hybrid::FlyoutEdge::Top) == NVE_APP_SCENE_EDGE_TOP);
static_assert(static_cast<uint8_t>(nve::hybrid::FlyoutEdge::Bottom) == NVE_APP_SCENE_EDGE_BOTTOM);
static_assert(static_cast<uint8_t>(nve::hybrid::FlyoutEdge::Left) == NVE_APP_SCENE_EDGE_LEFT);
static_assert(static_cast<uint8_t>(nve::hybrid::FlyoutEdge::Right) == NVE_APP_SCENE_EDGE_RIGHT);

namespace nve::app_scene::apple {

namespace {

constexpr size_t kMaxSurfaceKeyBytes = 128u;
constexpr size_t kMaxBadgeBytes = 64u;
constexpr size_t kMaxDisplays = 16u;

void throw_if_error(int32_t rc, const char* detail) {
  if (rc != NVE_APP_SCENE_UIKIT_OK) {
    throw nve::host::DirectError(rc < 0 ? rc : NVE_MOD_INTERNAL_ERROR, detail);
  }
}

bool has_ctrl_chars(std::string_view s) noexcept {
  for (unsigned char c : s) {
    if (c < 0x20u || c == 0x7Fu) return true;
  }
  return false;
}

void validate_rect(const nve::hybrid::ScreenRect& r, bool require_positive) {
  if (!std::isfinite(r.x) || !std::isfinite(r.y) || !std::isfinite(r.width) ||
      !std::isfinite(r.height)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "rect must be finite");
  }
  if (require_positive ? (r.width <= 0.0f || r.height <= 0.0f)
                       : (r.width < 0.0f || r.height < 0.0f)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "rect dimensions out of range");
  }
}

void validate_open_spec(const nve::hybrid::SurfaceOpenSpec& spec) {
  if (spec.surfaceKey.empty() || spec.surfaceKey.size() > kMaxSurfaceKeyBytes ||
      has_ctrl_chars(spec.surfaceKey)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "invalid surface_key");
  }
  validate_rect(spec.initialBounds, true);
  if (spec.role == nve::hybrid::SurfaceRole::Sheet && spec.parentSurfaceId == 0u) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "Sheet requires non-zero parent_surface_id");
  }
  if (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout) {
    if (spec.anchorKind == nve::hybrid::FlyoutAnchorKind::None) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "AnchoredFlyout requires anchor_kind");
    }
    if (spec.anchorKind == nve::hybrid::FlyoutAnchorKind::StatusItem) {
      throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "UIKit has no desktop status-item anchor");
    }
  }
}

}  // namespace

void UiKitAppSceneHost::setEventSink(NveDirectEventSink sink) noexcept {
  std::lock_guard<std::mutex> lock(mu_);
  sink_ = sink;
}

void UiKitAppSceneHost::onNativeDismissed(void* ctx, uint32_t surface_id) noexcept {
  if (ctx != nullptr) {
    static_cast<UiKitAppSceneHost*>(ctx)->handleNativeDismissed(surface_id);
  }
}

void UiKitAppSceneHost::handleNativeDismissed(uint32_t surface_id) noexcept {
  bool removed = false;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surface_id);
    if (it != surfaces_.end()) {
      if (it->second.singleton) {
        auto sit = singletons_.find(it->second.key);
        if (sit != singletons_.end() && sit->second == surface_id) singletons_.erase(sit);
      }
      surfaces_.erase(it);
      removed = true;
    }
  }
  if (removed) {
    emitLifecycle(surface_id, nve::hybrid::SurfaceLifecycleKind::DismissedOutside);
    emitLifecycle(surface_id, nve::hybrid::SurfaceLifecycleKind::Closed);
  }
}

void UiKitAppSceneHost::emitLifecycle(
    uint32_t surface_id, nve::hybrid::SurfaceLifecycleKind kind) noexcept {
  NveDirectEventSink sink{};
  {
    std::lock_guard<std::mutex> lock(mu_);
    sink = sink_;
  }
  if (sink.emit_fn != nullptr) {
    (void)nve::hybrid::AppSceneHostRegistration::pushSurfaceLifecycle(
        sink, NveSurfaceToken{0u, 0u}, surface_id, kind);
  }
}

void UiKitAppSceneHost::emitState(uint32_t surface_id, nve::hybrid::SceneState state) noexcept {
  NveDirectEventSink sink{};
  {
    std::lock_guard<std::mutex> lock(mu_);
    sink = sink_;
  }
  if (sink.emit_fn != nullptr) {
    (void)nve::hybrid::AppSceneHostRegistration::pushSurfaceStateChanged(
        sink, NveSurfaceToken{0u, 0u}, surface_id, state);
  }
}

nve::hybrid::AppSceneCapabilities UiKitAppSceneHost::capabilities(NveSurfaceToken /*surface*/) {
  NveAppSceneUiKitCapabilities raw{};
  nve_app_scene_uikit_capabilities(&raw);
  nve::hybrid::AppSceneCapabilities out{};
  out.supportsMultiSurface = raw.supports_multi_surface;
  out.supportsAccessoryMode = raw.supports_accessory_mode;
  out.supportsAnchoredFlyout = raw.supports_anchored_flyout;
  out.supportsStatusItemAnchor = raw.supports_status_item_anchor;
  out.supportsGlobalPositioning = raw.supports_global_positioning;
  out.supportsSheet = raw.supports_sheet;
  out.supportsPip = raw.supports_pip;
  out.supportsBackdropMaterial = raw.supports_backdrop_material;
  out.supportsAppBadge = raw.supports_app_badge;
  return out;
}

void UiKitAppSceneHost::setAppPresence(
    NveSurfaceToken /*surface*/, nve::hybrid::AppPresence presence) {
  if (presence != nve::hybrid::AppPresence::Standard) {
    throw nve::host::DirectError(
        NVE_MOD_UNSUPPORTED, "UIKit does not support Accessory or Adaptive process presence");
  }
}

void UiKitAppSceneHost::setAppBadge(
    NveSurfaceToken /*surface*/, const std::optional<std::string>& label) {
  if (label.has_value()) {
    if (label->size() > kMaxBadgeBytes || has_ctrl_chars(*label)) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "invalid app badge label");
    }
    throw_if_error(
        nve_app_scene_uikit_set_badge(label->data(), label->size()),
        "UIKit setBadgeCount failed");
  } else {
    throw_if_error(nve_app_scene_uikit_set_badge(nullptr, 0u), "UIKit clear badge failed");
  }
}

void UiKitAppSceneHost::requestAppQuit(NveSurfaceToken /*surface*/) {
  throw nve::host::DirectError(
      NVE_MOD_UNSUPPORTED, "iOS/iPadOS/visionOS apps do not self-terminate programmatically");
}

uint32_t UiKitAppSceneHost::openOrReuse(const nve::hybrid::SurfaceOpenSpec& spec) {
  validate_open_spec(spec);

  uint32_t existing_id = 0u;
  bool was_hibernated = false;
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (spec.singleton) {
      auto sit = singletons_.find(spec.surfaceKey);
      if (sit != singletons_.end()) {
        auto it = surfaces_.find(sit->second);
        if (it != surfaces_.end()) {
          existing_id = it->first;
          was_hibernated = (it->second.state == nve::hybrid::SceneState::Hibernated);
          if (was_hibernated) it->second.state = nve::hybrid::SceneState::Normal;
        }
      }
    }
  }
  if (existing_id != 0u) {
    (void)nve_app_scene_uikit_focus_surface(existing_id);
    if (was_hibernated) {
      emitState(existing_id, nve::hybrid::SceneState::Normal);
      emitLifecycle(existing_id, nve::hybrid::SurfaceLifecycleKind::Shown);
    }
    emitLifecycle(existing_id, nve::hybrid::SurfaceLifecycleKind::Focused);
    return existing_id;
  }

  uint32_t allocated = 0u;
  {
    std::lock_guard<std::mutex> lock(mu_);
    allocated = next_surface_id_++;
    SurfaceRecord rec{};
    rec.id = allocated;
    rec.key = spec.surfaceKey;
    rec.singleton = spec.singleton;
    rec.hibernateOnDismiss = spec.hibernateOnDismiss;
    rec.role = spec.role;
    rec.bounds = spec.initialBounds;
    surfaces_.emplace(allocated, std::move(rec));
    if (spec.singleton) singletons_[spec.surfaceKey] = allocated;
  }

  int32_t rc = NVE_APP_SCENE_UIKIT_OK;
  const bool transient = (spec.dismiss == nve::hybrid::DismissPolicy::Transient);
  switch (spec.role) {
    case nve::hybrid::SurfaceRole::Primary:
      break;
    case nve::hybrid::SurfaceRole::Secondary:
    case nve::hybrid::SurfaceRole::FloatingPanel:
      rc = nve_app_scene_uikit_request_secondary_scene(
          spec.surfaceKey.data(), spec.surfaceKey.size(), allocated);
      break;
    case nve::hybrid::SurfaceRole::AnchoredFlyout: {
      const nve::hybrid::ScreenRect a = spec.anchorRect.value_or(spec.initialBounds);
      rc = nve_app_scene_uikit_present_popover(
          allocated,
          NveAppSceneUiKitRect{a.x, a.y, a.width, a.height},
          spec.initialBounds.width,
          spec.initialBounds.height,
          static_cast<uint8_t>(spec.preferredEdge),
          transient,
          &UiKitAppSceneHost::onNativeDismissed,
          this);
      break;
    }
    case nve::hybrid::SurfaceRole::Sheet:
      rc = nve_app_scene_uikit_present_sheet(
          allocated,
          spec.title.data(),
          spec.title.size(),
          spec.initialBounds.width,
          spec.initialBounds.height,
          transient,
          &UiKitAppSceneHost::onNativeDismissed,
          this);
      break;
    case nve::hybrid::SurfaceRole::PictureInPicture:
      rc = NVE_APP_SCENE_UIKIT_UNSUPPORTED;
      break;
  }

  if (rc != NVE_APP_SCENE_UIKIT_OK) {
    std::lock_guard<std::mutex> lock(mu_);
    surfaces_.erase(allocated);
    if (spec.singleton) {
      auto sit = singletons_.find(spec.surfaceKey);
      if (sit != singletons_.end() && sit->second == allocated) singletons_.erase(sit);
    }
    throw_if_error(rc, "UIKit openSurface failed");
  }

  emitLifecycle(allocated, nve::hybrid::SurfaceLifecycleKind::Opened);
  return allocated;
}

uint32_t UiKitAppSceneHost::openSurface(
    NveSurfaceToken /*surface*/, const nve::hybrid::SurfaceOpenSpec& spec) {
  return openOrReuse(spec);
}

std::optional<uint32_t> UiKitAppSceneHost::toggleSurface(
    NveSurfaceToken surface, const nve::hybrid::SurfaceOpenSpec& spec) {
  validate_open_spec(spec);
  uint32_t visible_id = 0u;
  bool force_close = true;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto sit = singletons_.find(spec.surfaceKey);
    if (sit != singletons_.end()) {
      auto it = surfaces_.find(sit->second);
      if (it != surfaces_.end() && it->second.state != nve::hybrid::SceneState::Hibernated) {
        visible_id = it->first;
        force_close = !it->second.hibernateOnDismiss;
      }
    }
  }
  if (visible_id != 0u) {
    closeSurface(surface, visible_id, force_close);
    return std::nullopt;
  }
  nve::hybrid::SurfaceOpenSpec singleton_spec = spec;
  singleton_spec.singleton = true;
  return openOrReuse(singleton_spec);
}

void UiKitAppSceneHost::closeSurface(
    NveSurfaceToken /*surface*/, uint32_t surfaceId, bool force) {
  if (surfaceId == 0u) throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface_id must be non-zero");
  bool should_hibernate = false;
  bool should_request = false;
  bool should_close = false;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surfaceId);
    if (it == surfaces_.end()) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface not found");
    }
    if (!force && it->second.hibernateOnDismiss) {
      if (it->second.state != nve::hybrid::SceneState::Hibernated) {
        it->second.state = nve::hybrid::SceneState::Hibernated;
        should_hibernate = true;
      }
    } else if (!force) {
      if (!it->second.closePending) {
        it->second.closePending = true;
        should_request = true;
      }
    } else {
      if (it->second.singleton) {
        auto sit = singletons_.find(it->second.key);
        if (sit != singletons_.end() && sit->second == surfaceId) singletons_.erase(sit);
      }
      surfaces_.erase(it);
      should_close = true;
    }
  }
  if (should_hibernate) {
    (void)nve_app_scene_uikit_dismiss_presented(surfaceId);
    emitState(surfaceId, nve::hybrid::SceneState::Hibernated);
    emitLifecycle(surfaceId, nve::hybrid::SurfaceLifecycleKind::Hibernated);
  } else if (should_request) {
    emitLifecycle(surfaceId, nve::hybrid::SurfaceLifecycleKind::CloseRequested);
  } else if (should_close) {
    (void)nve_app_scene_uikit_dismiss_presented(surfaceId);
    emitLifecycle(surfaceId, nve::hybrid::SurfaceLifecycleKind::Closed);
  }
}

void UiKitAppSceneHost::focusSurface(NveSurfaceToken /*surface*/, uint32_t surfaceId) {
  if (surfaceId == 0u) throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface_id must be non-zero");
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (surfaces_.find(surfaceId) == surfaces_.end()) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface not found");
    }
  }
  throw_if_error(nve_app_scene_uikit_focus_surface(surfaceId), "UIKit focusSurface failed");
  emitLifecycle(surfaceId, nve::hybrid::SurfaceLifecycleKind::Focused);
}

void UiKitAppSceneHost::setSurfaceTitle(
    NveSurfaceToken /*surface*/, uint32_t surfaceId, std::string_view /*title*/) {
  std::lock_guard<std::mutex> lock(mu_);
  if (surfaceId == 0u || surfaces_.find(surfaceId) == surfaces_.end()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface not found");
  }
}

void UiKitAppSceneHost::setSurfaceBounds(
    NveSurfaceToken /*surface*/, uint32_t surfaceId, const nve::hybrid::ScreenRect& bounds) {
  validate_rect(bounds, true);
  std::lock_guard<std::mutex> lock(mu_);
  auto it = surfaces_.find(surfaceId);
  if (surfaceId == 0u || it == surfaces_.end()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface not found");
  }
  it->second.bounds = bounds;
}

void UiKitAppSceneHost::setSurfaceState(
    NveSurfaceToken /*surface*/, uint32_t surfaceId, nve::hybrid::SceneState state) {
  bool changed = false;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surfaceId);
    if (surfaceId == 0u || it == surfaces_.end()) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface not found");
    }
    if (it->second.state != state) {
      it->second.state = state;
      changed = true;
    }
  }
  if (state == nve::hybrid::SceneState::Hibernated) {
    (void)nve_app_scene_uikit_dismiss_presented(surfaceId);
  }
  if (changed) emitState(surfaceId, state);
}

void UiKitAppSceneHost::reanchorFlyout(
    NveSurfaceToken /*surface*/, const nve::hybrid::FlyoutReanchorSpec& spec) {
  if (spec.surfaceId == 0u || !spec.anchorRect.has_value()) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "invalid reanchor spec");
  }
  if (spec.anchorKind == nve::hybrid::FlyoutAnchorKind::StatusItem) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "UIKit has no desktop status-item anchor");
  }
  validate_rect(*spec.anchorRect, false);
  const auto& r = *spec.anchorRect;
  throw_if_error(
      nve_app_scene_uikit_reanchor_popover(
          spec.surfaceId,
          NveAppSceneUiKitRect{r.x, r.y, r.width, r.height},
          static_cast<uint8_t>(spec.preferredEdge)),
      "UIKit reanchor popover failed");
}

void UiKitAppSceneHost::respondCloseRequest(
    NveSurfaceToken surface, uint32_t surfaceId, bool allow) {
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surfaceId);
    if (surfaceId == 0u || it == surfaces_.end() || !it->second.closePending) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface is not close-pending");
    }
    it->second.closePending = false;
  }
  if (allow) closeSurface(surface, surfaceId, true);
}

std::vector<nve::hybrid::DisplayInfo> UiKitAppSceneHost::listDisplays(NveSurfaceToken /*surface*/) {
  NveAppSceneUiKitDisplayInfo raw[kMaxDisplays]{};
  size_t count = 0u;
  throw_if_error(
      nve_app_scene_uikit_list_displays(raw, kMaxDisplays, &count),
      "UIKit listDisplays failed");
  std::vector<nve::hybrid::DisplayInfo> out;
  out.reserve(count);
  for (size_t i = 0u; i < count; ++i) {
    nve::hybrid::DisplayInfo d{};
    d.displayId = raw[i].display_id;
    d.boundsX = raw[i].bounds_x;
    d.boundsY = raw[i].bounds_y;
    d.boundsWidth = raw[i].bounds_width;
    d.boundsHeight = raw[i].bounds_height;
    d.workX = raw[i].work_x;
    d.workY = raw[i].work_y;
    d.workWidth = raw[i].work_width;
    d.workHeight = raw[i].work_height;
    d.scaleFactor = raw[i].scale_factor;
    d.isPrimary = raw[i].is_primary;
    out.push_back(d);
  }
  return out;
}

}  // namespace nve::app_scene::apple

#endif  // !TARGET_OS_OSX
