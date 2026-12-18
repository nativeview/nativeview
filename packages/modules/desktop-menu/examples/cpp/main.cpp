#include <nv/desktop_menu/DesktopMenuHybridSpec.generated.hpp>
#include <nv/host/service_transport.hpp>

#include <cassert>
#include <cstdio>
#include <memory>
#include <optional>
#include <vector>

namespace {

using nv::host::ServiceRegistry;
using nv::hybrid::BarEdge;
using nv::hybrid::ContextMenuRequest;
using nv::hybrid::DesktopMenuCapabilities;
using nv::hybrid::DesktopMenuClient;
using nv::hybrid::DesktopMenuProvider;
using nv::hybrid::MenuItemKind;
using nv::hybrid::MenuItemPatch;
using nv::hybrid::MenuItemSpec;
using nv::hybrid::PredefinedMenuRole;
using nv::hybrid::TrayAnchorRect;
using nv::hybrid::TrayIconPatch;
using nv::hybrid::TrayIconSpec;

class DemoDesktopMenuProvider final : public DesktopMenuProvider {
 public:
  std::vector<MenuItemSpec> app_menu;
  DesktopMenuCapabilities capabilities(NvSurfaceToken) override {
    DesktopMenuCapabilities c{};
    c.hasAppMenuBar = true;
    c.hasNativeContextMenu = true;
    c.hasSystemTray = true;
    return c;
  }
  void setAppMenu(NvSurfaceToken, const std::vector<MenuItemSpec>& items) override { app_menu = items; }
  void setWindowMenu(NvSurfaceToken, uint32_t, const std::vector<MenuItemSpec>&) override {}
  void updateItem(NvSurfaceToken, const MenuItemPatch& patch) override {
    for (auto& item : app_menu) {
      if (item.id == patch.itemId && patch.enabled) item.enabled = *patch.enabled;
    }
  }
  void showContextMenu(NvSurfaceToken, const ContextMenuRequest&) override {}
  void setTrayIcon(NvSurfaceToken, const TrayIconSpec&) override {}
  void updateTrayIcon(NvSurfaceToken, const TrayIconPatch&) override {}
  void removeTrayIcon(NvSurfaceToken, uint32_t) override {}
  std::optional<TrayAnchorRect> getTrayAnchorRect(NvSurfaceToken, uint32_t) override {
    return TrayAnchorRect{1200.0f, 0.0f, 24.0f, 24.0f, 2.0f, 1u, BarEdge::Top, true, 0u, 0u};
  }
};

}  // namespace

int main() {
  auto provider = std::make_shared<DemoDesktopMenuProvider>();
  ServiceRegistry::register_provider(DesktopMenuClient::kServiceId, provider);

  // #region quickstart
  nv::hybrid::DesktopMenuClient menu;
  auto caps = menu.capabilities();
  if (caps && caps->hasAppMenuBar) {
    nv::hybrid::MenuItemSpec file{};
    file.id = 1u;
    file.parentId = 0u;
    file.kind = nv::hybrid::MenuItemKind::Submenu;
    file.role = nv::hybrid::PredefinedMenuRole::None;
    file.label = "File";
    file.enabled = true;

    nv::hybrid::MenuItemSpec save{};
    save.id = 10u;
    save.parentId = 1u;
    save.kind = nv::hybrid::MenuItemKind::Action;
    save.role = nv::hybrid::PredefinedMenuRole::None;
    save.label = "Save";
    save.accelerator = "CmdOrCtrl+S";
    save.enabled = false;

    (void)menu.set_app_menu({file, save});

    nv::hybrid::MenuItemPatch patch{};
    patch.itemId = 10u;
    patch.enabled = true;
    (void)menu.update_item(patch);
  }
  // #endregion quickstart

  assert(provider->app_menu.size() == 2u);
  assert(provider->app_menu[1].enabled);
  ServiceRegistry::clear();
  std::printf("C++ DesktopMenuClient example passed\n");
  return 0;
}
