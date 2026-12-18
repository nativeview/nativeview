// Verifies `nv::hybrid::HapticsClient` over an in-process `HapticsProvider` (zero FFI hop),
// default `ServiceRegistry` construction, a wire-level `nv::host::ServiceTransport`, and live
// `libnv_runtime` `nv::host::RuntimeRouterTransport`.

#include <nv/haptics/HapticsHybridSpec.generated.hpp>
#include <nv/host/testing/runtime_loader.hpp>

#include <cassert>
#include <cstdint>
#include <cstring>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

class RecordingHapticsProvider final : public nv::hybrid::HapticsProvider {
 public:
  std::vector<std::string> log;
  bool fail_unsupported = false;

  void impact(NvSurfaceToken, nv::hybrid::ImpactStyle style) override {
    if (fail_unsupported) throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "no actuator");
    log.push_back("impact:" + std::to_string(static_cast<uint8_t>(style)));
  }
  void notification(NvSurfaceToken, nv::hybrid::NotificationHaptic kind) override {
    if (fail_unsupported) throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "no actuator");
    log.push_back("notification:" + std::to_string(static_cast<uint8_t>(kind)));
  }
  void selection(NvSurfaceToken) override {
    if (fail_unsupported) throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "no actuator");
    log.push_back("selection");
  }
  void interaction(NvSurfaceToken, nv::hybrid::InteractionHaptic kind) override {
    if (fail_unsupported) throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "no actuator");
    log.push_back("interaction:" + std::to_string(static_cast<uint8_t>(kind)));
  }
  void prepare(NvSurfaceToken, nv::hybrid::HapticStyle style) override {
    if (fail_unsupported) throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "no actuator");
    log.push_back("prepare:" + std::to_string(static_cast<uint8_t>(style)));
  }
};

class MockHapticsTransport final : public nv::host::ServiceTransport {
 public:
  std::vector<std::string> log;
  bool fail_unsupported = false;

  nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != nv::hybrid::HapticsClient::kServiceId) {
      return nv::host::Unexpected<nv::host::DirectError>(
          nv::host::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    if (fail_unsupported) {
      return nv::host::Unexpected<nv::host::DirectError>(
          nv::host::DirectError(NV_MOD_UNSUPPORTED, "no actuator"));
    }
    nv::host::WireReader r(request);
    switch (method_id) {
      case NV_MOD_HAPTICS_METHOD_IMPACT: {
        uint8_t raw = r.read_u8();
        if (!r.ok() || !r.require_end() || !nv::hybrid::is_valid_ImpactStyle(raw)) {
          return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_CODEC, "bad impact"));
        }
        log.push_back("impact:" + std::to_string(raw));
        return std::vector<uint8_t>{};
      }
      case NV_MOD_HAPTICS_METHOD_NOTIFICATION: {
        uint8_t raw = r.read_u8();
        if (!r.ok() || !r.require_end() || !nv::hybrid::is_valid_NotificationHaptic(raw)) {
          return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_CODEC, "bad notification"));
        }
        log.push_back("notification:" + std::to_string(raw));
        return std::vector<uint8_t>{};
      }
      case NV_MOD_HAPTICS_METHOD_SELECTION:
        if (!request.empty()) {
          return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_CODEC, "bad selection"));
        }
        log.push_back("selection");
        return std::vector<uint8_t>{};
      case NV_MOD_HAPTICS_METHOD_INTERACTION: {
        uint8_t raw = r.read_u8();
        if (!r.ok() || !r.require_end() || !nv::hybrid::is_valid_InteractionHaptic(raw)) {
          return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_CODEC, "bad interaction"));
        }
        log.push_back("interaction:" + std::to_string(raw));
        return std::vector<uint8_t>{};
      }
      case NV_MOD_HAPTICS_METHOD_PREPARE: {
        uint8_t raw = r.read_u8();
        if (!r.ok() || !r.require_end() || !nv::hybrid::is_valid_HapticStyle(raw)) {
          return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_CODEC, "bad prepare"));
        }
        log.push_back("prepare:" + std::to_string(raw));
        return std::vector<uint8_t>{};
      }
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
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }
};

void test_in_process_and_default_registry_client() {
  auto provider = std::make_shared<RecordingHapticsProvider>();
  nv::host::ServiceRegistry::register_provider(nv::hybrid::HapticsClient::kServiceId, provider);

  nv::hybrid::HapticsClient client;
  assert(client.prepare(nv::hybrid::HapticStyle::ImpactHeavy).has_value());
  assert(client.impact(nv::hybrid::ImpactStyle::Heavy).has_value());
  assert(client.notification(nv::hybrid::NotificationHaptic::Success).has_value());
  assert(client.selection().has_value());
  assert(client.interaction(nv::hybrid::InteractionHaptic::ToggleOn).has_value());

  assert(provider->log.size() == 5u);
  assert(provider->log[0] == "prepare:4");
  assert(provider->log[1] == "impact:3");
  assert(provider->log[2] == "notification:1");
  assert(provider->log[3] == "selection");
  assert(provider->log[4] == "interaction:1");

  provider->fail_unsupported = true;
  auto err = client.impact(nv::hybrid::ImpactStyle::Light);
  assert(!err.has_value());
  assert(err.error().code() == NV_MOD_UNSUPPORTED);
  nv::host::ServiceRegistry::unregister_provider(nv::hybrid::HapticsClient::kServiceId);
}

void test_mock_transport_client() {
  auto tx = std::make_shared<MockHapticsTransport>();
  nv::hybrid::HapticsClient client(tx);

  assert(client.prepare(nv::hybrid::HapticStyle::Selection).has_value());
  assert(client.impact(nv::hybrid::ImpactStyle::Rigid).has_value());
  assert(client.notification(nv::hybrid::NotificationHaptic::Warning).has_value());
  assert(client.selection().has_value());
  assert(client.interaction(nv::hybrid::InteractionHaptic::LongPress).has_value());
  assert(tx->log.size() == 5u);

  tx->fail_unsupported = true;
  auto err = client.selection();
  assert(!err.has_value());
  assert(err.error().code() == NV_MOD_UNSUPPORTED);
}

void test_live_runtime_router_client() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value() && "NV_RUNTIME_LIB must point to libnv_runtime for live haptics router verification");
  auto session = rt->create_session();
  assert(session.has_value());

  RecordingHapticsProvider provider;
  nv::hybrid::HapticsHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModHapticsHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != nv::hybrid::HapticsClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = nv::hybrid::HapticsHostRegistration::wire_to_direct_haptics(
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
  nv::hybrid::HapticsClient client(tx);

  assert(client.prepare(nv::hybrid::HapticStyle::ImpactMedium).has_value());
  assert(client.impact(nv::hybrid::ImpactStyle::Medium).has_value());
  assert(client.notification(nv::hybrid::NotificationHaptic::Error).has_value());
  assert(client.selection().has_value());
  assert(client.interaction(nv::hybrid::InteractionHaptic::ToggleOff).has_value());
  assert(provider.log.size() == 5u);
  assert(provider.log[1] == "impact:2");
  assert(provider.log[4] == "interaction:2");

  provider.fail_unsupported = true;
  auto err = client.impact(nv::hybrid::ImpactStyle::Soft);
  assert(!err.has_value());
  assert(err.error().code() == NV_MOD_UNSUPPORTED);

  tx->shutdown();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_default_registry_client();
  test_mock_transport_client();
  test_live_runtime_router_client();
  std::cout << "haptics C++ HapticsClient tests passed\n";
  return 0;
}
