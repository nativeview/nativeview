// Windows implementation of the app-side Direct-FFI `WidgetsHost` capability (`interface_id =
// 0x001D`, `packages/modules/widgets/src/spec.rs`).
//
// - `reloadTimelines`: triggers active widget refresh for `kind` (or all kinds when `nullopt`).
// - `activeWidgets`: enumerates pinned widgets via `WidgetProviderCore` / WinRT `WidgetManager`.
// - `sharedContainerDir`: returns the MSIX shared local container directory (`widget-state.nv` +
//   `outbox/`).
// - `startLiveActivity` / `updateLiveActivity` / `endLiveActivity`: honestly report
//   `NV_MOD_UNSUPPORTED` (Windows has no OS Live Activity / Live Update surface).
#pragma once

#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include <nv/widgets/WidgetsHybridSpec.generated.hpp>
#include <nv/widgets/windows/codec.hpp>
#include <nv/widgets/windows/provider_core.hpp>

#if defined(_WIN32) && defined(__has_include)
#if __has_include(<winrt/Microsoft.Windows.Widgets.Providers.h>) && __has_include(<winrt/Windows.Storage.h>)
#define NV_WIDGETS_WINRT_HOST_AVAILABLE 1
#include <winrt/Microsoft.Windows.Widgets.Providers.h>
#include <winrt/Microsoft.Windows.Widgets.h>
#include <winrt/Windows.Storage.h>
#include <nv/widgets/windows/winrt_provider.hpp>
#endif
#endif

namespace nv::widgets_windows {

/// Injectable host-side ops backing `WindowsWidgetsHost` (portable in tests; WinRT on Windows 11).
struct WindowsWidgetsHostOps {
  std::function<void(const std::optional<std::string>& kind)> reload_timelines{};
  std::function<std::vector<hybrid::ActiveWidgetInfo>()> active_widgets{};
  std::function<std::string()> shared_container_dir{};
};

/// Builds `WindowsWidgetsHostOps` wired to a live in-process `WidgetProviderCore` and container dir.
[[nodiscard]] inline WindowsWidgetsHostOps make_provider_widgets_host_ops(
    std::shared_ptr<WidgetProviderCore> provider, std::string container_dir) {
  WindowsWidgetsHostOps ops{};
  ops.reload_timelines = [provider](const std::optional<std::string>& kind) {
    if (!provider) return;
    if (kind.has_value()) {
      (void)provider->refresh_active_widgets(std::string_view(*kind));
    } else {
      (void)provider->refresh_active_widgets(std::nullopt);
    }
  };
  ops.active_widgets = [provider]() -> std::vector<hybrid::ActiveWidgetInfo> {
    std::vector<hybrid::ActiveWidgetInfo> out;
    if (!provider) return out;
    const auto tracked = provider->tracked_widgets();
    out.reserve(tracked.size());
    for (const TrackedWidget& w : tracked) {
      hybrid::ActiveWidgetInfo info{};
      info.kind = w.definition_id;
      info.family = static_cast<uint8_t>(widget_family_from_windows_size(w.size));
      info.instanceId = w.widget_id;
      if (!w.custom_state.empty()) info.configId = w.custom_state;
      out.push_back(std::move(info));
    }
    return out;
  };
  ops.shared_container_dir = [dir = std::move(container_dir)]() -> std::string { return dir; };
  return ops;
}

#if defined(NV_WIDGETS_WINRT_HOST_AVAILABLE)
/// Builds `WindowsWidgetsHostOps` backed by Windows 11 MSIX `WidgetManager::GetDefault()` and
/// `Windows::Storage::ApplicationData::Current().LocalFolder()`.
[[nodiscard]] inline WindowsWidgetsHostOps make_winrt_widgets_host_ops(
    std::shared_ptr<WidgetProviderCore> provider = nullptr) {
  WindowsWidgetsHostOps ops{};
  ops.reload_timelines = [provider](const std::optional<std::string>& kind) {
    if (!provider) {
      throw host::DirectError(NV_MOD_UNSUPPORTED,
                              "WidgetsHost::reloadTimelines requires an in-process WidgetProviderCore");
    }
    (void)provider->refresh_active_widgets(kind ? std::optional<std::string_view>(*kind) : std::nullopt);
  };
  ops.active_widgets = []() -> std::vector<hybrid::ActiveWidgetInfo> {
    std::vector<hybrid::ActiveWidgetInfo> out;
    using winrt::Microsoft::Windows::Widgets::Providers::WidgetManager;
    const auto infos = WidgetManager::GetDefault().GetWidgetInfos();
    for (const auto& item : infos) {
      const auto ctx = item.WidgetContext();
      const WindowsWidgetSize sz = from_winrt_widget_size(ctx.Size());
      hybrid::ActiveWidgetInfo info{};
      info.kind = winrt::to_string(ctx.DefinitionId());
      info.family = static_cast<uint8_t>(widget_family_from_windows_size(sz));
      info.instanceId = winrt::to_string(ctx.Id());
      const std::string state = winrt::to_string(item.CustomState());
      if (!state.empty()) info.configId = state;
      out.push_back(std::move(info));
    }
    return out;
  };
  ops.shared_container_dir = []() -> std::string {
    const std::string base = winrt::to_string(winrt::Windows::Storage::ApplicationData::Current().LocalFolder().Path());
    return base.empty() ? std::string{} : (base + "\\nativeview-widgets");
  };
  return ops;
}
#endif

/// Concrete Direct-FFI `WidgetsHost` (`0x001D`) host implementation for Windows.
class WindowsWidgetsHost final : public hybrid::HybridWidgetsHostHost {
 public:
  explicit WindowsWidgetsHost(WindowsWidgetsHostOps ops) : ops_(std::move(ops)) {}

  void reloadTimelines(NvSurfaceToken /*surface*/, const std::optional<std::string>& kind) override {
    if (!ops_.reload_timelines) {
      throw host::DirectError(NV_MOD_UNSUPPORTED, "WidgetsHost::reloadTimelines is not configured");
    }
    ops_.reload_timelines(kind);
  }

  std::vector<hybrid::ActiveWidgetInfo> activeWidgets(NvSurfaceToken /*surface*/) override {
    if (!ops_.active_widgets) {
      throw host::DirectError(NV_MOD_UNSUPPORTED, "WidgetsHost::activeWidgets is not configured");
    }
    return ops_.active_widgets();
  }

  std::string sharedContainerDir(NvSurfaceToken /*surface*/) override {
    if (!ops_.shared_container_dir) {
      throw host::DirectError(NV_MOD_UNSUPPORTED, "WidgetsHost::sharedContainerDir is not configured");
    }
    std::string dir = ops_.shared_container_dir();
    if (dir.empty()) {
      throw host::DirectError(NV_MOD_IO_ERROR, "WidgetsHost shared container directory is empty");
    }
    return dir;
  }

  std::string startLiveActivity(NvSurfaceToken /*surface*/,
                                const hybrid::LiveActivityStartRequest& /*req*/) override {
    throw host::DirectError(NV_MOD_UNSUPPORTED, "Live Activities are not supported on Windows");
  }

  void updateLiveActivity(NvSurfaceToken /*surface*/,
                          const hybrid::LiveActivityUpdateRequest& /*req*/) override {
    throw host::DirectError(NV_MOD_UNSUPPORTED, "Live Activities are not supported on Windows");
  }

  void endLiveActivity(NvSurfaceToken /*surface*/,
                       const hybrid::LiveActivityEndRequest& /*req*/) override {
    throw host::DirectError(NV_MOD_UNSUPPORTED, "Live Activities are not supported on Windows");
  }

  hybrid::LiveActivityCapabilities liveActivityCapabilities(NvSurfaceToken /*surface*/) override {
    return hybrid::LiveActivityCapabilities{false, false, false, false, false, 0, 0, 0};
  }

  std::vector<hybrid::ActiveLiveActivityInfo> activeLiveActivities(NvSurfaceToken /*surface*/) override {
    return {};
  }

 private:
  WindowsWidgetsHostOps ops_;
};

}  // namespace nv::widgets_windows
