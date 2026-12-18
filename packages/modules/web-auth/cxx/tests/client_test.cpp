#include <cassert>
#include <cstring>
#include <future>
#include <iostream>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

#include <nv/host/testing/runtime_loader.hpp>
#include <nv/web_auth/WebAuthHybridSpec.generated.hpp>

using namespace nv::hybrid;

namespace {

class MemoryWebAuthProvider final : public WebAuthProvider {
 public:
  bool canAuthenticate(NvSurfaceToken) override { return true; }

  void authenticate(
      NvSurfaceToken,
      uint64_t request_id,
      const WebAuthRequest& request,
      std::function<void(int32_t, WebAuthResult)> on_done) override {
    if (request.url.rfind("https://", 0) != 0 || request.callbackScheme.empty()) {
      on_done(NV_MOD_INVALID_ARG, WebAuthResult{});
      return;
    }
    if (deferred) {
      std::lock_guard<std::mutex> lk(mu_);
      pending_id_ = request_id;
      pending_cb_ = std::move(on_done);
      return;
    }
    WebAuthResult res{};
    res.outcome = WebAuthOutcome::Completed;
    res.callbackUrl = request.callbackScheme + "://callback?code=cpp-code&state=s1";
    on_done(NV_MOD_OK, std::move(res));
  }

  void cancelSession(NvSurfaceToken) override {
    std::function<void(int32_t, WebAuthResult)> cb;
    {
      std::lock_guard<std::mutex> lk(mu_);
      pending_id_ = 0;
      cb = std::move(pending_cb_);
    }
    if (cb) {
      WebAuthResult res{};
      res.outcome = WebAuthOutcome::Cancelled;
      cb(NV_MOD_OK, std::move(res));
    }
  }

  void cancel(NvSurfaceToken, uint64_t request_id) override {
    std::function<void(int32_t, WebAuthResult)> cb;
    {
      std::lock_guard<std::mutex> lk(mu_);
      if (pending_id_ == request_id) {
        pending_id_ = 0;
        cb = std::move(pending_cb_);
      }
    }
    if (cb) cb(NV_MOD_CANCELLED, WebAuthResult{});
  }

  bool deferred = false;

 private:
  std::mutex mu_;
  uint64_t pending_id_ = 0;
  std::function<void(int32_t, WebAuthResult)> pending_cb_;
};

class MockWebAuthTransport final : public nv::host::ServiceTransport {
 public:
  explicit MockWebAuthTransport(std::shared_ptr<MemoryWebAuthProvider> provider)
      : provider_(std::move(provider)) {}

  nv::host::Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id,
      uint32_t method_id,
      std::span<const uint8_t>) override {
    if (service_id != WebAuthClient::kServiceId) {
      return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "wrong service"));
    }
    if (method_id == NV_MOD_WEB_AUTH_METHOD_CAN_AUTHENTICATE) {
      WireWriter w;
      w.put_bool(provider_->canAuthenticate({0u, 0u}));
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_WEB_AUTH_METHOD_CANCEL_SESSION) {
      provider_->cancelSession({0u, 0u});
      return std::vector<uint8_t>{};
    }
    return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id,
      uint32_t method_id,
      std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, DirectError>)> on_done) override {
    if (service_id != WebAuthClient::kServiceId || method_id != NV_MOD_WEB_AUTH_METHOD_AUTHENTICATE) {
      on_done(nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown async")));
      return {};
    }
    WireReader r(request);
    auto req = WebAuthRequest::decode_wire(r);
    if (!r.ok() || !r.require_end()) {
      on_done(nv::host::Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad request")));
      return {};
    }
    const uint64_t id = ++next_id_;
    provider_->authenticate({0u, 0u}, id, req, [cb = std::move(on_done)](int32_t st, WebAuthResult res) mutable {
      if (st != NV_MOD_OK) {
        cb(nv::host::Unexpected<DirectError>(DirectError(st, "auth failed")));
        return;
      }
      WireWriter w;
      res.encode_wire(w);
      cb(std::vector<uint8_t>(w.bytes().begin(), w.bytes().end()));
    });
    auto prov = provider_;
    return nv::host::AsyncCallHandle([prov, id]() { prov->cancel({0u, 0u}, id); });
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }

 private:
  std::shared_ptr<MemoryWebAuthProvider> provider_;
  uint64_t next_id_ = 0;
};

void exercise_client(const WebAuthClient& client, MemoryWebAuthProvider& provider) {
  auto can = client.can_authenticate();
  assert(can.has_value() && *can);

  WebAuthRequest req{};
  req.url = "https://idp.example.com/authorize?state=s1";
  req.callbackScheme = "nvauth";
  req.ephemeralSession = true;

  std::promise<nv::host::Expected<WebAuthResult, DirectError>> p1;
  auto f1 = p1.get_future();
  auto h1 = client.authenticate(req, [&](auto res) { p1.set_value(std::move(res)); });
  auto r1 = f1.get();
  assert(r1.has_value());
  assert(r1->outcome == WebAuthOutcome::Completed);
  assert(r1->callbackUrl.has_value());
  assert(*r1->callbackUrl == "nvauth://callback?code=cpp-code&state=s1");

  // Validation error path.
  WebAuthRequest bad{};
  bad.url = "javascript:alert(1)";
  bad.callbackScheme = "nvauth";
  std::promise<nv::host::Expected<WebAuthResult, DirectError>> p_bad;
  auto f_bad = p_bad.get_future();
  auto h_bad = client.authenticate(bad, [&](auto res) { p_bad.set_value(std::move(res)); });
  auto r_bad = f_bad.get();
  assert(!r_bad.has_value());
  assert(r_bad.error().code() == NV_MOD_INVALID_ARG);

  // User-facing cancel_session resolves Cancelled.
  provider.deferred = true;
  std::promise<nv::host::Expected<WebAuthResult, DirectError>> p2;
  auto f2 = p2.get_future();
  auto h2 = client.authenticate(req, [&](auto res) { p2.set_value(std::move(res)); });
  auto cancel_res = client.cancel_session();
  assert(cancel_res.has_value());
  auto r2 = f2.get();
  assert(r2.has_value());
  assert(r2->outcome == WebAuthOutcome::Cancelled);
  assert(!r2->callbackUrl.has_value());
  provider.deferred = false;
}

void test_in_process_and_registry() {
  auto provider = std::make_shared<MemoryWebAuthProvider>();
  nv::host::ServiceRegistry::register_provider(WebAuthClient::kServiceId, provider);
  WebAuthClient client;
  exercise_client(client, *provider);
  nv::host::ServiceRegistry::unregister_provider(WebAuthClient::kServiceId);
}

void test_mock_transport() {
  auto provider = std::make_shared<MemoryWebAuthProvider>();
  auto tx = std::make_shared<MockWebAuthTransport>(provider);
  WebAuthClient client(tx);
  exercise_client(client, *provider);
}

void test_live_runtime_router() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  if (!rt.has_value()) return;

  auto session = rt->create_session();
  assert(session.has_value());

  auto provider = std::make_shared<MemoryWebAuthProvider>();
  WebAuthHostRegistration reg(*provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct ReplyBox {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModWebAuthHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != WebAuthClient::kServiceId) return NV_HOST_UNSUPPORTED;
    ReplyBox reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* box = static_cast<ReplyBox*>(done_ctx);
      box->status = st;
      if (ptr && len > 0) box->bytes.assign(ptr, ptr + len);
    };
    const int32_t st = WebAuthHostRegistration::wire_to_direct_web_auth(
        ctx, NvSurfaceToken{0u, 0u}, request_id, method_id, req.ptr, req.len, on_done, &reply);
    if (st < 0) return st;
    if (reply.status < 0) return reply.status;
    if (out_len) *out_len = reply.bytes.size();
    if (reply.bytes.size() > out_cap) return NV_HOST_BUFFER_TOO_SMALL;
    if (!reply.bytes.empty() && out_buf) {
      std::memcpy(out_buf, reply.bytes.data(), reply.bytes.size());
    }
    return NV_HOST_OK;
  };
  assert(session->set_host_callbacks(&hcb) == NV_RUNTIME_OK);

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  WebAuthClient client(router);
  auto can = client.can_authenticate();
  assert(can.has_value() && *can);

  WebAuthRequest req{};
  req.url = "https://idp.example.com/authorize?state=s1";
  req.callbackScheme = "nvauth";
  req.ephemeralSession = true;
  std::promise<nv::host::Expected<WebAuthResult, DirectError>> p;
  auto f = p.get_future();
  auto h = client.authenticate(req, [&](auto res) { p.set_value(std::move(res)); });
  auto res = f.get();
  assert(res.has_value() && res->outcome == WebAuthOutcome::Completed);
  assert(res->callbackUrl.has_value() && *res->callbackUrl == "nvauth://callback?code=cpp-code&state=s1");

  router->shutdown();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_registry();
  test_mock_transport();
  test_live_runtime_router();
  std::cout << "web-auth C++ WebAuthClient tests passed\n";
  return 0;
}
