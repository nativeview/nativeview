// Private internal declarations shared between `NveAppSceneApple.mm` and `NveAppSceneAppleOps.mm`.
#pragma once

#include "NveAppSceneApple.hpp"
#include "nve_app_scene_apple_core.h"

#include <nve/app_scene/app_scene_policy.h>
#include <nve/host/ascii.hpp>

#include <chrono>
#include <cmath>
#include <mutex>
#include <unordered_map>

namespace nve::app_scene {

namespace detail {

constexpr uint8_t kWmBarEdgeTop = 1u;
constexpr uint8_t kWmBarEdgeUnknown = 0u;

inline bool rect_contains_point(const nve::hybrid::ScreenRect& r, float px, float py) noexcept {
  return px >= r.x && px <= (r.x + r.width) && py >= r.y && py <= (r.y + r.height);
}

inline bool same_rect(const nve::hybrid::ScreenRect& a, const nve::hybrid::ScreenRect& b) noexcept {
  return std::fabs(a.x - b.x) < 0.01f && std::fabs(a.y - b.y) < 0.01f &&
         std::fabs(a.width - b.width) < 0.01f && std::fabs(a.height - b.height) < 0.01f;
}

void validate_rect(const nve::hybrid::ScreenRect& r, bool allow_zero);
void validate_open_spec(const nve::hybrid::SurfaceOpenSpec& spec);
NveWmOpenDesc spec_to_wm_desc(const nve::hybrid::SurfaceOpenSpec& spec,
                              const nve::hybrid::ScreenRect& bounds) noexcept;
nve::hybrid::DisplayInfo display_from_c(const NveAsAppleDisplayInfo& raw) noexcept;
std::vector<nve::hybrid::DisplayInfo> query_displays_vec();
std::pair<NveWmRect, float> pick_work_area(const std::vector<nve::hybrid::DisplayInfo>& displays,
                                           const nve::hybrid::ScreenRect& anchor) noexcept;

}  // namespace detail

struct ManagedEntry {
  nve::hybrid::SurfaceOpenSpec spec{};
  bool is_headless = false;
  bool hibernated = false;
  float scale_factor = 1.0f;
  std::optional<nve::hybrid::ScreenRect> last_anchor{};
  void* last_status_item = nullptr;
};

struct PresenceSyncArgs {
  nve::hybrid::AppPresence requested = nve::hybrid::AppPresence::Standard;
  uint8_t has_promoting = 0u;
};

struct AppleAppSceneHost::Impl {
  std::mutex mu;
  bool alive = true;
  NveDirectEventSink sink{nullptr, nullptr};
  HostDelegate delegate{};
  nve::host::WindowManagerHost wm;
  nve::host::ToggleDebounce debounce{nve_app_scene_tray_toggle_debounce_ms()};
  nve::hybrid::AppPresence requested_presence = nve::hybrid::AppPresence::Standard;
  uint32_t next_surface_id = 2u;
  std::unordered_map<uint32_t, ManagedEntry> surfaces;
  std::unordered_map<std::string, uint32_t> singletons;
  std::optional<uint64_t> synthetic_now_ns;
  AppleAppSceneHost* owner = nullptr;
  NveAsAppleCore* core = nullptr;

  struct ResolvedFlyout {
    nve::hybrid::ScreenRect bounds{};
    std::optional<nve::hybrid::ScreenRect> anchor_rect{};
    float scale_factor = 1.0f;
    void* status_item = nullptr;
  };

  explicit Impl(AppleAppSceneHost* host_owner, NveDirectEventSink initial_sink);
  ~Impl();

  static void on_flyout_dismissed_trampoline(void* ctx, uint32_t surface_id, uint8_t has_point,
                                             float click_x, float click_y);
  static void on_displays_changed_trampoline(void* ctx, const NveAsAppleDisplayInfo* raw,
                                             size_t count);

  void shutdown() noexcept;
  [[nodiscard]] uint64_t now_ns_locked() const noexcept;
  [[nodiscard]] NveDirectEventSink snapshot_sink();
  void drain_wm_events_locked() noexcept;
  [[nodiscard]] PresenceSyncArgs presence_sync_args_locked() const noexcept;
  int32_t apply_presence_unlocked(PresenceSyncArgs args) noexcept;

  void emit_lifecycle(uint32_t sid, nve::hybrid::SurfaceLifecycleKind kind);
  void emit_state(uint32_t sid, nve::hybrid::SceneState state);
  void emit_bounds(const nve::hybrid::SurfaceBoundsUpdate& update);
  void emit_presence(nve::hybrid::AppPresence p);

  ResolvedFlyout resolve_flyout(const nve::hybrid::SurfaceOpenSpec& spec, float width,
                                float height);
  uint32_t open_or_reuse(const nve::hybrid::SurfaceOpenSpec& spec);
  void close_or_hibernate(uint32_t sid, bool force);
};

}  // namespace nve::app_scene
