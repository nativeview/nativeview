// Verifies `nv::hybrid::ShareClient` over in-process `ShareProvider` (default `ServiceRegistry`),
// mock `nv::host::ServiceTransport`, async cancellation, error propagation, and live `libnv_runtime`
// `nv::host::RuntimeRouterTransport`.

#include <nv/host/testing/runtime_loader.hpp>
#include <nv/share/ShareHybridSpec.generated.hpp>

#include <cassert>
#include <cstdint>
#include <cstring>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace {

using nv::hybrid::ShareClient;
using nv::hybrid::ShareHostRegistration;
using nv::hybrid::ShareOutcome;
using nv::hybrid::SharePayload;
using nv::hybrid::ShareProvider;
using nv::hybrid::ShareResult;

class MemoryShareProvider final : public ShareProvider {
 public:
  bool enabled = true;
  bool hold_pending = false;
  std::vector<SharePayload> shared;
  std::vector<uint64_t> cancelled_ids;
  std::function<void(int32_t, ShareResult)> pending_cb;

  bool canShare(NvSurfaceToken) override { return enabled; }

  void share(NvSurfaceToken, uint64_t, const SharePayload& payload,
             std::function<void(int32_t, ShareResult)> on_done) override {
    if (!enabled) {
      on_done(NV_MOD_UNSUPPORTED, ShareResult{});
      return;
    }
    if (!payload.text.has_value() && !payload.url.has_value() && payload.filePaths.empty()) {
      on_done(NV_MOD_INVALID_ARG, ShareResult{});
      return;
    }
    shared.push_back(payload);
    if (hold_pending) {
      pending_cb = std::move(on_done);
      return;
    }
    ShareResult res{};
    res.outcome = ShareOutcome::Completed;
    res.activityType = "cpp.test.share";
    on_done(NV_MOD_OK, std::move(res));
  }

  void cancel(NvSurfaceToken, uint64_t request_id) override {
    cancelled_ids.push_back(request_id);
    if (pending_cb) {
      auto cb = std::move(pending_cb);
      cb(NV_MOD_CANCELLED, ShareResult{});
    }
  }
};

class MockShareTransport final : public nv::host::ServiceTransport {
 public:
  bool enabled = true;
  bool cancelled = false;
  std::vector<SharePayload> shared;

  nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != ShareClient::kServiceId) {
      return nv::host::Unexpected<nv::host::DirectError>(
          nv::host::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    if (method_id == NV_MOD_SHARE_METHOD_CAN_SHARE) {
      nv::host::WireWriter w;
      w.put_bool(enabled);
      auto b = w.bytes();
      return std::vector<uint8_t>(b.begin(), b.end());
    }
    if (method_id == NV_MOD_SHARE_METHOD_SHARE) {
      nv::host::WireReader r(request);
      auto payload = SharePayload::decode_wire(r);
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_CODEC, "bad payload"));
      }
      if (!payload.text.has_value() && !payload.url.has_value() && payload.filePaths.empty()) {
        return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_INVALID_ARG, "empty"));
      }
      shared.push_back(payload);
      ShareResult res{};
      res.outcome = ShareOutcome::Dismissed;
      nv::host::WireWriter w;
      res.encode_wire(w);
      auto b = w.bytes();
      return std::vector<uint8_t>(b.begin(), b.end());
    }
    return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_UNSUPPORTED, "method"));
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>)> on_done) override {
    if (on_done) on_done(invoke_sync(service_id, method_id, request));
    return nv::host::AsyncCallHandle([this]() { cancelled = true; });
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }
};

void test_in_process_and_cancel() {
  auto provider = std::make_shared<MemoryShareProvider>();
  nv::host::ServiceRegistry::register_provider(ShareClient::kServiceId, provider);

  ShareClient client;
  assert(client.can_share().value() == true);

  SharePayload payload{};
  payload.title = "NativeView";
  payload.text = "Hello from C++";
  payload.url = "https://nativeview.dev";

  bool done = false;
  (void)client.share(payload, [&](auto res) {
    assert(res.has_value());
    assert(res->outcome == ShareOutcome::Completed);
    assert(res->activityType == "cpp.test.share");
    done = true;
  });
  assert(done);
  assert(provider->shared.size() == 1u);

  // Empty payload reports InvalidArg.
  SharePayload empty{};
  int32_t err_code = 0;
  (void)client.share(empty, [&](auto res) {
    assert(!res.has_value());
    err_code = res.error().code();
  });
  assert(err_code == NV_MOD_INVALID_ARG);

  // Async cancellation.
  provider->hold_pending = true;
  int32_t cancel_code = 0;
  auto handle = client.share(payload, [&](auto res) {
    assert(!res.has_value());
    cancel_code = res.error().code();
  });
  handle.cancel();
  assert(cancel_code == NV_MOD_CANCELLED);
  assert(provider->cancelled_ids.size() == 1u);

  nv::host::ServiceRegistry::unregister_provider(ShareClient::kServiceId);
}

void test_mock_transport_client() {
  auto tx = std::make_shared<MockShareTransport>();
  ShareClient client(tx);

  assert(client.can_share().value() == true);
  SharePayload payload{};
  payload.url = "https://nativeview.dev/share";
  payload.filePaths = {"/tmp/report.pdf"};

  bool settled = false;
  auto h = client.share(payload, [&](auto res) {
    assert(res.has_value());
    assert(res->outcome == ShareOutcome::Dismissed);
    assert(!res->activityType.has_value());
    settled = true;
  });
  assert(settled);
  h.cancel();
  assert(tx->cancelled);
  assert(tx->shared.size() == 1u && tx->shared[0].filePaths.size() == 1u);
}

void test_live_runtime_router_client() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value() && "NV_RUNTIME_LIB must point to libnv_runtime for live share router verification");
  auto session = rt->create_session();
  assert(session.has_value());

  MemoryShareProvider provider;
  ShareHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModShareHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != ShareClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = ShareHostRegistration::wire_to_direct_share(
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
  ShareClient client(tx);

  assert(client.can_share().value() == true);
  SharePayload payload{};
  payload.title = "Live Router Share";
  payload.url = "https://nativeview.dev";
  bool ok = false;
  (void)client.share(payload, [&](auto res) {
    assert(res.has_value());
    assert(res->outcome == ShareOutcome::Completed);
    assert(res->activityType == "cpp.test.share");
    ok = true;
  });
  assert(ok);
  assert(provider.shared.size() == 1u);

  tx->shutdown();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_cancel();
  test_mock_transport_client();
  test_live_runtime_router_client();
  std::cout << "share C++ ShareClient tests passed\n";
  return 0;
}
