// C++20 DesktopMenuClient tests covering default ServiceRegistry, in-process provider,
// wire ServiceTransport with all 4 events (fan-out, RAII unsubscribe, bounded buffering,
// malformed resilience), and live libnv_runtime router transport + stress.

#include <nv/desktop_menu/DesktopMenuHybridSpec.generated.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/host/testing/runtime_loader.hpp>

#include <atomic>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <deque>
#include <functional>
#include <map>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <thread>
#include <vector>

namespace {

using nv::host::AsyncCallHandle;
using nv::host::DirectError;
using nv::host::EventSubscription;
using nv::host::Expected;
using nv::host::ServiceRegistry;
using nv::host::ServiceTransport;
using nv::host::Unexpected;
using nv::host::WireReader;
using nv::host::WireWriter;
using nv::hybrid::BarEdge;
using nv::hybrid::ContextMenuRequest;
using nv::hybrid::DesktopMenuCapabilities;
using nv::hybrid::DesktopMenuClient;
using nv::hybrid::DesktopMenuContextMenuClosedEvent;
using nv::hybrid::DesktopMenuHostRegistration;
using nv::hybrid::DesktopMenuMenuActionEvent;
using nv::hybrid::DesktopMenuProvider;
using nv::hybrid::DesktopMenuTrayActivatedEvent;
using nv::hybrid::DesktopMenuTrayAvailabilityChangedEvent;
using nv::hybrid::MenuEventSource;
using nv::hybrid::MenuItemKind;
using nv::hybrid::MenuItemPatch;
using nv::hybrid::MenuItemSpec;
using nv::hybrid::PredefinedMenuRole;
using nv::hybrid::TrayAnchorRect;
using nv::hybrid::TrayIconPatch;
using nv::hybrid::TrayIconSpec;
using nv::hybrid::TrayTrigger;

MenuItemSpec make_action(uint32_t id, uint32_t parent_id, std::string label, std::string accel = "") {
  MenuItemSpec s{};
  s.id = id;
  s.parentId = parent_id;
  s.kind = MenuItemKind::Action;
  s.role = PredefinedMenuRole::None;
  s.label = std::move(label);
  s.accelerator = std::move(accel);
  s.enabled = true;
  s.checked = false;
  s.radioGroup = 0u;
  return s;
}

MenuItemSpec make_submenu(uint32_t id, std::string label) {
  MenuItemSpec s{};
  s.id = id;
  s.parentId = 0u;
  s.kind = MenuItemKind::Submenu;
  s.role = PredefinedMenuRole::None;
  s.label = std::move(label);
  s.enabled = true;
  return s;
}

class MemoryDesktopMenuProvider final : public DesktopMenuProvider {
 public:
  std::vector<MenuItemSpec> app_menu;
  std::map<uint32_t, std::vector<MenuItemSpec>> window_menus;
  std::map<uint32_t, TrayIconSpec> trays;
  std::optional<ContextMenuRequest> last_context;

  DesktopMenuCapabilities capabilities(NvSurfaceToken) override {
    DesktopMenuCapabilities c{};
    c.hasAppMenuBar = true;
    c.hasWindowMenuBar = true;
    c.hasNativeContextMenu = true;
    c.hasSystemTray = true;
    c.hasTrayTitle = true;
    c.hasTrayAnchorRect = true;
    c.hasTraySplitClicks = true;
    return c;
  }

  void setAppMenu(NvSurfaceToken, const std::vector<MenuItemSpec>& items) override {
    app_menu = items;
  }

  void setWindowMenu(NvSurfaceToken, uint32_t surface_id, const std::vector<MenuItemSpec>& items) override {
    window_menus[surface_id] = items;
  }

  void updateItem(NvSurfaceToken, const MenuItemPatch& patch) override {
    for (auto& item : app_menu) {
      if (item.id == patch.itemId) {
        if (patch.label) item.label = *patch.label;
        if (patch.enabled) item.enabled = *patch.enabled;
        if (patch.checked) item.checked = *patch.checked;
        return;
      }
    }
    throw DirectError(NV_MOD_INVALID_ARG, "unknown item");
  }

  void showContextMenu(NvSurfaceToken, const ContextMenuRequest& req) override {
    if (req.requestId == 0u) throw DirectError(NV_MOD_INVALID_ARG, "zero request_id");
    last_context = req;
  }

  void setTrayIcon(NvSurfaceToken, const TrayIconSpec& spec) override {
    if (spec.trayId == 0u) throw DirectError(NV_MOD_INVALID_ARG, "zero tray_id");
    trays[spec.trayId] = spec;
  }

  void updateTrayIcon(NvSurfaceToken, const TrayIconPatch& patch) override {
    auto it = trays.find(patch.trayId);
    if (it == trays.end()) throw DirectError(NV_MOD_INVALID_ARG, "unknown tray");
    if (patch.title) it->second.title = *patch.title;
    if (patch.tooltip) it->second.tooltip = *patch.tooltip;
    if (patch.visible) it->second.visible = *patch.visible;
  }

  void removeTrayIcon(NvSurfaceToken, uint32_t tray_id) override {
    trays.erase(tray_id);
  }

  std::optional<TrayAnchorRect> getTrayAnchorRect(NvSurfaceToken, uint32_t tray_id) override {
    if (!trays.contains(tray_id)) return std::nullopt;
    TrayAnchorRect r{};
    r.x = 1200.0f;
    r.y = 0.0f;
    r.width = 24.0f;
    r.height = 24.0f;
    r.scaleFactor = 2.0f;
    r.displayId = 1u;
    r.barEdge = BarEdge::Top;
    r.isExact = true;
    return r;
  }
};

class WireDesktopMenuTransport final : public ServiceTransport {
 public:
  MemoryDesktopMenuProvider backend;
  std::mutex mu;
  uint64_t next_sub_id = 1u;
  std::map<uint64_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>> subs;

  size_t subscriber_count() {
    std::lock_guard<std::mutex> g(mu);
    return subs.size();
  }

  void emit_raw(uint32_t event_id, std::span<const uint8_t> payload) {
    std::vector<std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>> copy;
    {
      std::lock_guard<std::mutex> g(mu);
      for (const auto& [_, fn] : subs) copy.push_back(fn);
    }
    for (const auto& fn : copy) fn(event_id, 0u, payload);
  }

  void emit_menu_action(MenuEventSource src, uint32_t sid, uint32_t item_id) {
    WireWriter w;
    DesktopMenuMenuActionEvent{src, sid, item_id}.encode_wire(w);
    emit_raw(NV_MOD_DESKTOP_MENU_EVENT_MENU_ACTION, w.bytes());
  }

  void emit_context_closed(uint64_t req_id) {
    WireWriter w;
    DesktopMenuContextMenuClosedEvent{req_id}.encode_wire(w);
    emit_raw(NV_MOD_DESKTOP_MENU_EVENT_CONTEXT_MENU_CLOSED, w.bytes());
  }

  void emit_tray_activated(uint32_t tray_id, TrayTrigger trig) {
    TrayAnchorRect r{};
    r.x = 1180.0f;
    r.width = 24.0f;
    r.height = 24.0f;
    r.scaleFactor = 2.0f;
    r.displayId = 1u;
    r.barEdge = BarEdge::Top;
    r.isExact = true;
    WireWriter w;
    DesktopMenuTrayActivatedEvent{tray_id, trig, r}.encode_wire(w);
    emit_raw(NV_MOD_DESKTOP_MENU_EVENT_TRAY_ACTIVATED, w.bytes());
  }

  void emit_tray_availability(bool avail) {
    WireWriter w;
    DesktopMenuTrayAvailabilityChangedEvent{avail}.encode_wire(w);
    emit_raw(NV_MOD_DESKTOP_MENU_EVENT_TRAY_AVAILABILITY_CHANGED, w.bytes());
  }

  Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id,
      uint32_t method_id,
      std::span<const uint8_t> request) override {
    if (service_id != DesktopMenuClient::kServiceId) {
      return Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "wrong service"));
    }
    try {
      const NvSurfaceToken surf{0u, 0u};
      WireWriter w;
      switch (method_id) {
        case NV_MOD_DESKTOP_MENU_METHOD_CAPABILITIES:
          backend.capabilities(surf).encode_wire(w);
          return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
        case NV_MOD_DESKTOP_MENU_METHOD_SET_TRAY_ICON: {
          WireReader r(request);
          const auto spec = TrayIconSpec::decode_wire(r);
          if (!r.require_end()) return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad"));
          backend.setTrayIcon(surf, spec);
          return std::vector<uint8_t>{};
        }
        case NV_MOD_DESKTOP_MENU_METHOD_GET_TRAY_ANCHOR_RECT: {
          WireReader r(request);
          const uint32_t tray_id = r.read_u32();
          if (!r.require_end()) return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad"));
          const auto rect = backend.getTrayAnchorRect(surf, tray_id);
          if (rect.has_value()) {
            w.put_bool(true);
            rect->encode_wire(w);
          } else {
            w.put_bool(false);
          }
          return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
        }
        default:
          return Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unhandled method"));
      }
    } catch (const DirectError& e) {
      return Unexpected<DirectError>(e);
    }
  }

  AsyncCallHandle invoke_async(
      uint32_t, uint32_t, std::span<const uint8_t>,
      std::function<void(Expected<std::vector<uint8_t>, DirectError>)> on_done) override {
    if (on_done) on_done(Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "no async")));
    return {};
  }

  EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> on_event) override {
    if (service_id != DesktopMenuClient::kServiceId) return {};
    uint64_t id = 0u;
    {
      std::lock_guard<std::mutex> g(mu);
      id = next_sub_id++;
      subs[id] = std::move(on_event);
    }
    return EventSubscription([this, id]() {
      std::lock_guard<std::mutex> g(mu);
      subs.erase(id);
    });
  }
};

void test_in_process_and_default_registry() {
  ServiceRegistry::clear();
  auto provider = std::make_shared<MemoryDesktopMenuProvider>();
  DesktopMenuClient::register_provider(provider);

  DesktopMenuClient client;
  const auto caps = client.capabilities().value();
  assert(caps.hasAppMenuBar && caps.hasSystemTray && caps.hasNativeContextMenu);

  std::vector<MenuItemSpec> items{
      make_submenu(1u, "File"),
      make_action(10u, 1u, "Save", "CmdOrCtrl+S"),
  };
  assert(client.set_app_menu(items).has_value());
  assert(client.set_window_menu(1u, items).has_value());

  MenuItemPatch patch{};
  patch.itemId = 10u;
  patch.label = "Save*";
  patch.enabled = false;
  assert(client.update_item(patch).has_value());
  assert(provider->app_menu[1].label == "Save*");
  assert(!provider->app_menu[1].enabled);

  ContextMenuRequest ctx{};
  ctx.requestId = 7u;
  ctx.surfaceId = 1u;
  ctx.x = 120.0f;
  ctx.y = 48.0f;
  ctx.items = {make_action(20u, 0u, "Copy", "CmdOrCtrl+C")};
  assert(client.show_context_menu(ctx).has_value());
  assert(provider->last_context.has_value() && provider->last_context->requestId == 7u);

  TrayIconSpec tray{};
  tray.trayId = 1u;
  tray.title = "NV";
  tray.tooltip = "NativeView";
  tray.accessibleLabel = "NativeView";
  tray.visible = true;
  assert(client.set_tray_icon(tray).has_value());
  TrayIconPatch tpatch{};
  tpatch.trayId = 1u;
  tpatch.title = "NV (3)";
  assert(client.update_tray_icon(tpatch).has_value());
  assert(provider->trays.at(1u).title == "NV (3)");

  auto rect = client.get_tray_anchor_rect(1u).value();
  assert(rect.has_value() && rect->barEdge == BarEdge::Top && rect->isExact);
  assert(client.remove_tray_icon(1u).has_value());
  assert(!client.get_tray_anchor_rect(1u).value().has_value());

  ServiceRegistry::clear();
}

void test_wire_transport_and_events() {
  auto tx = std::make_shared<WireDesktopMenuTransport>();
  DesktopMenuClient client(tx);

  TrayIconSpec tray{};
  tray.trayId = 2u;
  tray.title = "Status";
  tray.visible = true;
  assert(client.set_tray_icon(tray).has_value());
  assert(client.get_tray_anchor_rect(2u).value().has_value());
  assert(!client.get_tray_anchor_rect(99u).value().has_value());

  std::vector<uint32_t> actions_a;
  std::vector<uint32_t> actions_b;
  std::vector<uint64_t> closed_ids;
  std::vector<TrayTrigger> triggers;
  std::vector<bool> availabilities;

  auto sub_a = client.on_menu_action([&](const DesktopMenuMenuActionEvent& e) {
    actions_a.push_back(e.itemId);
  }).value();
  {
    auto sub_b = client.on_menu_action([&](const DesktopMenuMenuActionEvent& e) {
      actions_b.push_back(e.itemId);
    }).value();
    auto sub_closed = client.on_context_menu_closed([&](const DesktopMenuContextMenuClosedEvent& e) {
      closed_ids.push_back(e.requestId);
    }).value();
    auto sub_tray = client.on_tray_activated([&](const DesktopMenuTrayActivatedEvent& e) {
      triggers.push_back(e.trigger);
    }).value();
    auto sub_avail = client.on_tray_availability_changed([&](const DesktopMenuTrayAvailabilityChangedEvent& e) {
      availabilities.push_back(e.available);
    }).value();
    assert(tx->subscriber_count() == 5u);

    const std::vector<uint8_t> malformed{0xFFu, 0x01u};
    tx->emit_raw(NV_MOD_DESKTOP_MENU_EVENT_MENU_ACTION, malformed);
    tx->emit_menu_action(MenuEventSource::AppMenuBar, 1u, 10u);
    tx->emit_context_closed(7u);
    tx->emit_tray_activated(2u, TrayTrigger::LeftClick);
    tx->emit_tray_availability(true);
  }
  assert(tx->subscriber_count() == 1u);
  tx->emit_menu_action(MenuEventSource::TrayMenu, 0u, 11u);
  assert(actions_a.size() == 2u && actions_a[0] == 10u && actions_a[1] == 11u);
  assert(actions_b.size() == 1u && actions_b[0] == 10u);
  assert(closed_ids.size() == 1u && closed_ids[0] == 7u);
  assert(triggers.size() == 1u && triggers[0] == TrayTrigger::LeftClick);
  assert(availabilities.size() == 1u && availabilities[0]);
  sub_a.reset();
  assert(tx->subscriber_count() == 0u);

  // Bounded ring buffer drop-oldest under burst.
  std::deque<uint32_t> ring;
  size_t dropped = 0u;
  auto ring_sub = client.on_menu_action([&](const DesktopMenuMenuActionEvent& e) {
    if (ring.size() >= 2u) {
      ring.pop_front();
      ++dropped;
    }
    ring.push_back(e.itemId);
  }).value();
  for (uint32_t i = 1u; i <= 6u; ++i) {
    tx->emit_menu_action(MenuEventSource::ContextMenu, 1u, i);
  }
  assert(dropped == 4u && ring.size() == 2u && ring[0] == 5u && ring[1] == 6u);
  ring_sub.reset();
}

void test_live_runtime_router() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value() && "NV_RUNTIME_LIB must point to libnv_runtime");
  auto session = rt->create_session();
  assert(session.has_value());

  MemoryDesktopMenuProvider provider;
  DesktopMenuHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModDesktopMenuHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != DesktopMenuClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = DesktopMenuHostRegistration::wire_to_direct_desktop_menu(
        ctx, {0u, 0u}, request_id, method_id, req.ptr, req.len, on_done, &reply);
    if (rc < 0) return rc;
    if (reply.status < 0) return reply.status;
    if (out_len != nullptr) *out_len = reply.bytes.size();
    if (reply.bytes.size() > out_cap) return NV_HOST_BUFFER_TOO_SMALL;
    if (!reply.bytes.empty() && out_buf != nullptr) {
      std::memcpy(out_buf, reply.bytes.data(), reply.bytes.size());
    }
    return NV_HOST_OK;
  };
  assert(session->set_host_callbacks(&hcb) == NV_RUNTIME_OK);

  auto tx = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  DesktopMenuClient client(tx);

  assert(client.capabilities().value().hasAppMenuBar);
  TrayIconSpec tray{};
  tray.trayId = 5u;
  tray.title = "Live";
  tray.visible = true;
  assert(client.set_tray_icon(tray).has_value());
  assert(client.get_tray_anchor_rect(5u).value().has_value());

  const NvDirectEventSink sink{nullptr, rt->api()->direct_event_emit};
  std::vector<bool> avail_seen;
  auto avail_sub = client.on_tray_availability_changed([&](const DesktopMenuTrayAvailabilityChangedEvent& e) {
    avail_seen.push_back(e.available);
  }).value();
  assert(DesktopMenuHostRegistration::pushTrayAvailabilityChanged(sink, {0u, 0u}, true) >= 0);
  assert(avail_seen.size() == 1u && avail_seen[0]);
  avail_sub.reset();

  // Concurrent subscribe/unsubscribe + emit stress on live RuntimeRouterTransport.
  {
    std::atomic<bool> stop{false};
    std::atomic<size_t> hits{0u};
    std::vector<std::thread> workers;
    for (int t = 0; t < 4; ++t) {
      workers.emplace_back([&]() {
        for (int i = 0; i < 60; ++i) {
          auto s = client.on_menu_action([&](const DesktopMenuMenuActionEvent&) {
            hits.fetch_add(1u, std::memory_order_relaxed);
          }).value();
          std::this_thread::yield();
          s.reset();
        }
      });
    }
    std::thread emitter([&]() {
      while (!stop.load(std::memory_order_relaxed)) {
        (void)DesktopMenuHostRegistration::pushMenuAction(
            sink, {0u, 0u}, MenuEventSource::AppMenuBar, 1u, 10u);
      }
    });
    for (auto& w : workers) w.join();
    stop.store(true, std::memory_order_relaxed);
    emitter.join();
    assert(hits.load(std::memory_order_relaxed) > 0u);
  }

  assert(client.remove_tray_icon(5u).has_value());
  tx.reset();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_default_registry();
  test_wire_transport_and_events();
  test_live_runtime_router();
  std::printf("desktop-menu C++ DesktopMenuClient tests passed\n");
  return 0;
}
