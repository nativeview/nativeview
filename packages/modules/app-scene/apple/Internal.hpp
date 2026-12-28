// Private internal declarations shared between `Core.mm` and `Ops.mm`.
#pragma once

#include <nv/app_scene/apple/host.hpp>
#include "nv/app_scene/apple/core.h"

#include <nv/app_scene/policy.h>
#include <nv/host/ascii.hpp>

#include <atomic>
#include <chrono>
#include <cmath>
#include <mutex>
#include <unordered_map>

namespace nv::app_scene {

namespace detail {

constexpr uint8_t kWmBarEdgeTop = 1u;
constexpr uint8_t kWmBarEdgeUnknown = 0u;

inline bool rect_contains_point(const nv::hybrid::ScreenRect& r, float px, float py) noexcept {
  return px >= r.x && px <= (r.x + r.width) && py >= r.y && py <= (r.y + r.height);
}

inline bool same_rect(const nv::hybrid::ScreenRect& a, const nv::hybrid::ScreenRect& b) noexcept {
  return std::fabs(a.x - b.x) < 0.01f && std::fabs(a.y - b.y) < 0.01f &&
         std::fabs(a.width - b.width) < 0.01f && std::fabs(a.height - b.height) < 0.01f;
}

void validate_rect(const nv::hybrid::ScreenRect& r, bool allow_zero);
void validate_open_spec(const nv::hybrid::SurfaceOpenSpec& spec);
NvWmOpenDesc spec_to_wm_desc(const nv::hybrid::SurfaceOpenSpec& spec,
                              const nv::hybrid::ScreenRect& bounds) noexcept;
nv::hybrid::DisplayInfo display_from_c(const NvAsAppleDisplayInfo& raw) noexcept;
std::vector<nv::hybrid::DisplayInfo> query_displays_vec();
std::pair<NvWmRect, float> pick_work_area(const std::vector<nv::hybrid::DisplayInfo>& displays,
                                           const nv::hybrid::ScreenRect& anchor) noexcept;

}  // namespace detail

struct ManagedEntry {
  nv::hybrid::SurfaceOpenSpec spec{};
  bool is_headless = false;
  bool hibernated = false;
  float scale_factor = 1.0f;
  std::optional<nv::hybrid::ScreenRect> last_anchor{};
  void* last_status_item = nullptr;
};

struct PresenceSyncArgs {
  nv::hybrid::AppPresence requested = nv::hybrid::AppPresence::Standard;
  uint8_t has_promoting = 0u;
  bool clear_progress = false;
};

struct AppleAppSceneHost::Impl {
  std::mutex mu;
  bool alive = true;
  NvDirectEventSink sink{nullptr, nullptr};
  HostDelegate delegate{};
  nv::host::WindowManagerHost wm;
  nv::host::ToggleDebounce debounce{nv_app_scene_tray_toggle_debounce_ms()};
  nv::hybrid::AppPresence requested_presence = nv::hybrid::AppPresence::Standard;
  uint32_t next_surface_id = 2u;
  std::unordered_map<uint32_t, ManagedEntry> surfaces;
  std::unordered_map<std::string, uint32_t> singletons;
  std::optional<uint64_t> synthetic_now_ns;
  AppleAppSceneHost* owner = nullptr;
  std::mutex core_init_mu;
  std::atomic<NativeViewAsAppleCore*> core{nullptr};

  struct ResolvedFlyout {
    nv::hybrid::ScreenRect bounds{};
    std::optional<nv::hybrid::ScreenRect> anchor_rect{};
    float scale_factor = 1.0f;
    void* status_item = nullptr;
  };

  explicit Impl(AppleAppSceneHost* host_owner, NvDirectEventSink initial_sink);
  ~Impl();

  static void on_flyout_dismissed_trampoline(void* ctx, uint32_t surface_id, uint8_t has_point,
                                             float click_x, float click_y);
  static void on_displays_changed_trampoline(void* ctx, const NvAsAppleDisplayInfo* raw,
                                             size_t count);

  [[nodiscard]] NativeViewAsAppleCore* ensure_core() noexcept;
  void shutdown() noexcept;
  [[nodiscard]] uint64_t now_ns_locked() const noexcept;
  [[nodiscard]] NvDirectEventSink snapshot_sink();
  void drain_wm_events_locked() noexcept;
  [[nodiscard]] PresenceSyncArgs presence_sync_args_locked() const noexcept;
  int32_t apply_presence_unlocked(PresenceSyncArgs args) noexcept;

  [[nodiscard]] PresenceSyncArgs record_closed_locked(const std::vector<uint32_t>& closed);
  void emit_lifecycle(uint32_t sid, nv::hybrid::SurfaceLifecycleKind kind);
  void emit_state(uint32_t sid, nv::hybrid::SceneState state);
  void emit_bounds(const nv::hybrid::SurfaceBoundsUpdate& update);
  void emit_presence(nv::hybrid::AppPresence p);

  ResolvedFlyout resolve_flyout(const nv::hybrid::SurfaceOpenSpec& spec, float width,
                                float height);
  uint32_t open_or_reuse(const nv::hybrid::SurfaceOpenSpec& spec);
  void close_or_hibernate(uint32_t sid, bool force);
};

}  // namespace nv::app_scene
