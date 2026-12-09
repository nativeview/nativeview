// `ResourceUsers`: the reverse index resource id -> views stays exact under random re-pointing,
// clearing, and resets (checked against a naive oracle), its head map is O(referenced ids) for any
// id value (no table sized by the largest id), and a reset forgets everything and shrinks.
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <map>
#include <random>
#include <vector>

#include "../check.h"
#include "nv/host/detail/resource_users.hpp"
#include "nv/host/detail/retained_tree_batch.hpp"

namespace {

using nv::host::ResourceUsers;

std::vector<uint32_t> users_of(const ResourceUsers& u, uint32_t id) {
  std::vector<uint32_t> out;
  u.for_each_user(id, [&](uint32_t v) { out.push_back(v); });
  std::sort(out.begin(), out.end());
  return out;
}

void test_random_ops_match_an_oracle() {
  constexpr uint32_t kViews = 64u;
  // Few ids, including huge ones and ids colliding in a 16-slot table, so chains and
  // backward-shift deletes are exercised.
  const std::vector<uint32_t> ids = {1u, 2u, 3u, 17u, 33u, 49u, 0x00FFFFFFu, 0xFFFFFFFEu, 0x80000000u, 977u};
  ResourceUsers u;
  u.reserve_views(kViews);
  std::vector<ResourceUsers::Ids> oracle(kViews, ResourceUsers::Ids{});
  std::mt19937 rng(7u);
  for (int step = 0; step < 20000; ++step) {
    const uint32_t view = rng() % kViews;
    switch (rng() % 8u) {
      case 0: u.clear(view); oracle[view] = {}; break;
      case 1:
        if (step % 2000 == 1999) {
          u.reset();
          std::fill(oracle.begin(), oracle.end(), ResourceUsers::Ids{});
        }
        break;
      default: {
        ResourceUsers::Ids next{};
        for (uint32_t& id : next) id = rng() % 3u == 0u ? 0u : ids[rng() % ids.size()];
        u.set(view, next);
        oracle[view] = next;
      }
    }
    if (step % 97 != 0) continue;
    size_t referenced = 0u;
    for (const uint32_t id : ids) {
      std::vector<uint32_t> expected;
      for (uint32_t v = 0u; v < kViews; ++v) {
        for (const uint32_t r : oracle[v]) {
          if (r == id) expected.push_back(v);
        }
      }
      std::sort(expected.begin(), expected.end());
      CHECK(users_of(u, id) == expected);
      referenced += expected.empty() ? 0u : 1u;
    }
    CHECK(u.referenced() == referenced);
    CHECK(users_of(u, 0u).empty() && users_of(u, 4u).empty());
  }
}

void test_memory_is_bounded_by_referenced_ids_not_id_values() {
  ResourceUsers u;
  u.reserve_views(2u);
  u.set(0u, {0xFFFFFFF0u, 0x7FFFFFFFu, 0u, 0u});
  u.set(1u, {0xFFFFFFF0u, 0u, 0u, 5u});
  CHECK(u.referenced() == 3u && u.capacity() <= 16u);
  CHECK((users_of(u, 0xFFFFFFF0u) == std::vector<uint32_t>{0u, 1u}));
  // Many ids grow the map; a reset after they are gone shrinks it back.
  ResourceUsers big;
  big.reserve_views(4096u);
  for (uint32_t v = 0u; v < 4096u; ++v) big.set(v, {v * 7919u + 1u, 0u, 0u, 0u});
  CHECK(big.referenced() == 4096u && big.capacity() >= 4096u && big.capacity() <= 4u * 4096u);
  for (uint32_t v = 0u; v < 4096u; ++v) big.clear(v);
  CHECK(big.referenced() == 0u);
  big.reset();
  CHECK(big.capacity() <= 16u);
  // Unlinked ids leave nothing behind.
  u.clear(0u);
  u.clear(1u);
  CHECK(u.referenced() == 0u && users_of(u, 0xFFFFFFF0u).empty());
}

std::vector<std::pair<uint32_t, uint16_t>> bindings_of(const ResourceUsers& u, uint32_t id) {
  std::vector<std::pair<uint32_t, uint16_t>> out;
  u.for_each_binding(id, [&](uint32_t v, uint16_t slot) { out.emplace_back(v, slot); });
  std::sort(out.begin(), out.end());
  return out;
}

void test_overflow_slots_removal_and_reuse() {
  ResourceUsers u;
  u.reserve_views(4u);
  // 4 core slots + 6 overflow slots across 2 plugin slots on view 1.
  u.set(1u, {10u, 20u, 30u, 40u});
  const uint32_t plugin_a[] = {100u, 101u, 102u, 103u};
  const uint32_t plugin_b[] = {200u, 201u};
  u.set_extra(1u, plugin_a, 7u);
  u.set_extra(1u, plugin_b, 9u);
  CHECK(u.overflow_live() == 6u);
  CHECK(u.referenced() == 10u);
  CHECK((bindings_of(u, 10u) == std::vector<std::pair<uint32_t, uint16_t>>{{1u, ResourceUsers::kCoreSlot}}));
  CHECK((bindings_of(u, 103u) == std::vector<std::pair<uint32_t, uint16_t>>{{1u, uint16_t{7u}}}));
  CHECK((bindings_of(u, 201u) == std::vector<std::pair<uint32_t, uint16_t>>{{1u, uint16_t{9u}}}));

  // Updating core slots preserves overflow bindings.
  u.set(1u, {11u, 20u, 0u, 40u});
  CHECK(users_of(u, 10u).empty() && users_of(u, 30u).empty());
  CHECK((users_of(u, 11u) == std::vector<uint32_t>{1u}));
  CHECK((bindings_of(u, 103u) == std::vector<std::pair<uint32_t, uint16_t>>{{1u, uint16_t{7u}}}));
  CHECK(u.overflow_live() == 6u);

  // Re-setting plugin_a with same values is steady-state (pool does not grow).
  const size_t pool_before = u.overflow_pool_size();
  u.set_extra(1u, plugin_a, 7u);
  CHECK(u.overflow_pool_size() == pool_before && u.overflow_live() == 6u);

  // Shrinking plugin_a frees excess slots; clearing plugin_b drops only slot 9.
  const uint32_t plugin_a_small[] = {100u, 109u};
  u.set_extra(1u, plugin_a_small, 7u);
  CHECK(u.overflow_live() == 4u);
  CHECK(users_of(u, 102u).empty() && users_of(u, 103u).empty());
  CHECK((bindings_of(u, 109u) == std::vector<std::pair<uint32_t, uint16_t>>{{1u, uint16_t{7u}}}));
  u.clear_slot(1u, 9u);
  CHECK(u.overflow_live() == 2u && users_of(u, 200u).empty() && users_of(u, 201u).empty());

  // Node removal + reuse recycles overflow pool entries with zero pool growth.
  u.clear(1u);
  CHECK(u.overflow_live() == 0u && u.referenced() == 0u);
  const uint32_t reused[] = {301u, 302u, 303u, 304u, 305u, 306u};
  u.set_extra(2u, reused, 12u);
  CHECK(u.overflow_live() == 6u);
  CHECK(u.overflow_pool_size() == pool_before);
  for (uint32_t r : reused) {
    CHECK((bindings_of(u, r) == std::vector<std::pair<uint32_t, uint16_t>>{{2u, uint16_t{12u}}}));
  }

  // Shared resource across core + overflow on different views reports both owners and slots.
  u.set(3u, {301u, 0u, 0u, 0u});
  CHECK((bindings_of(u, 301u) ==
         std::vector<std::pair<uint32_t, uint16_t>>{{2u, uint16_t{12u}}, {3u, ResourceUsers::kCoreSlot}}));
  u.reset();
  CHECK(u.referenced() == 0u && u.overflow_live() == 0u && u.overflow_pool_size() == 0u);

  // Deterministic `add_extra` and `clear_extra` coverage.
  u.set(1u, {55u, 0u, 0u, 0u});
  u.add_extra(1u, 0u, 4u);  // zero id ignored
  u.add_extra(1u, 600u, 4u);
  u.add_extra(1u, 601u, 4u);
  u.add_extra(1u, 602u, 8u);
  CHECK(u.overflow_live() == 3u);
  CHECK((bindings_of(u, 600u) == std::vector<std::pair<uint32_t, uint16_t>>{{1u, uint16_t{4u}}}));
  CHECK((bindings_of(u, 602u) == std::vector<std::pair<uint32_t, uint16_t>>{{1u, uint16_t{8u}}}));
  u.clear_extra(1u);
  CHECK(u.overflow_live() == 0u);
  CHECK(users_of(u, 600u).empty() && users_of(u, 601u).empty() && users_of(u, 602u).empty());
  // Core slots survive `clear_extra`.
  CHECK((bindings_of(u, 55u) == std::vector<std::pair<uint32_t, uint16_t>>{{1u, ResourceUsers::kCoreSlot}}));
}

void test_reset_overflow_capacity_scaling_and_binder_safety() {
  // Steady-state > 1024 overflow bindings keep capacity across reset (no drop to 0).
  ResourceUsers u;
  u.reserve_views(2000u);
  for (uint32_t v = 0u; v < 1500u; ++v) u.add_extra(v, 1000u + v, 3u);
  const size_t cap_before = u.overflow_pool_capacity();
  CHECK(cap_before >= 1500u);
  u.reset();
  CHECK(u.overflow_live() == 0u && u.overflow_pool_size() == 0u);
  CHECK(u.overflow_pool_capacity() == cap_before);

  // Huge spike cleared back to 0 shrinks on reset.
  ResourceUsers spike;
  spike.reserve_views(8000u);
  for (uint32_t v = 0u; v < 8000u; ++v) spike.add_extra(v, 1000u + v, 3u);
  CHECK(spike.overflow_pool_capacity() >= 8000u);
  for (uint32_t v = 0u; v < 8000u; ++v) spike.clear_extra(v);
  spike.reset();
  CHECK(spike.overflow_pool_capacity() <= 1024u);

  // `ResourceBinder` accepts packed `NodeId` (non-zero generation in top 8 bits) and bounds-checks OOB.
  ResourceUsers bounded;
  bounded.reserve_views(8u);
  nv::host::ResourceBinder binder(bounded, 5u);
  const uint32_t packed_id = (7u << 24u) | 3u;
  const uint32_t ids[] = {701u, 702u};
  binder.set(packed_id, ids);
  CHECK(bounded.overflow_live() == 2u);
  CHECK((bindings_of(bounded, 701u) == std::vector<std::pair<uint32_t, uint16_t>>{{3u, uint16_t{5u}}}));
  CHECK((bindings_of(bounded, 702u) == std::vector<std::pair<uint32_t, uint16_t>>{{3u, uint16_t{5u}}}));
  binder.set_one(packed_id, 703u);
  CHECK(bounded.overflow_live() == 1u);
  CHECK((bindings_of(bounded, 703u) == std::vector<std::pair<uint32_t, uint16_t>>{{3u, uint16_t{5u}}}));
  binder.clear(packed_id);
  CHECK(bounded.overflow_live() == 0u);

  // Out-of-bounds packed NodeId and raw index must be harmless no-ops (ASan/UBSan clean).
  const uint32_t oob_packed = (9u << 24u) | 99999u;
  binder.set(oob_packed, ids);
  binder.set_one(oob_packed, 704u);
  binder.clear(oob_packed);
  bounded.set(99999u, {1u, 2u, 3u, 4u});
  bounded.add_extra(99999u, 705u, 5u);
  bounded.clear_extra(99999u);
  bounded.clear(99999u);
  CHECK(bounded.overflow_live() == 0u && bounded.referenced() == 0u);
}

void test_random_overflow_ops_match_an_oracle() {
  constexpr uint32_t kViews = 32u;
  const std::vector<uint32_t> ids = {1u, 2u, 3u, 17u, 33u, 0x00FFFFFFu, 0xFFFFFFFEu, 977u};
  const std::vector<uint16_t> tag_slots = {3u, 7u, 42u, ResourceUsers::kLegacyModuleSlot};
  ResourceUsers u;
  u.reserve_views(kViews);
  std::vector<ResourceUsers::Ids> core_oracle(kViews, ResourceUsers::Ids{});
  std::vector<std::map<uint16_t, std::vector<uint32_t>>> extra_oracle(kViews);
  std::mt19937 rng(99u);
  for (int step = 0; step < 12000; ++step) {
    const uint32_t view = rng() % kViews;
    switch (rng() % 11u) {
      case 0:
        u.clear(view);
        core_oracle[view] = {};
        extra_oracle[view].clear();
        break;
      case 1: {
        const uint16_t s = tag_slots[rng() % tag_slots.size()];
        u.clear_slot(view, s);
        extra_oracle[view].erase(s);
        break;
      }
      case 2:
        if (step % 1500 == 1499) {
          u.reset();
          std::fill(core_oracle.begin(), core_oracle.end(), ResourceUsers::Ids{});
          for (auto& m : extra_oracle) m.clear();
        }
        break;
      case 3:
      case 4: {
        ResourceUsers::Ids next{};
        for (uint32_t& id : next) id = rng() % 3u == 0u ? 0u : ids[rng() % ids.size()];
        u.set(view, next);
        core_oracle[view] = next;
        break;
      }
      case 5: {
        u.clear_extra(view);
        extra_oracle[view].clear();
        break;
      }
      case 6: {
        const uint16_t s = tag_slots[rng() % tag_slots.size()];
        const uint32_t rid = rng() % 4u == 0u ? 0u : ids[rng() % ids.size()];
        u.add_extra(view, rid, s);
        if (rid != 0u) extra_oracle[view][s].push_back(rid);
        break;
      }
      default: {
        const uint16_t s = tag_slots[rng() % tag_slots.size()];
        const size_t n = rng() % 9u;  // 0..8 overflow bindings (>4 core slots)
        std::vector<uint32_t> next(n);
        std::vector<uint32_t> nonzero;
        for (size_t k = 0u; k < n; ++k) {
          next[k] = rng() % 4u == 0u ? 0u : ids[rng() % ids.size()];
          if (next[k] != 0u) nonzero.push_back(next[k]);
        }
        u.set_extra(view, next, s);
        if (nonzero.empty()) {
          extra_oracle[view].erase(s);
        } else {
          extra_oracle[view][s] = std::move(nonzero);
        }
        break;
      }
    }
    if (step % 113 != 0) continue;
    size_t expected_overflow = 0u;
    for (const auto& m : extra_oracle) {
      for (const auto& [_, vec] : m) expected_overflow += vec.size();
    }
    CHECK(u.overflow_live() == expected_overflow);
    for (const uint32_t id : ids) {
      std::vector<std::pair<uint32_t, uint16_t>> expected;
      for (uint32_t v = 0u; v < kViews; ++v) {
        for (const uint32_t r : core_oracle[v]) {
          if (r == id) expected.emplace_back(v, ResourceUsers::kCoreSlot);
        }
        for (const auto& [s, vec] : extra_oracle[v]) {
          for (const uint32_t r : vec) {
            if (r == id) expected.emplace_back(v, s);
          }
        }
      }
      std::sort(expected.begin(), expected.end());
      CHECK(bindings_of(u, id) == expected);
    }
  }
}

}  // namespace

int main() {
  test_random_ops_match_an_oracle();
  test_memory_is_bounded_by_referenced_ids_not_id_values();
  test_overflow_slots_removal_and_reuse();
  test_reset_overflow_capacity_scaling_and_binder_safety();
  test_random_overflow_ops_match_an_oracle();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_resource_users_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_resource_users_test: ok\n");
  return 0;
}
