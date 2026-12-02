// Apple Direct-FFI `app-scene` host leaf (`NVE_MOD_APP_SCENE_SERVICE_ID = 0x001A`)
// implementing `nve::hybrid::HybridAppSceneHost` over canonical `NveAppSceneAppleCore` and
// single-source `nve::host::WindowManagerHost` / `ToggleDebounce` (`nve_wm_*`).
#pragma once

#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <nve/app_scene/AppSceneHybridSpec.generated.hpp>
#include <nve/host/window_manager.hpp>

namespace nve::app_scene {

/// Parses CLI `--presence <standard|accessory|adaptive>` into `AppPresence`.
[[nodiscard]] std::optional<nve::hybrid::AppPresence> parse_presence_flag(
    const char* raw) noexcept;

/// Resolved OS status-item anchor (`rect` in top-left logical coords, bar edge, and status button
/// handles from `AppleDesktopMenuHost`).
struct StatusItemAnchor {
  nve::hybrid::ScreenRect rect{};
  uint8_t bar_edge = 1u;  // BarEdge::Top default on macOS
  uint32_t display_id = 0u;
  void* ns_status_item = nullptr;
};

/// Host realization delegate callbacks invoked by `AppleAppSceneHost` when surfaces are opened,
/// shown, hibernated, closed, focused, resized, or quit is requested.
struct HostDelegate {
  std::function<std::optional<StatusItemAnchor>(uint32_t tray_id)> resolve_status_item;
  std::function<void(uint32_t surface_id, const nve::hybrid::SurfaceOpenSpec& spec,
                     const nve::hybrid::ScreenRect& computed_bounds, void* ns_status_item)>
      on_open_surface;
  std::function<void(uint32_t surface_id, const nve::hybrid::SurfaceOpenSpec& spec,
                     const nve::hybrid::ScreenRect& computed_bounds, void* ns_status_item)>
      on_show_surface;
  std::function<void(uint32_t surface_id)> on_hibernate_surface;
  std::function<void(const std::vector<uint32_t>& closed_ids)> on_close_surfaces;
  std::function<void(uint32_t surface_id)> on_focus_surface;
  std::function<void(uint32_t surface_id, std::string_view title)> on_set_title;
  std::function<void(uint32_t surface_id, const nve::hybrid::ScreenRect& bounds)> on_set_bounds;
  std::function<void(uint32_t surface_id, nve::hybrid::SceneState state)> on_set_state;
  std::function<void(uint32_t surface_id, const nve::hybrid::ScreenRect& bounds)> on_reanchor_flyout;
  std::function<void()> on_request_app_quit;
};

class AppleAppSceneHost final : public nve::hybrid::HybridAppSceneHost {
 public:
  explicit AppleAppSceneHost(NveDirectEventSink event_sink = {nullptr, nullptr});
  ~AppleAppSceneHost() override;

  AppleAppSceneHost(const AppleAppSceneHost&) = delete;
  AppleAppSceneHost& operator=(const AppleAppSceneHost&) = delete;

  void set_event_sink(NveDirectEventSink sink) noexcept;
  void set_delegate(HostDelegate delegate);
  void shutdown() noexcept;

  /// Registers an already-created host surface (`Headless` controller or `Primary`) in the shared
  /// `nve_wm_*` state machine and applies initial `AppPresence`.
  bool register_initial_surface(uint32_t surface_id, std::string_view key, uint8_t presentation_kind,
                                nve::hybrid::AppPresence presence, float width = 0.0f,
                                float height = 0.0f);

  /// Registers a host-owned window directly in `nve_wm_*` when opened outside `openSurface`
  /// (idempotent if `surface_id` is already tracked).
  bool register_host_surface(uint32_t surface_id, const NveWmOpenDesc& desc, std::string_view title);

  /// Computes clamped flyout bounds for `surface_id` given an intrinsic content size.
  [[nodiscard]] std::optional<nve::hybrid::ScreenRect> compute_flyout_bounds_for_size(
      uint32_t surface_id, float content_width, float content_height);

  /// Handles transient flyout dismissal (outside click / resign-key / Escape): arms
  /// `ToggleDebounce` only when dismissal was focus-loss/popover-close or click inside the status
  /// item anchor (never for unrelated outside clicks or Escape), hibernates or closes, updates
  /// Adaptive presence, and emits Direct-FFI lifecycle events.
  void handle_transient_dismiss(uint32_t surface_id, bool by_escape,
                                std::optional<std::pair<float, float>> click_point = std::nullopt);

  /// Initiates an OS window close request (e.g. clicking macOS close button): marks close-pending
  /// in `nve_wm_*` and emits `SurfaceLifecycleKind::CloseRequested` so the app can veto or allow
  /// via `respond_close_request`. Returns `true` if `surface_id` was valid.
  bool request_os_close(uint32_t surface_id);

  /// Notifies `AppleAppSceneHost` that an OS window was closed externally.
  std::vector<uint32_t> on_os_surface_closed(uint32_t surface_id);

  /// Notifies `AppleAppSceneHost` of OS focus/bounds changes. If focus is blocked by an active
  /// modal child, writes the blocker's surface id to `out_modal_blocker` and returns `false`.
  bool on_os_surface_focused(uint32_t surface_id, bool focused,
                             uint32_t* out_modal_blocker = nullptr);
  void on_os_surface_bounds_changed(uint32_t surface_id, const nve::hybrid::ScreenRect& bounds,
                                    float scale_factor);

  [[nodiscard]] bool should_exit_on_last_window_closed() const noexcept;
  [[nodiscard]] nve::hybrid::AppPresence effective_presence() const noexcept;
  [[nodiscard]] nve::hybrid::AppPresence requested_presence() const noexcept;
  [[nodiscard]] uint32_t active_modal_blocker(uint32_t surface_id) const noexcept;
  [[nodiscard]] uint32_t focused_surface_id() const noexcept;
  [[nodiscard]] uint32_t primary_surface_id() const noexcept;
  [[nodiscard]] bool is_surface_open(uint32_t surface_id) const noexcept;
  [[nodiscard]] size_t open_surface_count() const noexcept;
  [[nodiscard]] size_t visible_surface_count() const noexcept;
  [[nodiscard]] nve::host::WindowManagerHost& window_manager() noexcept;
  [[nodiscard]] void* raw_apple_core() const noexcept;

  // `HybridAppSceneHost` overrides.
  nve::hybrid::AppSceneCapabilities capabilities(NveSurfaceToken surface) override;
  void setAppPresence(NveSurfaceToken surface, nve::hybrid::AppPresence presence) override;
  void setAppBadge(NveSurfaceToken surface, const std::optional<std::string>& label) override;
  void requestAppQuit(NveSurfaceToken surface) override;
  uint32_t openSurface(NveSurfaceToken surface, const nve::hybrid::SurfaceOpenSpec& spec) override;
  std::optional<uint32_t> toggleSurface(NveSurfaceToken surface,
                                        const nve::hybrid::SurfaceOpenSpec& spec) override;
  void closeSurface(NveSurfaceToken surface, uint32_t surfaceId, bool force) override;
  void focusSurface(NveSurfaceToken surface, uint32_t surfaceId) override;
  void setSurfaceTitle(NveSurfaceToken surface, uint32_t surfaceId,
                       std::string_view title) override;
  void setSurfaceBounds(NveSurfaceToken surface, uint32_t surfaceId,
                        const nve::hybrid::ScreenRect& bounds) override;
  void setSurfaceState(NveSurfaceToken surface, uint32_t surfaceId,
                       nve::hybrid::SceneState state) override;
  void reanchorFlyout(NveSurfaceToken surface,
                      const nve::hybrid::FlyoutReanchorSpec& spec) override;
  void respondCloseRequest(NveSurfaceToken surface, uint32_t surfaceId, bool allow) override;
  std::vector<nve::hybrid::DisplayInfo> listDisplays(NveSurfaceToken surface) override;

  // Inspection / native test helpers.
  [[nodiscard]] uint8_t activation_policy() const noexcept;
  [[nodiscard]] std::optional<std::string> badge_label() const;
  void set_synthetic_clock_ns(std::optional<uint64_t> now_ns) noexcept;
  void notify_screen_parameters_changed_for_test() noexcept;

 private:
  struct Impl;
  std::unique_ptr<Impl> impl_;
};

/// Move-only RAII wrapper around an Apple `NSPanel` (`NSVisualEffectView`) or `NSPopover`
/// anchored flyout owned by `hosts/macos-shell` (`NveMacWindowManager`).
class AppleFlyoutWindow final {
 public:
  AppleFlyoutWindow() noexcept = default;
  ~AppleFlyoutWindow() noexcept;

  AppleFlyoutWindow(const AppleFlyoutWindow&) = delete;
  AppleFlyoutWindow& operator=(const AppleFlyoutWindow&) = delete;
  AppleFlyoutWindow(AppleFlyoutWindow&& other) noexcept;
  AppleFlyoutWindow& operator=(AppleFlyoutWindow&& other) noexcept;

  [[nodiscard]] static AppleFlyoutWindow create(
      void* raw_apple_core,
      uint32_t surface_id,
      const nve::hybrid::SurfaceOpenSpec& spec,
      const nve::hybrid::ScreenRect& bounds,
      void* content_nsview,
      void* ns_status_item_or_window = nullptr) noexcept;

  void reset() noexcept;
  [[nodiscard]] bool valid() const noexcept { return handle_ != nullptr; }

  void set_ignored_status_item(void* ns_status_item) noexcept;
  void set_frame(const nve::hybrid::ScreenRect& top_left_rect) noexcept;
  bool show(void* ns_status_item_or_view = nullptr, uint8_t preferred_edge = 0u,
            const nve::hybrid::ScreenRect* relative_rect = nullptr) noexcept;
  void hide() noexcept;

  [[nodiscard]] void* nswindow() const noexcept;
  [[nodiscard]] void* visual_effect_view() const noexcept;
  [[nodiscard]] void* nspopover() const noexcept;
  [[nodiscard]] bool is_visible() const noexcept;

  [[nodiscard]] bool simulate_outside_click_for_test(float x, float y,
                                                     void* clicked_nswindow = nullptr) noexcept;
  [[nodiscard]] bool simulate_resign_key_for_test() noexcept;

  /// Extracts `statusItem.button.window` (or view's window) from an `NSStatusItem*`/`NSView*`.
  [[nodiscard]] static void* status_item_button_window(void* ns_anchor_obj) noexcept;

  /// Converts top-left logical `ScreenRect` into AppKit bottom-left origin coordinates.
  [[nodiscard]] static nve::hybrid::ScreenRect top_left_to_cocoa_frame(
      const nve::hybrid::ScreenRect& top_left_rect) noexcept;

 private:
  explicit AppleFlyoutWindow(void* handle) noexcept : handle_(handle) {}
  void* handle_ = nullptr;
};

}  // namespace nve::app_scene
