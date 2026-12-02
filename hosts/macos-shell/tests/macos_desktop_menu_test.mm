// End-to-end macOS Direct-FFI desktop-menu v2 test against real `libnve_runtime` (`RuntimeSession`)
// and real AppKit `NSMenu` / `NSStatusItem` (`AppleDesktopMenuHost`) under ASan/UBSan.
#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>

#include "NveDesktopMenuApple.hpp"
#include <nve/desktop_menu/desktop_menu_helpers_c.h>
#include <nve/host/nve2_writer.hpp>
#include <nve/host/runtime_session.hpp>

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <limits>
#include <span>
#include <string>
#include <thread>
#include <vector>

#define CHECK(expr)                                                                  \
  do {                                                                               \
    if (!(expr)) {                                                                   \
      std::fprintf(stderr, "CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, #expr); \
      std::abort();                                                                  \
    }                                                                                \
  } while (false)

namespace {

struct CapturedDirectEvent {
  uint32_t service_id = 0u;
  uint32_t event_id = 0u;
  uint32_t flags = 0u;
  std::vector<uint8_t> payload;
};

struct DirectMenuTestApp {
  NveSurfaceId surface_id = 0u;
  NveDirectHostEnv env{};
  bool bound = false;
  const NveModDesktopMenuHostOps* menu_ops = nullptr;
  nve::host::Nve2Writer writer;
  std::vector<uint8_t> frame;
  std::vector<CapturedDirectEvent> events;

  static DirectMenuTestApp* active_instance;

  static NveAppHandle create(NveSurfaceId sid) {
    auto* app = new DirectMenuTestApp();
    app->surface_id = sid;
    app->writer.create(1u);
    const auto span = app->writer.finish(1u);
    app->frame.assign(span.begin(), span.end());
    active_instance = app;
    return reinterpret_cast<NveAppHandle>(app);
  }

  static void destroy(NveAppHandle handle) {
    auto* app = reinterpret_cast<DirectMenuTestApp*>(handle);
    if (active_instance == app) active_instance = nullptr;
    delete app;
  }

  static NveBufferSlice render(NveAppHandle handle, NveFrameId) {
    auto* app = reinterpret_cast<DirectMenuTestApp*>(handle);
    return NveBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch_events(NveAppHandle, NveEventBatch) { return 0u; }

  static void bind_direct_host(NveAppHandle handle, const NveDirectHostEnv* env) {
    auto* app = reinterpret_cast<DirectMenuTestApp*>(handle);
    if (env == nullptr) {
      app->bound = false;
      app->menu_ops = nullptr;
      return;
    }
    app->env = *env;
    app->bound = true;
    app->menu_ops = nullptr;
    if (env->get_host_ops != nullptr) {
      const void* raw = env->get_host_ops(env->env_ctx, NVE_MOD_DESKTOP_MENU_SERVICE_ID,
                                          NVE_MOD_DESKTOP_MENU_SCHEMA_HASH,
                                          sizeof(NveModDesktopMenuHostOps));
      app->menu_ops = static_cast<const NveModDesktopMenuHostOps*>(raw);
    }
  }

  static uint32_t dispatch_direct_completion(NveAppHandle, uint64_t, int32_t, const uint8_t*, size_t) {
    return 0u;
  }

  static uint32_t dispatch_direct_event(NveAppHandle handle, NveHostServiceId service_id, uint32_t event_id,
                                        uint32_t flags, const uint8_t* ptr, size_t len) {
    if (service_id != NVE_MOD_DESKTOP_MENU_SERVICE_ID) return 0u;
    auto* app = reinterpret_cast<DirectMenuTestApp*>(handle);
    CapturedDirectEvent ev{};
    ev.service_id = service_id;
    ev.event_id = event_id;
    ev.flags = flags;
    if (ptr != nullptr && len > 0u) ev.payload.assign(ptr, ptr + len);
    app->events.push_back(std::move(ev));
    return 1u;
  }

  static const void* get_interface(NveInterfaceId id) {
    static const NveSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events};
    static const NveDirectHostApi kDirect{&bind_direct_host, &dispatch_direct_completion,
                                          &dispatch_direct_event};
    if (id == NVE_IFACE_SURFACE) return &kSurface;
    if (id == NVE_IFACE_DIRECT_HOST) return &kDirect;
    return nullptr;
  }
};

DirectMenuTestApp* DirectMenuTestApp::active_instance = nullptr;

std::vector<uint8_t> encode_items(const std::vector<nve::hybrid::MenuItemSpec>& items) {
  nve::host::WireWriter w;
  w.put_u32(static_cast<uint32_t>(items.size()));
  for (const auto& item : items) item.encode_wire(w);
  CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

std::vector<uint8_t> encode_patch(const nve::hybrid::MenuItemPatch& patch) {
  nve::host::WireWriter w;
  patch.encode_wire(w);
  CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

std::vector<uint8_t> encode_tray(const nve::hybrid::TrayIconSpec& spec) {
  nve::host::WireWriter w;
  spec.encode_wire(w);
  CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

std::vector<uint8_t> encode_tray_patch(const nve::hybrid::TrayIconPatch& patch) {
  nve::host::WireWriter w;
  patch.encode_wire(w);
  CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

std::vector<uint8_t> encode_ctx(const nve::hybrid::ContextMenuRequest& req) {
  nve::host::WireWriter w;
  req.encode_wire(w);
  CHECK(w.ok());
  return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
}

void test_end_to_end_apple_desktop_menu() {
  using namespace nve::hybrid;
  using nve::desktop_menu::AppleDesktopMenuHost;

  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  CHECK(api != nullptr);

  auto session_opt = nve::host::RuntimeSession::create(
      api, nve::host::RuntimeSession::default_config(42u, 640.0f, 480.0f, 2.0f));
  CHECK(session_opt.has_value());
  nve::host::RuntimeSession& session = *session_opt;

  // Register AppleDesktopMenuHost in the runtime's DirectHostRegistry before attaching the app.
  AppleDesktopMenuHost host(session.direct_event_sink(), /*apply_to_nsapp=*/false);
  DesktopMenuHostRegistration reg(host);
  CHECK(reg.register_with(api->register_host_ops, api->unregister_host_ops) == NVE_MOD_OK);

  CHECK(session.attach_app_interface(&DirectMenuTestApp::get_interface) == NVE_RUNTIME_OK);
  bool changed = false;
  CHECK(session.tick(0.0f, &changed) == NVE_RUNTIME_OK);

  DirectMenuTestApp* app = DirectMenuTestApp::active_instance;
  CHECK(app != nullptr && app->bound && app->menu_ops != nullptr);
  const NveModDesktopMenuHostOps* ops = app->menu_ops;
  const NveSurfaceToken surface = app->env.surface;
  CHECK(surface.surface_id != 0u);
  host.set_target_surface(surface);

  // 0. Verify retained tray_availability_changed(true) arrived on initial tick.
  CHECK(app->events.size() == 1u);
  CHECK(app->events[0].event_id == NVE_MOD_DESKTOP_MENU_EVENT_TRAY_AVAILABILITY_CHANGED);
  CHECK((app->events[0].flags & NVE_DIRECT_EVENT_FLAG_RETAINED) != 0u);
  {
    nve::host::WireReader r(app->events[0].payload);
    CHECK(r.read_bool() == true);
    CHECK(r.require_end());
  }
  app->events.clear();

  // 1. Capabilities via Direct C-ABI (8-byte POD).
  NveHybridDesktopMenuCapabilities raw_caps{};
  CHECK(ops->capabilities(ops->host_ctx, surface, &raw_caps) == NVE_MOD_OK);
  CHECK(raw_caps.has_app_menu_bar);
  CHECK(!raw_caps.has_window_menu_bar);
  CHECK(raw_caps.has_native_context_menu);
  CHECK(raw_caps.has_system_tray);
  CHECK(raw_caps.has_tray_title);
  CHECK(raw_caps.has_tray_anchor_rect);
  CHECK(raw_caps.has_tray_split_clicks);

  // 2. Install real AppKit NSMenu with submenu, action, checkbox, radio group, separator, predefined,
  //    plus modifierless shortcuts (`F5` / `Escape`) verifying AppKit's default Command mask is cleared.
  std::vector<MenuItemSpec> items;
  items.push_back(MenuItemSpec{1u, 0u, MenuItemKind::Submenu, PredefinedMenuRole::None, "File", "", true, false, 0u});
  items.push_back(MenuItemSpec{10u, 1u, MenuItemKind::Action, PredefinedMenuRole::None, "New Task", "CmdOrCtrl+N", true, false, 0u});
  items.push_back(MenuItemSpec{11u, 1u, MenuItemKind::Checkbox, PredefinedMenuRole::None, "Show Panel", "CmdOrCtrl+Shift+S", true, false, 0u});
  items.push_back(MenuItemSpec{12u, 1u, MenuItemKind::Radio, PredefinedMenuRole::None, "Light", "", true, true, 1u});
  items.push_back(MenuItemSpec{13u, 1u, MenuItemKind::Radio, PredefinedMenuRole::None, "Dark", "", true, false, 1u});
  items.push_back(MenuItemSpec{14u, 1u, MenuItemKind::Separator, PredefinedMenuRole::None, "", "", true, false, 0u});
  items.push_back(MenuItemSpec{15u, 1u, MenuItemKind::Predefined, PredefinedMenuRole::Quit, "", "", true, false, 0u});
  items.push_back(MenuItemSpec{16u, 1u, MenuItemKind::Action, PredefinedMenuRole::None, "Reload", "F5", true, false, 0u});
  items.push_back(MenuItemSpec{17u, 1u, MenuItemKind::Action, PredefinedMenuRole::None, "Cancel", "Escape", true, false, 0u});

  const auto items_wire = encode_items(items);
  CHECK(ops->set_app_menu(ops->host_ctx, surface, items_wire.data(), items_wire.size()) == NVE_MOD_OK);
  CHECK(host.app_menu_handle() != nullptr);
  CHECK(host.item_title(10u) == "New Task");
  CHECK(host.item_enabled(10u));
  CHECK(!host.item_checked(11u));
  CHECK(host.item_checked(12u));
  CHECK(!host.item_checked(13u));

  // Verify real AppKit NSMenuItem shortcut binding (`Cmd+N`) and modifierless `F5`/`Escape` (mask == 0).
  NSMenuItem* newTaskItem = (__bridge NSMenuItem*)host.item_handle(10u);
  CHECK(newTaskItem != nil);
  CHECK([newTaskItem.keyEquivalent isEqualToString:@"n"]);
  CHECK((newTaskItem.keyEquivalentModifierMask & NSEventModifierFlagCommand) != 0);
  CHECK(!host.item_key_equivalent(16u).empty());
  CHECK(host.item_modifier_mask(16u) == 0ull);
  CHECK(!host.item_key_equivalent(17u).empty());
  CHECK(host.item_modifier_mask(17u) == 0ull);

  // 3. O(1) incremental updateItem mutates live NSMenuItem in place.
  MenuItemPatch patch{};
  patch.itemId = 10u;
  patch.label = "Create Task";
  patch.enabled = true;
  const auto patch_wire = encode_patch(patch);
  CHECK(ops->update_item(ops->host_ctx, surface, patch_wire.data(), patch_wire.size()) == NVE_MOD_OK);
  CHECK(host.item_title(10u) == "Create Task");

  // Missing item returns NVE_MOD_NOT_FOUND.
  MenuItemPatch missing{};
  missing.itemId = 9999u;
  missing.label = "Nope";
  const auto missing_wire = encode_patch(missing);
  CHECK(ops->update_item(ops->host_ctx, surface, missing_wire.data(), missing_wire.size()) == NVE_MOD_NOT_FOUND);

  // 4. Trigger real AppKit target-action -> DirectEventHub -> app->dispatch_direct_event on tick!
  CHECK(host.perform_item_action(10u));
  CHECK(host.perform_item_action(11u));
  CHECK(host.perform_item_action(13u));
  CHECK(host.item_checked(11u));   // checkbox toggled
  CHECK(!host.item_checked(12u));  // radio mutual exclusion
  CHECK(host.item_checked(13u));

  CHECK(session.tick(0.0f, &changed) == NVE_RUNTIME_OK);
  CHECK(app->events.size() == 3u);
  CHECK(app->events[0].service_id == NVE_MOD_DESKTOP_MENU_SERVICE_ID);
  CHECK(app->events[0].event_id == NVE_MOD_DESKTOP_MENU_EVENT_MENU_ACTION);
  {
    nve::host::WireReader r(app->events[0].payload);
    CHECK(r.read_u8() == static_cast<uint8_t>(MenuEventSource::AppMenuBar));
    CHECK(r.read_u32() == 0u);
    CHECK(r.read_u32() == 10u);
    CHECK(r.require_end());
  }
  {
    nve::host::WireReader r(app->events[2].payload);
    CHECK(r.read_u8() == static_cast<uint8_t>(MenuEventSource::AppMenuBar));
    CHECK(r.read_u32() == 0u);
    CHECK(r.read_u32() == 13u);
    CHECK(r.require_end());
  }

  // 5. setWindowMenu is honestly Unsupported on macOS.
  CHECK(ops->set_window_menu(ops->host_ctx, surface, 1u, items_wire.data(), items_wire.size()) == NVE_MOD_UNSUPPORTED);

  // 6. Real AppKit NSStatusItem v2:
  //    - Split clicks: menu_on_left_click == false with non-empty menu_items MUST keep `si.menu == nil`
  //      and wire `si.button.target`/`action` so left-click emits `TrayActivated` with real `TrayAnchorRect`!
  //    - Multi-frame 1x + 2x `icon_frames` builds a 2-rep 18x18 pt `NSImage`.
  //    - `title` sets `si.button.title` with `NSImageLeading`; `update_tray_icon` mutates in place.
  TrayIconSpec tray{};
  tray.trayId = 7u;
  tray.title = "42%";
  tray.tooltip = "NVE macOS Tray";
  tray.accessibleLabel = "NVE Status";
  tray.iconFrames = {
      TrayIconFrame{18u, 18u, 100u, std::vector<uint8_t>(18u * 18u * 4u, 0xFFu)},
      TrayIconFrame{36u, 36u, 200u, std::vector<uint8_t>(36u * 36u * 4u, 0xEEu)},
  };
  tray.isTemplate = true;
  tray.visible = true;
  tray.menuOnLeftClick = false;
  tray.menuItems = {
      MenuItemSpec{501u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, "Preferences", "", true, false, 0u},
  };
  const auto tray_wire = encode_tray(tray);
  CHECK(ops->set_tray_icon(ops->host_ctx, surface, tray_wire.data(), tray_wire.size()) == NVE_MOD_OK);
  CHECK(host.tray_item_handle(7u) != nullptr);
  {
    NSStatusItem* si = (__bridge NSStatusItem*)host.tray_item_handle(7u);
    CHECK(si != nil && si.button != nil);
    // Split-click invariant: statusItem.menu MUST be nil when menu_on_left_click == false!
    CHECK(si.menu == nil);
    CHECK(si.button.target != nil && si.button.action != NULL);
    CHECK(si.visible == YES);
    CHECK([si.button.title isEqualToString:@"42%"]);
    CHECK(si.button.imagePosition == NSImageLeading);
    CHECK(si.button.image != nil);
    CHECK(si.button.image.representations.count == 2u);
    CHECK(std::fabs(si.button.image.size.width - 18.0) < 0.05);
    CHECK(std::fabs(si.button.image.size.height - 18.0) < 0.05);
  }

  // get_tray_anchor_rect returns a live top-left logical screen rect when visible.
  NveHybridTrayAnchorRect live_anchor{};
  const int32_t anchor_rc = ops->get_tray_anchor_rect(ops->host_ctx, surface, 7u, &live_anchor);
  if (anchor_rc == NVE_MOD_OK) {
    CHECK(live_anchor.width > 0.0f && live_anchor.height > 0.0f);
    CHECK(live_anchor.scale_factor > 0.0f);
    CHECK(live_anchor.bar_edge == static_cast<uint8_t>(BarEdge::Top));
    CHECK(live_anchor.is_exact == 1u);
  } else {
    // Headless WindowServer without a menu bar returns OkNone cleanly.
    CHECK(anchor_rc == NVE_MOD_OK_NONE);
  }

  // Exercise real `[NveDmAppleTarget onTrayButton:]` directly (left-click with menu_on_left_click == false
  // and non-empty menu_items MUST emit TrayActivated(LeftClick) and NOT pop the menu).
  {
    NSStatusItem* si = (__bridge NSStatusItem*)host.tray_item_handle(7u);
    CHECK(si != nil && si.button != nil && si.button.target != nil && si.button.action != NULL);
    #pragma clang diagnostic push
    #pragma clang diagnostic ignored "-Warc-performSelector-leaks"
    [si.button.target performSelector:si.button.action withObject:si.button];
    #pragma clang diagnostic pop
  }
  CHECK(session.tick(0.0f, &changed) == NVE_RUNTIME_OK);
  CHECK(app->events.size() == 4u);
  CHECK(app->events[3].event_id == NVE_MOD_DESKTOP_MENU_EVENT_TRAY_ACTIVATED);
  {
    nve::host::WireReader r(app->events[3].payload);
    CHECK(r.read_u32() == 7u);
    CHECK(r.read_u8() == static_cast<uint8_t>(TrayTrigger::LeftClick));
    const auto ev_anchor = TrayAnchorRect::decode_wire(r);
    CHECK(r.ok() && r.require_end());
    CHECK(ev_anchor.scaleFactor > 0.0f);
    CHECK(ev_anchor.barEdge == BarEdge::Top);
  }

  // Exercise production `dispatchTrayButton:event:` with real synthetic NSEvents:
  // 1) Right-click with non-empty menu_items pops menu INSTEAD of emitting TrayActivated(RightClick).
  {
    NSEvent* rightEv = [NSEvent mouseEventWithType:NSEventTypeRightMouseUp
                                          location:NSMakePoint(10.0, 10.0)
                                     modifierFlags:0
                                         timestamp:0.0
                                      windowNumber:0
                                           context:nil
                                       eventNumber:1
                                        clickCount:1
                                          pressure:1.0];
    bool would_pop = false;
    CHECK(host.dispatch_tray_event_for_test(7u, (__bridge void*)rightEv, &would_pop));
    CHECK(would_pop);
    CHECK(session.tick(0.0f, &changed) == NVE_RUNTIME_OK);
    CHECK(app->events.size() == 4u);  // Zero TrayActivated double-emit!
  }
  // 2) Ctrl+LeftClick with non-empty menu_items also pops menu instead of emitting RightClick.
  {
    NSEvent* ctrlLeftEv = [NSEvent mouseEventWithType:NSEventTypeLeftMouseUp
                                             location:NSMakePoint(10.0, 10.0)
                                        modifierFlags:NSEventModifierFlagControl
                                            timestamp:0.0
                                         windowNumber:0
                                              context:nil
                                          eventNumber:2
                                           clickCount:1
                                             pressure:1.0];
    bool would_pop = false;
    CHECK(host.dispatch_tray_event_for_test(7u, (__bridge void*)ctrlLeftEv, &would_pop));
    CHECK(would_pop);
    CHECK(session.tick(0.0f, &changed) == NVE_RUNTIME_OK);
    CHECK(app->events.size() == 4u);
  }
  // 3) Double-click emits DoubleClick; OtherMouse button 2 emits MiddleClick; button 3 is ignored.
  {
    NSEvent* dblEv = [NSEvent mouseEventWithType:NSEventTypeLeftMouseUp
                                        location:NSMakePoint(10.0, 10.0)
                                   modifierFlags:0
                                       timestamp:0.0
                                    windowNumber:0
                                         context:nil
                                     eventNumber:3
                                      clickCount:2
                                        pressure:1.0];
    bool would_pop = true;
    CHECK(host.dispatch_tray_event_for_test(7u, (__bridge void*)dblEv, &would_pop));
    CHECK(!would_pop);
    CGEventRef cgMid = CGEventCreateMouseEvent(NULL, kCGEventOtherMouseUp, CGPointMake(10.0, 10.0), kCGMouseButtonCenter);
    CGEventSetIntegerValueField(cgMid, kCGMouseEventButtonNumber, 2);
    NSEvent* midEv = [NSEvent eventWithCGEvent:cgMid];
    CFRelease(cgMid);
    CHECK(host.dispatch_tray_event_for_test(7u, (__bridge void*)midEv, &would_pop));
    CHECK(!would_pop);

    CGEventRef cgBtn3 = CGEventCreateMouseEvent(NULL, kCGEventOtherMouseUp, CGPointMake(10.0, 10.0), kCGMouseButtonCenter);
    CGEventSetIntegerValueField(cgBtn3, kCGMouseEventButtonNumber, 3);
    NSEvent* btn3Ev = [NSEvent eventWithCGEvent:cgBtn3];
    CFRelease(cgBtn3);
    CHECK(!host.dispatch_tray_event_for_test(7u, (__bridge void*)btn3Ev, &would_pop));

    CHECK(session.tick(0.0f, &changed) == NVE_RUNTIME_OK);
    CHECK(app->events.size() == 6u);
    {
      nve::host::WireReader r(app->events[4].payload);
      CHECK(r.read_u32() == 7u);
      CHECK(r.read_u8() == static_cast<uint8_t>(TrayTrigger::DoubleClick));
    }
    {
      nve::host::WireReader r(app->events[5].payload);
      CHECK(r.read_u32() == 7u);
      CHECK(r.read_u8() == static_cast<uint8_t>(TrayTrigger::MiddleClick));
    }
  }

  // O(1) update_tray_icon mutates title, tooltip, and visible without rebuilding the tray,
  // while preserving custom accessibleLabel ("NVE Status").
  TrayIconPatch tp{};
  tp.trayId = 7u;
  tp.title = "99%";
  tp.tooltip = "Updated Tooltip";
  tp.visible = false;
  const auto tp_wire = encode_tray_patch(tp);
  CHECK(ops->update_tray_icon(ops->host_ctx, surface, tp_wire.data(), tp_wire.size()) == NVE_MOD_OK);
  {
    NSStatusItem* si = (__bridge NSStatusItem*)host.tray_item_handle(7u);
    CHECK(si != nil && si.button != nil);
    CHECK([si.button.title isEqualToString:@"99%"]);
    CHECK([si.button.toolTip isEqualToString:@"Updated Tooltip"]);
    CHECK([[si.button accessibilityLabel] isEqualToString:@"NVE Status"]);
    CHECK(si.visible == NO);
  }
  // Hidden tray MUST return NVE_MOD_OK_NONE from get_tray_anchor_rect.
  CHECK(ops->get_tray_anchor_rect(ops->host_ctx, surface, 7u, &live_anchor) == NVE_MOD_OK_NONE);

  // Unknown tray returns NVE_MOD_NOT_FOUND.
  CHECK(ops->get_tray_anchor_rect(ops->host_ctx, surface, 999u, &live_anchor) == NVE_MOD_NOT_FOUND);
  CHECK(ops->remove_tray_icon(ops->host_ctx, surface, 7u) == NVE_MOD_OK);
  CHECK(host.tray_item_handle(7u) == nullptr);
  CHECK(ops->remove_tray_icon(ops->host_ctx, surface, 7u) == NVE_MOD_NOT_FOUND);

  // 6a. Menu-less tray: right-click MUST emit TrayActivated(RightClick) (would_pop_menu == false),
  //     and updating tooltip without a custom accessible_label syncs accessibilityLabel.
  {
    TrayIconSpec menuless{};
    menuless.trayId = 8u;
    menuless.tooltip = "Initial Tip";
    menuless.visible = true;
    menuless.menuOnLeftClick = false;
    const auto ml_wire = encode_tray(menuless);
    CHECK(ops->set_tray_icon(ops->host_ctx, surface, ml_wire.data(), ml_wire.size()) == NVE_MOD_OK);
    NSEvent* rightEv = [NSEvent mouseEventWithType:NSEventTypeRightMouseUp
                                          location:NSMakePoint(10.0, 10.0)
                                     modifierFlags:0
                                         timestamp:0.0
                                      windowNumber:0
                                           context:nil
                                       eventNumber:4
                                        clickCount:1
                                          pressure:1.0];
    bool would_pop = true;
    CHECK(host.dispatch_tray_event_for_test(8u, (__bridge void*)rightEv, &would_pop));
    CHECK(!would_pop);
    CHECK(session.tick(0.0f, &changed) == NVE_RUNTIME_OK);
    CHECK(app->events.size() == 7u);
    {
      nve::host::WireReader r(app->events[6].payload);
      CHECK(r.read_u32() == 8u);
      CHECK(r.read_u8() == static_cast<uint8_t>(TrayTrigger::RightClick));
    }
    TrayIconPatch ml_patch{};
    ml_patch.trayId = 8u;
    ml_patch.tooltip = "Synced Tip";
    const auto ml_patch_wire = encode_tray_patch(ml_patch);
    CHECK(ops->update_tray_icon(ops->host_ctx, surface, ml_patch_wire.data(), ml_patch_wire.size()) == NVE_MOD_OK);
    NSStatusItem* si = (__bridge NSStatusItem*)host.tray_item_handle(8u);
    CHECK(si != nil && si.button != nil);
    CHECK([[si.button accessibilityLabel] isEqualToString:@"Synced Tip"]);
    CHECK(ops->remove_tray_icon(ops->host_ctx, surface, 8u) == NVE_MOD_OK);
  }

  // 6b. menu_on_left_click == true attaches si.menu directly and clears button.target/action.
  TrayIconSpec menu_tray{};
  menu_tray.trayId = 9u;
  menu_tray.tooltip = "Menu-On-Left Tray";
  menu_tray.iconFrames = {
      TrayIconFrame{36u, 36u, 200u, std::vector<uint8_t>(36u * 36u * 4u, 0xFFu)},
  };
  menu_tray.isTemplate = true;
  menu_tray.visible = true;
  menu_tray.menuOnLeftClick = true;
  menu_tray.menuItems = {
      MenuItemSpec{601u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, "Quit", "", true, false, 0u},
  };
  const auto menu_tray_wire = encode_tray(menu_tray);
  CHECK(ops->set_tray_icon(ops->host_ctx, surface, menu_tray_wire.data(), menu_tray_wire.size()) == NVE_MOD_OK);
  {
    NSStatusItem* si = (__bridge NSStatusItem*)host.tray_item_handle(9u);
    CHECK(si != nil && si.button != nil && si.button.image != nil);
    CHECK(si.menu != nil);
    CHECK(si.button.target == nil && si.button.action == NULL);
    CHECK(std::fabs(si.button.image.size.width - 18.0) < 0.05);
    CHECK(std::fabs(si.button.image.size.height - 18.0) < 0.05);
  }
  CHECK(!host.dispatch_tray_event_for_test(9u, nullptr, nullptr));
  CHECK(ops->remove_tray_icon(ops->host_ctx, surface, 9u) == NVE_MOD_OK);

  // 7. Adversarial inputs (zero id, orphan parent, embedded NUL, RGBA mismatch, >4 frames, NaN) fail closed.
  const auto bad_zero_wire = encode_items({MenuItemSpec{0u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, "Zero", "", true, false, 0u}});
  CHECK(ops->set_app_menu(ops->host_ctx, surface, bad_zero_wire.data(), bad_zero_wire.size()) == NVE_MOD_INVALID_ARG);
  const auto bad_orphan_wire = encode_items({MenuItemSpec{1u, 99u, MenuItemKind::Action, PredefinedMenuRole::None, "Orphan", "", true, false, 0u}});
  CHECK(ops->set_app_menu(ops->host_ctx, surface, bad_orphan_wire.data(), bad_orphan_wire.size()) == NVE_MOD_INVALID_ARG);
  const auto bad_nul_wire = encode_items({MenuItemSpec{1u, 0u, MenuItemKind::Action, PredefinedMenuRole::None, std::string("A\0B", 3u), "", true, false, 0u}});
  CHECK(ops->set_app_menu(ops->host_ctx, surface, bad_nul_wire.data(), bad_nul_wire.size()) == NVE_MOD_INVALID_ARG);

  TrayIconSpec bad_tray{};
  bad_tray.trayId = 8u;
  bad_tray.visible = true;
  bad_tray.iconFrames = {TrayIconFrame{4u, 4u, 100u, {1u, 2u, 3u}}};  // mismatch vs 4*4*4
  const auto bad_tray_wire = encode_tray(bad_tray);
  CHECK(ops->set_tray_icon(ops->host_ctx, surface, bad_tray_wire.data(), bad_tray_wire.size()) == NVE_MOD_INVALID_ARG);

  ContextMenuRequest bad_ctx{};
  bad_ctx.requestId = 1u;
  bad_ctx.surfaceId = 42u;
  bad_ctx.x = std::numeric_limits<float>::quiet_NaN();
  bad_ctx.y = 10.0f;
  const auto bad_ctx_wire = encode_ctx(bad_ctx);
  CHECK(ops->show_context_menu(ops->host_ctx, surface, bad_ctx_wire.data(), bad_ctx_wire.size()) == NVE_MOD_INVALID_ARG);

  // Existing menu survived all rejected adversarial calls intact.
  CHECK(host.item_title(10u) == "Create Task");

  // 7b. Repeated setAppMenu replacement cycles + queued context menu invalidated on shutdown (ASan UAF guard).
  for (int i = 0; i < 3; ++i) {
    CHECK(ops->set_app_menu(ops->host_ctx, surface, items_wire.data(), items_wire.size()) == NVE_MOD_OK);
  }
  ContextMenuRequest queued_ctx{};
  queued_ctx.requestId = 900u;
  queued_ctx.surfaceId = 42u;
  queued_ctx.x = 16.0f;
  queued_ctx.y = 16.0f;
  queued_ctx.items = {MenuItemSpec{1u, 0u, MenuItemKind::Predefined, PredefinedMenuRole::Copy, "", "", true, false, 0u}};
  const auto queued_ctx_wire = encode_ctx(queued_ctx);
  CHECK(ops->show_context_menu(ops->host_ctx, surface, queued_ctx_wire.data(), queued_ctx_wire.size()) == NVE_MOD_OK);

  // 8. Natural reverse-order teardown WITHOUT manual `attach_app_interface(nullptr)`:
  //    destroy session first so leases drop, then unregister & shutdown host before main queue drains!
  host.shutdown();
  session_opt.reset();
  reg.unregister();
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];

  // 9. Off-main-thread tray-only teardown regression (R2-P1-1):
  //    install ONLY a tray icon (no app menu), invoke shutdown() from a worker thread, and verify
  //    main-runloop cleanup removes the NSStatusItem cleanly without use-after-move or off-main AppKit release.
  {
    AppleDesktopMenuHost off_main_host({nullptr, nullptr}, /*apply_to_nsapp=*/false);
    TrayIconSpec t{};
    t.trayId = 77u;
    t.tooltip = "Off-Main Teardown Tray";
    t.visible = true;
    t.iconFrames = {
        TrayIconFrame{16u, 16u, 100u, std::vector<uint8_t>(16u * 16u * 4u, 0xEEu)},
    };
    t.isTemplate = true;
    off_main_host.setTrayIcon(NveSurfaceToken{0u, 0u}, t);
    CHECK(off_main_host.tray_item_handle(77u) != nullptr);

    std::thread worker([&] { off_main_host.shutdown(); });
    worker.join();
    CHECK(off_main_host.tray_item_handle(77u) == nullptr);
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
  }
}

void test_portable_c_helpers_and_coord_flip() {
  // 1. Deterministic Cocoa bottom-left -> NVE top-left screen coordinate flip math.
  {
    float x = 0.0f, y = 0.0f, w = 0.0f, h = 0.0f;
    // Primary 1440x900 display: status item at top menu bar (Cocoa y = 876, height = 24 -> NVE y = 0).
    nve::desktop_menu::AppleDesktopMenuHost::flip_screen_rect(
        1200.0, 876.0, 28.0, 24.0, 900.0, &x, &y, &w, &h);
    CHECK(std::fabs(x - 1200.0f) < 0.001f);
    CHECK(std::fabs(y - 0.0f) < 0.001f);
    CHECK(std::fabs(w - 28.0f) < 0.001f);
    CHECK(std::fabs(h - 24.0f) < 0.001f);

    // Secondary monitor positioned below primary (Cocoa y = -24, height = 24 -> NVE y = 900).
    nve::desktop_menu::AppleDesktopMenuHost::flip_screen_rect(
        300.0, -24.0, 22.0, 24.0, 900.0, &x, &y, &w, &h);
    CHECK(std::fabs(x - 300.0f) < 0.001f);
    CHECK(std::fabs(y - 900.0f) < 0.001f);
  }

  // 2. Linux DBusMenu `_` -> `__` escaping helper.
  {
    char* esc = nve_dm_c_escape_underscore_alloc("Open_File__Now", 14u);
    CHECK(esc != nullptr && std::string(esc) == "Open__File____Now");
    free(esc);
    char* empty = nve_dm_c_escape_underscore_alloc("", 0u);
    CHECK(empty != nullptr && std::string(empty).empty());
    free(empty);
  }

  // 3. Win32 NOTIFYICON_VERSION_4 single-fire message classification (no legacy double-fire).
  {
    CHECK(nve_dm_c_win_classify_tray_msg(1u, 0x0400u /* NIN_SELECT */) == NVE_DM_TRAY_LEFT_CLICK);
    CHECK(nve_dm_c_win_classify_tray_msg(1u, 0x0401u /* NIN_KEYSELECT */) == NVE_DM_TRAY_LEFT_CLICK);
    CHECK(nve_dm_c_win_classify_tray_msg(1u, 0x007Bu /* WM_CONTEXTMENU */) == NVE_DM_TRAY_RIGHT_CLICK);
    CHECK(nve_dm_c_win_classify_tray_msg(1u, 0x0203u /* WM_LBUTTONDBLCLK */) == NVE_DM_TRAY_DOUBLE_CLICK);
    CHECK(nve_dm_c_win_classify_tray_msg(1u, 0x0208u /* WM_MBUTTONUP */) == NVE_DM_TRAY_MIDDLE_CLICK);
    // Legacy WM_LBUTTONUP / WM_RBUTTONUP MUST be ignored under v4!
    CHECK(nve_dm_c_win_classify_tray_msg(1u, 0x0202u /* WM_LBUTTONUP */) == 0u);
    CHECK(nve_dm_c_win_classify_tray_msg(1u, 0x0205u /* WM_RBUTTONUP */) == 0u);
    // Legacy mode (v4_active == 0) handles legacy messages and ignores NIN_SELECT.
    CHECK(nve_dm_c_win_classify_tray_msg(0u, 0x0202u) == NVE_DM_TRAY_LEFT_CLICK);
    CHECK(nve_dm_c_win_classify_tray_msg(0u, 0x0205u) == NVE_DM_TRAY_RIGHT_CLICK);
    CHECK(nve_dm_c_win_classify_tray_msg(0u, 0x0400u) == 0u);
  }

  // 4. Per-thread active callback depth tracker (inline + heap overflow beyond 16 threads).
  {
    NveDmCCbTracker t{};
    for (uint64_t tid = 1u; tid <= 20u; ++tid) {
      nve_dm_c_cb_enter(&t, tid);
    }
    nve_dm_c_cb_enter(&t, 7u);  // nested re-entry on thread 7
    CHECK(t.in_flight == 21u);
    CHECK(nve_dm_c_cb_self_depth(&t, 7u) == 2u);
    CHECK(nve_dm_c_cb_self_depth(&t, 20u) == 1u);
    CHECK(nve_dm_c_cb_self_depth(&t, 99u) == 0u);
    nve_dm_c_cb_leave(&t, 7u);
    CHECK(nve_dm_c_cb_self_depth(&t, 7u) == 1u);
    for (uint64_t tid = 1u; tid <= 20u; ++tid) {
      nve_dm_c_cb_leave(&t, tid);
    }
    CHECK(t.in_flight == 0u);
    CHECK(t.slot_count == 0u);
    nve_dm_c_cb_tracker_destroy(&t);
  }

  // 5. C ingress validator rejects invalid kind/role and out-of-range non-zero scale_x100.
  {
    NveDmCItemView bad_kind{};
    bad_kind.id = 1u;
    bad_kind.kind = 0u;
    CHECK(nve_dm_c_validate_items(&bad_kind, 1u) == NVE_DM_INVALID_ARG);
    bad_kind.kind = 7u;
    CHECK(nve_dm_c_validate_items(&bad_kind, 1u) == NVE_DM_INVALID_ARG);
    bad_kind.kind = NVE_DM_KIND_ACTION;
    bad_kind.role = 16u;
    CHECK(nve_dm_c_validate_items(&bad_kind, 1u) == NVE_DM_INVALID_ARG);

    uint8_t px[16] = {0u};
    NveDmCTrayFrameView bad_scale{2u, 2u, 49u, px, sizeof(px)};
    CHECK(nve_dm_c_validate_tray_spec(1u, nullptr, 0u, nullptr, 0u, nullptr, 0u, &bad_scale, 1u, nullptr, 0u) ==
          NVE_DM_INVALID_ARG);
    bad_scale.scale_x100 = 1001u;
    CHECK(nve_dm_c_validate_tray_spec(1u, nullptr, 0u, nullptr, 0u, nullptr, 0u, &bad_scale, 1u, nullptr, 0u) ==
          NVE_DM_INVALID_ARG);
    bad_scale.scale_x100 = 200u;
    CHECK(nve_dm_c_validate_tray_spec(1u, nullptr, 0u, nullptr, 0u, nullptr, 0u, &bad_scale, 1u, nullptr, 0u) ==
          NVE_DM_OK);
  }
}

}  // namespace

int main() {
  @autoreleasepool {
    (void)[NSApplication sharedApplication];
    test_portable_c_helpers_and_coord_flip();
    test_end_to_end_apple_desktop_menu();
    std::puts("nve_macos_desktop_menu_test: ALL PASSED");
  }
  return 0;
}
