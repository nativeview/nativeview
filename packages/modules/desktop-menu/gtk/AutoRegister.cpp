#include <nv/desktop_menu/gtk/host.hpp>
#include <nv/os_modules/auto_register.hpp>

namespace nv::desktop_menu {
namespace {

const nv::os_modules::AutoRegisterOsModule<
    nv::hybrid::DesktopMenuProvider, GtkDesktopMenuHost, nv::hybrid::DesktopMenuClient::kServiceId,
    nv::os_modules::AutoRegisterEventMode::SharedHubCtor>
    g_desktop_menu_gtk_autoregister{
        [](GtkDesktopMenuHost& h, NvDirectEventSink s) { h.set_event_sink(s); }};

}  // namespace
}  // namespace nv::desktop_menu

extern "C" void nv_desktop_menu_gtk_autoregister_anchor() noexcept {}
