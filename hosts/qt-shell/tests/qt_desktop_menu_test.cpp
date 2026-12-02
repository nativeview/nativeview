// Qt 6 Direct-FFI desktop-menu test running under `QT_QPA_PLATFORM=offscreen`.
// - On macOS & Windows: exercises the OS-unified canonical `AppleDesktopMenuHost` /
//   `WinDesktopMenuHost` via `NveQtDirectModules` (`[INV:os-module-single-source]`).
// - On Linux: exercises `QtDesktopMenuHost` (`QMenuBar` + `QAction` + non-blocking `QMenu::popup`
//   + honest `QSystemTrayIcon::isSystemTrayAvailable()` probe + `UiDispatchGate` abort).
#include "NveQtDirectModules.hpp"
#include "NveQtWidget.hpp"
#include "qt_test_helpers.hpp"

#include <QActionGroup>
#include <QSystemTrayIcon>

#include <atomic>
#include <cstdint>
#include <limits>
#include <thread>
#include <vector>

namespace {

using namespace nve::hybrid;
using namespace nve::qt;
using namespace nve::qt::test;

struct CapturedEvent {
  uint32_t service_id = 0u;
  uint32_t event_id = 0u;
  std::vector<uint8_t> payload;
};

struct DirectQtMenuApp {
  NveDirectHostEnv env{};
  const NveModDesktopMenuHostOps* ops = nullptr;
  nve::host::Nve2Writer writer;
  std::vector<uint8_t> frame;
  std::vector<CapturedEvent> events;

  static DirectQtMenuApp* current;

  static NveAppHandle create(NveSurfaceId) {
    auto* app = new DirectQtMenuApp();
    app->writer.create(1u);
    const auto span = app->writer.finish(1u);
    app->frame.assign(span.begin(), span.end());
    current = app;
    return reinterpret_cast<NveAppHandle>(app);
  }
  static void destroy(NveAppHandle h) {
    auto* app = reinterpret_cast<DirectQtMenuApp*>(h);
    if (current == app) current = nullptr;
    delete app;
  }
  static NveBufferSlice render(NveAppHandle h, NveFrameId) {
    auto* app = reinterpret_cast<DirectQtMenuApp*>(h);
    return NveBufferSlice{app->frame.data(), app->frame.size()};
  }
  static uint32_t dispatch_events(NveAppHandle, NveEventBatch) { return 0u; }
  static void bind_direct_host(NveAppHandle h, const NveDirectHostEnv* env) {
    auto* app = reinterpret_cast<DirectQtMenuApp*>(h);
    if (env == nullptr) {
      app->ops = nullptr;
      return;
    }
    app->env = *env;
    app->ops = env->get_host_ops != nullptr
                   ? static_cast<const NveModDesktopMenuHostOps*>(env->get_host_ops(
                         env->env_ctx, NVE_MOD_DESKTOP_MENU_SERVICE_ID,
                         NVE_MOD_DESKTOP_MENU_SCHEMA_HASH, sizeof(NveModDesktopMenuHostOps)))
                   : nullptr;
  }
  static uint32_t dispatch_direct_completion(NveAppHandle, uint64_t, int32_t, const uint8_t*, size_t) {
    return 0u;
  }
  static uint32_t dispatch_direct_event(NveAppHandle h, NveHostServiceId sid, uint32_t eid, uint32_t,
                                        const uint8_t* ptr, size_t len) {
    if (sid != NVE_MOD_DESKTOP_MENU_SERVICE_ID) return 0u;
    auto* app = reinterpret_cast<DirectQtMenuApp*>(h);
    CapturedEvent ev{};
    ev.service_id = sid;
    ev.event_id = eid;
    if (ptr != nullptr && len > 0u) ev.payload.assign(ptr, ptr + len);
    app->events.push_back(std::move(ev));
    return 1u;
  }
  static const void* get_interface(NveInterfaceId id) {
    static const NveSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events};
    static const NveDirectHostApi kDirect{&bind_direct_host, &dispatch_direct_completion, &dispatch_direct_event};
    if (id == NVE_IFACE_SURFACE) return &kSurface;
    if (id == NVE_IFACE_DIRECT_HOST) return &kDirect;
    return nullptr;
  }
};

DirectQtMenuApp* DirectQtMenuApp::current = nullptr;

std::vector<uint8_t> enc_items(const std::vector<MenuItemSpec>& items) {
  nve::host::WireWriter w;
  w.put_u32(static_cast<uint32_t>(items.size()));
  for (const auto& i : items) i.encode_wire(w);
  NVE_CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

std::vector<uint8_t> enc_patch(const MenuItemPatch& p) {
  nve::host::WireWriter w;
  p.encode_wire(w);
  NVE_CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

#if !defined(__APPLE__) && !defined(_WIN32)
std::vector<uint8_t> enc_ctx(const ContextMenuRequest& req) {
  nve::host::WireWriter w;
  req.encode_wire(w);
  NVE_CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

std::vector<uint8_t> enc_tray(const TrayIconSpec& spec) {
  nve::host::WireWriter w;
  spec.encode_wire(w);
  NVE_CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}
#endif

}  // namespace

void nve_test_qt_desktop_menu() {
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  NVE_CHECK(api != nullptr);

  std::vector<MenuItemSpec> items{
      MenuItemSpec{1u, 0u, MenuItemKind::Submenu, PredefinedMenuRole::None, "File & Edit", "", true, false, 0u},
      MenuItemSpec{10u, 1u, MenuItemKind::Action, PredefinedMenuRole::None, "New & Open", "CmdOrCtrl+N", true, false, 0u},
      MenuItemSpec{11u, 1u, MenuItemKind::Checkbox, PredefinedMenuRole::None, "Preview", "Meta+P", true, false, 0u},
      MenuItemSpec{12u, 1u, MenuItemKind::Radio, PredefinedMenuRole::None, "Light", "", true, true, 1u},
      MenuItemSpec{13u, 1u, MenuItemKind::Radio, PredefinedMenuRole::None, "Dark", "", true, false, 1u},
      MenuItemSpec{14u, 1u, MenuItemKind::Separator, PredefinedMenuRole::None, "", "", true, false, 0u},
  };
  const auto items_wire = enc_items(items);

#if defined(__APPLE__) || defined(_WIN32)
  // On macOS and Windows, `hosts/qt-shell` routes `DesktopMenuHost` directly to the canonical
  // per-OS leaf (`AppleDesktopMenuHost` / `WinDesktopMenuHost`), eliminating toolkit duplication.
  {
    NveQtDirectModules modules;
    NVE_CHECK(modules.register_all(api));
    {
      NveQtWidget widget(QtHostConfig{.surface_id = 51u, .width = 480.0f, .height = 360.0f});
      QtHost& qt_host = widget.host();
      modules.attach_menu_window(51u, &widget);
      NVE_CHECK(qt_host.attach_interface(&DirectQtMenuApp::get_interface));
      DirectQtMenuApp* app = DirectQtMenuApp::current;
      NVE_CHECK(app != nullptr && app->ops != nullptr);
      const NveModDesktopMenuHostOps* ops = app->ops;
      const NveSurfaceToken surface = app->env.surface;
      modules.desktop_menu().set_target_surface(surface);

      NveHybridDesktopMenuCapabilities caps{};
      NVE_CHECK(ops->capabilities(ops->host_ctx, surface, &caps) == NVE_MOD_OK);
      NVE_CHECK(caps.has_native_context_menu);
#if defined(__APPLE__)
      NVE_CHECK(nve_qt_apple_nswindow_from_winid(0u) == nullptr);
      NVE_CHECK(caps.has_app_menu_bar && caps.has_system_tray);
      NVE_CHECK(ops->set_app_menu(ops->host_ctx, surface, items_wire.data(), items_wire.size()) == NVE_MOD_OK);
      MenuItemPatch patch{};
      patch.itemId = 10u;
      patch.label = "New & Save";
      const auto patch_wire = enc_patch(patch);
      NVE_CHECK(ops->update_item(ops->host_ctx, surface, patch_wire.data(), patch_wire.size()) == NVE_MOD_OK);
      NVE_CHECK(modules.desktop_menu().item_title(10u) == "New & Save");
      app->events.clear();
      NVE_CHECK(modules.desktop_menu().perform_item_action(10u));
      (void)qt_host.pump();
      NVE_CHECK(app->events.size() == 1u);
      NVE_CHECK(app->events[0].service_id == NVE_MOD_DESKTOP_MENU_SERVICE_ID);
      NVE_CHECK(app->events[0].event_id == NVE_MOD_DESKTOP_MENU_EVENT_MENU_ACTION);
#else
      NVE_CHECK(caps.has_system_tray);
      NVE_CHECK(ops->set_window_menu(ops->host_ctx, surface, 51u, items_wire.data(), items_wire.size()) == NVE_MOD_OK);
      MenuItemPatch patch{};
      patch.itemId = 10u;
      patch.label = "New & Save";
      const auto patch_wire = enc_patch(patch);
      NVE_CHECK(ops->update_item(ops->host_ctx, surface, patch_wire.data(), patch_wire.size()) == NVE_MOD_OK);
      const auto cmd_id = modules.desktop_menu().command_id_for_item(51u, 10u);
      NVE_CHECK(cmd_id.has_value());
      app->events.clear();
      // B4: Test real Win32 HWND message routing through SetWindowSubclass (`own_message_window=true`).
      HWND test_hwnd = ::CreateWindowExW(
          0, L"STATIC", L"", 0, 0, 0, 100, 100, HWND_MESSAGE, nullptr, ::GetModuleHandleW(nullptr), nullptr);
      NVE_CHECK(test_hwnd != nullptr);
      modules.desktop_menu().bind_window_hwnd(51u, test_hwnd);
      NVE_CHECK(ops->set_window_menu(ops->host_ctx, surface, 51u, items_wire.data(), items_wire.size()) == NVE_MOD_OK);
      const auto bound_cmd = modules.desktop_menu().command_id_for_item(51u, 10u);
      NVE_CHECK(bound_cmd.has_value());
      (void)::SendMessageW(test_hwnd, WM_COMMAND, MAKEWPARAM(*bound_cmd, 0), 0);
      (void)qt_host.pump();
      NVE_CHECK(app->events.size() == 1u);
      NVE_CHECK(app->events[0].service_id == NVE_MOD_DESKTOP_MENU_SERVICE_ID);
      NVE_CHECK(app->events[0].event_id == NVE_MOD_DESKTOP_MENU_EVENT_MENU_ACTION);
      modules.desktop_menu().unbind_window_hwnd(51u);
      ::DestroyWindow(test_hwnd);
#endif
      // Adversarial inputs fail closed.
      const auto bad_zero = enc_items({MenuItemSpec{0u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, "Zero", "", true, false, 0u}});
#if defined(__APPLE__)
      NVE_CHECK(ops->set_app_menu(ops->host_ctx, surface, bad_zero.data(), bad_zero.size()) == NVE_MOD_INVALID_ARG);
#else
      NVE_CHECK(ops->set_window_menu(ops->host_ctx, surface, 51u, bad_zero.data(), bad_zero.size()) == NVE_MOD_INVALID_ARG);
#endif
      modules.detach_menu_window(51u);
    }
    modules.desktop_menu().shutdown();
    modules.unregister_all();
  }
#else
  using nve::desktop_menu::QtDesktopMenuHost;

  NveQtWidget widget(QtHostConfig{.surface_id = 51u, .width = 480.0f, .height = 360.0f});
  QtHost& qt_host = widget.host();

  QtDesktopMenuHost menu_host(qt_host.session().direct_event_sink());
  menu_host.attach_window(51u, &widget);
  DesktopMenuHostRegistration reg(menu_host);
  NVE_CHECK(reg.register_with(api->register_host_ops, api->unregister_host_ops) == NVE_MOD_OK);

  NVE_CHECK(qt_host.attach_interface(&DirectQtMenuApp::get_interface));
  DirectQtMenuApp* app = DirectQtMenuApp::current;
  NVE_CHECK(app != nullptr && app->ops != nullptr);
  const NveModDesktopMenuHostOps* ops = app->ops;
  const NveSurfaceToken surface = app->env.surface;
  menu_host.set_target_surface(surface);

  NveHybridDesktopMenuCapabilities caps{};
  NVE_CHECK(ops->capabilities(ops->host_ctx, surface, &caps) == NVE_MOD_OK);
  NVE_CHECK(caps.has_native_context_menu);
  NVE_CHECK(caps.has_system_tray == QSystemTrayIcon::isSystemTrayAvailable());

  if (caps.has_app_menu_bar) {
    NVE_CHECK(ops->set_app_menu(ops->host_ctx, surface, items_wire.data(), items_wire.size()) == NVE_MOD_OK);
    NVE_CHECK(menu_host.app_menu_bar() != nullptr);
  } else {
    NVE_CHECK(ops->set_app_menu(ops->host_ctx, surface, items_wire.data(), items_wire.size()) == NVE_MOD_UNSUPPORTED);
    NVE_CHECK(ops->set_window_menu(ops->host_ctx, surface, 51u, items_wire.data(), items_wire.size()) == NVE_MOD_OK);
    NVE_CHECK(menu_host.window_menu_bar(51u) != nullptr);
  }

  QAction* actNew = menu_host.action_for_item(10u);
  QAction* actPreview = menu_host.action_for_item(11u);
  QAction* actLight = menu_host.action_for_item(12u);
  QAction* actDark = menu_host.action_for_item(13u);
  NVE_CHECK(actNew != nullptr && actPreview != nullptr && actLight != nullptr && actDark != nullptr);
  NVE_CHECK(actNew->text() == QStringLiteral("New && Open"));
  NVE_CHECK(!actNew->shortcut().isEmpty());
  NVE_CHECK(!actPreview->shortcut().isEmpty());
  NVE_CHECK(actPreview->isCheckable() && !actPreview->isChecked());
  NVE_CHECK(actLight->isChecked() && !actDark->isChecked());

  MenuItemPatch patch{};
  patch.itemId = 10u;
  patch.label = "New & Save";
  const auto patch_wire = enc_patch(patch);
  NVE_CHECK(ops->update_item(ops->host_ctx, surface, patch_wire.data(), patch_wire.size()) == NVE_MOD_OK);
  NVE_CHECK(actNew->text() == QStringLiteral("New && Save"));

  actNew->trigger();
  actPreview->trigger();
  actDark->trigger();
  NVE_CHECK(actPreview->isChecked());
  NVE_CHECK(!actLight->isChecked() && actDark->isChecked());

  (void)qt_host.pump();
  NVE_CHECK(app->events.size() == 3u);
  NVE_CHECK(app->events[0].service_id == NVE_MOD_DESKTOP_MENU_SERVICE_ID);
  NVE_CHECK(app->events[0].event_id == NVE_MOD_DESKTOP_MENU_EVENT_MENU_ACTION);
  {
    nve::host::WireReader r(app->events[0].payload);
    const uint8_t src = r.read_u8();
    NVE_CHECK(src == static_cast<uint8_t>(caps.has_app_menu_bar ? MenuEventSource::AppMenuBar
                                                                : MenuEventSource::WindowMenuBar));
    (void)r.read_u32();
    NVE_CHECK(r.read_u32() == 10u);
    NVE_CHECK(r.require_end());
  }

  ContextMenuRequest ctx{};
  ctx.requestId = 99u;
  ctx.surfaceId = 51u;
  ctx.x = 32.0f;
  ctx.y = 24.0f;
  ctx.items = {
      MenuItemSpec{80u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, "Inspect", "", true, false, 0u},
      MenuItemSpec{81u, 0u, MenuItemKind::Separator, PredefinedMenuRole::None, "", "", true, false, 0u},
      MenuItemSpec{82u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, "Copy", "", true, false, 0u},
  };
  const auto ctx_wire = enc_ctx(ctx);
  NVE_CHECK(ops->show_context_menu(ops->host_ctx, surface, ctx_wire.data(), ctx_wire.size()) == NVE_MOD_OK);
  spin();

  if (!caps.has_system_tray) {
    TrayIconSpec tray{};
    tray.trayId = 1u;
    tray.tooltip = "Offscreen";
    tray.visible = true;
    const auto tray_wire = enc_tray(tray);
    NVE_CHECK(ops->set_tray_icon(ops->host_ctx, surface, tray_wire.data(), tray_wire.size()) == NVE_MOD_UNSUPPORTED);
  }

  const auto bad_zero = enc_items({MenuItemSpec{0u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, "Zero", "", true, false, 0u}});
  NVE_CHECK(ops->set_window_menu(ops->host_ctx, surface, 51u, bad_zero.data(), bad_zero.size()) == NVE_MOD_INVALID_ARG);
  const auto bad_nul = enc_items({MenuItemSpec{1u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, std::string("X\0Y", 3u), "", true, false, 0u}});
  NVE_CHECK(ops->set_window_menu(ops->host_ctx, surface, 51u, bad_nul.data(), bad_nul.size()) == NVE_MOD_INVALID_ARG);
  ContextMenuRequest nan_ctx = ctx;
  nan_ctx.x = std::numeric_limits<float>::quiet_NaN();
  const auto nan_wire = enc_ctx(nan_ctx);
  NVE_CHECK(ops->show_context_menu(ops->host_ctx, surface, nan_wire.data(), nan_wire.size()) == NVE_MOD_INVALID_ARG);

  std::vector<MenuItemSpec> top_radio{
      MenuItemSpec{201u, 0u, MenuItemKind::Radio, PredefinedMenuRole::None, "Mode A", "Ctrl+ArrowUp", true, true, 7u},
      MenuItemSpec{202u, 0u, MenuItemKind::Radio, PredefinedMenuRole::None, "Mode B", "CmdOrCtrl+KeyB", true, false, 7u},
      MenuItemSpec{203u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, "Bad", "CmdOrCtrl+Bogus", true, false, 0u},
  };
  const auto top_radio_wire = enc_items(top_radio);
  for (int i = 0; i < 6; ++i) {
    NVE_CHECK(ops->set_window_menu(ops->host_ctx, surface, 51u, top_radio_wire.data(), top_radio_wire.size()) == NVE_MOD_OK);
  }
  QMenuBar* win_bar = menu_host.window_menu_bar(51u);
  NVE_CHECK(win_bar != nullptr);
  NVE_CHECK(win_bar->findChildren<QActionGroup*>().size() == 1);
  NVE_CHECK(!menu_host.action_for_item(201u)->shortcut().isEmpty());
  NVE_CHECK(!menu_host.action_for_item(202u)->shortcut().isEmpty());
  NVE_CHECK(menu_host.action_for_item(203u)->shortcut().isEmpty());
  menu_host.shutdown();
  NVE_CHECK(qt_host.session().runtime().attach_app_interface(nullptr) == NVE_RUNTIME_OK);
  reg.unregister();
  menu_host.detach_window(51u);
  spin();

  {
    NveQtDirectModules modules;
    NVE_CHECK(modules.register_all(api));
    {
      NveQtWidget w2(QtHostConfig{.surface_id = 52u, .width = 320.0f, .height = 240.0f});
      modules.attach_menu_window(52u, &w2);
      modules.desktop_menu().setWindowMenu(NveSurfaceToken{0u, 0u}, 52u, items);
      NVE_CHECK(w2.host().attach_interface(&DirectQtMenuApp::get_interface));
      NVE_CHECK(DirectQtMenuApp::current != nullptr && DirectQtMenuApp::current->ops != nullptr);
    }

    modules.dispatch_gate()->close();
    std::atomic<int32_t> worker_code{0};
    std::thread worker([&] {
      try {
        modules.desktop_menu().setWindowMenu(NveSurfaceToken{0u, 0u}, 52u, items);
      } catch (const nve::host::DirectError& e) {
        worker_code.store(e.code());
      }
    });
    worker.join();
    NVE_CHECK(worker_code.load() == NVE_MOD_CANCELLED);
    modules.unregister_all();
  }
#endif
}
