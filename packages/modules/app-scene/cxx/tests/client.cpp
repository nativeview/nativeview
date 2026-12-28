// C++20 AppSceneClient tests covering default ServiceRegistry, in-process provider,
// wire ServiceTransport with all 5 events (fan-out, RAII unsubscribe, bounded buffering,
// malformed resilience), and live libnv_runtime router transport + stress.

#include <nv/app_scene/AppSceneHybridSpec.generated.hpp>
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
using nv::hybrid::AppPresence;
using nv::hybrid::AppSceneCapabilities;
using nv::hybrid::AppSceneClient;
using nv::hybrid::AppSceneDisplaysChangedEvent;
using nv::hybrid::AppSceneHostRegistration;
using nv::hybrid::AppScenePresenceChangedEvent;
using nv::hybrid::AppSceneProvider;
using nv::hybrid::AppSceneSurfaceBoundsChangedEvent;
using nv::hybrid::AppSceneSurfaceLifecycleEvent;
using nv::hybrid::AppSceneSurfaceStateChangedEvent;
using nv::hybrid::DismissPolicy;
using nv::hybrid::DisplayInfo;
using nv::hybrid::FlyoutAnchorKind;
using nv::hybrid::FlyoutChrome;
using nv::hybrid::FlyoutEdge;
using nv::hybrid::FlyoutReanchorSpec;
using nv::hybrid::FlyoutSizing;
using nv::hybrid::SceneState;
using nv::hybrid::ScreenRect;
using nv::hybrid::SurfaceBoundsUpdate;
using nv::hybrid::SurfaceLifecycleKind;
using nv::hybrid::SurfaceMaterial;
using nv::hybrid::SurfaceOpenSpec;
using nv::hybrid::SurfaceRole;

SurfaceOpenSpec make_spec(std::string key, std::string title, bool singleton = true) {
  SurfaceOpenSpec s{};
  s.surfaceKey = std::move(key);
  s.singleton = singleton;
  s.role = SurfaceRole::Secondary;
  s.title = std::move(title);
  s.initialBounds = ScreenRect{100.0f, 80.0f, 480.0f, 320.0f};
  s.flags = 0x3u;
  s.anchorKind = FlyoutAnchorKind::None;
  s.preferredEdge = FlyoutEdge::Auto;
  s.chrome = FlyoutChrome::FloatingPanel;
  s.sizing = FlyoutSizing::Fixed;
  s.dismiss = DismissPolicy::Manual;
  s.material = SurfaceMaterial::Opaque;
  return s;
}

class MemoryAppSceneProvider final : public AppSceneProvider {
 public:
  uint32_t next_id = 1u;
  AppPresence presence = AppPresence::Standard;
  std::optional<std::string> badge;
  std::map<uint32_t, SurfaceOpenSpec> surfaces;
  std::map<uint32_t, SceneState> states;
  std::map<std::string, uint32_t> singletons;

  AppSceneCapabilities capabilities(NvSurfaceToken) override {
    AppSceneCapabilities c{};
    c.supportsMultiSurface = true;
    c.supportsAccessoryMode = true;
    c.supportsAnchoredFlyout = true;
    c.supportsSheet = true;
    c.supportsAppBadge = true;
    return c;
  }

  void setAppPresence(NvSurfaceToken, AppPresence p) override { presence = p; }
  void setAppBadge(NvSurfaceToken, const std::optional<std::string>& label) override { badge = label; }
  nv::hybrid::AppProgress progress;
  void setAppProgress(NvSurfaceToken, const nv::hybrid::AppProgress& p) override { progress = p; }
  void requestAppQuit(NvSurfaceToken) override {}

  uint32_t openSurface(NvSurfaceToken, const SurfaceOpenSpec& spec) override {
    if (spec.surfaceKey.empty()) throw DirectError(NV_MOD_INVALID_ARG, "empty key");
    if (spec.singleton) {
      auto it = singletons.find(spec.surfaceKey);
      if (it != singletons.end()) return it->second;
    }
    const uint32_t id = next_id++;
    surfaces[id] = spec;
    states[id] = SceneState::Normal;
    if (spec.singleton) singletons[spec.surfaceKey] = id;
    return id;
  }

  std::optional<uint32_t> toggleSurface(NvSurfaceToken surf, const SurfaceOpenSpec& spec) override {
    auto it = singletons.find(spec.surfaceKey);
    if (it != singletons.end()) {
      const uint32_t id = it->second;
      closeSurface(surf, id, true);
      return std::nullopt;
    }
    SurfaceOpenSpec copy = spec;
    copy.singleton = true;
    return openSurface(surf, copy);
  }

  void closeSurface(NvSurfaceToken, uint32_t sid, bool force) override {
    auto it = surfaces.find(sid);
    if (it == surfaces.end()) throw DirectError(NV_MOD_INVALID_ARG, "unknown surface");
    if (force) {
      singletons.erase(it->second.surfaceKey);
      surfaces.erase(it);
      states.erase(sid);
    }
  }

  void focusSurface(NvSurfaceToken, uint32_t sid) override {
    if (!surfaces.contains(sid)) throw DirectError(NV_MOD_INVALID_ARG, "unknown surface");
  }

  void setSurfaceTitle(NvSurfaceToken, uint32_t sid, std::string_view title) override {
    auto it = surfaces.find(sid);
    if (it == surfaces.end()) throw DirectError(NV_MOD_INVALID_ARG, "unknown surface");
    it->second.title = std::string(title);
  }

  void setSurfaceBounds(NvSurfaceToken, uint32_t sid, const ScreenRect& bounds) override {
    auto it = surfaces.find(sid);
    if (it == surfaces.end()) throw DirectError(NV_MOD_INVALID_ARG, "unknown surface");
    it->second.initialBounds = bounds;
  }

  void setSurfaceState(NvSurfaceToken, uint32_t sid, SceneState state) override {
    if (!surfaces.contains(sid)) throw DirectError(NV_MOD_INVALID_ARG, "unknown surface");
    states[sid] = state;
  }

  void reanchorFlyout(NvSurfaceToken, const FlyoutReanchorSpec& spec) override {
    if (spec.anchorKind == FlyoutAnchorKind::None) {
      throw DirectError(NV_MOD_INVALID_ARG, "none anchor");
    }
  }

  void respondCloseRequest(NvSurfaceToken surf, uint32_t sid, bool allow) override {
    if (allow) closeSurface(surf, sid, true);
  }

  std::vector<DisplayInfo> listDisplays(NvSurfaceToken) override {
    DisplayInfo d{};
    d.displayId = 1u;
    d.boundsWidth = 1920.0f;
    d.boundsHeight = 1080.0f;
    d.workWidth = 1920.0f;
    d.workHeight = 1055.0f;
    d.scaleFactor = 2.0f;
    d.isPrimary = true;
    return {d};
  }
};

class WireAppSceneTransport final : public ServiceTransport {
 public:
  MemoryAppSceneProvider backend;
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

  void emit_lifecycle(uint32_t sid, SurfaceLifecycleKind kind) {
    WireWriter w;
    w.put_u32(sid);
    w.put_u8(static_cast<uint8_t>(kind));
    emit_raw(NV_MOD_APP_SCENE_EVENT_SURFACE_LIFECYCLE, w.bytes());
  }

  void emit_bounds(const SurfaceBoundsUpdate& upd) {
    WireWriter w;
    upd.encode_wire(w);
    emit_raw(NV_MOD_APP_SCENE_EVENT_SURFACE_BOUNDS_CHANGED, w.bytes());
  }

  void emit_state(uint32_t sid, SceneState state) {
    WireWriter w;
    w.put_u32(sid);
    w.put_u8(static_cast<uint8_t>(state));
    emit_raw(NV_MOD_APP_SCENE_EVENT_SURFACE_STATE_CHANGED, w.bytes());
  }

  void emit_displays(const std::vector<DisplayInfo>& list) {
    WireWriter w;
    w.put_len(list.size());
    for (const auto& d : list) d.encode_wire(w);
    emit_raw(NV_MOD_APP_SCENE_EVENT_DISPLAYS_CHANGED, w.bytes());
  }

  void emit_presence(AppPresence p) {
    WireWriter w;
    w.put_u8(static_cast<uint8_t>(p));
    emit_raw(NV_MOD_APP_SCENE_EVENT_PRESENCE_CHANGED, w.bytes());
  }

  Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id,
      uint32_t method_id,
      std::span<const uint8_t> request) override {
    if (service_id != AppSceneClient::kServiceId) {
      return Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "wrong service"));
    }
    try {
      const NvSurfaceToken surf{0u, 0u};
      WireWriter w;
      switch (method_id) {
        case NV_MOD_APP_SCENE_METHOD_CAPABILITIES:
          backend.capabilities(surf).encode_wire(w);
          return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
        case NV_MOD_APP_SCENE_METHOD_OPEN_SURFACE: {
          WireReader r(request);
          const auto spec = SurfaceOpenSpec::decode_wire(r);
          if (!r.require_end()) return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad"));
          w.put_u32(backend.openSurface(surf, spec));
          return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
        }
        case NV_MOD_APP_SCENE_METHOD_CLOSE_SURFACE: {
          WireReader r(request);
          const uint32_t sid = r.read_u32();
          const bool force = r.read_bool();
          if (!r.require_end()) return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad"));
          backend.closeSurface(surf, sid, force);
          return std::vector<uint8_t>{};
        }
        case NV_MOD_APP_SCENE_METHOD_LIST_DISPLAYS: {
          const auto list = backend.listDisplays(surf);
          w.put_len(list.size());
          for (const auto& d : list) d.encode_wire(w);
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
    if (service_id != AppSceneClient::kServiceId) return {};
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
  auto provider = std::make_shared<MemoryAppSceneProvider>();
  AppSceneClient::register_provider(provider);

  AppSceneClient client;
  assert(client.capabilities().value().supportsMultiSurface);
  assert(client.list_displays().value().size() == 1u);

  assert(client.set_app_presence(AppPresence::Accessory).has_value());
  assert(provider->presence == AppPresence::Accessory);
  assert(client.set_app_badge("5").has_value());
  assert(provider->badge == "5");
  using Progress = nv::hybrid::AppProgress;
  assert(client.set_app_progress(Progress::Warning{42}).has_value());
  assert(provider->progress == Progress(Progress::Warning{42}));
  assert(client.set_app_progress(Progress::Clear{}).has_value());
  assert(provider->progress == Progress(Progress::Clear{}));

  const uint32_t sid = client.open_surface(make_spec("settings", "Settings")).value();
  assert(sid > 0u);
  assert(client.set_surface_title(sid, "Preferences").has_value());
  assert(provider->surfaces.at(sid).title == "Preferences");
  assert(client.set_surface_state(sid, SceneState::Maximized).has_value());
  assert(provider->states.at(sid) == SceneState::Maximized);

  // Toggle closes existing singleton and returns nullopt.
  auto toggled_off = client.toggle_surface(make_spec("settings", "Settings")).value();
  assert(!toggled_off.has_value());
  // Toggle again re-opens.
  auto toggled_on = client.toggle_surface(make_spec("settings", "Settings")).value();
  assert(toggled_on.has_value());
  assert(client.close_surface(*toggled_on, true).has_value());

  ServiceRegistry::clear();
}

void test_wire_transport_and_events() {
  auto tx = std::make_shared<WireAppSceneTransport>();
  AppSceneClient client(tx);

  const uint32_t sid = client.open_surface(make_spec("inspector", "Inspector")).value();
  assert(sid == 1u);

  std::vector<SurfaceLifecycleKind> life_a;
  std::vector<SurfaceLifecycleKind> life_b;
  std::vector<float> widths;
  std::vector<SceneState> states;
  std::vector<size_t> display_counts;
  std::vector<AppPresence> presences;

  auto sub_a = client.on_surface_lifecycle([&](const AppSceneSurfaceLifecycleEvent& e) {
    life_a.push_back(e.kind);
  }).value();
  {
    auto sub_b = client.on_surface_lifecycle([&](const AppSceneSurfaceLifecycleEvent& e) {
      life_b.push_back(e.kind);
    }).value();
    auto sub_bounds = client.on_surface_bounds_changed([&](const AppSceneSurfaceBoundsChangedEvent& e) {
      widths.push_back(e.update.width);
    }).value();
    auto sub_state = client.on_surface_state_changed([&](const AppSceneSurfaceStateChangedEvent& e) {
      states.push_back(e.state);
    }).value();
    auto sub_disp = client.on_displays_changed([&](const AppSceneDisplaysChangedEvent& e) {
      display_counts.push_back(e.displays.size());
    }).value();
    auto sub_pres = client.on_presence_changed([&](const AppScenePresenceChangedEvent& e) {
      presences.push_back(e.presence);
    }).value();
    assert(tx->subscriber_count() == 6u);

    const std::vector<uint8_t> malformed{0xFFu, 0x01u};
    tx->emit_raw(NV_MOD_APP_SCENE_EVENT_SURFACE_LIFECYCLE, malformed);
    tx->emit_lifecycle(sid, SurfaceLifecycleKind::Opened);
    tx->emit_bounds(SurfaceBoundsUpdate{sid, 10.0f, 20.0f, 640.0f, 480.0f, 2.0f});
    tx->emit_state(sid, SceneState::Fullscreen);
    tx->emit_displays(tx->backend.listDisplays({0u, 0u}));
    tx->emit_presence(AppPresence::Adaptive);
  }
  assert(tx->subscriber_count() == 1u);
  tx->emit_lifecycle(sid, SurfaceLifecycleKind::Closed);
  assert(life_a.size() == 2u && life_b.size() == 1u);
  assert(widths.size() == 1u && widths[0] == 640.0f);
  assert(states.size() == 1u && states[0] == SceneState::Fullscreen);
  assert(display_counts.size() == 1u && display_counts[0] == 1u);
  assert(presences.size() == 1u && presences[0] == AppPresence::Adaptive);
  sub_a.reset();
  assert(tx->subscriber_count() == 0u);

  // Bounded ring buffer drop-oldest under burst.
  std::deque<uint32_t> ring;
  size_t dropped = 0u;
  auto ring_sub = client.on_surface_lifecycle([&](const AppSceneSurfaceLifecycleEvent& e) {
    if (ring.size() >= 2u) {
      ring.pop_front();
      ++dropped;
    }
    ring.push_back(e.surfaceId);
  }).value();
  for (uint32_t i = 1u; i <= 6u; ++i) tx->emit_lifecycle(i, SurfaceLifecycleKind::Focused);
  assert(dropped == 4u && ring.size() == 2u && ring[0] == 5u && ring[1] == 6u);
  ring_sub.reset();
}

void test_live_runtime_router() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value() && "NV_RUNTIME_LIB must point to libnv_runtime");
  auto session = rt->create_session();
  assert(session.has_value());

  MemoryAppSceneProvider provider;
  AppSceneHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModAppSceneHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != AppSceneClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = AppSceneHostRegistration::wire_to_direct_app_scene(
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
  AppSceneClient client(tx);

  assert(client.capabilities().value().supportsMultiSurface);
  const uint32_t sid = client.open_surface(make_spec("live", "Live Window")).value();
  assert(sid == 1u);

  const NvDirectEventSink sink{nullptr, rt->api()->direct_event_emit};
  std::vector<AppPresence> retained_seen;
  auto pres_sub = client.on_presence_changed([&](const AppScenePresenceChangedEvent& e) {
    retained_seen.push_back(e.presence);
  }).value();
  assert(AppSceneHostRegistration::pushPresenceChanged(sink, {0u, 0u}, AppPresence::Accessory) >= 0);
  assert(retained_seen.size() == 1u && retained_seen[0] == AppPresence::Accessory);
  pres_sub.reset();

  // Concurrent subscribe/unsubscribe + emit stress on live RuntimeRouterTransport.
  {
    std::atomic<bool> stop{false};
    std::atomic<size_t> hits{0u};
    std::vector<std::thread> workers;
    for (int t = 0; t < 4; ++t) {
      workers.emplace_back([&]() {
        for (int i = 0; i < 60; ++i) {
          auto s = client.on_surface_lifecycle([&](const AppSceneSurfaceLifecycleEvent&) {
            hits.fetch_add(1u, std::memory_order_relaxed);
          }).value();
          std::this_thread::yield();
          s.reset();
        }
      });
    }
    std::thread emitter([&]() {
      while (!stop.load(std::memory_order_relaxed)) {
        (void)AppSceneHostRegistration::pushSurfaceLifecycle(
            sink, {0u, 0u}, sid, SurfaceLifecycleKind::Focused);
      }
    });
    for (auto& w : workers) w.join();
    stop.store(true, std::memory_order_relaxed);
    emitter.join();
    assert(hits.load(std::memory_order_relaxed) > 0u);
  }

  assert(client.close_surface(sid, true).has_value());
  tx.reset();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_default_registry();
  test_wire_transport_and_events();
  test_live_runtime_router();
  std::printf("app-scene C++ AppSceneClient tests passed\n");
  return 0;
}
