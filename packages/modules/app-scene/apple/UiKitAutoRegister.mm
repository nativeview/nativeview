#include <nv/app_scene/apple/uikit.h>
#include <nv/host/service_registry.hpp>

#include <memory>
#include <mutex>

namespace nv::app_scene::apple {
namespace {

struct AppSceneUiKitDefaultState {
  std::mutex mu;
  std::shared_ptr<nv::host::LocalEventHub> hub;
  std::shared_ptr<UiKitAppSceneHost> host;
};

AppSceneUiKitDefaultState& default_state() {
  static auto* s = new AppSceneUiKitDefaultState();
  return *s;
}

struct AppSceneUiKitAutoRegister {
  AppSceneUiKitAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::AppSceneProvider>(
        nv::hybrid::AppSceneClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::AppSceneProvider> {
          auto& st = default_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          if (!st.host) {
            st.host = std::make_shared<UiKitAppSceneHost>();
            st.host->setEventSink(st.hub->direct_event_sink());
          }
          return st.host;
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::AppSceneClient::kServiceId,
        []() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto& st = default_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          if (st.host) st.host->setEventSink(st.hub->direct_event_sink());
          return st.hub;
        });
  }
};
const AppSceneUiKitAutoRegister g_app_scene_uikit_autoregister{};

}  // namespace
}  // namespace nv::app_scene::apple

extern "C" void nv_app_scene_apple_autoregister_anchor() noexcept {}
