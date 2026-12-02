// Shared ingress validation, `NveWmOpenDesc` mapping, `SurfaceShellParams`, and event-sink guard
// for `packages/modules/app-scene` native leaves (`windows/`, `gtk/`, `qt/`).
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
#include <utility>

#include "AppSceneHybridSpec.generated.hpp"
#include "app_scene_policy.h"

#include <nve/host/window_manager.hpp>

namespace nve::app_scene {

inline constexpr size_t kMaxAppBadgeBytes = NVE_MAX_APP_BADGE_BYTES;
inline constexpr size_t kMaxInitialPropsBytes = NVE_MAX_INITIAL_PROPS_BYTES;
inline constexpr uint32_t kKnownWindowFlagsMask = (1u << 9u) - 1u;

struct ResolvedAnchor {
  nve::hybrid::ScreenRect rect{};
  uint8_t bar_edge = 0u;  // 0=Unknown, 1=Top, 2=Bottom, 3=Left, 4=Right
  bool is_exact = false;
};

/// Normalized host-window parameters extracted from `SurfaceOpenSpec` once for every native shell.
struct SurfaceShellParams {
  uint32_t surface_id = 0u;
  std::string title;
  int x = 0;
  int y = 0;
  int width = 1;
  int height = 1;
  uint32_t parent_surface_id = 0u;
  bool modal = false;
  bool always_on_top = false;
  bool cascade_close = false;
  bool borderless_flyout = false;
  bool tool_window = false;
  bool transient_dismiss = false;
  bool hibernate_on_dismiss = false;
  bool intrinsic_sizing = false;
  uint8_t material = 0u;
  uint8_t preferred_edge = 0u;
  float min_width = 0.0f;
  float min_height = 0.0f;
  float max_width = 0.0f;
  float max_height = 0.0f;
  std::optional<NveWmRect> anchor_rect{};
};

/// Host-shell realization hooks invoked (on the UI thread) when `AppSceneHostBase` opens, shows,
/// hibernates, closes, or updates surfaces.
struct SceneHostCallbacks {
  std::function<void(nve::hybrid::AppPresence)> on_presence_changed;
  std::function<void()> on_quit_requested;
  std::function<std::optional<ResolvedAnchor>(uint32_t tray_id)> resolve_status_item_anchor;
  std::function<void(uint32_t surface_id, const nve::hybrid::SurfaceOpenSpec& spec,
                     const nve::hybrid::ScreenRect& resolved_bounds)>
      on_realize_surface;
  std::function<void(uint32_t surface_id, const nve::hybrid::ScreenRect& resolved_bounds)> on_show_surface;
  std::function<void(uint32_t surface_id)> on_hibernate_surface;
  std::function<void(uint32_t surface_id)> on_close_surface;
  std::function<void(uint32_t surface_id)> on_focus_surface;
  std::function<void(uint32_t surface_id, std::string_view title)> on_set_title;
  std::function<void(uint32_t surface_id, const nve::hybrid::ScreenRect& bounds)> on_set_bounds;
  std::function<void(uint32_t surface_id, nve::hybrid::SceneState state)> on_set_state;
};

/// Converts a `SurfaceOpenSpec` + resolved `ScreenRect` into normalized `SurfaceShellParams`.
[[nodiscard]] inline SurfaceShellParams to_shell_params(
    uint32_t sid,
    const nve::hybrid::SurfaceOpenSpec& spec,
    const nve::hybrid::ScreenRect& bounds,
    std::string_view default_title) {
  SurfaceShellParams p{};
  p.surface_id = sid;
  p.title = spec.title.empty() ? std::string(default_title) : spec.title;
  p.x = static_cast<int>(std::lround(bounds.x));
  p.y = static_cast<int>(std::lround(bounds.y));
  p.width = std::max(1, static_cast<int>(std::lround(bounds.width)));
  p.height = std::max(1, static_cast<int>(std::lround(bounds.height)));
  p.parent_surface_id = spec.parentSurfaceId;
  p.modal = (spec.flags & (1u << 4u)) != 0u || spec.role == nve::hybrid::SurfaceRole::Sheet;
  p.always_on_top = (spec.flags & (1u << 3u)) != 0u ||
                    spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout ||
                    spec.role == nve::hybrid::SurfaceRole::PictureInPicture;
  p.cascade_close = p.modal || spec.role == nve::hybrid::SurfaceRole::FloatingPanel;
  p.borderless_flyout = spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout;
  p.tool_window = p.borderless_flyout || spec.role == nve::hybrid::SurfaceRole::FloatingPanel ||
                  spec.role == nve::hybrid::SurfaceRole::PictureInPicture;
  p.transient_dismiss = spec.dismiss == nve::hybrid::DismissPolicy::Transient;
  p.hibernate_on_dismiss = spec.hibernateOnDismiss;
  p.intrinsic_sizing = spec.sizing == nve::hybrid::FlyoutSizing::Intrinsic;
  p.material = static_cast<uint8_t>(spec.material);
  p.preferred_edge = static_cast<uint8_t>(spec.preferredEdge);
  if (spec.minSize.has_value()) {
    p.min_width = spec.minSize->width;
    p.min_height = spec.minSize->height;
  }
  if (spec.maxSize.has_value()) {
    p.max_width = spec.maxSize->width;
    p.max_height = spec.maxSize->height;
  }
  if (spec.anchorRect.has_value()) {
    p.anchor_rect = NveWmRect{spec.anchorRect->x, spec.anchorRect->y,
                              spec.anchorRect->width, spec.anchorRect->height};
  }
  return p;
}

/// Copies normalized `SurfaceShellParams` into any shell window spec struct.
template <class HostSpec, class TitleConv>
[[nodiscard]] inline HostSpec convert_shell_params(const SurfaceShellParams& p, TitleConv&& conv_title) {
  HostSpec s{};
  s.surface_id = p.surface_id;
  s.title = conv_title(p.title);
  s.x = p.x;
  s.y = p.y;
  s.width = p.width;
  s.height = p.height;
  s.parent_surface_id = p.parent_surface_id;
  s.modal = p.modal;
  s.cascade_close = p.cascade_close;
  s.borderless_flyout = p.borderless_flyout;
  s.transient_dismiss = p.transient_dismiss;
  s.hibernate_on_dismiss = p.hibernate_on_dismiss;
  s.intrinsic_sizing = p.intrinsic_sizing;
  s.min_width = p.min_width;
  s.min_height = p.min_height;
  s.max_width = p.max_width;
  s.max_height = p.max_height;
  s.anchor_rect = p.anchor_rect;
  return s;
}

namespace detail {

[[nodiscard]] inline bool has_ascii_ctrl(std::string_view s) noexcept {
  for (const unsigned char c : s) {
    if (c < 0x20u || c == 0x7Fu) return true;
  }
  return false;
}

inline void validate_surface_id(uint32_t sid) {
  if (sid == 0u) throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "surface_id must be non-zero");
}

inline void validate_surface_key(std::string_view key) {
  if (key.empty() || key.size() > nve_app_scene_max_surface_key_bytes() || has_ascii_ctrl(key)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "invalid surface_key");
  }
}

inline void validate_title(std::string_view title) {
  if (title.size() > nve_app_scene_max_window_title_bytes() || title.find('\0') != std::string_view::npos) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "invalid surface title");
  }
}

inline void validate_badge(const std::optional<std::string>& label) {
  if (label.has_value() && (label->size() > kMaxAppBadgeBytes || has_ascii_ctrl(*label))) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "invalid app badge label");
  }
}

inline void validate_size(const nve::hybrid::Size2f& sz) {
  if (!std::isfinite(sz.width) || !std::isfinite(sz.height) || sz.width <= 0.0f || sz.height <= 0.0f) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "size must be finite and positive");
  }
}

inline void validate_rect(const nve::hybrid::ScreenRect& r, bool require_positive) {
  if (!std::isfinite(r.x) || !std::isfinite(r.y) || !std::isfinite(r.width) || !std::isfinite(r.height)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "rect must have finite coordinates");
  }
  const float min_dim = require_positive ? std::numeric_limits<float>::epsilon() : 0.0f;
  if (r.width < min_dim || r.height < min_dim) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "rect dimensions out of range");
  }
}

inline void validate_open_spec(const nve::hybrid::SurfaceOpenSpec& spec) {
  validate_surface_key(spec.surfaceKey);
  validate_title(spec.title);
  if ((spec.flags & ~kKnownWindowFlagsMask) != 0u) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "unknown window flags bits");
  }
  if (spec.initialProps.size() > kMaxInitialPropsBytes) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "initial_props exceeds limit");
  }
  validate_rect(spec.initialBounds, true);
  if (spec.minSize.has_value()) validate_size(*spec.minSize);
  if (spec.maxSize.has_value()) validate_size(*spec.maxSize);
  if (spec.minSize.has_value() && spec.maxSize.has_value() &&
      (spec.minSize->width > spec.maxSize->width || spec.minSize->height > spec.maxSize->height)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "min_size exceeds max_size");
  }
  if (spec.anchorRect.has_value()) validate_rect(*spec.anchorRect, false);
  if (spec.role == nve::hybrid::SurfaceRole::Sheet && spec.parentSurfaceId == 0u) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "Sheet requires parent_surface_id");
  }
  if (spec.role == nve::hybrid::SurfaceRole::AnchoredFlyout) {
    switch (spec.anchorKind) {
      case nve::hybrid::FlyoutAnchorKind::StatusItem:
        if (spec.anchorId == 0u) {
          throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "StatusItem anchor requires anchor_id");
        }
        break;
      case nve::hybrid::FlyoutAnchorKind::SurfaceRect:
        if (spec.parentSurfaceId == 0u || !spec.anchorRect.has_value()) {
          throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "SurfaceRect anchor requires parent and rect");
        }
        break;
      case nve::hybrid::FlyoutAnchorKind::ScreenRect:
        if (!spec.anchorRect.has_value()) {
          throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "ScreenRect anchor requires anchor_rect");
        }
        break;
      case nve::hybrid::FlyoutAnchorKind::None:
      default:
        throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "AnchoredFlyout requires anchor_kind");
    }
  }
}

inline void validate_reanchor_spec(const nve::hybrid::FlyoutReanchorSpec& spec) {
  validate_surface_id(spec.surfaceId);
  if (spec.anchorRect.has_value()) validate_rect(*spec.anchorRect, false);
  switch (spec.anchorKind) {
    case nve::hybrid::FlyoutAnchorKind::StatusItem:
      if (spec.anchorId == 0u) throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "invalid anchor_id");
      break;
    case nve::hybrid::FlyoutAnchorKind::SurfaceRect:
      if (spec.anchorId == 0u || !spec.anchorRect.has_value()) {
        throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "SurfaceRect reanchor requires anchor_id and rect");
      }
      break;
    case nve::hybrid::FlyoutAnchorKind::ScreenRect:
      if (!spec.anchorRect.has_value()) {
        throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "ScreenRect reanchor requires anchor_rect");
      }
      break;
    case nve::hybrid::FlyoutAnchorKind::None:
    default:
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "reanchor requires non-None anchor_kind");
  }
}

[[nodiscard]] inline nve::hybrid::DisplayInfo default_fallback_display() noexcept {
  return nve::hybrid::DisplayInfo{
      .displayId = 1u, .boundsX = 0.0f, .boundsY = 0.0f, .boundsWidth = 1920.0f, .boundsHeight = 1080.0f,
      .workX = 0.0f, .workY = 0.0f, .workWidth = 1920.0f, .workHeight = 1040.0f, .scaleFactor = 1.0f,
      .isPrimary = true, .reserved0 = 0u, .reserved1 = 0u, .reserved2 = 0u,
  };
}

[[nodiscard]] inline NveWmRect to_wm_rect(const nve::hybrid::ScreenRect& r) noexcept {
  return NveWmRect{r.x, r.y, r.width, r.height};
}

[[nodiscard]] inline nve::hybrid::ScreenRect from_wm_rect(const NveWmRect& r) noexcept {
  return nve::hybrid::ScreenRect{r.x, r.y, r.width, r.height};
}

[[nodiscard]] inline bool rects_equal(const nve::hybrid::ScreenRect& a,
                                      const nve::hybrid::ScreenRect& b) noexcept {
  return std::abs(a.x - b.x) < 0.01f && std::abs(a.y - b.y) < 0.01f &&
         std::abs(a.width - b.width) < 0.01f && std::abs(a.height - b.height) < 0.01f;
}

[[nodiscard]] inline int32_t map_wm_status(int32_t rc) noexcept {
  switch (rc) {
    case NVE_WM_OK: return NVE_MOD_OK;
    case NVE_WM_NOT_FOUND: return NVE_MOD_NOT_FOUND;
    case NVE_WM_INVALID_ARG:
    case NVE_WM_ALREADY_EXISTS:
    case NVE_WM_PARENT_NOT_FOUND:
    case NVE_WM_BLOCKED_BY_MODAL:
    case NVE_WM_NOT_CLOSE_PENDING:
    case NVE_WM_ALREADY_CLOSED: return NVE_MOD_INVALID_ARG;
    default: return NVE_MOD_INTERNAL_ERROR;
  }
}

[[nodiscard]] inline NveWmOpenDesc to_wm_open_desc(const nve::hybrid::SurfaceOpenSpec& spec,
                                                   const nve::hybrid::ScreenRect& bounds) noexcept {
  NveWmOpenDesc d{};
  switch (spec.role) {
    case nve::hybrid::SurfaceRole::Primary: d.presentation_kind = NVE_WM_PRES_PRIMARY; break;
    case nve::hybrid::SurfaceRole::Secondary: d.presentation_kind = NVE_WM_PRES_SECONDARY; break;
    case nve::hybrid::SurfaceRole::FloatingPanel: d.presentation_kind = NVE_WM_PRES_FLOATING_PANEL; break;
    case nve::hybrid::SurfaceRole::PictureInPicture: d.presentation_kind = NVE_WM_PRES_PIP; break;
    case nve::hybrid::SurfaceRole::Sheet: d.presentation_kind = NVE_WM_PRES_SHEET; break;
    case nve::hybrid::SurfaceRole::AnchoredFlyout: d.presentation_kind = NVE_WM_PRES_ANCHORED_FLYOUT; break;
  }
  d.modal = (spec.flags & (1u << 4u)) != 0u ? 1u : 0u;
  d.always_on_top = (spec.flags & (1u << 3u)) != 0u ? 1u : 0u;
  d.follow_active_space = spec.followActiveSpace ? 1u : 0u;
  d.parent_surface_id = spec.parentSurfaceId;
  d.flags = spec.flags;
  d.state = static_cast<uint8_t>(nve::hybrid::SceneState::Normal);
  d.anchor_kind = static_cast<uint8_t>(spec.anchorKind);
  d.preferred_edge = static_cast<uint8_t>(spec.preferredEdge);
  d.chrome = static_cast<uint8_t>(spec.chrome);
  d.sizing = static_cast<uint8_t>(spec.sizing);
  d.dismiss = static_cast<uint8_t>(spec.dismiss);
  d.material = static_cast<uint8_t>(spec.material);
  d.has_anchor_rect = spec.anchorRect.has_value() ? 1u : 0u;
  d.anchor_id = spec.anchorId;
  d.bounds = to_wm_rect(bounds);
  if (spec.anchorRect.has_value()) d.anchor_rect = to_wm_rect(*spec.anchorRect);
  if (spec.minSize.has_value()) {
    d.has_min_size = 1u;
    d.min_width = spec.minSize->width;
    d.min_height = spec.minSize->height;
  }
  if (spec.maxSize.has_value()) {
    d.has_max_size = 1u;
    d.max_width = spec.maxSize->width;
    d.max_height = spec.maxSize->height;
  }
  return d;
}

}  // namespace detail

/// Thread-safe event-sink lifetime guard for `AppSceneHostBase`.
struct AppSceneSinkGuard final {
  std::mutex mu;
  bool alive = true;
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target_surface{0u, 0u};

  explicit AppSceneSinkGuard(NveDirectEventSink initial = {nullptr, nullptr}) noexcept : sink(initial) {}

  void set_sink(NveDirectEventSink next) noexcept {
    std::lock_guard<std::mutex> lock(mu);
    if (alive) sink = next;
  }

  void set_target_surface(NveSurfaceToken token) noexcept {
    std::lock_guard<std::mutex> lock(mu);
    if (alive) target_surface = token;
  }

  void invalidate() noexcept {
    std::lock_guard<std::mutex> lock(mu);
    alive = false;
    sink = NveDirectEventSink{nullptr, nullptr};
  }

  [[nodiscard]] bool has_sink() noexcept {
    std::lock_guard<std::mutex> lock(mu);
    return alive && sink.emit_fn != nullptr;
  }

  [[nodiscard]] bool snapshot(NveDirectEventSink& out_sink, NveSurfaceToken& out_surf,
                              NveSurfaceToken override_surf = {0u, 0u}) noexcept {
    std::lock_guard<std::mutex> lock(mu);
    if (!alive || sink.emit_fn == nullptr) return false;
    out_sink = sink;
    out_surf = override_surf.surface_id != 0u ? override_surf : target_surface;
    return true;
  }
};

}  // namespace nve::app_scene
