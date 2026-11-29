// Header-only `nve::linking_cxx::PendingUrlQueue` contract test shared by every C++/ObjC++/JNI
// Linking leaf: cold-start URL before bind, several URLs while unbound, FIFO without loss or
// duplicates, per-surface targeting, cap-16 overflow eviction, invalid URL rejection, and
// concurrent producers/consumers.
#include <nve/linking/linking_validate.hpp>

#include <atomic>
#include <cstdio>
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

using nve::linking_cxx::PendingUrlQueue;

namespace {

bool take_is(PendingUrlQueue& q, uint32_t surface, const char* expected) {
  const auto got = q.take(surface);
  return got.has_value() && *got == expected;
}

void cold_start_and_unbound_fifo() {
  PendingUrlQueue q;
  CHECK(!q.take(1u).has_value());

  // Cold start: launch URL queued before any surface exists, delivered exactly once (trimmed).
  CHECK(q.try_enqueue("  nve://launch/1\t", 0u) == std::optional<std::string>("nve://launch/1"));
  CHECK(take_is(q, 1u, "nve://launch/1"));
  CHECK(!q.take(1u).has_value());

  // Several URLs while unbound keep FIFO order.
  CHECK(q.enqueue("nve://a") == "nve://a");
  CHECK(q.enqueue("nve://b") == "nve://b");
  CHECK(q.enqueue("nve://c") == "nve://c");
  CHECK(q.size() == 3u);
  CHECK(take_is(q, 7u, "nve://a"));
  CHECK(take_is(q, 7u, "nve://b"));
  CHECK(take_is(q, 7u, "nve://c"));
  CHECK(!q.take(7u).has_value());
}

void surface_targeting() {
  PendingUrlQueue q;
  (void)q.enqueue("nve://for-2", 2u);
  (void)q.enqueue("nve://any", 0u);
  (void)q.enqueue("nve://for-1", 1u);
  // Surface 1 skips the entry targeted at surface 2 without reordering it.
  CHECK(take_is(q, 1u, "nve://any"));
  CHECK(take_is(q, 1u, "nve://for-1"));
  CHECK(!q.take(1u).has_value());
  CHECK(take_is(q, 2u, "nve://for-2"));
  CHECK(q.take(NveSurfaceToken{2u, 9u}) == std::nullopt);
  (void)q.enqueue("nve://token", 3u);
  CHECK(q.take(NveSurfaceToken{3u, 9u}) == std::optional<std::string>("nve://token"));
}

void invalid_urls_rejected() {
  PendingUrlQueue q;
  for (const char* bad : {"", "   ", "no-scheme", ":x", "1bad://x", "https:", "bad\nurl", "x_y://z"}) {
    CHECK(!q.try_enqueue(bad).has_value());
    bool threw = false;
    try {
      (void)q.enqueue(bad);
    } catch (const nve::host::DirectError& e) {
      threw = e.code() == NVE_MOD_INVALID_ARG;
    }
    CHECK(threw);
  }
  CHECK(q.size() == 0u);
}

void overflow_evicts_oldest_and_bounded_drain() {
  PendingUrlQueue q;
  const size_t total = PendingUrlQueue::kMaxCapacity + 5u;
  for (size_t i = 0; i < total; ++i) {
    (void)q.enqueue("nve://burst/" + std::to_string(i));
  }
  CHECK(q.size() == PendingUrlQueue::kMaxCapacity);
  std::vector<std::string> drained;
  for (size_t i = 0; i <= PendingUrlQueue::kMaxCapacity; ++i) {
    auto url = q.take(1u);
    if (!url) break;
    drained.push_back(std::move(*url));
  }
  CHECK(drained.size() == PendingUrlQueue::kMaxCapacity);
  for (size_t i = 0; i < drained.size(); ++i) {
    CHECK(drained[i] == "nve://burst/" + std::to_string(total - PendingUrlQueue::kMaxCapacity + i));
  }
  (void)q.enqueue("nve://cleared");
  q.clear();
  CHECK(!q.take(0u).has_value());
}

void concurrent_producers_no_loss_no_duplicates() {
  PendingUrlQueue q;
  constexpr int kProducers = 4;
  constexpr int kPerProducer = 200;
  std::atomic<bool> done{false};
  std::set<std::string> seen;
  int duplicates = 0;
  std::thread consumer([&] {
    for (;;) {
      const bool finished = done.load(std::memory_order_acquire);
      while (auto url = q.take(1u)) {
        if (!seen.insert(*url).second) ++duplicates;
      }
      if (finished) break;
      std::this_thread::yield();
    }
  });
  std::vector<std::thread> producers;
  for (int p = 0; p < kProducers; ++p) {
    producers.emplace_back([&q, p] {
      for (int i = 0; i < kPerProducer; ++i) {
        (void)q.enqueue("nve://p" + std::to_string(p) + "/" + std::to_string(i));
        // Throttle below queue capacity so the consumer keeps up (overflow is covered above).
        while (q.size() >= PendingUrlQueue::kMaxCapacity / 2u) std::this_thread::yield();
      }
    });
  }
  for (auto& t : producers) t.join();
  done.store(true, std::memory_order_release);
  consumer.join();
  CHECK(duplicates == 0);
  CHECK(seen.size() == static_cast<size_t>(kProducers * kPerProducer));
}

}  // namespace

int main() {
  cold_start_and_unbound_fifo();
  surface_targeting();
  invalid_urls_rejected();
  overflow_evicts_oldest_and_bounded_drain();
  concurrent_producers_no_loss_no_duplicates();
  if (g_failures != 0) {
    std::fprintf(stderr, "pending_url_queue_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::puts("pending_url_queue_test: ok");
  return 0;
}
