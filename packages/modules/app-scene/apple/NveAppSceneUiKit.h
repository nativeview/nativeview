#pragma once

#include <TargetConditionals.h>

#if !TARGET_OS_OSX || defined(NVE_APP_SCENE_UIKIT_HOST_TEST)

#include <nve/app_scene/AppSceneHybridSpec.generated.hpp>

#include <cstdint>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

struct NveAppSceneUiKitHost;

namespace nve::app_scene::apple {

/// iOS / iPadOS / visionOS UIKit Direct-FFI `app-scene` host leaf backed by
/// `NveAppSceneUiKitCore` (`UIPopoverPresentationController`, `UISheetPresentationController`,
/// `UIWindowScene` / `requestSceneSessionActivation`, `UNUserNotificationCenter.setBadgeCount`).
class UiKitAppSceneHost final : public nve::hybrid::HybridAppSceneHost {
 public:
  UiKitAppSceneHost();
  ~UiKitAppSceneHost() override;

  UiKitAppSceneHost(const UiKitAppSceneHost&) = delete;
  UiKitAppSceneHost& operator=(const UiKitAppSceneHost&) = delete;

  void setEventSink(NveDirectEventSink sink) noexcept;

  nve::hybrid::AppSceneCapabilities capabilities(NveSurfaceToken surface) override;
  void setAppPresence(NveSurfaceToken surface, nve::hybrid::AppPresence presence) override;
  void setAppBadge(NveSurfaceToken surface, const std::optional<std::string>& label) override;
  void requestAppQuit(NveSurfaceToken surface) override;
  uint32_t openSurface(NveSurfaceToken surface, const nve::hybrid::SurfaceOpenSpec& spec) override;
  std::optional<uint32_t> toggleSurface(
      NveSurfaceToken surface, const nve::hybrid::SurfaceOpenSpec& spec) override;
  void closeSurface(NveSurfaceToken surface, uint32_t surfaceId, bool force) override;
  void focusSurface(NveSurfaceToken surface, uint32_t surfaceId) override;
  void setSurfaceTitle(
      NveSurfaceToken surface, uint32_t surfaceId, std::string_view title) override;
  void setSurfaceBounds(
      NveSurfaceToken surface, uint32_t surfaceId, const nve::hybrid::ScreenRect& bounds) override;
  void setSurfaceState(
      NveSurfaceToken surface, uint32_t surfaceId, nve::hybrid::SceneState state) override;
  void reanchorFlyout(
      NveSurfaceToken surface, const nve::hybrid::FlyoutReanchorSpec& spec) override;
  void respondCloseRequest(NveSurfaceToken surface, uint32_t surfaceId, bool allow) override;
  std::vector<nve::hybrid::DisplayInfo> listDisplays(NveSurfaceToken surface) override;

 private:
  struct SurfaceRecord {
    uint32_t id{};
    std::string key;
    std::string title;
    bool singleton{};
    bool hibernateOnDismiss{};
    bool closePending{};
    nve::hybrid::SurfaceRole role{nve::hybrid::SurfaceRole::Primary};
    nve::hybrid::SceneState state{nve::hybrid::SceneState::Normal};
    nve::hybrid::DismissPolicy dismiss{nve::hybrid::DismissPolicy::Manual};
    nve::hybrid::FlyoutEdge preferredEdge{nve::hybrid::FlyoutEdge::Auto};
    std::optional<nve::hybrid::ScreenRect> anchorRect;
    nve::hybrid::ScreenRect bounds{};
  };

  static void onNativeDismissed(void* ctx, uint32_t surface_id) noexcept;
  void handleNativeDismissed(uint32_t surface_id) noexcept;
  int32_t realizeSurface(uint32_t surface_id, const SurfaceRecord& rec) noexcept;
  uint32_t openOrReuse(const nve::hybrid::SurfaceOpenSpec& spec);
  void emitLifecycle(uint32_t surface_id, nve::hybrid::SurfaceLifecycleKind kind) noexcept;
  void emitState(uint32_t surface_id, nve::hybrid::SceneState state) noexcept;

  NveAppSceneUiKitHost* core_host_{nullptr};
  std::mutex mu_;
  NveDirectEventSink sink_{nullptr, nullptr};
  uint32_t next_surface_id_{1u};
  std::unordered_map<uint32_t, SurfaceRecord> surfaces_;
  std::unordered_map<std::string, uint32_t> singletons_;
};

}  // namespace nve::app_scene::apple

#endif  // !TARGET_OS_OSX || defined(NVE_APP_SCENE_UIKIT_HOST_TEST)
