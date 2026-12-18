// C++20 AiClient tests covering default ServiceRegistry, in-process provider with async
// cancellation, wire ServiceTransport, and live libnv_runtime router transport.

#include <nv/ai/AiHybridSpec.generated.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/host/testing/runtime_loader.hpp>

#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <span>
#include <string>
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
using nv::hybrid::AiAvailability;
using nv::hybrid::AiCapabilities;
using nv::hybrid::AiClient;
using nv::hybrid::AiGenerationRequest;
using nv::hybrid::AiGenerationResponse;
using nv::hybrid::AiHostRegistration;
using nv::hybrid::AiLocality;
using nv::hybrid::AiMessage;
using nv::hybrid::AiMessageRole;
using nv::hybrid::AiProvider;
using nv::hybrid::SmartReplyEntry;
using nv::hybrid::SmartReplyRequest;
using nv::hybrid::SmartReplySuggestion;

class MemoryAiProvider final : public AiProvider {
 public:
  bool defer_generate = false;
  uint64_t last_cancelled = 0u;
  std::map<uint64_t, std::function<void(int32_t, AiGenerationResponse)>> pending_generate;

  AiAvailability availability(NvSurfaceToken) override { return AiAvailability::Available; }

  AiCapabilities capabilities(NvSurfaceToken) override {
    AiCapabilities c{};
    c.onDevice = true;
    c.supportsRemote = false;
    c.supportsTextGeneration = true;
    c.supportsSmartReply = true;
    c.supportsStreaming = false;
    c.backendName = "cxx-memory-ai";
    return c;
  }

  void generateText(NvSurfaceToken,
                    uint64_t request_id,
                    const AiGenerationRequest& request,
                    std::function<void(int32_t, AiGenerationResponse)> on_done) override {
    if (request.locality.has_value() && *request.locality == AiLocality::RemoteOnly) {
      on_done(NV_MOD_UNSUPPORTED, AiGenerationResponse{});
      return;
    }
    if (defer_generate) {
      pending_generate[request_id] = std::move(on_done);
      return;
    }
    AiGenerationResponse resp{};
    resp.text = request.messages.empty() ? "empty" : ("echo:" + request.messages.back().content);
    resp.model = "cxx-memory-ai";
    resp.finishReason = "stop";
    on_done(NV_MOD_OK, std::move(resp));
  }

  void suggestReplies(
      NvSurfaceToken,
      uint64_t,
      const SmartReplyRequest& request,
      std::function<void(int32_t, std::vector<SmartReplySuggestion>)> on_done) override {
    std::vector<SmartReplySuggestion> out;
    const size_t limit = request.maxSuggestions == 0u ? 3u : request.maxSuggestions;
    if (!request.entries.empty()) {
      out.push_back(SmartReplySuggestion{"Sounds good!", 0.92f});
      if (limit >= 2u) {
        out.push_back(SmartReplySuggestion{"Let me check.", 0.78f});
      }
    }
    on_done(NV_MOD_OK, std::move(out));
  }

  void cancel(NvSurfaceToken, uint64_t request_id) override {
    last_cancelled = request_id;
    auto it = pending_generate.find(request_id);
    if (it != pending_generate.end()) {
      auto cb = std::move(it->second);
      pending_generate.erase(it);
      cb(NV_MOD_CANCELLED, AiGenerationResponse{});
    }
  }
};

class WireAiTransport final : public ServiceTransport {
 public:
  MemoryAiProvider backend;
  uint64_t next_id = 1u;

  Expected<std::vector<uint8_t>, DirectError> invoke_sync(
      uint32_t service_id,
      uint32_t method_id,
      std::span<const uint8_t> request) override {
    if (service_id != AiClient::kServiceId) {
      return Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "wrong service"));
    }
    if (!request.empty()) {
      return Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "unexpected payload"));
    }
    const NvSurfaceToken surface{0u, 0u};
    WireWriter w;
    switch (method_id) {
      case NV_MOD_AI_METHOD_AVAILABILITY:
        w.put_u8(static_cast<uint8_t>(backend.availability(surface)));
        return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
      case NV_MOD_AI_METHOD_CAPABILITIES:
        backend.capabilities(surface).encode_wire(w);
        return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
      default:
        return Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown sync method"));
    }
  }

  AsyncCallHandle invoke_async(
      uint32_t service_id,
      uint32_t method_id,
      std::span<const uint8_t> request,
      std::function<void(Expected<std::vector<uint8_t>, DirectError>)> on_done) override {
    if (service_id != AiClient::kServiceId) {
      if (on_done) on_done(Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "wrong service")));
      return {};
    }
    const uint64_t req_id = next_id++;
    const NvSurfaceToken surface{0u, 0u};
    WireReader r(request);
    if (method_id == NV_MOD_AI_METHOD_GENERATE_TEXT) {
      const auto req = AiGenerationRequest::decode_wire(r);
      if (!r.require_end()) {
        if (on_done) on_done(Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "trailing bytes")));
        return {};
      }
      backend.generateText(surface, req_id, req,
                           [cb = std::move(on_done)](int32_t st, AiGenerationResponse resp) mutable {
                             if (!cb) return;
                             if (st != NV_MOD_OK) {
                               cb(Unexpected<DirectError>(DirectError(st, "generate_text failed")));
                               return;
                             }
                             WireWriter w;
                             resp.encode_wire(w);
                             const auto b = w.bytes();
                             cb(std::vector<uint8_t>(b.begin(), b.end()));
                           });
      return AsyncCallHandle([this, req_id]() { backend.cancel({0u, 0u}, req_id); });
    }
    if (method_id == NV_MOD_AI_METHOD_SUGGEST_REPLIES) {
      const auto req = SmartReplyRequest::decode_wire(r);
      if (!r.require_end()) {
        if (on_done) on_done(Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "trailing bytes")));
        return {};
      }
      backend.suggestReplies(
          surface, req_id, req,
          [cb = std::move(on_done)](int32_t st, std::vector<SmartReplySuggestion> list) mutable {
            if (!cb) return;
            if (st != NV_MOD_OK) {
              cb(Unexpected<DirectError>(DirectError(st, "suggest_replies failed")));
              return;
            }
            WireWriter w;
            w.put_len(list.size());
            for (const auto& s : list) s.encode_wire(w);
            const auto b = w.bytes();
            cb(std::vector<uint8_t>(b.begin(), b.end()));
          });
      return AsyncCallHandle([this, req_id]() { backend.cancel({0u, 0u}, req_id); });
    }
    if (on_done) on_done(Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown method")));
    return {};
  }

  EventSubscription subscribe_events(
      uint32_t,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }
};

void test_in_process_default_registry_and_cancel() {
  ServiceRegistry::clear();

  AiClient empty_client;
  assert(!empty_client.availability().has_value());

  auto provider = std::make_shared<MemoryAiProvider>();
  ServiceRegistry::register_provider(AiClient::kServiceId, provider);

  AiClient client;
  assert(client.availability().value() == AiAvailability::Available);
  auto caps = client.capabilities();
  assert(caps.has_value() && caps->onDevice && caps->supportsTextGeneration);
  assert(caps->backendName == "cxx-memory-ai");

  AiGenerationRequest gen_req{};
  gen_req.systemPrompt = "Be brief";
  gen_req.messages.push_back(AiMessage{AiMessageRole::User, "Hello AI", std::nullopt, std::nullopt});
  gen_req.maxTokens = 64u;
  gen_req.temperature = 0.2f;
  gen_req.locality = AiLocality::LocalOnly;

  std::string out_text;
  (void)client.generate_text(gen_req, [&](auto res) {
    assert(res.has_value());
    out_text = res->text;
  });
  assert(out_text == "echo:Hello AI");

  // RemoteOnly rejected with UNSUPPORTED.
  gen_req.locality = AiLocality::RemoteOnly;
  int32_t err_code = 0;
  (void)client.generate_text(gen_req, [&](auto res) {
    assert(!res.has_value());
    err_code = res.error().code();
  });
  assert(err_code == NV_MOD_UNSUPPORTED);

  // Mid-flight cancellation routes through provider.cancel.
  provider->defer_generate = true;
  gen_req.locality = AiLocality::LocalOnly;
  int32_t cancel_code = 0;
  auto handle = client.generate_text(gen_req, [&](auto res) {
    assert(!res.has_value());
    cancel_code = res.error().code();
  });
  handle.cancel();
  assert(provider->last_cancelled != 0u && cancel_code == NV_MOD_CANCELLED);
  provider->defer_generate = false;

  // Smart replies.
  SmartReplyRequest sr_req{};
  sr_req.entries.push_back(SmartReplyEntry{"sam", "Sam", "Lunch at noon?", false, 1700000000000});
  sr_req.maxSuggestions = 2u;
  sr_req.toneHint = "casual";
  size_t reply_count = 0u;
  (void)client.suggest_replies(sr_req, [&](auto res) {
    assert(res.has_value());
    reply_count = res->size();
  });
  assert(reply_count == 2u);

  ServiceRegistry::clear();
}

void test_wire_transport() {
  auto tx = std::make_shared<WireAiTransport>();
  AiClient client(tx);

  assert(client.availability().value() == AiAvailability::Available);
  assert(client.capabilities().value().supportsSmartReply);

  AiGenerationRequest req{};
  req.messages.push_back(AiMessage{AiMessageRole::User, "Ping", std::nullopt, std::nullopt});
  std::string got;
  (void)client.generate_text(req, [&](auto res) {
    assert(res.has_value());
    got = res->text;
  });
  assert(got == "echo:Ping");

  SmartReplyRequest sr{};
  sr.entries.push_back(SmartReplyEntry{"u1", std::nullopt, "Ready?", false, 100});
  sr.maxSuggestions = 1u;
  std::string first_reply;
  (void)client.suggest_replies(sr, [&](auto res) {
    assert(res.has_value() && res->size() == 1u);
    first_reply = (*res)[0].text;
  });
  assert(first_reply == "Sounds good!");
}

void test_live_runtime_router() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value() && "NV_RUNTIME_LIB must point to libnv_runtime");
  auto session = rt->create_session();
  assert(session.has_value());

  MemoryAiProvider provider;
  AiHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModAiHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != AiClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = AiHostRegistration::wire_to_direct_ai(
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
  AiClient client(tx);

  assert(client.availability().value() == AiAvailability::Available);
  auto caps = client.capabilities();
  assert(caps.has_value() && caps->backendName == "cxx-memory-ai");

  AiGenerationRequest req{};
  req.messages.push_back(AiMessage{AiMessageRole::User, "LiveRouter", std::nullopt, std::nullopt});
  std::string live_text;
  (void)client.generate_text(req, [&](auto res) {
    assert(res.has_value());
    live_text = res->text;
  });
  assert(live_text == "echo:LiveRouter");

  tx.reset();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_default_registry_and_cancel();
  test_wire_transport();
  test_live_runtime_router();
  std::printf("ai C++ AiClient tests passed\n");
  return 0;
}
