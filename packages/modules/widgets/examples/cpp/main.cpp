#include <nv/host/service_transport.hpp>
#include <nv/widgets/WidgetsHybridSpec.generated.hpp>

#include <cassert>
#include <cstdio>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace {

using nv::host::ServiceRegistry;
using nv::hybrid::ActiveLiveActivityInfo;
using nv::hybrid::ActiveWidgetInfo;
using nv::hybrid::LiveActivityCapabilities;
using nv::hybrid::LiveActivityDismissalPolicy;
using nv::hybrid::LiveActivityEndRequest;
using nv::hybrid::LiveActivityStartRequest;
using nv::hybrid::LiveActivityUpdateRequest;
using nv::hybrid::WidgetsHostClient;
using nv::hybrid::WidgetsHostProvider;

class DemoWidgetsHostProvider final : public WidgetsHostProvider {
 public:
  std::vector<std::optional<std::string>> reloads;
  void reloadTimelines(NvSurfaceToken, const std::optional<std::string>& kind) override {
    reloads.push_back(kind);
  }
  std::vector<ActiveWidgetInfo> activeWidgets(NvSurfaceToken) override {
    return {ActiveWidgetInfo{"todos", 1u, "todos:0", std::nullopt}};
  }
  std::string sharedContainerDir(NvSurfaceToken) override { return "/tmp/nv-widgets-demo"; }
  std::string startLiveActivity(NvSurfaceToken, const LiveActivityStartRequest&) override { return "act-1"; }
  void updateLiveActivity(NvSurfaceToken, const LiveActivityUpdateRequest&) override {}
  void endLiveActivity(NvSurfaceToken, const LiveActivityEndRequest&) override {}
  LiveActivityCapabilities liveActivityCapabilities(NvSurfaceToken) override {
    LiveActivityCapabilities c{};
    c.supported = true;
    c.enabled = true;
    return c;
  }
  std::vector<ActiveLiveActivityInfo> activeLiveActivities(NvSurfaceToken) override { return {}; }
};

}  // namespace

int main() {
  auto provider = std::make_shared<DemoWidgetsHostProvider>();
  ServiceRegistry::register_provider(WidgetsHostClient::kServiceId, provider);

  // #region quickstart
  nv::hybrid::WidgetsHostClient widgets;
  auto dir = widgets.shared_container_dir();
  (void)widgets.reload_timelines(std::optional<std::string>("todos"));
  auto active = widgets.active_widgets();
  // #endregion quickstart

  assert(dir.has_value() && *dir == "/tmp/nv-widgets-demo");
  assert(active.has_value() && active->size() == 1u);
  assert(provider->reloads.size() == 1u && provider->reloads[0] == "todos");
  ServiceRegistry::clear();
  std::printf("C++ WidgetsHostClient example passed\n");
  return 0;
}
