#include <nv/linking/linux/host.hpp>
#include <nv/linking/linux/core.h>

namespace nv::linking_linux {

void LinuxLinkingHost::openUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  const int32_t st = nv_linking_linux_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size());
  if (st != NV_LINKING_LINUX_OK) {
    throw nv::host::DirectError(st, "Linux linking openUrl failed");
  }
}

bool LinuxLinkingHost::canOpenUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  uint8_t can = 0u;
  const int32_t st = nv_linking_linux_can_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size(), &can);
  if (st != NV_LINKING_LINUX_OK) {
    throw nv::host::DirectError(st, "Linux linking canOpenUrl failed");
  }
  return can != 0u;
}

namespace {
struct LinkingLinuxAutoRegister {
  LinkingLinuxAutoRegister() {
    auto shared_host = std::make_shared<std::shared_ptr<LinuxLinkingHost>>();
    auto shared_mu = std::make_shared<std::mutex>();
    auto ensure_host = [shared_host, shared_mu]() -> std::shared_ptr<LinuxLinkingHost> {
      std::lock_guard<std::mutex> lock(*shared_mu);
      if (!*shared_host) *shared_host = std::make_shared<LinuxLinkingHost>();
      return *shared_host;
    };
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::LinkingProvider>(
        nv::hybrid::LinkingClient::kServiceId,
        [ensure_host]() -> std::shared_ptr<nv::hybrid::LinkingProvider> {
          return ensure_host();
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::LinkingClient::kServiceId,
        [ensure_host]() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto host = ensure_host();
          auto hub = std::make_shared<nv::host::LocalEventHub>();
          host->set_event_sink(hub->direct_event_sink());
          return hub;
        });
  }
};
const LinkingLinuxAutoRegister g_linking_linux_autoregister{};
}  // namespace

}  // namespace nv::linking_linux

extern "C" void nv_linking_linux_autoregister_anchor() noexcept {}
