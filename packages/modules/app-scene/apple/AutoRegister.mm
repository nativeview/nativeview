#include <nv/app_scene/apple/host.hpp>
#include <nv/host/service_registry.hpp>

#include <memory>
#include <mutex>

namespace nv::app_scene {
namespace {

struct AppSceneAppleDefaultState {
  std::mutex mu;
  std::shared_ptr<nv::host::LocalEventHub> hub;
  std::shared_ptr<AppleAppSceneHost> host;
};

AppSceneAppleDefaultState& default_state() {
  static auto* s = new AppSceneAppleDefaultState();
  return *s;
}

std::shared_ptr<nv::host::LocalEventHub> shared_hub() {
  auto& st = default_state();
  std::lock_guard<std::mutex> lock(st.mu);
  if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
  if (st.host) st.host->set_event_sink(st.hub->direct_event_sink());
  return st.hub;
}

std::shared_ptr<AppleAppSceneHost> shared_host() {
  auto& st = default_state();
  std::lock_guard<std::mutex> lock(st.mu);
  if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
  if (!st.host) st.host = std::make_shared<AppleAppSceneHost>(st.hub->direct_event_sink());
  return st.host;
}

struct AppSceneAppleAutoRegister {
  AppSceneAppleAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::AppSceneProvider>(
        nv::hybrid::AppSceneClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::AppSceneProvider> { return shared_host(); });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::AppSceneClient::kServiceId,
        []() -> std::shared_ptr<nv::host::ServiceTransport> { return shared_hub(); });
  }
};
const AppSceneAppleAutoRegister g_app_scene_apple_autoregister{};

}  // namespace
}  // namespace nv::app_scene

extern "C" void nv_app_scene_apple_autoregister_anchor() noexcept {}
