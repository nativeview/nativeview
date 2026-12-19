#include <nv/desktop_menu/gtk/host.hpp>
#include <nv/host/service_registry.hpp>

#include <memory>
#include <mutex>

namespace nv::desktop_menu {
namespace {

struct DesktopMenuGtkDefaultState {
  std::mutex mu;
  std::shared_ptr<nv::host::LocalEventHub> hub;
  std::shared_ptr<GtkDesktopMenuHost> host;
};

DesktopMenuGtkDefaultState& default_gtk_state() {
  static auto* s = new DesktopMenuGtkDefaultState();
  return *s;
}

struct DesktopMenuGtkAutoRegister {
  DesktopMenuGtkAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::DesktopMenuProvider>(
        nv::hybrid::DesktopMenuClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::DesktopMenuProvider> {
          auto& st = default_gtk_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          if (!st.host) st.host = std::make_shared<GtkDesktopMenuHost>(st.hub->direct_event_sink());
          return st.host;
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::DesktopMenuClient::kServiceId,
        []() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto& st = default_gtk_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          if (st.host) st.host->set_event_sink(st.hub->direct_event_sink());
          return st.hub;
        });
  }
};
const DesktopMenuGtkAutoRegister g_desktop_menu_gtk_autoregister{};

}  // namespace
}  // namespace nv::desktop_menu

extern "C" void nv_desktop_menu_gtk_autoregister_anchor() noexcept {}
