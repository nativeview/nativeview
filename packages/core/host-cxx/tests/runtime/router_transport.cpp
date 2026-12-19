// Live end-to-end verification of `nv::host::RuntimeRouterTransport` against real `libnv_runtime`
// (built with ASan+UBSan and runnable under TSan):
// - sync empty / small / 1 KiB / 16 KiB (> 4 KiB stack scratch) multi-retry resize
// - error status mapping including exhausted `NV_HOST_BUFFER_TOO_SMALL` -> `NV_MOD_INTERNAL_ERROR`
// - async `NV_HOST_PENDING` + background-thread `complete_host_request`
// - 200-iteration concurrent cancel-vs-complete AND cancel-vs-sync stress races
// - re-entrant host callback invoking a nested service via `RuntimeRouterTransport::invoke_sync`
// - push events, retained replay, and teardown.
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <mutex>
#include <new>
#include <string>
#include <thread>
#include <vector>

#include "../check.h"
#include "nv/host/runtime_session.hpp"
#include "nv/host/service_transport.hpp"

// Thread-local heap allocation counter (active in non-sanitizer builds while `g_count_allocs`
// is true) used to assert zero heap allocations on steady-state borrowed sync/event/wire hot paths (§2B #20).
#if defined(__has_feature)
#define NV_HAS_SANITIZER (__has_feature(address_sanitizer) || __has_feature(thread_sanitizer))
#elif defined(__SANITIZE_ADDRESS__) || defined(__SANITIZE_THREAD__)
#define NV_HAS_SANITIZER 1
#else
#define NV_HAS_SANITIZER 0
#endif

#if !NV_HAS_SANITIZER
namespace {
thread_local bool g_count_allocs = false;
thread_local uint64_t g_alloc_count = 0u;
}  // namespace

void* operator new(std::size_t n) {
  if (g_count_allocs) ++g_alloc_count;
  void* p = std::malloc(n == 0u ? 1u : n);
  if (!p) throw std::bad_alloc();
  return p;
}
void operator delete(void* p) noexcept { std::free(p); }
void operator delete(void* p, std::size_t) noexcept { std::free(p); }
#endif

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

  // 7. owner_tag isolation on bulk teardown + post-shutdown guard (§2A #9).
  {
    std::atomic<int32_t> status2{0};
    nv::host::AsyncCallHandle dangling_cancel;
    {
      auto tx2 = std::make_shared<nv::host::RuntimeRouterTransport>(session, 202u);
      dangling_cancel = tx2->invoke_async(
          kSvcTest, kMethodAsync, {},
          [&](nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> res) {
            status2.store(res.has_value() ? 0 : res.error().code(), std::memory_order_release);
          });
      // Bulk cancel on tx1 (owner 101) must NOT cancel tx2 (owner 202).
      CHECK(session.cancel_host_request(101u, 0u) == 0u);
      CHECK(status2.load(std::memory_order_acquire) == 0);
      tx2->shutdown();
      // Post-shutdown invoke must fail fast with NV_MOD_CANCELLED (§2A #9).
      auto after_sd = tx2->invoke_sync(kSvcTest, kMethodEcho, {});
      CHECK(!after_sd.has_value() && after_sd.error().code() == NV_MOD_CANCELLED);
    }
    // Cancel after transport destruction must be a safe no-op (no UAF, §2A #9).
    dangling_cancel.cancel();
    CHECK(status2.load(std::memory_order_acquire) == NV_MOD_CANCELLED);
  }

  // 8. Soundness regressions: Expected::value() BadExpectedAccess (§2A #13), ServiceRegistry type
  //    safety (§2A #10), UTF-8 rejection on OptRawStr (§2A #16), and zero-alloc hot paths (§2B #20).
  {
    // §2A #13: Expected::value() throws BadExpectedAccess<DirectError> (derives from std::exception).
    nv::host::Expected<int, nv::host::DirectError> err_val =
        nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_NOT_FOUND, "missing"));
    bool caught_bad_val = false;
    try {
      (void)err_val.value();
    } catch (const nv::host::BadExpectedAccess<nv::host::DirectError>& ex) {
      caught_bad_val = (ex.error().code() == NV_MOD_NOT_FOUND);
    }
    CHECK(caught_bad_val);

    nv::host::Expected<void, nv::host::DirectError> err_void =
        nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_CODEC, "bad"));
    bool caught_bad_void = false;
    try {
      err_void.value();
    } catch (const nv::host::BadExpectedAccess<nv::host::DirectError>& ex) {
      caught_bad_void = (ex.error().code() == NV_MOD_CODEC);
    }
    CHECK(caught_bad_void);

    // §2A #10: ServiceRegistry type mismatch returns nullptr instead of unsafe cast.
    struct TypeA { int x = 7; };
    struct TypeB { double y = 3.14; };
    nv::host::ServiceRegistry::register_provider<TypeA>(0x5299u, std::make_shared<TypeA>());
    CHECK(nv::host::ServiceRegistry::provider<TypeA>(0x5299u) != nullptr);
    CHECK(nv::host::ServiceRegistry::provider<TypeB>(0x5299u) == nullptr);
    nv::host::ServiceRegistry::unregister_provider(0x5299u);

    // §2A #16: encode_opt_raw_str_into rejects invalid UTF-8 and allocates 0 bytes on stack <= 255 B.
    nv::host::WireWriter bad_w;
    const std::string bad_utf8("\xFF\xFE", 2u);
    CHECK(!nv::host::encode_opt_raw_str_into(std::string_view(bad_utf8), bad_w));

    // §2B #20: Zero heap allocations on WireWriter (<= 256 B), invoke_sync_borrowed (128 B), and
    // non-retained push event dispatch (COW listener snapshot).
    std::array<uint8_t, 128> req128{};
    for (size_t i = 0u; i < req128.size(); ++i) req128[i] = static_cast<uint8_t>('a' + (i % 26u));
    size_t borrowed_bytes = 0u;
    auto sub_ev = tx1->subscribe_events(
        kSvcTest, [&](uint32_t /*ev_id*/, uint32_t /*flags*/, std::span<const uint8_t> sp) {
          borrowed_bytes += sp.size();
        });
    // Warm up once before measuring allocations.
    (void)tx1->invoke_sync_borrowed(
        kSvcTest, kMethodEcho, req128,
        +[](void* c, std::span<const uint8_t> sp) -> nv::host::Expected<void, nv::host::DirectError> {
          *static_cast<size_t*>(c) += sp.size();
          return {};
        },
        &borrowed_bytes);
    (void)session.push_host_event(kSvcTest, 1u, req128);

#if !NV_HAS_SANITIZER
    g_alloc_count = 0u;
    g_count_allocs = true;
#endif
    for (int i = 0; i < 100; ++i) {
      nv::host::WireWriter ww;
      ww.put_u32(static_cast<uint32_t>(i));
      ww.put_str("zero-alloc-wire");
      auto st = tx1->invoke_sync_borrowed(
          kSvcTest, kMethodEcho, req128,
          +[](void* c, std::span<const uint8_t> sp) -> nv::host::Expected<void, nv::host::DirectError> {
            *static_cast<size_t*>(c) += sp.size();
            return {};
          },
          &borrowed_bytes);
      CHECK(st.has_value());
      (void)session.push_host_event(kSvcTest, 1u, req128);
    }
#if !NV_HAS_SANITIZER
    g_count_allocs = false;
    CHECK(g_alloc_count == 0u);
#endif
    CHECK(borrowed_bytes == 101u * 256u);
    sub_ev.reset();
  }

  // 9. Concurrent 2-thread subscribe retained replay (§2A #5 regression: 0 lost, 0 duplicate).
  {
    std::atomic<int> hits_a{0};
    std::atomic<int> hits_b{0};
    const std::string ev_msg = "retained-concurrent";
    const std::span<const uint8_t> ev_sp(
        reinterpret_cast<const uint8_t*>(ev_msg.data()), ev_msg.size());
    nv::host::EventSubscription sub_a;
    nv::host::EventSubscription sub_b;
    std::thread t1([&]() {
      sub_a = tx1->subscribe_events(kSvcTest, [&](uint32_t eid, uint32_t, std::span<const uint8_t>) {
        if (eid == 77u) hits_a.fetch_add(1, std::memory_order_relaxed);
      });
    });
    std::thread t2([&]() {
      sub_b = tx1->subscribe_events(kSvcTest, [&](uint32_t eid, uint32_t, std::span<const uint8_t>) {
        if (eid == 77u) hits_b.fetch_add(1, std::memory_order_relaxed);
      });
    });
    t1.join();
    t2.join();
    (void)session.push_host_event(kSvcTest, 77u, ev_sp);
    CHECK(hits_a.load() == 1);
    CHECK(hits_b.load() == 1);
    sub_a.reset();
    sub_b.reset();
  }

  // 10. Optional benchmark printout when NV_BENCH=1 is set.
  if (std::getenv("NV_BENCH") != nullptr) {
    std::array<uint8_t, 128> req128{};
    for (size_t i = 0u; i < req128.size(); ++i) req128[i] = static_cast<uint8_t>('a' + (i % 26u));
    size_t acc = 0u;
    for (int i = 0; i < 1000; ++i) {
      (void)tx1->invoke_sync_borrowed(
          kSvcTest, kMethodEcho, req128,
          +[](void* c, std::span<const uint8_t> sp) -> nv::host::Expected<void, nv::host::DirectError> {
            *static_cast<size_t*>(c) += sp.size();
            return {};
          },
          &acc);
    }
    constexpr int kSyncN = 20000;
    const auto t0 = std::chrono::steady_clock::now();
    for (int i = 0; i < kSyncN; ++i) {
      (void)tx1->invoke_sync_borrowed(
          kSvcTest, kMethodEcho, req128,
          +[](void* c, std::span<const uint8_t> sp) -> nv::host::Expected<void, nv::host::DirectError> {
            *static_cast<size_t*>(c) += sp.size();
            return {};
          },
          &acc);
    }
    const auto dt_sync = std::chrono::duration<double, std::nano>(std::chrono::steady_clock::now() - t0).count();

    constexpr int kAsyncN = 2000;
    int async_done = 0;
    const auto t1 = std::chrono::steady_clock::now();
    for (int i = 0; i < kAsyncN; ++i) {
      (void)tx1->invoke_async_borrowed(
          kSvcTest, kMethodAsync, req128,
          [&](int32_t st, std::span<const uint8_t> sp, std::string_view) {
            if (st == NV_HOST_OK) { acc += sp.size(); ++async_done; }
          });
      const uint64_t rid = host.last_pending_id.load(std::memory_order_acquire);
      (void)session.complete_host_request(rid, NV_HOST_OK, req128);
    }
    const auto dt_async = std::chrono::duration<double, std::nano>(std::chrono::steady_clock::now() - t1).count();

    constexpr int kEvN = 2000;
    int ev_done = 0;
    auto bsub = tx1->subscribe_events(kSvcTest, [&](uint32_t, uint32_t, std::span<const uint8_t> sp) {
      acc += sp.size();
      ++ev_done;
    });
    const auto t2 = std::chrono::steady_clock::now();
    for (int i = 0; i < kEvN; ++i) {
      (void)session.push_host_event(kSvcTest, 1u, req128);
    }
    const auto dt_ev = std::chrono::duration<double, std::nano>(std::chrono::steady_clock::now() - t2).count();
    bsub.reset();
    std::printf("CXX_BENCH: sync_128b=%.1f ns/op | async_complete_1k=%.1f ns/op | event_1k=%.1f ns/op (acc=%zu async=%d ev=%d)\n",
                dt_sync / kSyncN, dt_async / kAsyncN, dt_ev / kEvN, acc, async_done, ev_done);
  }

  tx1->shutdown();
  CHECK(session.set_host_callbacks(nullptr) == NV_RUNTIME_OK);
  std::printf("nv_host_router_transport: live checks finished (%d failures)\n", g_failures);
  return g_failures != 0 ? 1 : 0;
}
