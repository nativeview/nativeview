#include <nv/host/view_prealloc.hpp>

#include <cstdio>
#include <memory>
#include <vector>

namespace {

int g_failures = 0;

void check(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL view_prealloc.cpp:%d: %s\n", line, expr);
    ++g_failures;
  }
}

#define CHECK(expr) check((expr), #expr, __LINE__)

using nv::host::IdlePreallocPlanner;
using nv::host::PreallocBudget;
using nv::host::PreallocKind;
using nv::host::ViewPool;

void test_defaults_and_slack_budget() {
  IdlePreallocPlanner p;
  CHECK(p.budget().max_containers == NV_PREALLOC_MAX_CONTAINERS);
  CHECK(p.budget().max_texts == NV_PREALLOC_MAX_TEXTS);
  CHECK(p.budget().max_scrolls == NV_PREALLOC_MAX_SCROLLS);
  CHECK(p.budget().min_idle_slack_ns == NV_PREALLOC_MIN_IDLE_SLACK_NS);
  CHECK(p.budget().max_items_per_slice == NV_PREALLOC_MAX_ITEMS_PER_SLICE);
  CHECK(!p.is_paused());
  CHECK(p.needs_prealloc());

  // Overrun cooldown blocks allocation right after a dropped frame until one quiet budget passes.
  constexpr uint64_t kBudget60 = 16'666'666u;
  CHECK(!IdlePreallocPlanner::is_in_overrun_cooldown(10'000'000u, 1'000'000u, 5'000'000u, kBudget60));
  CHECK(IdlePreallocPlanner::is_in_overrun_cooldown(22'100'000u, 1'000'000u, 22'000'000u, kBudget60));
  CHECK(IdlePreallocPlanner::is_in_overrun_cooldown(38'000'000u, 1'000'000u, 22'000'000u, kBudget60));
  CHECK(!IdlePreallocPlanner::is_in_overrun_cooldown(39'000'000u, 1'000'000u, 22'000'000u, kBudget60));
  CHECK(IdlePreallocPlanner::is_in_overrun_cooldown(10'000'000u, 1'000'000u, 5'000'000u, 0u));

  p.begin_slice();
  // 16.67ms frame budget, 10ms elapsed -> 6.67ms slack >= 3ms -> allowed.
  CHECK(p.should_allocate_next(10'000'000u, 16'666'666u));
  // Exact boundary: 13_666_666 elapsed -> 3_000_000 slack >= 3_000_000 -> allowed.
  CHECK(p.should_allocate_next(13'666'666u, 16'666'666u));
  // 1 ns short of min_idle_slack_ns -> refused.
  CHECK(!p.should_allocate_next(13'666'667u, 16'666'666u));
  // Past frame budget -> refused (no unsigned underflow!).
  CHECK(!p.should_allocate_next(20'000'000u, 16'666'666u));
}

void test_round_robin_and_slice_cap() {
  PreallocBudget b{};
  b.max_containers = 2u;
  b.max_texts = 2u;
  b.max_scrolls = 1u;
  b.max_items_per_slice = 2u;
  IdlePreallocPlanner p(b);

  // Slice 1: Container, Text (slice cap 2 reached).
  p.begin_slice();
  auto k0 = p.next_kind_to_prealloc(0u, 16'000'000u);
  CHECK(k0.has_value() && *k0 == PreallocKind::Container);
  CHECK(p.record_preallocated(*k0));

  auto k1 = p.next_kind_to_prealloc(1'000'000u, 16'000'000u);
  CHECK(k1.has_value() && *k1 == PreallocKind::Text);
  CHECK(p.record_preallocated(*k1));

  // Slice cap reached even with abundant slack (and enforced directly by record_preallocated).
  CHECK(!p.should_allocate_next(1'500'000u, 16'000'000u));
  CHECK(!p.next_kind_to_prealloc(1'500'000u, 16'000'000u).has_value());
  CHECK(!p.record_preallocated(PreallocKind::Scroll));

  // Slice 2: Scroll, Container.
  p.begin_slice();
  auto k2 = p.next_kind_to_prealloc(0u, 16'000'000u);
  CHECK(k2.has_value() && *k2 == PreallocKind::Scroll);
  CHECK(p.record_preallocated(*k2));

  auto k3 = p.next_kind_to_prealloc(0u, 16'000'000u);
  CHECK(k3.has_value() && *k3 == PreallocKind::Container);
  CHECK(p.record_preallocated(*k3));

  // Slice 3: Text (Scroll and Container are now full).
  p.begin_slice();
  auto k4 = p.next_kind_to_prealloc(0u, 16'000'000u);
  CHECK(k4.has_value() && *k4 == PreallocKind::Text);
  CHECK(p.record_preallocated(*k4));
  CHECK(!p.needs_prealloc());
  CHECK(p.total_pooled() == 5u);
  CHECK(!p.next_kind_to_prealloc(0u, 16'000'000u).has_value());

  // Over-cap push rejected.
  CHECK(!p.record_preallocated(PreallocKind::Scroll));
}

void test_memory_pressure_pause_and_resume() {
  PreallocBudget b{};
  b.max_containers = 2u;
  b.max_texts = 1u;
  b.max_scrolls = 1u;
  b.max_items_per_slice = 4u;
  IdlePreallocPlanner p(b);

  p.begin_slice();
  CHECK(p.record_preallocated(PreallocKind::Container));
  CHECK(p.record_preallocated(PreallocKind::Text));
  CHECK(p.total_pooled() == 2u);

  p.on_memory_pressure();
  CHECK(p.is_paused());
  CHECK(p.total_pooled() == 0u);
  CHECK(p.target(PreallocKind::Container) == 0u);
  CHECK(p.target(PreallocKind::Text) == 0u);
  CHECK(p.target(PreallocKind::Scroll) == 0u);
  CHECK(!p.needs_prealloc());
  CHECK(!p.should_allocate_next(0u, 16'000'000u));
  CHECK(!p.record_preallocated(PreallocKind::Container));

  p.resume_after_memory_pressure();
  CHECK(!p.is_paused());
  CHECK(p.needs_prealloc());
  CHECK(p.target(PreallocKind::Container) == 2u);
  CHECK(p.should_allocate_next(0u, 16'000'000u));
}

void test_view_pool_fifo_idle_slice_and_drain() {
  struct FakeView {
    int id = 0;
    PreallocKind kind = PreallocKind::Container;
  };
  PreallocBudget b{};
  b.max_containers = 2u;
  b.max_texts = 2u;
  b.max_scrolls = 1u;
  b.min_idle_slack_ns = 3'000'000u;
  b.max_items_per_slice = 2u;

  ViewPool<std::unique_ptr<FakeView>> pool(b);
  int next_id = 1;
  uint64_t clock_ns = 1'000'000'000u;
  auto factory = [&](PreallocKind k) {
    clock_ns += 500'000u;
    return std::make_unique<FakeView>(FakeView{next_id++, k});
  };

  // Run first idle slice: allocates 2 (Container #1, Text #2).
  CHECK(pool.run_idle_slice(16'000'000u, [&] { return clock_ns; }, factory) == 2u);
  CHECK(pool.size(PreallocKind::Container) == 1u);
  CHECK(pool.size(PreallocKind::Text) == 1u);
  CHECK(pool.size(PreallocKind::Scroll) == 0u);

  // Run second slice with tight slack (only 3.2ms remaining, each alloc takes 0.5ms -> only 1 fits).
  const uint64_t tight_origin = clock_ns;
  clock_ns += 12'800'000u;
  CHECK(pool.run_idle_slice(16'000'000u, [&] { return clock_ns; }, factory, tight_origin) == 1u);
  CHECK(pool.size(PreallocKind::Scroll) == 1u);

  // Fill remaining 2 items.
  CHECK(pool.run_idle_slice(16'000'000u, [&] { return clock_ns; }, factory) == 2u);
  CHECK(!pool.needs_prealloc());
  CHECK(pool.total_size() == 5u);

  // Acquire FIFO order for containers: #1 then #4.
  auto c1 = pool.acquire(PreallocKind::Container);
  auto c2 = pool.acquire(PreallocKind::Container);
  auto c3 = pool.acquire(PreallocKind::Container);
  CHECK(c1.has_value() && (*c1)->id == 1);
  CHECK(c2.has_value() && (*c2)->id == 4);
  CHECK(!c3.has_value());
  CHECK(pool.size(PreallocKind::Container) == 0u);
  CHECK(pool.needs_prealloc());

  // Memory pressure drains remaining 3 views and pauses.
  std::vector<int> dropped_ids;
  const size_t drained = pool.on_memory_pressure_with(
      [&](std::unique_ptr<FakeView> &v) { dropped_ids.push_back(v->id); });
  CHECK(drained == 3u);
  CHECK(dropped_ids.size() == 3u);
  CHECK(pool.empty());
  CHECK(pool.run_idle_slice(16'000'000u, [&] { return clock_ns; }, factory) == 0u);

  pool.resume();
  CHECK(pool.run_idle_slice(16'000'000u, [&] { return clock_ns; }, factory) == 2u);
  CHECK(pool.drain() == 2u);
  CHECK(pool.empty());
}

}  // namespace

int main() {
  test_defaults_and_slack_budget();
  test_round_robin_and_slice_cap();
  test_memory_pressure_pause_and_resume();
  test_view_pool_fifo_idle_slice_and_drain();
  if (g_failures != 0) {
    std::fprintf(stderr, "view_prealloc tests: %d failure(s)\n", g_failures);
    return 1;
  }
  return 0;
}
