// `nve::linking_cxx` contract conformance (shared by every C++/ObjC++/JNI Linking leaf): the
// generated `nve_linking::contract` validation vectors and queue script, plus overflow under
// concurrent producers and consumers.
#include <nve/linking/incoming_urls.hpp>
#include <nve/linking/linking_validate.hpp>

#include "linking_contract_vectors.generated.hpp"

#include <atomic>
#include <cstdio>
#include <cstring>
#include <map>
#include <set>
#include <string>
#include <thread>
#include <vector>

static int g_failures = 0;
#define CHECK(...)                                                                         \
  do {                                                                                     \
    if (!(__VA_ARGS__)) {                                                                  \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #__VA_ARGS__); \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (0)

namespace contract = nve::linking_contract;
using nve::linking_cxx::PendingUrlQueue;

namespace {

void constants_match_contract() {
  CHECK(nve::linking_cxx::kMaxPendingUrls == contract::kMaxPendingUrls);
  CHECK(nve::linking_cxx::kMaxUrlBytes == contract::kMaxUrlBytes);
}

void validation_vectors() {
  size_t i = 0;
  for (const auto& v : contract::kValidationVectors) {
    const auto got = nve::linking_cxx::try_validate_linking_url(v.input);
    const bool ok = v.expected == nullptr ? !got.has_value()
                                          : got.has_value() && *got == std::string_view(v.expected);
    if (!ok) std::fprintf(stderr, "validation vector %zu mismatched\n", i);
    CHECK(ok);
    bool threw = false;
    try {
      (void)nve::linking_cxx::validate_linking_url(v.input);
    } catch (const nve::host::DirectError& e) {
      threw = e.code() == NVE_MOD_INVALID_ARG;
    }
    CHECK(threw == (v.expected == nullptr));
    ++i;
  }
}

void queue_script() {
  PendingUrlQueue q;
  size_t i = 0;
  for (const auto& step : contract::kQueueScript) {
    bool ok = true;
    switch (step.kind) {
      case contract::StepKind::Enqueue: ok = q.try_enqueue(step.url, step.surface) == step.accepted; break;
      case contract::StepKind::EnqueueLaunch:
        ok = q.try_enqueue_launch(step.url, step.surface) == step.accepted;
        break;
      case contract::StepKind::Take: {
        const auto got = q.take(step.surface);
        ok = step.url == nullptr ? !got.has_value() : got.has_value() && *got == step.url;
        break;
      }
      case contract::StepKind::Discard: q.discard_surface(step.surface); break;
    }
    if (!ok) std::fprintf(stderr, "queue script step %zu mismatched\n", i);
    CHECK(ok);
    ++i;
  }
  CHECK(q.size() == 0u);
}

/// Producers outrun the consumer so the queue overflows under contention. Invariants: the size never
/// exceeds the cap, no URL is delivered twice, and each producer's survivors arrive in order.
void overflow_under_contention() {
  PendingUrlQueue q;
  constexpr int kProducers = 4;
  constexpr int kPerProducer = 2000;
  std::atomic<bool> done{false};
  std::atomic<bool> over_cap{false};
  std::set<std::string> seen;
  std::map<int, int> last_seq;
  int duplicates = 0;
  int reordered = 0;
  const auto record = [&](const std::string& url) {
    if (!seen.insert(url).second) ++duplicates;
    int p = 0, n = 0;
    if (std::sscanf(url.c_str(), "nve://p%d/%d", &p, &n) != 2) return;
    auto [it, fresh] = last_seq.try_emplace(p, n);
    if (!fresh) {
      if (n <= it->second) ++reordered;
      it->second = n;
    }
  };
  std::thread consumer([&] {
    for (;;) {
      const bool finished = done.load(std::memory_order_acquire);
      if (q.size() > nve::linking_cxx::kMaxPendingUrls) over_cap.store(true);
      while (auto url = q.take(1u)) record(*url);
      if (finished) break;
      std::this_thread::yield();
    }
  });
  std::vector<std::thread> producers;
  for (int p = 0; p < kProducers; ++p) {
    producers.emplace_back([&q, p] {
      for (int i = 0; i < kPerProducer; ++i) {
        const bool accepted =
            q.try_enqueue("nve://p" + std::to_string(p) + "/" + std::to_string(i), p % 2 == 0 ? 0u : 1u);
        if (!accepted) std::abort();
      }
    });
  }
  for (auto& t : producers) t.join();
  done.store(true, std::memory_order_release);
  consumer.join();
  CHECK(!over_cap.load());
  CHECK(duplicates == 0);
  CHECK(reordered == 0);
  CHECK(!seen.empty());
  CHECK(seen.size() <= static_cast<size_t>(kProducers * kPerProducer));
  CHECK(q.size() == 0u);
}

/// `IncomingUrls` enqueues *before* emitting: a consumer draining from inside the sink callback
/// already sees the URL. The wake-up carries no payload and is broadcast (routing is in the queue).
void enqueue_before_emit() {
  struct Probe {
    nve::linking_cxx::IncomingUrls* incoming = nullptr;
    int calls = 0;
    std::string drained;
    NveSurfaceToken target{};
    size_t payload_len = 99u;
    uint32_t event_id = 0u;
  } probe;
  nve::linking_cxx::IncomingUrls incoming;
  probe.incoming = &incoming;
  const auto emit = [](void* ctx, NveSurfaceToken target, NveHostServiceId service, uint32_t event_id,
                       uint32_t /*flags*/, const uint8_t* /*ptr*/, size_t len) -> int32_t {
    auto* p = static_cast<Probe*>(ctx);
    p->calls += 1;
    p->target = target;
    p->payload_len = len;
    p->event_id = service == NVE_MOD_LINKING_SERVICE_ID ? event_id : 0u;
    // The woken surface 3 (reload generation 7) drains its own and the broadcast entries.
    if (auto url = p->incoming->take(NveSurfaceToken{3u, 7u})) p->drained = std::move(*url);
    return NVE_MOD_OK;
  };

  // No sink: queued silently, drained on the next bind.
  CHECK(incoming.deliver("nve://before-bind") == NVE_MOD_OK);
  incoming.set_sink(NveDirectEventSink{&probe, emit});
  CHECK(incoming.take(NveSurfaceToken{9u, 0u}).value_or("") == "nve://before-bind");

  CHECK(incoming.deliver(" nve://inside-sink ", NveSurfaceToken{3u, 7u}) == NVE_MOD_OK);
  CHECK(probe.calls == 1);
  CHECK(probe.drained == "nve://inside-sink");
  CHECK(probe.target.surface_id == 0u && probe.target.reload_gen == 0u);
  CHECK(probe.payload_len == 0u);
  CHECK(probe.event_id == NVE_MOD_LINKING_EVENT_URL_RECEIVED);

  // Rejected URLs neither queue nor wake.
  CHECK(incoming.deliver("not a url") == NVE_MOD_INVALID_ARG);
  CHECK(probe.calls == 1);

  // A pending launch replay is idempotent but still wakes; discard drops a dead surface's entries.
  incoming.set_sink(NveDirectEventSink{nullptr, nullptr});
  CHECK(incoming.deliver_launch("nve://launch", NveSurfaceToken{4u, 0u}) == NVE_MOD_OK);
  CHECK(incoming.deliver_launch("nve://launch", NveSurfaceToken{4u, 0u}) == NVE_MOD_OK);
  CHECK(incoming.deliver("nve://dead", NveSurfaceToken{5u, 0u}) == NVE_MOD_OK);
  incoming.discard_surface(5u);
  CHECK(incoming.take(NveSurfaceToken{5u, 0u}) == std::nullopt);
  CHECK(incoming.take(NveSurfaceToken{4u, 0u}).value_or("") == "nve://launch");
  CHECK(incoming.take(NveSurfaceToken{4u, 0u}) == std::nullopt);
}

}  // namespace

int main() {
  constants_match_contract();
  validation_vectors();
  queue_script();
  overflow_under_contention();
  enqueue_before_emit();
  if (g_failures != 0) {
    std::fprintf(stderr, "pending_url_queue_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("pending_url_queue_test: ok");
  return 0;
}
