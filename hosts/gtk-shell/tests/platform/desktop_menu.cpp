// Pure GTK4 Direct-FFI desktop-menu test (`GMenu` + `GSimpleAction` + non-blocking `GtkPopoverMenu`
// + honest `GDBus` StatusNotifierItem probe; ZERO GTK3) against real `libnv_runtime`.
#include "../helpers.hpp"

#include "../../DirectModules.hpp"

#include <atomic>
#include <cstdint>
#include <limits>
#include <thread>
#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
using namespace nv::hybrid;
using nv::desktop_menu::GtkDesktopMenuHost;

struct CapturedEvent {
  uint32_t service_id = 0u;
  uint32_t event_id = 0u;
  std::vector<uint8_t> payload;
};

struct DirectGtkMenuApp {
  NvDirectHostEnv env{};
  const NvModDesktopMenuHostOps* ops = nullptr;
  nv::host::Nv02Writer writer;
  std::vector<uint8_t> frame;
  std::vector<CapturedEvent> events;

  static DirectGtkMenuApp* current;

  static NvAppHandle create(NvSurfaceId) {
    auto* app = new DirectGtkMenuApp();
    app->writer.create(1u);
    const auto span = app->writer.finish(1u);
    app->frame.assign(span.begin(), span.end());
    current = app;
    return reinterpret_cast<NvAppHandle>(app);
  }
  static void destroy(NvAppHandle h) {
    auto* app = reinterpret_cast<DirectGtkMenuApp*>(h);
    if (current == app) current = nullptr;
    delete app;
  }
  static NvBufferSlice render(NvAppHandle h, NvFrameId) {
    auto* app = reinterpret_cast<DirectGtkMenuApp*>(h);
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }
  static uint32_t dispatch_events(NvAppHandle, NvEventBatch) { return 0u; }
  static void bind_direct_host(NvAppHandle h, const NvDirectHostEnv* env) {
    auto* app = reinterpret_cast<DirectGtkMenuApp*>(h);
    if (env == nullptr) {
      app->ops = nullptr;
      return;
    }
    app->env = *env;
    app->ops = env->get_host_ops != nullptr
                   ? static_cast<const NvModDesktopMenuHostOps*>(env->get_host_ops(
                         env->env_ctx, NV_MOD_DESKTOP_MENU_SERVICE_ID,
                         NV_MOD_DESKTOP_MENU_SCHEMA_HASH, sizeof(NvModDesktopMenuHostOps)))
                   : nullptr;
  }
  static uint32_t dispatch_direct_completion(NvAppHandle, uint64_t, int32_t, const uint8_t*, size_t) {
    return 0u;
  }
  static uint32_t dispatch_direct_event(NvAppHandle h, NvHostServiceId sid, uint32_t eid, uint32_t,
                                        const uint8_t* ptr, size_t len) {
    if (sid != NV_MOD_DESKTOP_MENU_SERVICE_ID) return 0u;
    auto* app = reinterpret_cast<DirectGtkMenuApp*>(h);
    CapturedEvent ev{};
    ev.service_id = sid;
    ev.event_id = eid;
    if (ptr != nullptr && len > 0u) ev.payload.assign(ptr, ptr + len);
    app->events.push_back(std::move(ev));
    return 1u;
  }
  static const void* get_interface(NvInterfaceId id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events, nullptr, nullptr};
    static const NvDirectHostApi kDirect{&bind_direct_host, &dispatch_direct_completion, &dispatch_direct_event};
    if (id == NV_IFACE_SURFACE) return &kSurface;
    if (id == NV_IFACE_DIRECT_HOST) return &kDirect;
    return nullptr;
  }
};

DirectGtkMenuApp* DirectGtkMenuApp::current = nullptr;

std::vector<uint8_t> enc_items(const std::vector<MenuItemSpec>& items) {
  nv::host::WireWriter w;
  w.put_u32(static_cast<uint32_t>(items.size()));
  for (const auto& i : items) i.encode_wire(w);
  NV_CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

std::vector<uint8_t> enc_patch(const MenuItemPatch& p) {
  nv::host::WireWriter w;
  p.encode_wire(w);
  NV_CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

std::vector<uint8_t> enc_ctx(const ContextMenuRequest& req) {
  nv::host::WireWriter w;
  req.encode_wire(w);
  NV_CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

std::vector<uint8_t> enc_tray(const TrayIconSpec& spec) {
  nv::host::WireWriter w;
  spec.encode_wire(w);
  NV_CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

}  // namespace

void nv_test_gtk_desktop_menu() {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  NV_CHECK(api != nullptr);

  NvGtkHost gtk_host(GtkHostConfig{.surface_id = 41u, .width = 480.0f, .height = 360.0f});
  GtkWidget* window = present(gtk_host, 480, 360);

  GtkDesktopMenuHost menu_host(gtk_host.session().direct_event_sink(), nullptr);
  menu_host.attach_window(41u, window, gtk_host.host_widget());
  DesktopMenuHostRegistration reg(menu_host);
  NV_CHECK(reg.register_with(api->register_host_ops, api->unregister_host_ops) == NV_MOD_OK);

  NV_CHECK(gtk_host.attach_interface(&DirectGtkMenuApp::get_interface));
  DirectGtkMenuApp* app = DirectGtkMenuApp::current;
  NV_CHECK(app != nullptr && app->ops != nullptr);
  const NvModDesktopMenuHostOps* ops = app->ops;
  const NvSurfaceToken surface = app->env.surface;
  menu_host.set_target_surface(surface);

  // 1. Capabilities via Direct C-ABI.
  NvHybridDesktopMenuCapabilities caps{};
  NV_CHECK(ops->capabilities(ops->host_ctx, surface, &caps) == NV_MOD_OK);
  NV_CHECK(caps.has_window_menu_bar);
  NV_CHECK(caps.has_native_context_menu);

  // 2. Real GTK4 GMenu + GSimpleAction tree via setWindowMenu (including `_` mnemonic escaping & X11 keysyms).
  std::vector<MenuItemSpec> items{
      MenuItemSpec{1u, 0u, MenuItemKind::Submenu, PredefinedMenuRole::None, "File_Menu", "", true, false, 0u},
      MenuItemSpec{10u, 1u, MenuItemKind::Action, PredefinedMenuRole::None, "Open_File", "CmdOrCtrl+O", true, false, 0u},
      MenuItemSpec{11u, 1u, MenuItemKind::Checkbox, PredefinedMenuRole::None, "Word Wrap", "Ctrl+ArrowUp", true, false, 0u},
      MenuItemSpec{12u, 1u, MenuItemKind::Radio, PredefinedMenuRole::None, "Tabs", "PageUp", true, true, 3u},
      MenuItemSpec{13u, 1u, MenuItemKind::Radio, PredefinedMenuRole::None, "Spaces", "CmdOrCtrl+/", true, false, 3u},
      MenuItemSpec{14u, 1u, MenuItemKind::Separator, PredefinedMenuRole::None, "", "", true, false, 0u},
      MenuItemSpec{15u, 1u, MenuItemKind::Action, PredefinedMenuRole::None, "Toggle", "Shift+Spacebar", true, false, 0u},
      MenuItemSpec{16u, 1u, MenuItemKind::Action, PredefinedMenuRole::None, "Bad Accel", "CmdOrCtrl+Bogus", true, false, 0u},
  };
  const auto items_wire = enc_items(items);
  NV_CHECK(ops->set_window_menu(ops->host_ctx, surface, 41u, items_wire.data(), items_wire.size()) == NV_MOD_OK);
  NV_CHECK(menu_host.window_menu_model(41u) != nullptr);
  NV_CHECK(menu_host.action_for_item(10u) != nullptr);
  NV_CHECK(menu_host.item_enabled(10u));
  NV_CHECK(!menu_host.item_checked(11u));
  NV_CHECK(menu_host.item_accel(10u) == "<Primary>o");
  NV_CHECK(menu_host.item_accel(11u) == "<Control>Up");
  NV_CHECK(menu_host.item_accel(12u) == "Page_Up");
  NV_CHECK(menu_host.item_accel(13u) == "<Primary>slash");
  NV_CHECK(menu_host.item_accel(15u) == "<Shift>space");
  NV_CHECK(menu_host.item_accel(16u).empty());

  // 3. O(1) updateItem mutates live GSimpleAction enabled/label/submenu without stripping accel!
  MenuItemPatch patch{};
  patch.itemId = 10u;
  patch.label = "Open_Project";
  patch.enabled = false;
  const auto disable_wire = enc_patch(patch);
  NV_CHECK(ops->update_item(ops->host_ctx, surface, disable_wire.data(), disable_wire.size()) == NV_MOD_OK);
  NV_CHECK(!menu_host.item_enabled(10u));
  NV_CHECK(menu_host.item_label(10u) == "Open_Project");
  NV_CHECK(menu_host.item_accel(10u) == "<Primary>o");
  // Submenu label patch succeeds (previously threw NOT_FOUND).
  MenuItemPatch sub_patch{};
  sub_patch.itemId = 1u;
  sub_patch.label = "Project_Menu";
  const auto sub_wire = enc_patch(sub_patch);
  NV_CHECK(ops->update_item(ops->host_ctx, surface, sub_wire.data(), sub_wire.size()) == NV_MOD_OK);
  NV_CHECK(menu_host.item_label(1u) == "Project_Menu");
  patch.label = std::nullopt;
  patch.enabled = true;
  const auto enable_wire = enc_patch(patch);
  NV_CHECK(ops->update_item(ops->host_ctx, surface, enable_wire.data(), enable_wire.size()) == NV_MOD_OK);
  NV_CHECK(menu_host.item_enabled(10u));

  // 4. Activate real GSimpleActions (`g_action_activate`) -> DirectEventHub -> app->dispatch_direct_event.
  NV_CHECK(menu_host.activate_item_action(10u));
  NV_CHECK(menu_host.activate_item_action(11u));
  NV_CHECK(menu_host.activate_item_action(13u));
  NV_CHECK(menu_host.item_checked(11u));
  NV_CHECK(!menu_host.item_checked(12u));
  NV_CHECK(menu_host.item_checked(13u));

  (void)gtk_host.pump();
  // Whether the desktop has a tray is told at any time, and is not what is tested here.
  std::erase_if(app->events, [](const CapturedEvent& ev) {
    return ev.event_id == NV_MOD_DESKTOP_MENU_EVENT_TRAY_AVAILABILITY_CHANGED;
  });
  NV_CHECK(app->events.size() == 3u);
  NV_CHECK(app->events[0].service_id == NV_MOD_DESKTOP_MENU_SERVICE_ID);
  NV_CHECK(app->events[0].event_id == NV_MOD_DESKTOP_MENU_EVENT_MENU_ACTION);
  {
    nv::host::WireReader r(app->events[0].payload);
    NV_CHECK(r.read_u8() == static_cast<uint8_t>(MenuEventSource::WindowMenuBar));
    NV_CHECK(r.read_u32() == 41u);
    NV_CHECK(r.read_u32() == 10u);
    NV_CHECK(r.require_end());
  }

  // 5. Non-blocking GtkPopoverMenu returns immediately without stalling the tick.
  ContextMenuRequest ctx{};
  ctx.requestId = 88u;
  ctx.surfaceId = 41u;
  ctx.x = 64.0f;
  ctx.y = 48.0f;
  ctx.items = {MenuItemSpec{90u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, "Copy", "", true, false, 0u}};
  const auto ctx_wire = enc_ctx(ctx);
  NV_CHECK(ops->show_context_menu(ops->host_ctx, surface, ctx_wire.data(), ctx_wire.size()) == NV_MOD_OK);
  spin();

  // 6. Honest tray handling: if StatusNotifierWatcher is absent, setTrayIcon returns Unsupported.
  if (!caps.has_system_tray) {
    TrayIconSpec tray{};
    tray.trayId = 1u;
    tray.tooltip = "Headless";
    tray.visible = true;
    const auto tray_wire = enc_tray(tray);
    NV_CHECK(ops->set_tray_icon(ops->host_ctx, surface, tray_wire.data(), tray_wire.size()) == NV_MOD_UNSUPPORTED);
  }

  // 7. Adversarial inputs (zero id, embedded NUL, NaN) fail closed with NV_MOD_INVALID_ARG.
  const auto bad_zero = enc_items({MenuItemSpec{0u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, "Zero", "", true, false, 0u}});
  NV_CHECK(ops->set_window_menu(ops->host_ctx, surface, 41u, bad_zero.data(), bad_zero.size()) == NV_MOD_INVALID_ARG);
  const auto bad_nul = enc_items({MenuItemSpec{1u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, std::string("A\0B", 3u), "", true, false, 0u}});
  NV_CHECK(ops->set_window_menu(ops->host_ctx, surface, 41u, bad_nul.data(), bad_nul.size()) == NV_MOD_INVALID_ARG);
  ContextMenuRequest nan_ctx = ctx;
  nan_ctx.y = std::numeric_limits<float>::quiet_NaN();
  const auto nan_wire = enc_ctx(nan_ctx);
  NV_CHECK(ops->show_context_menu(ops->host_ctx, surface, nan_wire.data(), nan_wire.size()) == NV_MOD_INVALID_ARG);

  // 7b. Context menu on unbound window immediately emits `context_menu_closed`; repeated replacements are leak-free.
  ContextMenuRequest unbound_ctx = ctx;
  unbound_ctx.requestId = 89u;
  unbound_ctx.surfaceId = 9999u;
  const auto unbound_wire = enc_ctx(unbound_ctx);
  NV_CHECK(ops->show_context_menu(ops->host_ctx, surface, unbound_wire.data(), unbound_wire.size()) == NV_MOD_OK);
  (void)gtk_host.pump();
  bool saw_closed_89 = false;
  for (const auto& ev : app->events) {
    if (ev.event_id == NV_MOD_DESKTOP_MENU_EVENT_CONTEXT_MENU_CLOSED) {
      nv::host::WireReader r(ev.payload);
      if (r.read_u64() == 89u && r.require_end()) saw_closed_89 = true;
    }
  }
  NV_CHECK(saw_closed_89);
  for (int i = 0; i < 3; ++i) {
    NV_CHECK(ops->set_window_menu(ops->host_ctx, surface, 41u, items_wire.data(), items_wire.size()) == NV_MOD_OK);
  }

  // Tear down with a live popover still open (P0-3: must disconnect signal & destroy cleanly under ASan).
  menu_host.shutdown();
  NV_CHECK(gtk_host.session().runtime().attach_app_interface(nullptr) == NV_RUNTIME_OK);
  reg.unregister();
  menu_host.detach_window(41u);
  gtk_window_destroy(GTK_WINDOW(window));
  spin();

  // 8. NvGtkDirectModules lifecycle + off-thread UiDispatchGate::close() abort (P0-1, P0-2, P1-10):
  //    natural destruction order WITHOUT manual attach_app_interface(nullptr).
  {
    NvGtkDirectModules modules;
    NV_CHECK(modules.register_all(api));
    {
      NvGtkHost h2(GtkHostConfig{.surface_id = 42u, .width = 320.0f, .height = 240.0f});
      NV_CHECK(h2.attach_interface(&DirectGtkMenuApp::get_interface));
      NV_CHECK(DirectGtkMenuApp::current != nullptr && DirectGtkMenuApp::current->ops != nullptr);
    }  // h2 releases its ops lease naturally here.

    // Close dispatch gate and invoke setWindowMenu from a worker thread -> NV_MOD_CANCELLED, zero hang.
    modules.dispatch_gate()->close();
    std::atomic<int32_t> worker_code{0};
    std::thread worker([&] {
      try {
        modules.desktop_menu().setWindowMenu(NvSurfaceToken{0u, 0u}, 42u, items);
      } catch (const nv::host::DirectError& e) {
        worker_code.store(e.code());
      }
    });
    worker.join();
    NV_CHECK(worker_code.load() == NV_MOD_CANCELLED);
    modules.unregister_all();
  }

  // 9. Window-first close teardown regression (R2-P0-1): destroy GtkWindow + GtkBox menu bar +
  //    live GtkPopoverMenu BEFORE detach_window() and shutdown() (must be 100% UAF-free under ASan).
  {
    GtkWidget* close_first_win = gtk_window_new();
    GtkWidget* root_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_window_set_child(GTK_WINDOW(close_first_win), root_box);
    gtk_window_present(GTK_WINDOW(close_first_win));
    spin();

    GtkDesktopMenuHost host2;
    host2.attach_window(91u, close_first_win, root_box, root_box);
    host2.setWindowMenu(NvSurfaceToken{0u, 0u}, 91u, items);
    ContextMenuRequest pop_req = ctx;
    pop_req.requestId = 901u;
    pop_req.surfaceId = 91u;
    host2.showContextMenu(NvSurfaceToken{0u, 0u}, pop_req);
    spin();

    // User closes the window first, finalizing GtkWindow, GtkBox, GtkPopoverMenuBar, and GtkPopoverMenu.
    gtk_window_destroy(GTK_WINDOW(close_first_win));
    spin();

    // Subsequent detach_window() and shutdown() must observe GWeakRef==nullptr with zero UAF.
    host2.detach_window(91u);
    host2.shutdown();
  }
}
