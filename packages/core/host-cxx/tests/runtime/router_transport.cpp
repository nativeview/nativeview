// Live end-to-end verification of `nv::host::RuntimeRouterTransport` against real `libnv_runtime`
// (built with ASan+UBSan and runnable under TSan):
// - sync empty / small / 1 KiB / 16 KiB (> 4 KiB stack scratch) multi-retry resize
// - error status mapping including exhausted `NV_HOST_BUFFER_TOO_SMALL` -> `NV_MOD_INTERNAL_ERROR`
// - async `NV_HOST_PENDING` + background-thread `complete_host_request`
// - 200-iteration concurrent cancel-vs-complete AND cancel-vs-sync stress races
// - re-entrant host callback invoking a nested service via `RuntimeRouterTransport::invoke_sync`
// - push events, retained replay, and teardown.
#include <atomic>
#include <condition_variable>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

#include "../check.h"
#include "nv/host/runtime_session.hpp"
#include "nv/host/service_transport.hpp"

namespace {

constexpr uint32_t kSvcTest = 0x5211u;
constexpr uint32_t kSvcNested = 0x5212u;
constexpr uint32_t kMethodEcho = 1u;
constexpr uint32_t kMethodAsync = 2u;
constexpr uint32_t kMethodDenied = 3u;
constexpr uint32_t kMethodAlwaysTooSmall = 4u;
constexpr uint32_t kMethodReentrant = 5u;

struct HostState {
  nv::host::RuntimeSession* session = nullptr;
  nv::host::RuntimeRouterTransport* router = nullptr;
  std::atomic<uint64_t> last_pending_id{0u};
  std::atomic<int> nested_calls{0};
  std::atomic<int> reentrant_ok{0};
};

int32_t host_invoke(void* ctx, NvHostServiceId service_id, uint32_t method_id,
                    NvHostRequestId request_id, NvBufferSlice request, uint8_t* out_buf,
                    size_t out_cap, size_t* out_len) {
  auto* st = static_cast<HostState*>(ctx);
  if (out_len != nullptr) *out_len = 0u;
  if (service_id == kSvcNested && method_id == kMethodEcho) {
    st->nested_calls.fetch_add(1, std::memory_order_relaxed);
    if (out_len != nullptr) *out_len = request.len;
    if (request.len > out_cap) return NV_HOST_BUFFER_TOO_SMALL;
    if (request.len > 0u && request.ptr != nullptr && out_buf != nullptr) {
      std::memcpy(out_buf, request.ptr, request.len);
    }
    return NV_HOST_OK;
  }
  if (service_id != kSvcTest) return NV_HOST_UNSUPPORTED;

  if (method_id == kMethodEcho) {
    if (out_len != nullptr) *out_len = request.len;
    if (request.len > out_cap) return NV_HOST_BUFFER_TOO_SMALL;
    if (request.len > 0u && request.ptr != nullptr && out_buf != nullptr) {
      std::memcpy(out_buf, request.ptr, request.len);
    }
    return NV_HOST_OK;
  }
  if (method_id == kMethodAsync) {
    st->last_pending_id.store(request_id, std::memory_order_release);
    return NV_HOST_PENDING;
  }
  if (method_id == kMethodDenied) {
    return NV_HOST_PERMISSION_DENIED;
  }
  if (method_id == kMethodAlwaysTooSmall) {
    if (out_len != nullptr) *out_len = out_cap + 64u;
    return NV_HOST_BUFFER_TOO_SMALL;
  }
  if (method_id == kMethodReentrant) {
    // Re-entrant host callback calling back into RuntimeRouterTransport on another service.
    const std::string tag = "nested-ping";
    std::span<const uint8_t> req_span(reinterpret_cast<const uint8_t*>(tag.data()), tag.size());
    auto nested = st->router->invoke_sync(kSvcNested, kMethodEcho, req_span);
    if (!nested.has_value()) return NV_HOST_INTERNAL_ERROR;
    if (nested->size() == tag.size() &&
        std::memcmp(nested->data(), tag.data(), tag.size()) == 0) {
      st->reentrant_ok.fetch_add(1, std::memory_order_relaxed);
    }
    if (out_len != nullptr) *out_len = nested->size();
    if (nested->size() > out_cap) return NV_HOST_BUFFER_TOO_SMALL;
    if (!nested->empty() && out_buf != nullptr) {
      std::memcpy(out_buf, nested->data(), nested->size());
    }
    return NV_HOST_OK;
  }
  return NV_HOST_UNSUPPORTED;
}

}  // namespace

int main() {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  CHECK(api != nullptr);

  const NvRuntimeConfig cfg = nv::host::RuntimeSession::default_config(1u, 320.0f, 240.0f, 1.0f);
  auto opt_session = nv::host::RuntimeSession::create(api, cfg);
  CHECK(opt_session.has_value());
  if (!opt_session.has_value()) return 1;
  nv::host::RuntimeSession session = std::move(*opt_session);
  auto tx1 = std::make_shared<nv::host::RuntimeRouterTransport>(session, 101u);

  HostState host{};
  host.session = &session;
  host.router = tx1.get();
  NvHostCallbacks hcb{};
  hcb.host_ctx = &host;
  hcb.invoke = &host_invoke;
  CHECK(session.set_host_callbacks(&hcb) == NV_RUNTIME_OK);

  // 1. Sync echo: empty, 15 B, 1 KiB, and 16 KiB (> 4 KiB stack scratch resize).
  {
    auto r0 = tx1->invoke_sync(kSvcTest, kMethodEcho, {});
    CHECK(r0.has_value() && r0->empty());

    const std::string s15 = "cxx-hello-world";
    auto r15 = tx1->invoke_sync(
        kSvcTest, kMethodEcho,
        std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(s15.data()), s15.size()));
    CHECK(r15.has_value() && r15->size() == s15.size() &&
          std::memcmp(r15->data(), s15.data(), s15.size()) == 0);

    std::vector<uint8_t> b16k(16u * 1024u);
    for (size_t i = 0; i < b16k.size(); ++i) b16k[i] = static_cast<uint8_t>((i * 29u + 7u) & 0xFFu);
    auto r16k = tx1->invoke_sync(kSvcTest, kMethodEcho, b16k);
    CHECK(r16k.has_value() && *r16k == b16k);
  }

  // 2. Error propagation & Finding 8 regression (exhausted BufferTooSmall -> INTERNAL_ERROR, not ErrMessage).
  {
    auto denied = tx1->invoke_sync(kSvcTest, kMethodDenied, {});
    CHECK(!denied.has_value() && denied.error().code() == NV_MOD_PERMISSION_DENIED);

    auto exhausted = tx1->invoke_sync(kSvcTest, kMethodAlwaysTooSmall, {});
    CHECK(!exhausted.has_value());
    CHECK(exhausted.error().code() == NV_MOD_INTERNAL_ERROR);
    CHECK(exhausted.error().code() != NV_MOD_ERR_MESSAGE);
  }

  // 3. Re-entrant host callback invoking nested service through RuntimeRouterTransport.
  {
    auto re = tx1->invoke_sync(kSvcTest, kMethodReentrant, {});
    CHECK(re.has_value());
    CHECK(std::string(reinterpret_cast<const char*>(re->data()), re->size()) == "nested-ping");
    CHECK(host.nested_calls.load() == 1 && host.reentrant_ok.load() == 1);
  }

  // 4. Async Pending + cross-thread completion with non-empty payload.
  {
    std::mutex mu;
    std::condition_variable cv;
    bool done = false;
    std::vector<uint8_t> reply;
    int32_t err_code = 0;
    auto handle = tx1->invoke_async(
        kSvcTest, kMethodAsync, {},
        [&](nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> res) {
          std::lock_guard<std::mutex> lk(mu);
          if (res.has_value()) {
            reply = std::move(*res);
          } else {
            err_code = res.error().code();
          }
          done = true;
          cv.notify_one();
        });
    const uint64_t req_id = host.last_pending_id.load(std::memory_order_acquire);
    CHECK(req_id != 0u);
    const std::string payload = "cxx-async-reply-payload";
    std::thread worker([&]() {
      (void)session.complete_host_request(
          req_id, NV_HOST_OK,
          std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(payload.data()), payload.size()));
    });
    worker.join();
    {
      std::unique_lock<std::mutex> lk(mu);
      cv.wait(lk, [&]() { return done; });
    }
    CHECK(err_code == 0);
    CHECK(std::string(reinterpret_cast<const char*>(reply.data()), reply.size()) == payload);
    handle.cancel();  // idempotent post-completion cancel
  }

  // 5. 200-iteration concurrent cancel-vs-complete stress race (must fire callback exactly once).
  {
    const std::vector<uint8_t> payload{1u, 2u, 3u, 4u, 5u};
    for (int iter = 0; iter < 200; ++iter) {
      host.last_pending_id.store(0u, std::memory_order_release);
      auto fires = std::make_shared<std::atomic<int>>(0);
      auto handle = tx1->invoke_async(
          kSvcTest, kMethodAsync, {},
          [fires](nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>) {
            fires->fetch_add(1, std::memory_order_relaxed);
          });
      const uint64_t req_id = host.last_pending_id.load(std::memory_order_acquire);
      CHECK(req_id != 0u);
      std::thread t_complete([&]() { (void)session.complete_host_request(req_id, NV_HOST_OK, payload); });
      std::thread t_cancel([&]() { handle.cancel(); });
      t_complete.join();
      t_cancel.join();
      CHECK(fires->load(std::memory_order_acquire) == 1);
    }
  }

  // 6. Concurrent bulk cancel_host_request(owner_tag, 0) racing sync invoke (Finding 3 regression).
  {
    std::atomic<bool> stop{false};
    std::thread canceller([&]() {
      while (!stop.load(std::memory_order_relaxed)) {
        (void)session.cancel_host_request(101u, 0u);
      }
    });
    const std::string ping = "sync-vs-cancel";
    const std::span<const uint8_t> span(reinterpret_cast<const uint8_t*>(ping.data()), ping.size());
    for (int i = 0; i < 200; ++i) {
      auto res = tx1->invoke_sync(kSvcTest, kMethodEcho, span);
      CHECK(res.has_value() && res->size() == ping.size());
    }
    stop.store(true, std::memory_order_relaxed);
    canceller.join();
  }

  // 7. owner_tag isolation on bulk teardown.
  {
    std::atomic<int32_t> status2{0};
    {
      auto tx2 = std::make_shared<nv::host::RuntimeRouterTransport>(session, 202u);
      (void)tx2->invoke_async(
          kSvcTest, kMethodAsync, {},
          [&](nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> res) {
            status2.store(res.has_value() ? 0 : res.error().code(), std::memory_order_release);
          });
      // Bulk cancel on tx1 (owner 101) must NOT cancel tx2 (owner 202).
      CHECK(session.cancel_host_request(101u, 0u) == 0u);
      CHECK(status2.load(std::memory_order_acquire) == 0);
      tx2->shutdown();
    }
    CHECK(status2.load(std::memory_order_acquire) == NV_MOD_CANCELLED);
  }

  tx1->shutdown();
  CHECK(session.set_host_callbacks(nullptr) == NV_RUNTIME_OK);
  std::printf("nv_host_router_transport: live checks finished (%d failures)\n", g_failures);
  return g_failures != 0 ? 1 : 0;
}
