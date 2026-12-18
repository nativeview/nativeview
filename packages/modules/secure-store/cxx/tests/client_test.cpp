#include <nv/host/testing/runtime_loader.hpp>
#include <nv/secure_store/SecureStoreHybridSpec.generated.hpp>

#include <cassert>
#include <cstdint>
#include <cstring>
#include <iostream>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>

namespace {

using nv::host::DirectError;
using nv::host::Expected;
using nv::host::ServiceRegistry;
using nv::host::ServiceTransport;
using nv::host::Unexpected;
using nv::host::WireReader;
using nv::host::WireWriter;
using nv::hybrid::SecureStoreClient;
using nv::hybrid::SecureStoreHostRegistration;
using nv::hybrid::SecureStoreProvider;

void validate_key(std::string_view service, std::string_view account) {
  if (service.empty() || account.empty() ||
      service.find('\0') != std::string_view::npos ||
      account.find('\0') != std::string_view::npos) {
    throw DirectError(NV_MOD_INVALID_ARG, "service and account must be non-empty without NUL");
  }
}

class MemorySecureStoreProvider final : public SecureStoreProvider {
 public:
  std::optional<std::vector<uint8_t>> get(NvSurfaceToken, std::string_view service,
                                          std::string_view account) override {
    validate_key(service, account);
    auto it = entries.find({std::string(service), std::string(account)});
    if (it == entries.end()) return std::nullopt;
    return it->second;
  }

  void set(NvSurfaceToken, std::string_view service, std::string_view account,
           std::span<const uint8_t> secret) override {
    validate_key(service, account);
    entries[{std::string(service), std::string(account)}] =
        std::vector<uint8_t>(secret.begin(), secret.end());
  }

  bool delete_(NvSurfaceToken, std::string_view service, std::string_view account) override {
    validate_key(service, account);
    return entries.erase({std::string(service), std::string(account)}) > 0u;
  }

  std::map<std::pair<std::string, std::string>, std::vector<uint8_t>> entries;
};

class MockSecureStoreTransport final : public ServiceTransport {
 public:
  Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    assert(service_id == SecureStoreClient::kServiceId);
    WireReader r(request);
    try {
      if (method_id == NV_MOD_SECURE_STORE_METHOD_GET) {
        const auto svc = std::string(r.read_str());
        const auto acct = std::string(r.read_str());
        if (!r.ok() || !r.require_end()) return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad get"));
        auto val = backing.get({0u, 0u}, svc, acct);
        if (!val.has_value()) return std::vector<uint8_t>{0u};
        std::vector<uint8_t> out;
        out.push_back(1u);
        out.insert(out.end(), val->begin(), val->end());
        return out;
      }
      if (method_id == NV_MOD_SECURE_STORE_METHOD_SET) {
        const auto svc = std::string(r.read_str());
        const auto acct = std::string(r.read_str());
        const auto sec = r.read_bytes();
        if (!r.ok() || !r.require_end()) return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad set"));
        backing.set({0u, 0u}, svc, acct, sec);
        return std::vector<uint8_t>{};
      }
      if (method_id == NV_MOD_SECURE_STORE_METHOD_DELETE) {
        const auto svc = std::string(r.read_str());
        const auto acct = std::string(r.read_str());
        if (!r.ok() || !r.require_end()) return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "bad delete"));
        const bool removed = backing.delete_({0u, 0u}, svc, acct);
        return std::vector<uint8_t>{static_cast<uint8_t>(removed ? 1u : 0u)};
      }
      return Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
    } catch (const DirectError& e) {
      return Unexpected<DirectError>(e);
    }
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t, uint32_t, std::span<const uint8_t>,
      std::function<void(Expected<std::vector<uint8_t>, DirectError>)> on_done) override {
    on_done(Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "sync-only")));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }

  MemorySecureStoreProvider backing;
};

void exercise_client(const SecureStoreClient& client) {
  assert(!client.get("com.example.app", "token").value().has_value());
  const std::vector<uint8_t> bin{0x00u, 0x01u, 0x7Fu, 0xFFu, 0x42u};
  assert(client.set("com.example.app", "token", bin).has_value());
  auto got = client.get("com.example.app", "token").value();
  assert(got.has_value() && *got == bin);

  // Empty payload is distinct from absent.
  const std::vector<uint8_t> empty{};
  assert(client.set("com.example.app", "empty", empty).has_value());
  auto got_empty = client.get("com.example.app", "empty").value();
  assert(got_empty.has_value() && got_empty->empty());

  // Validation rejects empty keys.
  assert(client.get("", "token").error().code() == NV_MOD_INVALID_ARG);
  assert(client.set("com.example.app", "", bin).error().code() == NV_MOD_INVALID_ARG);

  // Idempotent delete.
  assert(client.delete_("com.example.app", "token").value() == true);
  assert(client.delete_("com.example.app", "token").value() == false);
  assert(!client.get("com.example.app", "token").value().has_value());
}

void test_in_process_and_default_registry() {
  auto provider = std::make_shared<MemorySecureStoreProvider>();
  ServiceRegistry::register_provider(SecureStoreClient::kServiceId, provider);
  SecureStoreClient client;
  exercise_client(client);
  ServiceRegistry::unregister_provider(SecureStoreClient::kServiceId);
}

void test_mock_transport() {
  auto tx = std::make_shared<MockSecureStoreTransport>();
  SecureStoreClient client(tx);
  exercise_client(client);
}

void test_live_runtime_router() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value());
  auto session = rt->create_session();
  assert(session.has_value());

  MemorySecureStoreProvider provider;
  SecureStoreHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModSecureStoreHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != SecureStoreClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = SecureStoreHostRegistration::wire_to_direct_secure_store(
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
  SecureStoreClient client(tx);
  exercise_client(client);

  tx->shutdown();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_default_registry();
  test_mock_transport();
  test_live_runtime_router();
  std::cout << "secure-store C++ SecureStoreClient tests passed\n";
  return 0;
}
