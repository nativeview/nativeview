#import <nv/app_scene/apple/uikit.h>

#if !TARGET_OS_OSX || defined(NV_APP_SCENE_UIKIT_HOST_TEST)

#include "nv/app_scene/apple/uikit_core.h"

#include <nv/app_scene/policy.h>

#include <cmath>
#include <limits>
#include <vector>

static_assert(NV_APP_SCENE_UIKIT_OK == NV_MOD_OK);
static_assert(NV_APP_SCENE_UIKIT_UNSUPPORTED == NV_MOD_UNSUPPORTED);
static_assert(NV_APP_SCENE_UIKIT_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED);
static_assert(NV_APP_SCENE_UIKIT_INVALID_ARG == NV_MOD_INVALID_ARG);
static_assert(NV_APP_SCENE_UIKIT_NOT_FOUND == NV_MOD_NOT_FOUND);
static_assert(NV_APP_SCENE_UIKIT_IO_ERROR == NV_MOD_IO_ERROR);
static_assert(NV_APP_SCENE_UIKIT_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR);
static_assert(static_cast<uint8_t>(nv::hybrid::FlyoutEdge::Auto) == NV_APP_SCENE_EDGE_AUTO);
static_assert(static_cast<uint8_t>(nv::hybrid::FlyoutEdge::Top) == NV_APP_SCENE_EDGE_TOP);
static_assert(static_cast<uint8_t>(nv::hybrid::FlyoutEdge::Bottom) == NV_APP_SCENE_EDGE_BOTTOM);
static_assert(static_cast<uint8_t>(nv::hybrid::FlyoutEdge::Left) == NV_APP_SCENE_EDGE_LEFT);
static_assert(static_cast<uint8_t>(nv::hybrid::FlyoutEdge::Right) == NV_APP_SCENE_EDGE_RIGHT);

namespace nv::app_scene::apple {

namespace {

constexpr size_t kMaxDisplays = 16u;
constexpr uint32_t kValidWindowFlagsMask = NV_VALID_WINDOW_FLAGS_MASK;

void throw_if_error(int32_t rc, const char* detail) {
  if (rc != NV_APP_SCENE_UIKIT_OK) {
    throw nv::host::DirectError(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR, detail);
  }
}

bool has_ctrl_chars(std::string_view s) noexcept {
  for (unsigned char c : s) {
    if (c < 0x20u || c == 0x7Fu) return true;
  }
  return false;
}

void validate_title(std::string_view title) {
  if (title.size() > NV_MAX_WINDOW_TITLE_BYTES) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface title exceeds maximum length");
  }
  for (char c : title) {
    if (c == '\0') {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface title must not contain NUL");
    }
  }
}

void validate_size(const nv::hybrid::Size2f& s) {
  if (!std::isfinite(s.width) || !std::isfinite(s.height) || s.width <= 0.0f || s.height <= 0.0f) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "size dimensions must be finite and > 0");
  }
}

void validate_rect(const nv::hybrid::ScreenRect& r, bool require_positive) {
  if (!std::isfinite(r.x) || !std::isfinite(r.y) || !std::isfinite(r.width) ||
      !std::isfinite(r.height)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "rect must be finite");
  }
  if (require_positive ? (r.width <= 0.0f || r.height <= 0.0f)
                       : (r.width < 0.0f || r.height < 0.0f)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "rect dimensions out of range");
  }
}

void validate_flyout_anchor(
    nv::hybrid::FlyoutAnchorKind kind,
    uint32_t anchor_id,
    uint32_t parent_surface_id,
    const std::optional<nv::hybrid::ScreenRect>& anchor_rect,
    bool is_reanchor) {
  if (anchor_rect.has_value()) validate_rect(*anchor_rect, false);
  switch (kind) {
    case nv::hybrid::FlyoutAnchorKind::None:
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "AnchoredFlyout requires anchor_kind");
    case nv::hybrid::FlyoutAnchorKind::StatusItem:
      if (anchor_id == 0u) {
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "StatusItem requires non-zero anchor_id");
      }
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "UIKit has no desktop status-item anchor");
    case nv::hybrid::FlyoutAnchorKind::SurfaceRect: {
      const uint32_t ref_id = is_reanchor ? anchor_id : parent_surface_id;
      if (ref_id == 0u || !anchor_rect.has_value()) {
        throw nv::host::DirectError(
            NV_MOD_INVALID_ARG, "SurfaceRect requires parent surface id and anchor_rect");
      }
      return;
    }
    case nv::hybrid::FlyoutAnchorKind::ScreenRect:
      if (!anchor_rect.has_value()) {
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "ScreenRect requires anchor_rect");
      }
      return;
  }
}

void validate_open_spec(const nv::hybrid::SurfaceOpenSpec& spec) {
  if (spec.surfaceKey.empty() || spec.surfaceKey.size() > NV_MAX_SURFACE_KEY_BYTES ||
      has_ctrl_chars(spec.surfaceKey)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid surface_key");
  }
  validate_title(spec.title);
  if ((spec.flags & ~kValidWindowFlagsMask) != 0u) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "unknown window flags bits");
  }
  if (spec.initialProps.size() > NV_MAX_INITIAL_PROPS_BYTES) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "initial_props exceeds maximum length");
  }
  validate_rect(spec.initialBounds, true);
  if (spec.minSize.has_value()) validate_size(*spec.minSize);
  if (spec.maxSize.has_value()) validate_size(*spec.maxSize);
  if (spec.minSize.has_value() && spec.maxSize.has_value() &&
      (spec.minSize->width > spec.maxSize->width || spec.minSize->height > spec.maxSize->height)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "min_size must not exceed max_size");
  }
  if (spec.anchorRect.has_value()) validate_rect(*spec.anchorRect, false);
  if (spec.role == nv::hybrid::SurfaceRole::Sheet && spec.parentSurfaceId == 0u) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "Sheet requires non-zero parent_surface_id");
  }
  if (spec.role == nv::hybrid::SurfaceRole::AnchoredFlyout) {
    validate_flyout_anchor(
        spec.anchorKind, spec.anchorId, spec.parentSurfaceId, spec.anchorRect, false);
  }
}

}  // namespace

UiKitAppSceneHost::UiKitAppSceneHost() = default;

NvAppSceneUiKitHost* UiKitAppSceneHost::ensureCoreHost() noexcept {
  if (auto* h = core_host_.load(std::memory_order_acquire); h != nullptr) return h;
  std::lock_guard<std::mutex> lock(core_init_mu_);
  if (auto* h = core_host_.load(std::memory_order_relaxed); h != nullptr) return h;
  auto* created = nv_app_scene_uikit_host_create();
  core_host_.store(created, std::memory_order_release);
  return created;
}

UiKitAppSceneHost::~UiKitAppSceneHost() {
  {
    std::lock_guard<std::mutex> lock(mu_);
    sink_ = NvDirectEventSink{nullptr, nullptr};
    surfaces_.clear();
    singletons_.clear();
  }
  if (auto* h = core_host_.exchange(nullptr, std::memory_order_acq_rel); h != nullptr) {
    nv_app_scene_uikit_host_destroy(h);
  }
}

void UiKitAppSceneHost::setEventSink(NvDirectEventSink sink) noexcept {
  std::lock_guard<std::mutex> lock(mu_);
  sink_ = sink;
}

void UiKitAppSceneHost::onNativeDismissed(void* ctx, uint32_t surface_id) noexcept {
  if (ctx != nullptr) {
    static_cast<UiKitAppSceneHost*>(ctx)->handleNativeDismissed(surface_id);
  }
}

void UiKitAppSceneHost::handleNativeDismissed(uint32_t surface_id) noexcept {
  bool hibernated = false;
  bool removed = false;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surface_id);
    if (it != surfaces_.end()) {
      if (it->second.hibernateOnDismiss) {
        if (it->second.state != nv::hybrid::SceneState::Hibernated) {
          it->second.state = nv::hybrid::SceneState::Hibernated;
          hibernated = true;
        }
      } else {
        if (it->second.singleton) {
          auto sit = singletons_.find(it->second.key);
          if (sit != singletons_.end() && sit->second == surface_id) singletons_.erase(sit);
        }
        surfaces_.erase(it);
        removed = true;
      }
    }
  }
  if (hibernated) {
    emitLifecycle(surface_id, nv::hybrid::SurfaceLifecycleKind::DismissedOutside);
    emitState(surface_id, nv::hybrid::SceneState::Hibernated);
    emitLifecycle(surface_id, nv::hybrid::SurfaceLifecycleKind::Hibernated);
  } else if (removed) {
    emitLifecycle(surface_id, nv::hybrid::SurfaceLifecycleKind::DismissedOutside);
    emitLifecycle(surface_id, nv::hybrid::SurfaceLifecycleKind::Closed);
  }
}

int32_t UiKitAppSceneHost::realizeSurface(
    uint32_t surface_id, const SurfaceRecord& rec) noexcept {
  const bool transient = (rec.dismiss == nv::hybrid::DismissPolicy::Transient);
  switch (rec.role) {
    case nv::hybrid::SurfaceRole::Primary:
      return NV_APP_SCENE_UIKIT_OK;
    case nv::hybrid::SurfaceRole::Secondary:
    case nv::hybrid::SurfaceRole::FloatingPanel:
      return nv_app_scene_uikit_request_secondary_scene(
          rec.key.data(), rec.key.size(), surface_id);
    case nv::hybrid::SurfaceRole::AnchoredFlyout: {
      const nv::hybrid::ScreenRect a = rec.anchorRect.value_or(rec.bounds);
      return nv_app_scene_uikit_present_popover(
          ensureCoreHost(),
          surface_id,
          NvAppSceneUiKitRect{a.x, a.y, a.width, a.height},
          rec.bounds.width,
          rec.bounds.height,
          static_cast<uint8_t>(rec.preferredEdge),
          transient,
          &UiKitAppSceneHost::onNativeDismissed,
          this);
    }
    case nv::hybrid::SurfaceRole::Sheet:
      return nv_app_scene_uikit_present_sheet(
          ensureCoreHost(),
          surface_id,
          rec.title.data(),
          rec.title.size(),
          rec.bounds.width,
          rec.bounds.height,
          transient,
          &UiKitAppSceneHost::onNativeDismissed,
          this);
    case nv::hybrid::SurfaceRole::PictureInPicture:
      return NV_APP_SCENE_UIKIT_UNSUPPORTED;
  }
  return NV_APP_SCENE_UIKIT_UNSUPPORTED;
}

namespace {
NvDirectEventSink snapshot_uikit_sink(std::mutex& mu, const NvDirectEventSink& slot) noexcept {
  std::lock_guard<std::mutex> lock(mu);
  return slot;
}
}  // namespace

void UiKitAppSceneHost::emitLifecycle(
    uint32_t surface_id, nv::hybrid::SurfaceLifecycleKind kind) noexcept {
  const NvDirectEventSink sink = snapshot_uikit_sink(mu_, sink_);
  if (sink.emit_fn != nullptr) {
    (void)nv::hybrid::AppSceneHostRegistration::pushSurfaceLifecycle(
        sink, NvSurfaceToken{0u, 0u}, surface_id, kind);
  }
}

void UiKitAppSceneHost::emitState(uint32_t surface_id, nv::hybrid::SceneState state) noexcept {
  const NvDirectEventSink sink = snapshot_uikit_sink(mu_, sink_);
  if (sink.emit_fn != nullptr) {
    (void)nv::hybrid::AppSceneHostRegistration::pushSurfaceStateChanged(
        sink, NvSurfaceToken{0u, 0u}, surface_id, state);
  }
}

nv::hybrid::AppSceneCapabilities UiKitAppSceneHost::capabilities(NvSurfaceToken /*surface*/) {
  NvAppSceneUiKitCapabilities raw{};
  nv_app_scene_uikit_capabilities(&raw);
  nv::hybrid::AppSceneCapabilities out{};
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
    NvSurfaceToken /*surface*/, nv::hybrid::AppPresence presence) {
  if (presence != nv::hybrid::AppPresence::Standard) {
    throw nv::host::DirectError(
        NV_MOD_UNSUPPORTED, "UIKit does not support Accessory or Adaptive process presence");
  }
}

void UiKitAppSceneHost::setAppBadge(
    NvSurfaceToken /*surface*/, const std::optional<std::string>& label) {
  if (label.has_value()) {
    if (label->size() > NV_MAX_APP_BADGE_BYTES || has_ctrl_chars(*label)) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid app badge label");
    }
    throw_if_error(
        nv_app_scene_uikit_set_badge(label->data(), label->size()),
        "UIKit setBadgeCount failed");
  } else {
    throw_if_error(nv_app_scene_uikit_set_badge(nullptr, 0u), "UIKit clear badge failed");
  }
}

void UiKitAppSceneHost::requestAppQuit(NvSurfaceToken /*surface*/) {
  throw nv::host::DirectError(
      NV_MOD_UNSUPPORTED, "iOS/iPadOS/visionOS apps do not self-terminate programmatically");
}

uint32_t UiKitAppSceneHost::openOrReuse(const nv::hybrid::SurfaceOpenSpec& spec) {
  validate_open_spec(spec);

  std::optional<SurfaceRecord> reused_rec;
  bool was_hibernated = false;
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (spec.singleton) {
      auto sit = singletons_.find(spec.surfaceKey);
      if (sit != singletons_.end()) {
        auto it = surfaces_.find(sit->second);
        if (it != surfaces_.end()) {
          was_hibernated = (it->second.state == nv::hybrid::SceneState::Hibernated);
          reused_rec = it->second;
        }
      }
    }
  }
  if (reused_rec.has_value()) {
    const uint32_t existing_id = reused_rec->id;
    if (was_hibernated) {
      throw_if_error(realizeSurface(existing_id, *reused_rec), "UIKit re-present surface failed");
      {
        std::lock_guard<std::mutex> lock(mu_);
        auto it = surfaces_.find(existing_id);
        if (it != surfaces_.end()) it->second.state = nv::hybrid::SceneState::Normal;
      }
      (void)nv_app_scene_uikit_focus_surface(existing_id);
      emitState(existing_id, nv::hybrid::SceneState::Normal);
      emitLifecycle(existing_id, nv::hybrid::SurfaceLifecycleKind::Shown);
      emitLifecycle(existing_id, nv::hybrid::SurfaceLifecycleKind::Focused);
    } else {
      (void)nv_app_scene_uikit_focus_surface(existing_id);
      emitLifecycle(existing_id, nv::hybrid::SurfaceLifecycleKind::Focused);
    }
    return existing_id;
  }

  SurfaceRecord rec{};
  uint32_t allocated = 0u;
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (next_surface_id_ == std::numeric_limits<uint32_t>::max()) {
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "surface_id space exhausted");
    }
    do {
      allocated = next_surface_id_++;
      if (allocated == 0u) {
        throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "surface_id space exhausted");
      }
    } while (surfaces_.find(allocated) != surfaces_.end());
    rec.id = allocated;
    rec.key = spec.surfaceKey;
    rec.title = spec.title;
    rec.singleton = spec.singleton;
    rec.hibernateOnDismiss = spec.hibernateOnDismiss;
    rec.role = spec.role;
    rec.dismiss = spec.dismiss;
    rec.preferredEdge = spec.preferredEdge;
    rec.anchorRect = spec.anchorRect;
    rec.bounds = spec.initialBounds;
    surfaces_.emplace(allocated, rec);
    if (spec.singleton) singletons_[spec.surfaceKey] = allocated;
  }

  const int32_t rc = realizeSurface(allocated, rec);
  if (rc != NV_APP_SCENE_UIKIT_OK) {
    std::lock_guard<std::mutex> lock(mu_);
    surfaces_.erase(allocated);
    if (spec.singleton) {
      auto sit = singletons_.find(spec.surfaceKey);
      if (sit != singletons_.end() && sit->second == allocated) singletons_.erase(sit);
    }
    throw_if_error(rc, "UIKit openSurface failed");
  }

  emitLifecycle(allocated, nv::hybrid::SurfaceLifecycleKind::Opened);
  return allocated;
}

uint32_t UiKitAppSceneHost::openSurface(
    NvSurfaceToken /*surface*/, const nv::hybrid::SurfaceOpenSpec& spec) {
  return openOrReuse(spec);
}

std::optional<uint32_t> UiKitAppSceneHost::toggleSurface(
    NvSurfaceToken surface, const nv::hybrid::SurfaceOpenSpec& spec) {
  validate_open_spec(spec);
  uint32_t visible_id = 0u;
  bool force_close = true;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto sit = singletons_.find(spec.surfaceKey);
    if (sit != singletons_.end()) {
      auto it = surfaces_.find(sit->second);
      if (it != surfaces_.end() && it->second.state != nv::hybrid::SceneState::Hibernated) {
        visible_id = it->first;
        force_close = !it->second.hibernateOnDismiss;
      }
    }
  }
  if (visible_id != 0u) {
    closeSurface(surface, visible_id, force_close);
    return std::nullopt;
  }
  nv::hybrid::SurfaceOpenSpec singleton_spec = spec;
  singleton_spec.singleton = true;
  return openOrReuse(singleton_spec);
}

void UiKitAppSceneHost::closeSurface(
    NvSurfaceToken /*surface*/, uint32_t surfaceId, bool force) {
  if (surfaceId == 0u) throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface_id must be non-zero");
  bool should_hibernate = false;
  bool should_request = false;
  bool should_close = false;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surfaceId);
    if (it == surfaces_.end()) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface not found");
    }
    if (!force && it->second.hibernateOnDismiss) {
      if (it->second.state != nv::hybrid::SceneState::Hibernated) {
        it->second.state = nv::hybrid::SceneState::Hibernated;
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
    if (auto* h = core_host_.load(std::memory_order_acquire); h != nullptr) {
      (void)nv_app_scene_uikit_dismiss_presented(h, surfaceId);
    }
    emitState(surfaceId, nv::hybrid::SceneState::Hibernated);
    emitLifecycle(surfaceId, nv::hybrid::SurfaceLifecycleKind::Hibernated);
  } else if (should_request) {
    emitLifecycle(surfaceId, nv::hybrid::SurfaceLifecycleKind::CloseRequested);
  } else if (should_close) {
    if (auto* h = core_host_.load(std::memory_order_acquire); h != nullptr) {
      (void)nv_app_scene_uikit_dismiss_presented(h, surfaceId);
    }
    emitLifecycle(surfaceId, nv::hybrid::SurfaceLifecycleKind::Closed);
  }
}

void UiKitAppSceneHost::focusSurface(NvSurfaceToken /*surface*/, uint32_t surfaceId) {
  if (surfaceId == 0u) throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface_id must be non-zero");
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (surfaces_.find(surfaceId) == surfaces_.end()) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface not found");
    }
  }
  throw_if_error(nv_app_scene_uikit_focus_surface(surfaceId), "UIKit focusSurface failed");
  emitLifecycle(surfaceId, nv::hybrid::SurfaceLifecycleKind::Focused);
}

void UiKitAppSceneHost::setSurfaceTitle(
    NvSurfaceToken /*surface*/, uint32_t surfaceId, std::string_view title) {
  validate_title(title);
  std::lock_guard<std::mutex> lock(mu_);
  auto it = surfaces_.find(surfaceId);
  if (surfaceId == 0u || it == surfaces_.end()) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface not found");
  }
  it->second.title.assign(title.data(), title.size());
}

void UiKitAppSceneHost::setSurfaceBounds(
    NvSurfaceToken /*surface*/, uint32_t surfaceId, const nv::hybrid::ScreenRect& bounds) {
  validate_rect(bounds, true);
  std::lock_guard<std::mutex> lock(mu_);
  auto it = surfaces_.find(surfaceId);
  if (surfaceId == 0u || it == surfaces_.end()) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface not found");
  }
  it->second.bounds = bounds;
}

void UiKitAppSceneHost::setSurfaceState(
    NvSurfaceToken /*surface*/, uint32_t surfaceId, nv::hybrid::SceneState state) {
  SurfaceRecord rec{};
  bool was_hibernated = false;
  bool changed = false;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surfaceId);
    if (surfaceId == 0u || it == surfaces_.end()) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface not found");
    }
    was_hibernated = (it->second.state == nv::hybrid::SceneState::Hibernated);
    changed = (it->second.state != state);
    rec = it->second;
  }
  if (was_hibernated && state != nv::hybrid::SceneState::Hibernated) {
    throw_if_error(realizeSurface(surfaceId, rec), "UIKit re-present surface failed");
  }
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surfaceId);
    if (it != surfaces_.end()) it->second.state = state;
  }
  if (state == nv::hybrid::SceneState::Hibernated && !was_hibernated) {
    if (auto* h = core_host_.load(std::memory_order_acquire); h != nullptr) {
      (void)nv_app_scene_uikit_dismiss_presented(h, surfaceId);
    }
  }
  if (changed) {
    emitState(surfaceId, state);
    if (was_hibernated && state != nv::hybrid::SceneState::Hibernated) {
      emitLifecycle(surfaceId, nv::hybrid::SurfaceLifecycleKind::Shown);
    } else if (state == nv::hybrid::SceneState::Hibernated) {
      emitLifecycle(surfaceId, nv::hybrid::SurfaceLifecycleKind::Hibernated);
    }
  }
}

void UiKitAppSceneHost::reanchorFlyout(
    NvSurfaceToken /*surface*/, const nv::hybrid::FlyoutReanchorSpec& spec) {
  if (spec.surfaceId == 0u) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface_id must be non-zero");
  }
  validate_flyout_anchor(spec.anchorKind, spec.anchorId, 0u, spec.anchorRect, true);
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(spec.surfaceId);
    if (it == surfaces_.end()) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface not found");
    }
    if (it->second.role != nv::hybrid::SurfaceRole::AnchoredFlyout) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface is not an AnchoredFlyout");
    }
  }
  const auto& r = *spec.anchorRect;
  throw_if_error(
      nv_app_scene_uikit_reanchor_popover(
          ensureCoreHost(),
          spec.surfaceId,
          NvAppSceneUiKitRect{r.x, r.y, r.width, r.height},
          static_cast<uint8_t>(spec.preferredEdge)),
      "UIKit reanchor popover failed");
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(spec.surfaceId);
    if (it != surfaces_.end()) {
      it->second.anchorRect = r;
      it->second.preferredEdge = spec.preferredEdge;
      it->second.bounds.x = r.x;
      it->second.bounds.y = r.y;
    }
  }
}

void UiKitAppSceneHost::respondCloseRequest(
    NvSurfaceToken surface, uint32_t surfaceId, bool allow) {
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto it = surfaces_.find(surfaceId);
    if (surfaceId == 0u || it == surfaces_.end() || !it->second.closePending) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "surface is not close-pending");
    }
    it->second.closePending = false;
  }
  if (allow) closeSurface(surface, surfaceId, true);
}

std::vector<nv::hybrid::DisplayInfo> UiKitAppSceneHost::listDisplays(NvSurfaceToken /*surface*/) {
  NvAppSceneUiKitDisplayInfo raw[kMaxDisplays]{};
  size_t count = 0u;
  throw_if_error(
      nv_app_scene_uikit_list_displays(raw, kMaxDisplays, &count),
      "UIKit listDisplays failed");
  std::vector<nv::hybrid::DisplayInfo> out;
  out.reserve(count);
  for (size_t i = 0u; i < count; ++i) {
    nv::hybrid::DisplayInfo d{};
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

}  // namespace nv::app_scene::apple

#endif  // !TARGET_OS_OSX || defined(NV_APP_SCENE_UIKIT_HOST_TEST)
