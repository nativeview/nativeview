#include <nv/host/testing/runtime_loader.hpp>
#include <nv/splash/SplashHybridSpec.generated.hpp>
#include <nv/splash/nv_splash_policy.generated.h>

#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

using nv::host::DirectError;
using nv::host::Expected;
using nv::host::ServiceRegistry;
using nv::host::ServiceTransport;
using nv::host::Unexpected;
using nv::host::WireReader;
using nv::host::WireWriter;
using nv::hybrid::SplashClient;
using nv::hybrid::SplashExit;
using nv::hybrid::SplashExitKind;
using nv::hybrid::SplashHostRegistration;
using nv::hybrid::SplashMetrics;
using nv::hybrid::SplashProvider;
using nv::hybrid::SplashState;

class InMemorySplashProvider final : public SplashProvider {
 public:
  void preventAutoHide(NvSurfaceToken /*surface*/) override {
    prevented = true;
    ++prevent_calls;
  }

  void hide(NvSurfaceToken /*surface*/, const SplashExit& exit) override {
    if (exit.kind == SplashExitKind::Instant && exit.durationMs != 0u) {
      throw DirectError(NV_MOD_INVALID_ARG, "instant exit requires duration_ms == 0");
    }
    if (exit.durationMs > NV_MAX_EXIT_DURATION_MS) {
      throw DirectError(NV_MOD_INVALID_ARG, "duration_ms exceeds policy max");
    }
    if (exit.kind == SplashExitKind::ScaleFade &&
        (exit.scaleX1000 < NV_MIN_EXIT_SCALE_X1000 ||
         exit.scaleX1000 > NV_MAX_EXIT_SCALE_X1000)) {
      throw DirectError(NV_MOD_INVALID_ARG, "scale_x1000 out of bounds");
    }
    last_exit = exit;
    current_state = SplashState::Hidden;
    current_metrics.visible = false;
  }

  SplashState state(NvSurfaceToken /*surface*/) override { return current_state; }

  SplashMetrics metrics(NvSurfaceToken /*surface*/) override { return current_metrics; }

  bool prevented = false;
  int prevent_calls = 0;
  SplashExit last_exit{};
  SplashState current_state = SplashState::Visible;
  SplashMetrics current_metrics{
      .visible = true,
      .hasIconRect = true,
      .iconX = 135.0f,
      .iconY = 362.0f,
      .iconWidth = 120.0f,
      .iconHeight = 120.0f,
      .viewportWidth = 390.0f,
      .viewportHeight = 844.0f,
  };
};

class MockSplashTransport final : public ServiceTransport {
 public:
  Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    assert(service_id == SplashClient::kServiceId);
    if (method_id == NV_MOD_SPLASH_METHOD_PREVENT_AUTO_HIDE) {
      prevented = true;
      return std::vector<uint8_t>{};
    }
    if (method_id == NV_MOD_SPLASH_METHOD_HIDE) {
      WireReader r(request);
      const auto exit = SplashExit::decode_wire(r);
      if (!r.ok() || !r.require_end()) return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad exit"));
      if (exit.kind == SplashExitKind::Instant && exit.durationMs != 0u) {
        return Unexpected<DirectError>(DirectError(NV_MOD_INVALID_ARG, "instant duration must be 0"));
      }
      st = SplashState::Hidden;
      return std::vector<uint8_t>{};
    }
    if (method_id == NV_MOD_SPLASH_METHOD_STATE) {
      WireWriter w;
      w.put_u8(static_cast<uint8_t>(st));
      const auto b = w.bytes();
      return std::vector<uint8_t>(b.begin(), b.end());
    }
    if (method_id == NV_MOD_SPLASH_METHOD_METRICS) {
      SplashMetrics m{};
      m.visible = (st != SplashState::Hidden);
      m.hasIconRect = true;
      m.iconWidth = 120.0f;
      m.iconHeight = 120.0f;
      m.viewportWidth = 800.0f;
      m.viewportHeight = 600.0f;
      WireWriter w;
      m.encode_wire(w);
      const auto b = w.bytes();
      return std::vector<uint8_t>(b.begin(), b.end());
    }
    return Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t, uint32_t, std::span<const uint8_t>,
      std::function<void(Expected<std::vector<uint8_t>, DirectError>)> done) override {
    done(Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "sync-only service")));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }

  bool prevented = false;
  SplashState st = SplashState::Visible;
};

void test_in_process_and_default_registry() {
  auto provider = std::make_shared<InMemorySplashProvider>();
  ServiceRegistry::register_provider(SplashClient::kServiceId, provider);

  SplashClient client;
  auto st = client.state();
  assert(st && *st == SplashState::Visible);
  auto m = client.metrics();
  assert(m && m->visible && m->hasIconRect && std::fabs(m->iconWidth - 120.0f) < 1e-3f);

  assert(client.prevent_auto_hide().has_value());
  assert(provider->prevented && provider->prevent_calls == 1);

  auto bad = client.hide(SplashExit{SplashExitKind::Instant, 40u, 1000u});
  assert(!bad && bad.error().code() == NV_MOD_INVALID_ARG);
  assert(client.state().value() == SplashState::Visible);

  assert(client.hide(SplashExit{SplashExitKind::Fade, 240u, 1000u}).has_value());
  assert(client.state().value() == SplashState::Hidden);
  assert(!client.metrics().value().visible);

  ServiceRegistry::unregister_provider(SplashClient::kServiceId);
}

void test_mock_transport_round_trip() {
  auto mock = std::make_shared<MockSplashTransport>();
  SplashClient client(mock);
  assert(client.state().value() == SplashState::Visible);
  assert(client.prevent_auto_hide().has_value());
  assert(mock->prevented);
  auto bad = client.hide(SplashExit{SplashExitKind::Instant, 1u, 1000u});
  assert(!bad && bad.error().code() == NV_MOD_INVALID_ARG);
  assert(client.hide(SplashExit{SplashExitKind::ScaleFade, 240u, 1080u}).has_value());
  assert(client.state().value() == SplashState::Hidden);
  assert(!client.metrics().value().visible);
}

void test_live_runtime_router_transport() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value() && "NV_RUNTIME_LIB must point to libnv_runtime for live splash router verification");
  auto session = rt->create_session();
  assert(session.has_value());

  InMemorySplashProvider provider;
  SplashHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModSplashHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != SplashClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = SplashHostRegistration::wire_to_direct_splash(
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

  auto transport = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  SplashClient client(transport);

  assert(client.state().value() == SplashState::Visible);
  assert(client.prevent_auto_hide().has_value());
  assert(provider.prevented);
  auto m = client.metrics();
  assert(m && m->visible && m->hasIconRect && std::fabs(m->viewportWidth - 390.0f) < 1e-3f);

  auto bad = client.hide(SplashExit{SplashExitKind::Fade, NV_MAX_EXIT_DURATION_MS + 1u, 1000u});
  assert(!bad && bad.error().code() == NV_MOD_INVALID_ARG);

  assert(client.hide(SplashExit{SplashExitKind::ScaleFade, 240u, 1080u}).has_value());
  assert(client.state().value() == SplashState::Hidden);
  assert(!client.metrics().value().visible);

  transport->shutdown();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_default_registry();
  test_mock_transport_round_trip();
  test_live_runtime_router_transport();
  std::cout << "splash C++ SplashClient tests passed\n";
  return 0;
}
