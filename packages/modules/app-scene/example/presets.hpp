// Shared surface descriptors, generated policy validation probes, and wire event decoding
// helpers shared by the standalone Qt 6 Widgets and GTK4 `nativeview-app-scene` showcases.
#pragma once

#include <cmath>
#include <cstdint>
#include <exception>
#include <limits>
#include <optional>
#include <span>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <nv/app_scene/common.hpp>
#include <nv/app_scene/policy.h>

namespace nv::app_scene::showcase {

inline constexpr uint32_t kRootSurfaceId = 1u;
inline constexpr NvSurfaceToken kSurface{kRootSurfaceId, 1u};
inline constexpr uint32_t kTrayAnchorId = 7u;

inline const char* presence_name(nv::hybrid::AppPresence p) noexcept {
  switch (p) {
    case nv::hybrid::AppPresence::Standard: return "Standard";
    case nv::hybrid::AppPresence::Accessory: return "Accessory";
    case nv::hybrid::AppPresence::Adaptive: return "Adaptive";
  }
  return "Unknown";
}

inline const char* lifecycle_name(nv::hybrid::SurfaceLifecycleKind k) noexcept {
  switch (k) {
    case nv::hybrid::SurfaceLifecycleKind::Opened: return "Opened";
    case nv::hybrid::SurfaceLifecycleKind::Shown: return "Shown";
    case nv::hybrid::SurfaceLifecycleKind::Hibernated: return "Hibernated";
    case nv::hybrid::SurfaceLifecycleKind::CloseRequested: return "CloseRequested";
    case nv::hybrid::SurfaceLifecycleKind::Closed: return "Closed";
    case nv::hybrid::SurfaceLifecycleKind::Focused: return "Focused";
    case nv::hybrid::SurfaceLifecycleKind::Blurred: return "Blurred";
    case nv::hybrid::SurfaceLifecycleKind::DismissedOutside: return "DismissedOutside";
    case nv::hybrid::SurfaceLifecycleKind::DismissedEscape: return "DismissedEscape";
  }
  return "Unknown";
}

inline const char* scene_state_name(nv::hybrid::SceneState s) noexcept {
  switch (s) {
    case nv::hybrid::SceneState::Normal: return "Normal";
    case nv::hybrid::SceneState::Minimized: return "Minimized";
    case nv::hybrid::SceneState::Maximized: return "Maximized";
    case nv::hybrid::SceneState::Fullscreen: return "Fullscreen";
    case nv::hybrid::SceneState::Hibernated: return "Hibernated";
  }
  return "Unknown";
}

inline nv::hybrid::AppPresence next_presence(nv::hybrid::AppPresence cur) noexcept {
  switch (cur) {
    case nv::hybrid::AppPresence::Standard: return nv::hybrid::AppPresence::Accessory;
    case nv::hybrid::AppPresence::Accessory: return nv::hybrid::AppPresence::Adaptive;
    case nv::hybrid::AppPresence::Adaptive: return nv::hybrid::AppPresence::Standard;
  }
  return nv::hybrid::AppPresence::Standard;
}

inline nv::hybrid::SurfaceOpenSpec make_secondary_spec(
    std::string key = "settings",
    std::string title = "AppScene Settings",
    bool singleton = true) {
  nv::hybrid::SurfaceOpenSpec spec{};
  spec.surfaceKey = std::move(key);
  spec.singleton = singleton;
  spec.role = nv::hybrid::SurfaceRole::Secondary;
  spec.title = std::move(title);
  spec.initialBounds = nv::hybrid::ScreenRect{80.0f, 80.0f, 420.0f, 320.0f};
  spec.minSize = nv::hybrid::Size2f{260.0f, 180.0f};
  spec.maxSize = nv::hybrid::Size2f{960.0f, 720.0f};
  spec.flags = 0x3u;  // RESIZABLE | DECORATED
  spec.parentSurfaceId = 0u;
  spec.anchorKind = nv::hybrid::FlyoutAnchorKind::None;
  spec.preferredEdge = nv::hybrid::FlyoutEdge::Auto;
  spec.chrome = nv::hybrid::FlyoutChrome::FloatingPanel;
  spec.sizing = nv::hybrid::FlyoutSizing::Fixed;
  spec.dismiss = nv::hybrid::DismissPolicy::Manual;
  spec.material = nv::hybrid::SurfaceMaterial::Opaque;
  spec.hibernateOnDismiss = false;
  return spec;
}

inline nv::hybrid::SurfaceOpenSpec make_flyout_spec(
    std::string key = "popover",
    nv::hybrid::ScreenRect anchor = nv::hybrid::ScreenRect{300.0f, 0.0f, 28.0f, 24.0f},
    bool hibernate = true) {
  nv::hybrid::SurfaceOpenSpec spec{};
  spec.surfaceKey = std::move(key);
  spec.singleton = true;
  spec.role = nv::hybrid::SurfaceRole::AnchoredFlyout;
  spec.title = "Quick Popover";
  spec.initialBounds = nv::hybrid::ScreenRect{0.0f, 0.0f, 320.0f, 220.0f};
  spec.minSize = nv::hybrid::Size2f{240.0f, 160.0f};
  spec.maxSize = nv::hybrid::Size2f{480.0f, 480.0f};
  spec.flags = 0x8u;  // ALWAYS_ON_TOP
  spec.parentSurfaceId = 0u;
  spec.anchorKind = nv::hybrid::FlyoutAnchorKind::ScreenRect;
  spec.anchorId = 0u;
  spec.anchorRect = anchor;
  spec.preferredEdge = nv::hybrid::FlyoutEdge::Auto;
  spec.chrome = nv::hybrid::FlyoutChrome::FloatingPanel;
  spec.sizing = nv::hybrid::FlyoutSizing::Fixed;
  spec.dismiss = nv::hybrid::DismissPolicy::Transient;
  spec.material = nv::hybrid::SurfaceMaterial::PopoverVibrancy;
  spec.hibernateOnDismiss = hibernate;
  return spec;
}

inline nv::hybrid::SurfaceOpenSpec make_sheet_spec(uint32_t parent_id, std::string key = "sheet") {
  nv::hybrid::SurfaceOpenSpec spec{};
  spec.surfaceKey = std::move(key);
  spec.singleton = true;
  spec.role = nv::hybrid::SurfaceRole::Sheet;
  spec.title = "Modal Sheet";
  spec.initialBounds = nv::hybrid::ScreenRect{120.0f, 120.0f, 360.0f, 220.0f};
  spec.flags = 0x10u;  // MODAL
  spec.parentSurfaceId = parent_id;
  spec.anchorKind = nv::hybrid::FlyoutAnchorKind::None;
  spec.preferredEdge = nv::hybrid::FlyoutEdge::Auto;
  spec.chrome = nv::hybrid::FlyoutChrome::FloatingPanel;
  spec.sizing = nv::hybrid::FlyoutSizing::Fixed;
  spec.dismiss = nv::hybrid::DismissPolicy::Manual;
  spec.material = nv::hybrid::SurfaceMaterial::Opaque;
  return spec;
}

inline nv::hybrid::FlyoutReanchorSpec make_reanchor_spec(
    uint32_t sid,
    nv::hybrid::ScreenRect anchor,
    nv::hybrid::FlyoutEdge edge = nv::hybrid::FlyoutEdge::Bottom) {
  nv::hybrid::FlyoutReanchorSpec spec{};
  spec.surfaceId = sid;
  spec.anchorKind = nv::hybrid::FlyoutAnchorKind::ScreenRect;
  spec.anchorId = 0u;
  spec.anchorRect = anchor;
  spec.preferredEdge = edge;
  return spec;
}

inline std::string format_capabilities(const nv::hybrid::AppSceneCapabilities& c) {
  auto b = [](bool v) -> const char* { return v ? "yes" : "no"; };
  return std::string("multi=") + b(c.supportsMultiSurface) +
         " accessory=" + b(c.supportsAccessoryMode) +
         " flyout=" + b(c.supportsAnchoredFlyout) +
         " sheet=" + b(c.supportsSheet) +
         " pip=" + b(c.supportsPip) +
         " globalPos=" + b(c.supportsGlobalPositioning) +
         " badge=" + b(c.supportsAppBadge);
}

inline std::string format_displays(const std::vector<nv::hybrid::DisplayInfo>& displays) {
  std::string out = "displays=" + std::to_string(displays.size());
  for (const auto& d : displays) {
    out += " [#" + std::to_string(d.displayId) + " " +
           std::to_string(static_cast<int>(std::lround(d.boundsWidth))) + "x" +
           std::to_string(static_cast<int>(std::lround(d.boundsHeight))) + " @" +
           std::to_string(d.scaleFactor).substr(0, 4) + (d.isPrimary ? " primary]" : "]");
  }
  return out;
}

struct DecodedEvent {
  uint32_t event_id = 0u;
  uint32_t surface_id = 0u;
  uint8_t lifecycle_kind = 0u;
  uint8_t scene_state = 0u;
  uint8_t presence = 0u;
  size_t display_count = 0u;
  nv::hybrid::SurfaceBoundsUpdate bounds{};
  std::string summary;
};

inline DecodedEvent decode_wire_event(uint32_t event_id, const uint8_t* ptr, size_t len) {
  DecodedEvent out{};
  out.event_id = event_id;
  nv::host::WireReader reader(len != 0u ? std::span<const uint8_t>(ptr, len)
                                        : std::span<const uint8_t>{});
  switch (event_id) {
    case NV_MOD_APP_SCENE_EVENT_SURFACE_LIFECYCLE: {
      const auto ev = nv::hybrid::AppSceneSurfaceLifecycleEvent::decode_wire(reader);
      if (!reader.require_end()) throw std::runtime_error("trailing bytes in surfaceLifecycle");
      out.surface_id = ev.surfaceId;
      out.lifecycle_kind = static_cast<uint8_t>(ev.kind);
      out.summary = "surfaceLifecycle(sid=" + std::to_string(ev.surfaceId) + ", kind=" +
                    lifecycle_name(ev.kind) + ")";
      break;
    }
    case NV_MOD_APP_SCENE_EVENT_SURFACE_BOUNDS_CHANGED: {
      const auto ev = nv::hybrid::AppSceneSurfaceBoundsChangedEvent::decode_wire(reader);
      if (!reader.require_end()) throw std::runtime_error("trailing bytes in surfaceBoundsChanged");
      out.surface_id = ev.update.surfaceId;
      out.bounds = ev.update;
      out.summary = "surfaceBoundsChanged(sid=" + std::to_string(ev.update.surfaceId) + ", " +
                    std::to_string(static_cast<int>(std::lround(ev.update.x))) + "," +
                    std::to_string(static_cast<int>(std::lround(ev.update.y))) + " " +
                    std::to_string(static_cast<int>(std::lround(ev.update.width))) + "x" +
                    std::to_string(static_cast<int>(std::lround(ev.update.height))) + ")";
      break;
    }
    case NV_MOD_APP_SCENE_EVENT_SURFACE_STATE_CHANGED: {
      const auto ev = nv::hybrid::AppSceneSurfaceStateChangedEvent::decode_wire(reader);
      if (!reader.require_end()) throw std::runtime_error("trailing bytes in surfaceStateChanged");
      out.surface_id = ev.surfaceId;
      out.scene_state = static_cast<uint8_t>(ev.state);
      out.summary = "surfaceStateChanged(sid=" + std::to_string(ev.surfaceId) + ", state=" +
                    scene_state_name(ev.state) + ")";
      break;
    }
    case NV_MOD_APP_SCENE_EVENT_DISPLAYS_CHANGED: {
      const auto ev = nv::hybrid::AppSceneDisplaysChangedEvent::decode_wire(reader);
      if (!reader.require_end()) throw std::runtime_error("trailing bytes in displaysChanged");
      out.display_count = ev.displays.size();
      out.summary = "displaysChanged(" + format_displays(ev.displays) + ")";
      break;
    }
    case NV_MOD_APP_SCENE_EVENT_PRESENCE_CHANGED: {
      const auto ev = nv::hybrid::AppScenePresenceChangedEvent::decode_wire(reader);
      if (!reader.require_end()) throw std::runtime_error("trailing bytes in presenceChanged");
      out.presence = static_cast<uint8_t>(ev.presence);
      out.summary = std::string("presenceChanged(") + presence_name(ev.presence) + ")";
      break;
    }
    default:
      out.summary = "unknownEvent(id=" + std::to_string(event_id) + ")";
      break;
  }
  return out;
}

template <class Fn>
inline bool expect_direct_error(int32_t expected_code, Fn&& fn, const char* label,
                                std::string* detail) {
  try {
    fn();
  } catch (const nv::host::DirectError& err) {
    if (err.code() == expected_code) return true;
    if (detail != nullptr) {
      *detail = std::string(label) + " threw code=" + std::to_string(err.code()) +
                ", expected=" + std::to_string(expected_code);
    }
    return false;
  } catch (const std::exception& err) {
    if (detail != nullptr) *detail = std::string(label) + " threw: " + err.what();
    return false;
  }
  if (detail != nullptr) *detail = std::string(label) + " succeeded unexpectedly";
  return false;
}

inline bool verify_policy_validation_probes(AppSceneHostBase& host, std::string* detail) {
  auto check_open = [&](const char* label, auto mutator) {
    return expect_direct_error(
        NV_MOD_INVALID_ARG,
        [&] {
          auto spec = make_secondary_spec("probe-win", "Probe", false);
          mutator(spec);
          (void)host.openSurface(kSurface, spec);
        },
        label, detail);
  };

  if (!check_open("empty surfaceKey", [](auto& s) { s.surfaceKey.clear(); })) return false;
  if (!check_open("oversized surfaceKey", [](auto& s) {
        s.surfaceKey.assign(nv_app_scene_max_surface_key_bytes() + 1u, 'k');
      })) {
    return false;
  }
  if (!check_open("ctrl char surfaceKey", [](auto& s) { s.surfaceKey = "bad\x07key"; })) {
    return false;
  }
  if (!check_open("oversized title", [](auto& s) {
        s.title.assign(nv_app_scene_max_window_title_bytes() + 1u, 't');
      })) {
    return false;
  }
  if (!check_open("embedded NUL title", [](auto& s) { s.title.assign("a\0b", 3u); })) return false;
  if (!check_open("unknown window flags", [](auto& s) { s.flags = (1u << 16u); })) return false;
  if (!check_open("zero width bounds", [](auto& s) { s.initialBounds.width = 0.0f; })) return false;
  if (!check_open("NaN bounds", [](auto& s) {
        s.initialBounds.x = std::numeric_limits<float>::quiet_NaN();
      })) {
    return false;
  }
  if (!check_open("minSize > maxSize", [](auto& s) {
        s.minSize = nv::hybrid::Size2f{500.0f, 400.0f};
        s.maxSize = nv::hybrid::Size2f{300.0f, 300.0f};
      })) {
    return false;
  }
  if (!check_open("sheet missing parent", [](auto& s) {
        s.role = nv::hybrid::SurfaceRole::Sheet;
        s.parentSurfaceId = 0u;
      })) {
    return false;
  }
  if (!check_open("flyout missing anchorKind", [](auto& s) {
        s.role = nv::hybrid::SurfaceRole::AnchoredFlyout;
        s.anchorKind = nv::hybrid::FlyoutAnchorKind::None;
      })) {
    return false;
  }
  if (!expect_direct_error(
          NV_MOD_INVALID_ARG, [&] { host.focusSurface(kSurface, 0u); }, "zero surfaceId focus",
          detail)) {
    return false;
  }
  if (!expect_direct_error(
          NV_MOD_INVALID_ARG, [&] { host.setSurfaceTitle(kSurface, 0u, "Title"); },
          "zero surfaceId title", detail)) {
    return false;
  }
  if (!expect_direct_error(
          NV_MOD_INVALID_ARG,
          [&] {
            host.setAppBadge(kSurface, std::string(nv_app_scene_max_app_badge_bytes() + 1u, '9'));
          },
          "oversized app badge", detail)) {
    return false;
  }
  if (!expect_direct_error(
          NV_MOD_INVALID_ARG, [&] { host.setAppBadge(kSurface, std::string("1\x07")); },
          "ctrl char app badge", detail)) {
    return false;
  }
  if (!expect_direct_error(
          NV_MOD_INVALID_ARG,
          [&] {
            nv::hybrid::FlyoutReanchorSpec r{};
            r.surfaceId = 2u;
            r.anchorKind = nv::hybrid::FlyoutAnchorKind::None;
            host.reanchorFlyout(kSurface, r);
          },
          "reanchor None anchorKind", detail)) {
    return false;
  }

  if (detail != nullptr) {
    *detail = "16 APP_SCENE_POLICY probes rejected with NV_MOD_INVALID_ARG";
  }
  return true;
}

inline bool has_lifecycle_event(const std::vector<DecodedEvent>& events, uint32_t sid,
                                nv::hybrid::SurfaceLifecycleKind kind) noexcept {
  for (const auto& ev : events) {
    if (ev.event_id == NV_MOD_APP_SCENE_EVENT_SURFACE_LIFECYCLE && ev.surface_id == sid &&
        ev.lifecycle_kind == static_cast<uint8_t>(kind)) {
      return true;
    }
  }
  return false;
}

inline bool has_state_event(const std::vector<DecodedEvent>& events, uint32_t sid,
                            nv::hybrid::SceneState state) noexcept {
  for (const auto& ev : events) {
    if (ev.event_id == NV_MOD_APP_SCENE_EVENT_SURFACE_STATE_CHANGED && ev.surface_id == sid &&
        ev.scene_state == static_cast<uint8_t>(state)) {
      return true;
    }
  }
  return false;
}

inline bool has_event_id(const std::vector<DecodedEvent>& events, uint32_t event_id) noexcept {
  for (const auto& ev : events) {
    if (ev.event_id == event_id) return true;
  }
  return false;
}

}  // namespace nv::app_scene::showcase
