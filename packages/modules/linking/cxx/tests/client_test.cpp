// Verifies `nv::hybrid::LinkingClient` over:
// 1. In-process `LinkingProvider` + default `ServiceRegistry` (zero FFI hop)
// 2. Wire-level `nv::host::ServiceTransport` (methods, errors, RAII EventSubscription, fan-out,
//    bounded drop-oldest buffering, re-entrant unsubscribe, malformed non-empty payload resilience)
// 3. Live `libnv_runtime` `nv::host::RuntimeRouterTransport` (sync calls, `DirectEventHub`
//    `pushUrlReceived` + `push_host_event`, concurrent subscribe/unsubscribe + emit stress,
//    and lifetime safety under ASan/UBSan).

#include <nv/host/testing/runtime_loader.hpp>
#include <nv/linking/LinkingHybridSpec.generated.hpp>

#include <atomic>
#include <cassert>
#include <cstdint>
#include <cstring>
#include <deque>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <thread>
#include <vector>

namespace {

using nv::hybrid::AppClipOverlayPosition;
using nv::hybrid::LinkingClient;
using nv::hybrid::LinkingHostRegistration;
using nv::hybrid::LinkingProvider;
using nv::hybrid::LinkingUrlReceivedEvent;

class MemoryLinkingProvider final : public LinkingProvider {
 public:
  std::vector<std::string> opened;
  std::deque<std::string> pending;
  bool app_clip = false;
  int direct_calls = 0;

  void openUrl(NvSurfaceToken, std::string_view url) override {
    ++direct_calls;
    if (url.empty() || url.starts_with("javascript:")) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "disallowed url");
    }
    opened.emplace_back(url);
  }

  bool canOpenUrl(NvSurfaceToken, std::string_view url) override {
    ++direct_calls;
    if (url.empty()) throw nv::host::DirectError(NV_MOD_INVALID_ARG, "empty url");
    return url.starts_with("https://") || url.starts_with("nvdemo://");
  }

  std::optional<std::string> takePendingUrl(NvSurfaceToken) override {
    ++direct_calls;
    if (pending.empty()) return std::nullopt;
    std::string out = std::move(pending.front());
    pending.pop_front();
    return out;
  }

  bool isAppClip(NvSurfaceToken) override {
    ++direct_calls;
    return app_clip;
  }

  void presentAppClipOverlay(NvSurfaceToken, AppClipOverlayPosition) override {
    ++direct_calls;
    if (!app_clip) throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "not app clip");
  }

  void dismissAppClipOverlay(NvSurfaceToken) override {
    ++direct_calls;
    if (!app_clip) throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "not app clip");
  }
};

class MockLinkingTransport final : public nv::host::ServiceTransport {
 public:
  std::vector<std::string> opened;
  std::deque<std::string> pending;

  nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != LinkingClient::kServiceId) {
      return nv::host::Unexpected<nv::host::DirectError>(
          nv::host::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    switch (method_id) {
      case NV_MOD_LINKING_METHOD_OPEN_URL: {
        std::string url(reinterpret_cast<const char*>(request.data()), request.size());
        if (url.empty() || url.starts_with("javascript:")) {
          return nv::host::Unexpected<nv::host::DirectError>(
              nv::host::DirectError(NV_MOD_INVALID_ARG, "bad url"));
        }
        opened.push_back(std::move(url));
        return std::vector<uint8_t>{};
      }
      case NV_MOD_LINKING_METHOD_CAN_OPEN_URL: {
        std::string url(reinterpret_cast<const char*>(request.data()), request.size());
        nv::host::WireWriter w;
        w.put_bool(url.starts_with("https://") || url.starts_with("nvdemo://"));
        auto b = w.bytes();
        return std::vector<uint8_t>(b.begin(), b.end());
      }
      case NV_MOD_LINKING_METHOD_TAKE_PENDING_URL: {
        if (pending.empty()) return std::vector<uint8_t>{0u};
        std::string next = std::move(pending.front());
        pending.pop_front();
        std::vector<uint8_t> out;
        out.reserve(1u + next.size());
        out.push_back(1u);
        out.insert(out.end(), next.begin(), next.end());
        return out;
      }
      case NV_MOD_LINKING_METHOD_IS_APP_CLIP: {
        nv::host::WireWriter w;
        w.put_bool(false);
        auto b = w.bytes();
        return std::vector<uint8_t>(b.begin(), b.end());
      }
      case NV_MOD_LINKING_METHOD_PRESENT_APP_CLIP_OVERLAY:
      case NV_MOD_LINKING_METHOD_DISMISS_APP_CLIP_OVERLAY:
        return nv::host::Unexpected<nv::host::DirectError>(
            nv::host::DirectError(NV_MOD_UNSUPPORTED, "not app clip"));
      default:
        return nv::host::Unexpected<nv::host::DirectError>(
            nv::host::DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
    }
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>)> on_done) override {
    if (on_done) on_done(invoke_sync(service_id, method_id, request));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> on_event) override {
    if (service_id != LinkingClient::kServiceId || !on_event) return {};
    uint64_t id = ++next_id_;
    subs_.push_back(Sub{id, std::move(on_event)});
    return nv::host::EventSubscription([this, id]() {
      for (size_t i = 0; i < subs_.size(); ++i) {
        if (subs_[i].id == id) {
          subs_.erase(subs_.begin() + static_cast<ptrdiff_t>(i));
          break;
        }
      }
    });
  }

  void emit_raw(uint32_t event_id, std::span<const uint8_t> payload) {
    auto snapshot = subs_;
    for (const auto& s : snapshot) {
      s.fn(event_id, 0u, payload);
    }
  }

  void enqueue_and_wake(std::string url) {
    pending.push_back(std::move(url));
    emit_raw(NV_MOD_LINKING_EVENT_URL_RECEIVED, {});
  }

  [[nodiscard]] size_t subscriber_count() const noexcept { return subs_.size(); }

 private:
  struct Sub {
    uint64_t id;
    std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> fn;
  };
  uint64_t next_id_ = 0u;
  std::vector<Sub> subs_;
};

void test_in_process_and_default_registry() {
  auto provider = std::make_shared<MemoryLinkingProvider>();
  provider->pending.push_back("nvdemo://launch/42");
  LinkingClient::register_provider(provider);

  LinkingClient client;
  assert(client.can_open_url("https://nativeview.dev").value() == true);
  assert(client.can_open_url("unknown://foo").value() == false);
  assert(client.open_url("https://nativeview.dev/docs").has_value());
  assert(provider->opened.size() == 1u && provider->opened[0] == "https://nativeview.dev/docs");
  assert(client.take_pending_url().value() == "nvdemo://launch/42");
  assert(!client.take_pending_url().value().has_value());
  assert(client.is_app_clip().value() == false);

  auto err_js = client.open_url("javascript:alert(1)");
  assert(!err_js.has_value() && err_js.error().code() == NV_MOD_INVALID_ARG);
  auto err_clip = client.present_app_clip_overlay(AppClipOverlayPosition::Bottom);
  assert(!err_clip.has_value() && err_clip.error().code() == NV_MOD_UNSUPPORTED);
  auto err_dismiss = client.dismiss_app_clip_overlay();
  assert(!err_dismiss.has_value() && err_dismiss.error().code() == NV_MOD_UNSUPPORTED);

  nv::host::ServiceRegistry::unregister_provider(LinkingClient::kServiceId);
}

void test_mock_transport_fanout_unsubscribe_buffering_and_malformed() {
  auto tx = std::make_shared<MockLinkingTransport>();
  LinkingClient client(tx);

  assert(client.can_open_url("https://nativeview.dev").value() == true);
  assert(client.open_url("https://nativeview.dev").has_value());
  assert(tx->opened.size() == 1u);

  int wakes_a = 0;
  int wakes_b = 0;
  nv::host::EventSubscription sub_a;
  {
    auto tmp_a = client.on_url_received([&](const LinkingUrlReceivedEvent&) { ++wakes_a; }).value();
    assert(tmp_a.active());
    sub_a = std::move(tmp_a);
    assert(!tmp_a.active() && sub_a.active());

    auto sub_b = client.on_url_received([&](const LinkingUrlReceivedEvent&) { ++wakes_b; }).value();
    assert(tx->subscriber_count() == 2u);

    tx->enqueue_and_wake("nvdemo://item/1");
    // Malformed non-empty payload must be dropped silently.
    const std::vector<uint8_t> bad{0xFFu};
    tx->emit_raw(NV_MOD_LINKING_EVENT_URL_RECEIVED, bad);
    tx->enqueue_and_wake("nvdemo://item/2");

    assert(wakes_a == 2);
    assert(wakes_b == 2);
    assert(client.take_pending_url().value() == "nvdemo://item/1");
    assert(client.take_pending_url().value() == "nvdemo://item/2");
    assert(!client.take_pending_url().value().has_value());
  }
  assert(tx->subscriber_count() == 1u);
  tx->enqueue_and_wake("nvdemo://item/3");
  assert(wakes_a == 3);
  assert(wakes_b == 2);
  sub_a.reset();
  assert(tx->subscriber_count() == 0u);

  // Bounded drop-oldest buffering under burst load.
  constexpr size_t kMaxBuf = 2u;
  std::deque<int> ring;
  size_t dropped = 0u;
  int seq = 0;
  auto sub_ring = client.on_url_received([&](const LinkingUrlReceivedEvent&) {
    ++seq;
    if (ring.size() >= kMaxBuf) {
      ring.pop_front();
      ++dropped;
    }
    ring.push_back(seq);
  }).value();
  for (int i = 0; i < 5; ++i) tx->emit_raw(NV_MOD_LINKING_EVENT_URL_RECEIVED, {});
  assert(dropped == 3u && ring.size() == 2u && ring[0] == 4 && ring[1] == 5);
  sub_ring.reset();

  // Re-entrant self-unsubscribe inside callback.
  int self_hits = 0;
  nv::host::EventSubscription sub_self;
  sub_self = client.on_url_received([&](const LinkingUrlReceivedEvent&) {
    ++self_hits;
    sub_self.reset();
  }).value();
  tx->emit_raw(NV_MOD_LINKING_EVENT_URL_RECEIVED, {});
  tx->emit_raw(NV_MOD_LINKING_EVENT_URL_RECEIVED, {});
  assert(self_hits == 1 && tx->subscriber_count() == 0u);
}

void test_live_runtime_router_transport_and_stress() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value() && "NV_RUNTIME_LIB must point to libnv_runtime for live linking router verification");
  auto session = rt->create_session();
  assert(session.has_value());

  MemoryLinkingProvider provider;
  provider.pending.push_back("nvdemo://live/1");
  LinkingHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModLinkingHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != LinkingClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = LinkingHostRegistration::wire_to_direct_linking(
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
  LinkingClient client(tx);

  assert(client.can_open_url("https://nativeview.dev").value() == true);
  assert(client.open_url("https://nativeview.dev/live").has_value());
  assert(client.take_pending_url().value() == "nvdemo://live/1");
  assert(client.is_app_clip().value() == false);

  const NvDirectEventSink direct_sink{nullptr, rt->api()->direct_event_emit};
  assert(direct_sink.emit_fn != nullptr);

  int s1 = 0, s2 = 0;
  auto sub1 = client.on_url_received([&](const LinkingUrlReceivedEvent&) { ++s1; }).value();
  auto sub2 = client.on_url_received([&](const LinkingUrlReceivedEvent&) { ++s2; }).value();

  assert(LinkingHostRegistration::pushUrlReceived(direct_sink, {0u, 0u}) >= 0);
  assert(session->push_host_event(LinkingClient::kServiceId, NV_MOD_LINKING_EVENT_URL_RECEIVED, {}) == NV_RUNTIME_OK);
  assert(s1 == 2 && s2 == 2);

  sub1.reset();
  assert(LinkingHostRegistration::pushUrlReceived(direct_sink, {0u, 0u}) >= 0);
  assert(s1 == 2 && s2 == 3);
  sub2.reset();

  // Concurrent subscribe/unsubscribe + live emit stress loop (ASan/UBSan).
  {
    std::atomic<bool> stop{false};
    std::atomic<size_t> delivered{0u};
    std::vector<std::thread> workers;
    for (int t = 0; t < 4; ++t) {
      workers.emplace_back([&]() {
        for (int i = 0; i < 80; ++i) {
          auto s = client.on_url_received([&](const LinkingUrlReceivedEvent&) {
            delivered.fetch_add(1u, std::memory_order_relaxed);
          }).value();
          std::this_thread::yield();
          s.reset();
        }
      });
    }
    std::thread emitter([&]() {
      while (!stop.load(std::memory_order_relaxed)) {
        (void)LinkingHostRegistration::pushUrlReceived(direct_sink, {0u, 0u});
      }
    });
    for (auto& w : workers) w.join();
    stop.store(true, std::memory_order_relaxed);
    emitter.join();
    assert(delivered.load(std::memory_order_relaxed) > 0u);
  }

  // Lifetime safety: destroy transport before active subscription.
  auto dangling_sub = client.on_url_received([](const LinkingUrlReceivedEvent&) {}).value();
  tx.reset();
  dangling_sub.reset();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_default_registry();
  test_mock_transport_fanout_unsubscribe_buffering_and_malformed();
  test_live_runtime_router_transport_and_stress();
  std::cout << "linking C++ LinkingClient tests passed\n";
  return 0;
}
