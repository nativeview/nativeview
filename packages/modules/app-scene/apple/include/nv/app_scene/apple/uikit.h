#pragma once

#include <TargetConditionals.h>

#if !TARGET_OS_OSX || defined(NV_APP_SCENE_UIKIT_HOST_TEST)

#include <nv/app_scene/AppSceneHybridSpec.generated.hpp>

#include <atomic>
#include <cstdint>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

struct NvAppSceneUiKitHost;

namespace nv::app_scene::apple {

/// iOS / iPadOS / visionOS UIKit Direct-FFI `app-scene` host leaf backed by
/// `NativeViewAppSceneUiKitCore` (`UIPopoverPresentationController`, `UISheetPresentationController`,
/// `UIWindowScene` / `requestSceneSessionActivation`, `UNUserNotificationCenter.setBadgeCount`).
class UiKitAppSceneHost final : public nv::hybrid::AppSceneProvider {
 public:
  UiKitAppSceneHost();
  ~UiKitAppSceneHost() override;

  UiKitAppSceneHost(const UiKitAppSceneHost&) = delete;
  UiKitAppSceneHost& operator=(const UiKitAppSceneHost&) = delete;

  void setEventSink(NvDirectEventSink sink) noexcept;

  nv::hybrid::AppSceneCapabilities capabilities(NvSurfaceToken surface) override;
  void setAppPresence(NvSurfaceToken surface, nv::hybrid::AppPresence presence) override;
  void setAppProgress(NvSurfaceToken, const nv::hybrid::AppProgress&) override {}
  void setAppBadge(NvSurfaceToken surface, const std::optional<std::string>& label) override;
  void requestAppQuit(NvSurfaceToken surface) override;
  uint32_t openSurface(NvSurfaceToken surface, const nv::hybrid::SurfaceOpenSpec& spec) override;
  std::optional<uint32_t> toggleSurface(
      NvSurfaceToken surface, const nv::hybrid::SurfaceOpenSpec& spec) override;
  void closeSurface(NvSurfaceToken surface, uint32_t surfaceId, bool force) override;
  void focusSurface(NvSurfaceToken surface, uint32_t surfaceId) override;
  void setSurfaceTitle(
      NvSurfaceToken surface, uint32_t surfaceId, std::string_view title) override;
  void setSurfaceBounds(
      NvSurfaceToken surface, uint32_t surfaceId, const nv::hybrid::ScreenRect& bounds) override;
  void setSurfaceState(
      NvSurfaceToken surface, uint32_t surfaceId, nv::hybrid::SceneState state) override;
  void reanchorFlyout(
      NvSurfaceToken surface, const nv::hybrid::FlyoutReanchorSpec& spec) override;
  void respondCloseRequest(NvSurfaceToken surface, uint32_t surfaceId, bool allow) override;
  std::vector<nv::hybrid::DisplayInfo> listDisplays(NvSurfaceToken surface) override;

 private:
  struct SurfaceRecord {
    uint32_t id{};
    std::string key;
    std::string title;
    bool singleton{};
    bool hibernateOnDismiss{};
    bool closePending{};
    nv::hybrid::SurfaceRole role{nv::hybrid::SurfaceRole::Primary};
    nv::hybrid::SceneState state{nv::hybrid::SceneState::Normal};
    nv::hybrid::DismissPolicy dismiss{nv::hybrid::DismissPolicy::Manual};
    nv::hybrid::FlyoutEdge preferredEdge{nv::hybrid::FlyoutEdge::Auto};
    std::optional<nv::hybrid::ScreenRect> anchorRect;
    nv::hybrid::ScreenRect bounds{};
  };

  static void onNativeDismissed(void* ctx, uint32_t surface_id) noexcept;
  void handleNativeDismissed(uint32_t surface_id) noexcept;
  int32_t realizeSurface(uint32_t surface_id, const SurfaceRecord& rec) noexcept;
  uint32_t openOrReuse(const nv::hybrid::SurfaceOpenSpec& spec);
  NvAppSceneUiKitHost* ensureCoreHost() noexcept;
  void emitLifecycle(uint32_t surface_id, nv::hybrid::SurfaceLifecycleKind kind) noexcept;
  void emitState(uint32_t surface_id, nv::hybrid::SceneState state) noexcept;

  std::mutex core_init_mu_;
  std::atomic<NvAppSceneUiKitHost*> core_host_{nullptr};
  std::mutex mu_;
  NvDirectEventSink sink_{nullptr, nullptr};
  uint32_t next_surface_id_{1u};
  std::unordered_map<uint32_t, SurfaceRecord> surfaces_;
  std::unordered_map<std::string, uint32_t> singletons_;
};

}  // namespace nv::app_scene::apple

#endif  // !TARGET_OS_OSX || defined(NV_APP_SCENE_UIKIT_HOST_TEST)
