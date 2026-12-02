// Portable + Win32 Direct-FFI desktop-menu suite for `hosts/windows-shell` against real
// `libnve_runtime` (`NveWinHost` + `WinDesktopMenuHost` + `DesktopMenuHostRegistration`).
#include "NveWinDirectModules.hpp"
#include "windows_test_helpers.hpp"

#include <nve/desktop_menu/desktop_menu_common.hpp>

#include <cmath>
#include <cstdint>
#include <limits>
#include <vector>

namespace {

using namespace nve::hybrid;
using namespace nve::win;
using namespace nve::win::test;
using nve::desktop_menu::WinDesktopMenuHost;

struct CapturedEvent {
  uint32_t service_id = 0u;
  uint32_t event_id = 0u;
  std::vector<uint8_t> payload;
};

struct DirectWinMenuApp {
  NveDirectHostEnv env{};
  const NveModDesktopMenuHostOps* ops = nullptr;
  nve::host::Nve2Writer writer;
  std::vector<uint8_t> frame;
  std::vector<CapturedEvent> events;

  static DirectWinMenuApp* current;

  static NveAppHandle create(NveSurfaceId) {
    auto* app = new DirectWinMenuApp();
    app->writer.create(1u);
    const auto span = app->writer.finish(1u);
    app->frame.assign(span.begin(), span.end());
    current = app;
    return reinterpret_cast<NveAppHandle>(app);
  }
  static void destroy(NveAppHandle h) {
    auto* app = reinterpret_cast<DirectWinMenuApp*>(h);
    if (current == app) current = nullptr;
    delete app;
  }
  static NveBufferSlice render(NveAppHandle h, NveFrameId) {
    auto* app = reinterpret_cast<DirectWinMenuApp*>(h);
    return NveBufferSlice{app->frame.data(), app->frame.size()};
  }
  static uint32_t dispatch_events(NveAppHandle, NveEventBatch) { return 0u; }
  static void bind_direct_host(NveAppHandle h, const NveDirectHostEnv* env) {
    auto* app = reinterpret_cast<DirectWinMenuApp*>(h);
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
    auto* app = reinterpret_cast<DirectWinMenuApp*>(h);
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

DirectWinMenuApp* DirectWinMenuApp::current = nullptr;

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

std::vector<uint8_t> enc_tray_patch(const TrayIconPatch& patch) {
  nve::host::WireWriter w;
  patch.encode_wire(w);
  NVE_CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

}  // namespace

void nve_test_win_desktop_menu() {
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  NVE_CHECK(api != nullptr);

  auto host_owner = make_host(WinHostConfig{.surface_id = 31u, .width = 640.0f, .height = 480.0f});
  NveWinHost& win_host = *host_owner;

  WinDesktopMenuHost menu_host(win_host.session().direct_event_sink());
  DesktopMenuHostRegistration reg(menu_host);
  NVE_CHECK(reg.register_with(api->register_host_ops, api->unregister_host_ops) == NVE_MOD_OK);

  NVE_CHECK(win_host.attach_interface(&DirectWinMenuApp::get_interface));
  DirectWinMenuApp* app = DirectWinMenuApp::current;
  NVE_CHECK(app != nullptr && app->ops != nullptr);
  const NveModDesktopMenuHostOps* ops = app->ops;
  const NveSurfaceToken surface = app->env.surface;
  menu_host.set_target_surface(surface);

  // 1. Capabilities: Win32 exposes per-window menu bar, context menu, system tray, anchor rect & split clicks.
  NveHybridDesktopMenuCapabilities caps{};
  NVE_CHECK(ops->capabilities(ops->host_ctx, surface, &caps) == NVE_MOD_OK);
  NVE_CHECK(!caps.has_app_menu_bar);
  NVE_CHECK(caps.has_window_menu_bar);
  NVE_CHECK(caps.has_native_context_menu);
  NVE_CHECK(caps.has_system_tray);
  NVE_CHECK(!caps.has_tray_title);
  NVE_CHECK(caps.has_tray_anchor_rect);
  NVE_CHECK(caps.has_tray_split_clicks);

  // Drain initial retained tray_availability_changed(true) emitted on host creation.
  (void)win_host.pump();
  NVE_CHECK(app->events.size() == 1u);
  NVE_CHECK(app->events[0].event_id == NVE_MOD_DESKTOP_MENU_EVENT_TRAY_AVAILABILITY_CHANGED);
  {
    nve::host::WireReader r(app->events[0].payload);
    NVE_CHECK(r.read_bool() == true);
    NVE_CHECK(r.require_end());
  }
  app->events.clear();

  // 2. setAppMenu honestly returns Unsupported; setWindowMenu builds model + Win32 ACCEL table
  //    (including 32-bit item_id > 0xFFFF mapped to dense 16-bit Win32 command IDs!).
  constexpr uint32_t kLargeItemId = 0x0002'1234u;
  std::vector<MenuItemSpec> items{
      MenuItemSpec{1u, 0u, MenuItemKind::Submenu, PredefinedMenuRole::None, "File", "", true, false, 0u},
      MenuItemSpec{10u, 1u, MenuItemKind::Action, PredefinedMenuRole::None, "Save", "CmdOrCtrl+S", true, false, 0u},
      MenuItemSpec{11u, 1u, MenuItemKind::Checkbox, PredefinedMenuRole::None, "Auto Save", "CmdOrCtrl+Shift+A", true, false, 0u},
      MenuItemSpec{12u, 1u, MenuItemKind::Radio, PredefinedMenuRole::None, "Grid", "", true, true, 2u},
      MenuItemSpec{13u, 1u, MenuItemKind::Radio, PredefinedMenuRole::None, "List", "", true, false, 2u},
      MenuItemSpec{kLargeItemId, 1u, MenuItemKind::Action, PredefinedMenuRole::None, "Big ID", "Ctrl+B", true, false, 0u},
  };
  const auto items_wire = enc_items(items);
  NVE_CHECK(ops->set_app_menu(ops->host_ctx, surface, items_wire.data(), items_wire.size()) == NVE_MOD_UNSUPPORTED);
  NVE_CHECK(ops->set_window_menu(ops->host_ctx, surface, 31u, items_wire.data(), items_wire.size()) == NVE_MOD_OK);

  const auto cmd10 = menu_host.command_id_for_item(31u, 10u);
  const auto cmdLarge = menu_host.command_id_for_item(31u, kLargeItemId);
  NVE_CHECK(cmd10.has_value() && cmdLarge.has_value() && *cmd10 != *cmdLarge);
  NVE_CHECK(menu_host.resolve_window_command_id(31u, *cmdLarge) == kLargeItemId);
  NVE_CHECK(!menu_host.resolve_window_command_id(31u, 9999u).has_value());

  const auto accels = menu_host.accelerator_entries(31u);
  NVE_CHECK(accels.size() == 3u);
  NVE_CHECK(accels[0].cmd_id == *cmd10 && accels[0].vk_code == static_cast<uint16_t>('S'));
  NVE_CHECK((accels[0].virt_flags & 0x09u) == 0x09u);  // FVIRTKEY | FCONTROL (CmdOrCtrl -> Ctrl on Win32)
  NVE_CHECK(accels[2].cmd_id == *cmdLarge && accels[2].vk_code == static_cast<uint16_t>('B'));

  // 2b. C++ accelerator parser parity with accelerator.rs (R2-P2-1).
  {
    using namespace nve::desktop_menu;
    const auto arrow = parse_accelerator("Ctrl+ArrowUp");
    NVE_CHECK(arrow.has_value() && arrow->key_upper == "UP");
    NVE_CHECK(format_accelerator_gtk(*arrow) == "<Control>Up");
    const auto space = parse_accelerator("Shift+Spacebar");
    NVE_CHECK(space.has_value() && space->key_upper == "SPACE");
    NVE_CHECK(format_accelerator_gtk(*space) == "<Shift>space");
    NVE_CHECK(format_accelerator_qt(*space) == "Shift+Space");
    const auto key_s = parse_accelerator("CmdOrCtrl+KeyS");
    NVE_CHECK(key_s.has_value() && key_s->key_upper == "S");
    const auto dig5 = parse_accelerator("Alt+Digit5");
    NVE_CHECK(dig5.has_value() && dig5->key_upper == "5");
    NVE_CHECK(!parse_accelerator("CmdOrCtrl+Bogus").has_value());
    NVE_CHECK(!parse_accelerator("Ctrl+F0").has_value());
    NVE_CHECK(!parse_accelerator("Ctrl+F25").has_value());
  }

  // 3. O(1) updateItem mutates retained leaf & submenu items in place; missing item -> NotFound.
  MenuItemPatch patch{};
  patch.itemId = 10u;
  patch.label = "Save All";
  const auto patch_wire = enc_patch(patch);
  NVE_CHECK(ops->update_item(ops->host_ctx, surface, patch_wire.data(), patch_wire.size()) == NVE_MOD_OK);
  const auto found = menu_host.find_item(10u);
  NVE_CHECK(found.has_value() && found->label == "Save All");
  MenuItemPatch sub_patch{};
  sub_patch.itemId = 1u;
  sub_patch.label = "Project & Files";
  const auto sub_patch_wire = enc_patch(sub_patch);
  NVE_CHECK(ops->update_item(ops->host_ctx, surface, sub_patch_wire.data(), sub_patch_wire.size()) == NVE_MOD_OK);
  const auto found_sub = menu_host.find_item(1u);
  NVE_CHECK(found_sub.has_value() && found_sub->label == "Project & Files");

  // 4. Command dispatch toggles checkbox, enforces radio mutual exclusion, and pushes menu_action via DirectEventHub.
  NVE_CHECK(menu_host.dispatch_command(31u, 10u));
  NVE_CHECK(menu_host.dispatch_command(31u, 11u));
  NVE_CHECK(menu_host.dispatch_command(31u, 13u));
  NVE_CHECK(menu_host.find_item(11u)->checked);
  NVE_CHECK(!menu_host.find_item(12u)->checked);
  NVE_CHECK(menu_host.find_item(13u)->checked);
  (void)win_host.pump();
  NVE_CHECK(app->events.size() == 3u);
  NVE_CHECK(app->events[0].service_id == NVE_MOD_DESKTOP_MENU_SERVICE_ID);
  NVE_CHECK(app->events[0].event_id == NVE_MOD_DESKTOP_MENU_EVENT_MENU_ACTION);

  // 5. Non-blocking context menu queues (preserving NveSurfaceToken & matching by requestId, R2-P1-3)
  //    and on _WIN32 verifies unbound HWND guard -> bound hidden overlapped HWND lifecycle (R2-P1-2, R2-P0-2).
  ContextMenuRequest ctx{};
  ctx.requestId = 77u;
  ctx.surfaceId = 31u;
  ctx.x = 120.0f;
  ctx.y = 80.0f;
  ctx.items = {MenuItemSpec{50u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, "Inspect", "", true, false, 0u}};
  const auto ctx_wire = enc_ctx(ctx);

  TrayIconSpec tray{};
  tray.trayId = 5u;
  tray.title = "";
  tray.tooltip = "NVE Win32 Tray";
  tray.accessibleLabel = "NVE Win32 Tray";
  tray.iconFrames = {
      TrayIconFrame{16u, 16u, 100u, std::vector<uint8_t>(16u * 16u * 4u, 0xCCu)},
      TrayIconFrame{32u, 32u, 200u, std::vector<uint8_t>(32u * 32u * 4u, 0xEEu)},
  };
  tray.visible = true;
  tray.menuOnLeftClick = false;
  tray.menuItems = {
      MenuItemSpec{11u, 0u, MenuItemKind::Checkbox, PredefinedMenuRole::None, "Tray Toggle", "", true, false, 0u},
  };
  const auto tray_wire = enc_tray(tray);

#ifdef _WIN32
  // Unbound surface_id=31 context menu honestly returns Unsupported before an HWND is bound.
  NVE_CHECK(ops->show_context_menu(ops->host_ctx, surface, ctx_wire.data(), ctx_wire.size()) == NVE_MOD_UNSUPPORTED);
  (void)win_host.pump();
  app->events.clear();

  HWND test_hwnd = ::CreateWindowExW(0, L"STATIC", L"NveDesktopMenuTest", WS_OVERLAPPEDWINDOW, 0, 0,
                                     100, 100, nullptr, nullptr, ::GetModuleHandleW(nullptr), nullptr);
  NVE_CHECK(test_hwnd != nullptr);
  menu_host.bind_window_hwnd(31u, test_hwnd);
  NVE_CHECK(ops->set_window_menu(ops->host_ctx, surface, 31u, items_wire.data(), items_wire.size()) == NVE_MOD_OK);
  // Patch submenu on live Win32 HMENU and verify SetMenuItemInfoW preserved its HMENU handle (R2-P0-2).
  NVE_CHECK(ops->update_item(ops->host_ctx, surface, sub_patch_wire.data(), sub_patch_wire.size()) == NVE_MOD_OK);
  HMENU attached_bar = ::GetMenu(test_hwnd);
  NVE_CHECK(attached_bar != nullptr && ::GetSubMenu(attached_bar, 0) != nullptr);
#endif

  ContextMenuRequest ctx2 = ctx;
  ctx2.requestId = 78u;
  const auto ctx2_wire = enc_ctx(ctx2);
  NVE_CHECK(ops->show_context_menu(ops->host_ctx, surface, ctx_wire.data(), ctx_wire.size()) == NVE_MOD_OK);
  NVE_CHECK(ops->show_context_menu(ops->host_ctx, surface, ctx2_wire.data(), ctx2_wire.size()) == NVE_MOD_OK);
  const auto taken2 = menu_host.take_pending_context_menu(78u);
  NVE_CHECK(taken2.has_value() && taken2->req.requestId == 78u &&
            taken2->surface.surface_id == surface.surface_id);
  const auto queued = menu_host.take_pending_context_menu(77u);
  NVE_CHECK(queued.has_value() && queued->req.requestId == 77u &&
            queued->surface.surface_id == surface.surface_id);
  menu_host.notify_context_menu_closed(77u, queued->surface);
  (void)win_host.pump();
  const size_t expected_after_ctx =
#ifdef _WIN32
      1u;
#else
      4u;
#endif
  NVE_CHECK(app->events.size() == expected_after_ctx &&
            app->events.back().event_id == NVE_MOD_DESKTOP_MENU_EVENT_CONTEXT_MENU_CLOSED);

  // 6. Tray icon lifecycle + colliding item_id isolation (window command must NOT toggle tray checkbox!).
  const int32_t tray_rc = ops->set_tray_icon(ops->host_ctx, surface, tray_wire.data(), tray_wire.size());
  TrayAnchorRect sample_anchor{40.0f, 12.0f, 24.0f, 24.0f, 1.5f, 1u, BarEdge::Bottom, true, 0u, 0u};
  TrayIconPatch tray_patch{5u, std::nullopt, std::string("Updated Tip"), false};
  const auto tray_patch_wire = enc_tray_patch(tray_patch);
#ifdef _WIN32
  // In interactive desktop sessions Shell_NotifyIconW succeeds; in headless Session 0 it returns Unsupported.
  if (tray_rc == NVE_MOD_OK) {
    NVE_CHECK(menu_host.tray_count() == 1u);
    NVE_CHECK(menu_host.tray_visible(5u));
    NVE_CHECK(ops->update_tray_icon(ops->host_ctx, surface, tray_patch_wire.data(), tray_patch_wire.size()) == NVE_MOD_OK);
    NVE_CHECK(!menu_host.tray_visible(5u));
    NVE_CHECK(menu_host.tray_tooltip(5u) == "Updated Tip");
    NveHybridTrayAnchorRect hidden_rect{};
    NVE_CHECK(ops->get_tray_anchor_rect(ops->host_ctx, surface, 5u, &hidden_rect) == NVE_MOD_OK_NONE);
    const bool before11 = menu_host.find_window_item(31u, 11u)->checked;
    NVE_CHECK(menu_host.dispatch_command(31u, 11u, MenuEventSource::WindowMenuBar));
    NVE_CHECK(menu_host.find_window_item(31u, 11u)->checked == !before11);
    NVE_CHECK(!menu_host.find_tray_item(5u, 11u)->checked);
    NVE_CHECK(!menu_host.dispatch_command(31u, 99999u, MenuEventSource::WindowMenuBar));
    NVE_CHECK(menu_host.dispatch_tray_event(5u, TrayTrigger::DoubleClick, sample_anchor));
    (void)win_host.pump();
    NVE_CHECK(app->events.back().event_id == NVE_MOD_DESKTOP_MENU_EVENT_TRAY_ACTIVATED);
    // High-bit 32-bit tray IDs sharing low 16 bits must map to distinct 16-bit Win32 os_uids.
    TrayIconSpec hi1 = tray;
    hi1.trayId = 0x0001'0005u;
    TrayIconSpec hi2 = tray;
    hi2.trayId = 0x0002'0005u;
    const auto hi1_wire = enc_tray(hi1);
    const auto hi2_wire = enc_tray(hi2);
    NVE_CHECK(ops->set_tray_icon(ops->host_ctx, surface, hi1_wire.data(), hi1_wire.size()) == NVE_MOD_OK);
    NVE_CHECK(ops->set_tray_icon(ops->host_ctx, surface, hi2_wire.data(), hi2_wire.size()) == NVE_MOD_OK);
    NVE_CHECK(menu_host.tray_count() == 3u);
    NVE_CHECK(ops->remove_tray_icon(ops->host_ctx, surface, hi1.trayId) == NVE_MOD_OK);
    NVE_CHECK(ops->remove_tray_icon(ops->host_ctx, surface, hi2.trayId) == NVE_MOD_OK);
    NVE_CHECK(ops->remove_tray_icon(ops->host_ctx, surface, 5u) == NVE_MOD_OK);
    NVE_CHECK(ops->remove_tray_icon(ops->host_ctx, surface, 5u) == NVE_MOD_NOT_FOUND);
  } else {
    NVE_CHECK(tray_rc == NVE_MOD_UNSUPPORTED);
  }
#else
  NVE_CHECK(tray_rc == NVE_MOD_OK);
  NVE_CHECK(menu_host.tray_count() == 1u);
  NVE_CHECK(menu_host.tray_visible(5u));
  NVE_CHECK(ops->update_tray_icon(ops->host_ctx, surface, tray_patch_wire.data(), tray_patch_wire.size()) == NVE_MOD_OK);
  NVE_CHECK(!menu_host.tray_visible(5u));
  NVE_CHECK(menu_host.tray_tooltip(5u) == "Updated Tip");
  NveHybridTrayAnchorRect portable_rect{};
  NVE_CHECK(ops->get_tray_anchor_rect(ops->host_ctx, surface, 5u, &portable_rect) == NVE_MOD_OK_NONE);
  // Window command for colliding item 11 toggles window 31 (true -> false) WITHOUT toggling tray 5 (stays false).
  NVE_CHECK(menu_host.dispatch_command(31u, 11u, MenuEventSource::WindowMenuBar));
  NVE_CHECK(!menu_host.find_window_item(31u, 11u)->checked);
  NVE_CHECK(!menu_host.find_tray_item(5u, 11u)->checked);
  // Unknown window command returns false without emitting.
  NVE_CHECK(!menu_host.dispatch_command(31u, 99999u, MenuEventSource::WindowMenuBar));
  NVE_CHECK(menu_host.dispatch_tray_event(5u, TrayTrigger::DoubleClick, sample_anchor));
  (void)win_host.pump();
  NVE_CHECK(app->events.size() == 6u && app->events[5].event_id == NVE_MOD_DESKTOP_MENU_EVENT_TRAY_ACTIVATED);
  NVE_CHECK(ops->remove_tray_icon(ops->host_ctx, surface, 5u) == NVE_MOD_OK);
  NVE_CHECK(ops->remove_tray_icon(ops->host_ctx, surface, 5u) == NVE_MOD_NOT_FOUND);
#endif

  // 7. Adversarial inputs (zero id, embedded NUL, NaN) fail closed.
  const auto bad_zero = enc_items({MenuItemSpec{0u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, "Bad", "", true, false, 0u}});
  NVE_CHECK(ops->set_window_menu(ops->host_ctx, surface, 31u, bad_zero.data(), bad_zero.size()) == NVE_MOD_INVALID_ARG);
  const auto bad_nul = enc_items({MenuItemSpec{1u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, std::string("A\0B", 3u), "", true, false, 0u}});
  NVE_CHECK(ops->set_window_menu(ops->host_ctx, surface, 31u, bad_nul.data(), bad_nul.size()) == NVE_MOD_INVALID_ARG);
  ContextMenuRequest nan_ctx = ctx;
  nan_ctx.x = std::numeric_limits<float>::quiet_NaN();
  const auto nan_wire = enc_ctx(nan_ctx);
  NVE_CHECK(ops->show_context_menu(ops->host_ctx, surface, nan_wire.data(), nan_wire.size()) == NVE_MOD_INVALID_ARG);

#ifdef _WIN32
  menu_host.unbind_window_hwnd(31u);
  ::DestroyWindow(test_hwnd);
#endif
  NVE_CHECK(win_host.session().runtime().attach_app_interface(nullptr) == NVE_RUNTIME_OK);
  reg.unregister();

  // 8. NveWinDirectModules natural teardown order WITHOUT manual attach_app_interface(nullptr) (P0-1, P1-10).
  {
    NveWinDirectModules modules;
    NVE_CHECK(modules.register_all(api));
    {
      auto h2 = make_host(WinHostConfig{.surface_id = 32u, .width = 320.0f, .height = 240.0f});
      NVE_CHECK(h2->attach_interface(&DirectWinMenuApp::get_interface));
      NVE_CHECK(DirectWinMenuApp::current != nullptr && DirectWinMenuApp::current->ops != nullptr);
    }  // h2 drops naturally, releasing its ops lease before modules.unregister_all().
    modules.unregister_all();
  }
}
