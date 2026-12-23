// C++20 WidgetsHostClient tests covering default ServiceRegistry, in-process provider,
// wire ServiceTransport with all 4 events (including 0-arg widgets_changed, fan-out,
// RAII unsubscribe, bounded buffering, malformed resilience), and live libnv_runtime
// router transport + stress.

#include <nv/host/service_transport.hpp>
#include <nv/host/testing/runtime_loader.hpp>
#include <nv/widgets/WidgetsHybridSpec.generated.hpp>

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
using nv::hybrid::ActiveLiveActivityInfo;
using nv::hybrid::ActiveWidgetInfo;
using nv::hybrid::LiveActivityCapabilities;
using nv::hybrid::LiveActivityDismissalPolicy;
using nv::hybrid::LiveActivityEndRequest;
using nv::hybrid::LiveActivityStartRequest;
using nv::hybrid::LiveActivityUpdateRequest;
using nv::hybrid::WidgetsHostClient;
using nv::hybrid::WidgetsHostHostRegistration;
using nv::hybrid::WidgetsHostLiveActivityActionEvent;
using nv::hybrid::WidgetsHostLiveActivityPushToStartTokenEvent;
using nv::hybrid::WidgetsHostLiveActivityPushTokenEvent;
using nv::hybrid::WidgetsHostProvider;
using nv::hybrid::WidgetsHostWidgetsChangedEvent;

class MemoryWidgetsHostProvider final : public WidgetsHostProvider {
 public:
  std::vector<std::optional<std::string>> reloads;
  std::map<std::string, ActiveLiveActivityInfo> activities;
  uint32_t next_id = 1u;

  void reloadTimelines(NvSurfaceToken, const std::optional<std::string>& kind) override {
    reloads.push_back(kind);
  }

  std::vector<ActiveWidgetInfo> activeWidgets(NvSurfaceToken) override {
    ActiveWidgetInfo w{};
    w.kind = "todos";
    w.family = 1u;
    w.instanceId = "todos:0";
    w.configId = "work";
    return {w};
  }

  std::string sharedContainerDir(NvSurfaceToken) override {
    return "/tmp/nv-widgets-shared";
  }

  std::string startLiveActivity(NvSurfaceToken, const LiveActivityStartRequest& req) override {
    if (req.kind.empty()) throw DirectError(NV_MOD_INVALID_ARG, "empty kind");
    const std::string id = "act-" + std::to_string(next_id++);
    ActiveLiveActivityInfo info{};
    info.activityId = id;
    info.kind = req.kind;
    info.rev = req.rev;
    info.isPromoted = true;
    activities[id] = info;
    return id;
  }

  void updateLiveActivity(NvSurfaceToken, const LiveActivityUpdateRequest& req) override {
    auto it = activities.find(req.activityId);
    if (it == activities.end()) throw DirectError(NV_MOD_INVALID_ARG, "unknown activity");
    it->second.rev = req.rev;
  }

  void endLiveActivity(NvSurfaceToken, const LiveActivityEndRequest& req) override {
    if (activities.erase(req.activityId) == 0u) {
      throw DirectError(NV_MOD_INVALID_ARG, "unknown activity");
    }
  }

  LiveActivityCapabilities liveActivityCapabilities(NvSurfaceToken) override {
    LiveActivityCapabilities c{};
    c.supported = true;
    c.enabled = true;
    c.promotedEnabled = true;
    c.supportsProgressStyle = true;
    c.supportsRemotePush = true;
    return c;
  }

  std::vector<ActiveLiveActivityInfo> activeLiveActivities(NvSurfaceToken) override {
    std::vector<ActiveLiveActivityInfo> out;
    out.reserve(activities.size());
    for (const auto& [_, v] : activities) out.push_back(v);
    return out;
  }
};

class WireWidgetsTransport final : public ServiceTransport {
 public:
  MemoryWidgetsHostProvider backend;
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

  Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id,
      uint32_t method_id,
      std::span<const uint8_t> request) override {
    if (service_id != WidgetsHostClient::kServiceId) {
      return Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "wrong service"));
    }
    try {
      const NvSurfaceToken surf{0u, 0u};
      WireWriter w;
      switch (method_id) {
        case NV_MOD_WIDGETS_HOST_METHOD_RELOAD_TIMELINES: {
          std::optional<std::string> kind;
          if (!nv::host::decode_opt_raw_str(request, kind)) {
            return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad kind"));
          }
          backend.reloadTimelines(surf, kind);
          return std::vector<uint8_t>{};
        }
        case NV_MOD_WIDGETS_HOST_METHOD_SHARED_CONTAINER_DIR: {
          const auto dir = backend.sharedContainerDir(surf);
          return std::vector<uint8_t>(dir.begin(), dir.end());
        }
        case NV_MOD_WIDGETS_HOST_METHOD_LIVE_ACTIVITY_CAPABILITIES:
          backend.liveActivityCapabilities(surf).encode_wire(w);
          return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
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
    if (service_id != WidgetsHostClient::kServiceId) return {};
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
  auto provider = std::make_shared<MemoryWidgetsHostProvider>();
  WidgetsHostClient::register_provider(provider);

  WidgetsHostClient client;
  assert(client.reload_timelines("todos").has_value());
  assert(client.reload_timelines(std::nullopt).has_value());
  assert(provider->reloads.size() == 2u && provider->reloads[0] == "todos" && !provider->reloads[1].has_value());

  const auto widgets = client.active_widgets().value();
  assert(widgets.size() == 1u && widgets[0].kind == "todos");
  assert(client.shared_container_dir().value() == "/tmp/nv-widgets-shared");
  assert(client.live_activity_capabilities().value().supported);

  LiveActivityStartRequest start{};
  start.kind = "celestial";
  start.instanceId = "main";
  start.rev = 1u;
  start.stateBytes = {1u, 2u, 3u};
  start.relevanceScore = 90.0;
  const std::string aid = client.start_live_activity(start).value();
  assert(aid == "act-1");
  assert(client.active_live_activities().value().size() == 1u);

  LiveActivityUpdateRequest upd{};
  upd.activityId = aid;
  upd.rev = 2u;
  upd.stateBytes = {4u, 5u};
  upd.relevanceScore = 95.0;
  assert(client.update_live_activity(upd).has_value());
  assert(client.active_live_activities().value()[0].rev == 2u);

  LiveActivityEndRequest end{};
  end.activityId = aid;
  end.finalRev = 3u;
  end.finalStateBytes = {6u};
  end.dismissalPolicy = LiveActivityDismissalPolicy::Immediate;
  assert(client.end_live_activity(end).has_value());
  assert(client.active_live_activities().value().empty());

  ServiceRegistry::clear();
}

void test_wire_transport_and_events() {
  auto tx = std::make_shared<WireWidgetsTransport>();
  WidgetsHostClient client(tx);

  assert(client.reload_timelines("focus").has_value());
  assert(client.shared_container_dir().value() == "/tmp/nv-widgets-shared");
  assert(client.live_activity_capabilities().value().supported);

  size_t changed_a = 0u;
  size_t changed_b = 0u;
  std::vector<std::string> tokens;
  std::vector<std::string> pts_tokens;
  std::vector<std::string> actions;

  auto sub_a = client.on_widgets_changed([&](const WidgetsHostWidgetsChangedEvent&) { ++changed_a; }).value();
  {
    auto sub_b = client.on_widgets_changed([&](const WidgetsHostWidgetsChangedEvent&) { ++changed_b; }).value();
    auto sub_tok = client.on_live_activity_push_token([&](const WidgetsHostLiveActivityPushTokenEvent& e) {
      tokens.push_back(e.activityId + ":" + e.tokenHex);
    }).value();
    auto sub_pts = client.on_live_activity_push_to_start_token([&](const WidgetsHostLiveActivityPushToStartTokenEvent& e) {
      pts_tokens.push_back(e.tokenHex);
    }).value();
    auto sub_act = client.on_live_activity_action([&](const WidgetsHostLiveActivityActionEvent& e) {
      actions.push_back(e.actionId + (e.url ? ("@" + *e.url) : ""));
    }).value();
    assert(tx->subscriber_count() == 5u);

    // Non-empty payload for 0-arg widgets_changed and invalid wire for action are dropped cleanly.
    const std::vector<uint8_t> bad{0xFFu};
    tx->emit_raw(NV_MOD_WIDGETS_HOST_EVENT_WIDGETS_CHANGED, bad);
    tx->emit_raw(NV_MOD_WIDGETS_HOST_EVENT_LIVE_ACTIVITY_ACTION, bad);

    tx->emit_raw(NV_MOD_WIDGETS_HOST_EVENT_WIDGETS_CHANGED, {});
    {
      WireWriter w;
      w.put_str("act-1");
      w.put_str("deadbeef");
      tx->emit_raw(NV_MOD_WIDGETS_HOST_EVENT_LIVE_ACTIVITY_PUSH_TOKEN, w.bytes());
    }
    {
      const std::string pts = "cafebabe";
      tx->emit_raw(
          NV_MOD_WIDGETS_HOST_EVENT_LIVE_ACTIVITY_PUSH_TO_START_TOKEN,
          std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(pts.data()), pts.size()));
    }
    {
      WireWriter w;
      w.put_str("act-1");
      w.put_str("toggle");
      w.put_bool(true);
      w.put_str("nv://toggle");
      tx->emit_raw(NV_MOD_WIDGETS_HOST_EVENT_LIVE_ACTIVITY_ACTION, w.bytes());
    }
  }
  assert(tx->subscriber_count() == 1u);
  tx->emit_raw(NV_MOD_WIDGETS_HOST_EVENT_WIDGETS_CHANGED, {});
  assert(changed_a == 2u && changed_b == 1u);
  assert(tokens.size() == 1u && tokens[0] == "act-1:deadbeef");
  assert(pts_tokens.size() == 1u && pts_tokens[0] == "cafebabe");
  assert(actions.size() == 1u && actions[0] == "toggle@nv://toggle");
  sub_a.reset();
  assert(tx->subscriber_count() == 0u);

  // Bounded ring buffer drop-oldest under burst.
  std::deque<std::string> ring;
  size_t dropped = 0u;
  auto ring_sub = client.on_live_activity_push_to_start_token(
      [&](const WidgetsHostLiveActivityPushToStartTokenEvent& e) {
        if (ring.size() >= 2u) {
          ring.pop_front();
          ++dropped;
        }
        ring.push_back(e.tokenHex);
      }).value();
  for (int i = 1; i <= 6; ++i) {
    const std::string t = "tok-" + std::to_string(i);
    tx->emit_raw(
        NV_MOD_WIDGETS_HOST_EVENT_LIVE_ACTIVITY_PUSH_TO_START_TOKEN,
        std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(t.data()), t.size()));
  }
  assert(dropped == 4u && ring.size() == 2u && ring[0] == "tok-5" && ring[1] == "tok-6");
  ring_sub.reset();
}

void test_live_runtime_router() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value() && "NV_RUNTIME_LIB must point to libnv_runtime");
  auto session = rt->create_session();
  assert(session.has_value());

  MemoryWidgetsHostProvider provider;
  WidgetsHostHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModWidgetsHostHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != WidgetsHostClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = WidgetsHostHostRegistration::wire_to_direct_widgets_host(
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
  WidgetsHostClient client(tx);

  assert(client.shared_container_dir().value() == "/tmp/nv-widgets-shared");
  assert(client.reload_timelines("todos").has_value());

  const NvDirectEventSink sink{nullptr, rt->api()->direct_event_emit};
  size_t changed_seen = 0u;
  auto sub = client.on_widgets_changed([&](const WidgetsHostWidgetsChangedEvent&) { ++changed_seen; }).value();
  assert(WidgetsHostHostRegistration::pushWidgetsChanged(sink, {0u, 0u}) >= 0);
  assert(changed_seen == 1u);
  sub.reset();

  // Concurrent subscribe/unsubscribe + emit stress on live RuntimeRouterTransport.
  {
    std::atomic<bool> stop{false};
    std::atomic<size_t> hits{0u};
    std::vector<std::thread> workers;
    for (int t = 0; t < 4; ++t) {
      workers.emplace_back([&]() {
        for (int i = 0; i < 60; ++i) {
          auto s = client.on_live_activity_push_to_start_token(
              [&](const WidgetsHostLiveActivityPushToStartTokenEvent&) {
                hits.fetch_add(1u, std::memory_order_relaxed);
              }).value();
          std::this_thread::yield();
          s.reset();
        }
      });
    }
    std::thread emitter([&]() {
      while (!stop.load(std::memory_order_relaxed)) {
        (void)WidgetsHostHostRegistration::pushLiveActivityPushToStartToken(
            sink, {0u, 0u}, "cafebabe");
      }
    });
    for (auto& w : workers) w.join();
    stop.store(true, std::memory_order_relaxed);
    emitter.join();
    assert(hits.load(std::memory_order_relaxed) > 0u);
  }

  tx.reset();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_default_registry();
  test_wire_transport_and_events();
  test_live_runtime_router();
  std::printf("widgets C++ WidgetsHostClient tests passed\n");
  return 0;
}
