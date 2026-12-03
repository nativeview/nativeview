// Live `libnve_runtime` tests of Slice M2 batch `RetainedTree`:
//   - `tag = (primary_slot << 16) | subtag(scene, tables, index)` without invoking 13-table
//     `read_node()` (`create`/`update`) for batch-handled plugin slots.
//   - Table-major `unmount_batch` -> `mount_batch` bucketing on create, `(old_tag != new_tag)`
//     transitions (plugin A <-> plugin B, plugin <-> core, subtag change), removal, and contents.
//   - ABI v15 `NveTableView::{dirty_owners, detached_owners}` driving `prepare_batch` / `sync_batch`.
//   - Generalized `ResourceUsers` overflow (>4 resources per node) routing `dirty_resources` hits
//     to `prepare_batch`, `sync_batch`, and `invalidate_paint` (`bump_paint` / damage rects).
//   - Both `TreeSyncMode::RetainedView` and `TreeSyncMode::SnapshotTree` (including optional
//     `recreates_on_tag_change`) + zero heap allocations in steady-state batch sync.
#include <algorithm>
#include <array>
#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <map>
#include <new>
#include <optional>
#include <span>
#include <string>
#include <utility>
#include <vector>

#include "check.h"
#include "nve/host/testing/recorder.hpp"

namespace {
std::atomic<size_t> g_allocs{0u};
}  // namespace

void* operator new(size_t n) {
  g_allocs.fetch_add(1u, std::memory_order_relaxed);
  if (void* p = std::malloc(n != 0u ? n : 1u)) return p;
  throw std::bad_alloc();
}
void operator delete(void* p) noexcept { std::free(p); }
void operator delete(void* p, size_t) noexcept { std::free(p); }

namespace {

using namespace nve::host;

// Two synthetic realizing plugin tables (`realization_priority` 110 and 120) and one priority-0
// modifier table, matching M0 ABI v15 / NVE2 v3 `NveTableDesc` semantics.
constexpr uint32_t kPluginADefaults[7] = {0u, 0u, 0u, 0u, 0u, 0u, 0u};
constexpr uint8_t kPluginAEffects[7] = {0x02u, 0x02u, 0x02u, 0x02u, 0x02u, 0x02u, 0x02u};  // Effect::PAINT
constexpr char kPluginAName[] = "nve.test.plugin_a";
constexpr uint8_t kPublishToSceneFlag = 1u << 1u;  // nve_abi::table::table_flags::PUBLISH_TO_SCENE

constexpr NveTableDesc kPluginADesc = {
    xxh64(kPluginAName),
    xxh64("schema:nve.test.plugin_a:v1"),
    kPluginAName,
    static_cast<uint32_t>(sizeof(kPluginAName) - 1u),
    1u,                   // sparse
    kPublishToSceneFlag,  // publish in NveSceneView
    7u,                   // words: [0] = mode/subtag, [1..6] = 6 resource ids (>4 overflow!)
    110u,                 // realization_priority
    0u,
    0x7Eu,                // resource_words: bits 1..6
    kPluginADefaults,
    kPluginAEffects,
};
constexpr FieldSpec kPluginAMode = field(0u, 0u, 32u, NVE_FIELD_U32);
constexpr FieldSpec kPluginARes[6] = {
    field(1u, 0u, 32u, NVE_FIELD_RESOURCE), field(2u, 0u, 32u, NVE_FIELD_RESOURCE),
    field(3u, 0u, 32u, NVE_FIELD_RESOURCE), field(4u, 0u, 32u, NVE_FIELD_RESOURCE),
    field(5u, 0u, 32u, NVE_FIELD_RESOURCE), field(6u, 0u, 32u, NVE_FIELD_RESOURCE),
};

constexpr uint32_t kPluginBDefaults[1] = {0u};
constexpr uint8_t kPluginBEffects[1] = {0x02u};
constexpr char kPluginBName[] = "nve.test.plugin_b";
constexpr NveTableDesc kPluginBDesc = {
    xxh64(kPluginBName),
    xxh64("schema:nve.test.plugin_b:v1"),
    kPluginBName,
    static_cast<uint32_t>(sizeof(kPluginBName) - 1u),
    1u,
    kPublishToSceneFlag,
    1u,    // words: [0] = payload
    120u,  // higher realization_priority than plugin A
    0u,
    0u,
    kPluginBDefaults,
    kPluginBEffects,
};
constexpr FieldSpec kPluginBVal = field(0u, 0u, 32u, NVE_FIELD_U32);

constexpr uint32_t kModDefaults[1] = {0u};
constexpr uint8_t kModEffects[1] = {0x02u};
constexpr char kModName[] = "nve.test.mod_zero";
constexpr NveTableDesc kModDesc = {
    xxh64(kModName),
    xxh64("schema:nve.test.mod_zero:v1"),
    kModName,
    static_cast<uint32_t>(sizeof(kModName) - 1u),
    1u,
    kPublishToSceneFlag,
    1u,
    0u,  // realization_priority = 0 (non-realizing modifier)
    0u,
    0u,
    kModDefaults,
    kModEffects,
};
constexpr FieldSpec kModVal = field(0u, 0u, 32u, NVE_FIELD_U32);

constexpr Key64 kTestResKind = Key64::of("nve.test.res");

struct BatchHandle {
  uint32_t id = 0u;
  uint32_t tag = 0u;
  uint32_t serial = 0u;
  bool core = false;
  uint32_t syncs = 0u;
  uint32_t paint_invalidations = 0u;
};

struct BatchLog {
  std::vector<std::string> events;
  std::vector<std::pair<uint8_t, std::vector<uint32_t>>> mount_batches;
  std::vector<std::pair<uint8_t, std::vector<uint32_t>>> unmount_batches;
  std::vector<std::pair<uint8_t, std::vector<uint32_t>>> prepare_dirty;
  std::vector<std::pair<uint8_t, std::vector<uint32_t>>> prepare_detached;
  std::vector<std::pair<uint8_t, std::vector<uint32_t>>> prepare_res_dirty;
  std::vector<std::pair<uint8_t, std::vector<uint32_t>>> sync_batches;
  std::vector<std::pair<uint8_t, std::vector<uint32_t>>> sync_detached;
  std::vector<std::pair<uint32_t, uint16_t>> invalidations;
  size_t core_creates = 0u;
  size_t core_updates = 0u;
  size_t core_destroys = 0u;

  void clear() {
    events.clear();
    mount_batches.clear();
    unmount_batches.clear();
    prepare_dirty.clear();
    prepare_detached.clear();
    prepare_res_dirty.clear();
    sync_batches.clear();
    sync_detached.clear();
    invalidations.clear();
    core_creates = core_updates = core_destroys = 0u;
  }
};

struct BatchAdapter {
  using Handle = BatchHandle;

  BoundTable plugin_a;
  BoundTable plugin_b;
  BoundTable mod_zero;
  uint8_t slot_a = NVE_PRIMARY_SLOT_NONE;
  uint8_t slot_b = NVE_PRIMARY_SLOT_NONE;
  uint8_t slot_mod = NVE_PRIMARY_SLOT_NONE;
  uint32_t next_serial = 1u;
  bool bind_overflow_6 = false;
  bool record_logs = true;
  bool recreate_only_subtag_hi = false;
  size_t prepare_calls = 0u;
  size_t sync_calls = 0u;
  size_t invalidation_calls = 0u;
  BatchLog log;

  void begin_sync(const SceneReader& scene, bool) {
    plugin_a.bind(scene, kPluginADesc);
    plugin_b.bind(scene, kPluginBDesc);
    mod_zero.bind(scene, kModDesc);
    slot_a = plugin_a.slot() ? static_cast<uint8_t>(*plugin_a.slot()) : NVE_PRIMARY_SLOT_NONE;
    slot_b = plugin_b.slot() ? static_cast<uint8_t>(*plugin_b.slot()) : NVE_PRIMARY_SLOT_NONE;
    slot_mod = mod_zero.slot() ? static_cast<uint8_t>(*mod_zero.slot()) : NVE_PRIMARY_SLOT_NONE;
  }

  void finish_sync() {}

  [[nodiscard]] uint16_t subtag(const SceneReader& scene, const SceneTables&, uint32_t index) const noexcept {
    const NveNodeRow* row = scene.row(index);
    if (row != nullptr && row->primary_slot == slot_a) {
      return static_cast<uint16_t>(plugin_a.at(index).bits(kPluginAMode) & 0xFFFFu);
    }
    return 0u;
  }

  [[nodiscard]] bool handles_slot_batch(uint8_t primary_slot) const noexcept {
    return primary_slot != NVE_PRIMARY_SLOT_NONE && (primary_slot == slot_a || primary_slot == slot_b);
  }

  [[nodiscard]] bool recreates_on_tag_change(uint32_t old_tag, uint32_t new_tag) const noexcept {
    if (!recreate_only_subtag_hi) return old_tag != new_tag;
    return (tag_subtag(old_tag) >= 100u) != (tag_subtag(new_tag) >= 100u);
  }

  void mount_batch(const SceneReader&, const SceneTables&, uint8_t primary_slot,
                   std::span<MountItem<Handle>> items) {
    if (record_logs) {
      log.events.push_back("mount");
      std::vector<uint32_t> ids;
      for (const auto& it : items) ids.push_back(it.id);
      log.mount_batches.emplace_back(primary_slot, std::move(ids));
    }
    for (auto& it : items) {
      *it.handle = Handle{it.id, it.tag, next_serial++, false, 0u, 0u};
    }
  }

  void unmount_batch(const SceneReader&, const SceneTables&, uint8_t primary_slot,
                     std::span<UnmountItem<Handle>> items) {
    if (record_logs) {
      log.events.push_back("unmount");
      std::vector<uint32_t> ids;
      for (const auto& it : items) ids.push_back(it.id);
      log.unmount_batches.emplace_back(primary_slot, std::move(ids));
    }
    for (auto& it : items) it.handle = Handle{};
  }

  [[nodiscard]] bool wants_table_prepare(uint8_t slot) const noexcept {
    return slot == slot_a || slot == slot_b || slot == slot_mod;
  }

  void prepare_batch(const SceneReader&, const SceneTables&, const TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, ResourceBinder& binder) {
    ++prepare_calls;
    const uint8_t slot = static_cast<uint8_t>(table.slot());
    if (record_logs) {
      log.events.push_back("prepare");
      log.prepare_dirty.emplace_back(slot, std::vector<uint32_t>(dirty_owners.begin(), dirty_owners.end()));
      log.prepare_detached.emplace_back(slot, std::vector<uint32_t>(detached_owners.begin(), detached_owners.end()));
      log.prepare_res_dirty.emplace_back(
          slot, std::vector<uint32_t>(resource_dirty_owners.begin(), resource_dirty_owners.end()));
    }
    if (slot == slot_a) {
      for (const uint32_t nid : dirty_owners) {
        const uint32_t idx = node_index(nid);
        const RowRef row = plugin_a.at(idx);
        if (bind_overflow_6) {
          const uint32_t six[6] = {row.bits(kPluginARes[0]), row.bits(kPluginARes[1]), row.bits(kPluginARes[2]),
                                   row.bits(kPluginARes[3]), row.bits(kPluginARes[4]), row.bits(kPluginARes[5])};
          binder.set(idx, six);
        } else {
          binder.set_one(idx, row.bits(kPluginARes[0]));
        }
      }
    }
  }

  [[nodiscard]] bool wants_table_sync(uint8_t slot) const noexcept {
    return slot == slot_a || slot == slot_b || slot == slot_mod;
  }

  void sync_batch(const SceneReader&, const SceneTables&, const TableReader& table,
                  std::span<const SyncItem<Handle>> items, std::span<const uint32_t> detached_owners) {
    ++sync_calls;
    const uint8_t slot = static_cast<uint8_t>(table.slot());
    if (record_logs) {
      log.events.push_back("sync");
      std::vector<uint32_t> ids;
      for (const auto& it : items) ids.push_back(it.id);
      log.sync_batches.emplace_back(slot, std::move(ids));
      log.sync_detached.emplace_back(slot, std::vector<uint32_t>(detached_owners.begin(), detached_owners.end()));
    }
    for (auto& it : items) {
      it.handle->tag = it.tag;
      ++it.handle->syncs;
    }
  }

  void invalidate_paint(uint32_t id, Handle& h, uint16_t slot) {
    ++invalidation_calls;
    ++h.paint_invalidations;
    if (record_logs) log.invalidations.emplace_back(id, slot);
  }

  Handle create(const NodeData& n) {
    ++log.core_creates;
    return Handle{n.id, 0u, next_serial++, true, 0u, 0u};
  }
  void update(Handle& h, const NodeData&) { ++log.core_updates; ++h.syncs; }
  void update_root(const NodeData&) {}
  void destroy(uint32_t, Handle& h) { ++log.core_destroys; h = Handle{}; }
  void set_children(const NodeGeometry&, Handle*, std::span<Handle* const>) {}
};

// Verify every new batch concept is satisfied.
static_assert(SlotTagAdapter<BatchAdapter>);
static_assert(BatchMountAdapter<BatchAdapter>);
static_assert(TablePrepareAdapter<BatchAdapter>);
static_assert(TableSyncAdapter<BatchAdapter>);
static_assert(PaintInvalidationAdapter<BatchAdapter>);
static_assert(TagRecreationAdapter<BatchAdapter>);

struct SessionHarness : testing::TreeHarness<BatchAdapter> {
  BatchAdapter& adapter = rec;
  explicit SessionHarness(TreeSyncMode mode = TreeSyncMode::RetainedView) { tree.set_mode(mode); }
};

void test_lazy_tag_bucketing_dirty_detached_and_overflow_resources() {
  SessionHarness h(TreeSyncMode::RetainedView);
  h.adapter.bind_overflow_6 = true;

  // Frame 1: root(1) -> [core(2), a1(3), a2(4), b1(5)].
  for (uint32_t id = 1u; id <= 5u; ++id) h.w.create(id);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u, 4u, 5u});
  const std::array<uint8_t, 4> payload = {1u, 2u, 3u, 4u};
  for (uint32_t r = 100u; r <= 105u; ++r) h.w.define_resource(r, kTestResKind, payload);
  for (uint32_t r = 200u; r <= 205u; ++r) h.w.define_resource(r, kTestResKind, payload);
  h.w.set(3u, kPluginADesc, kPluginAMode, 1u);
  for (uint32_t k = 0u; k < 6u; ++k) h.w.set(3u, kPluginADesc, kPluginARes[k], 100u + k);
  h.w.set(4u, kPluginADesc, kPluginAMode, 2u);
  for (uint32_t k = 0u; k < 6u; ++k) h.w.set(4u, kPluginADesc, kPluginARes[k], 200u + k);
  h.w.set(5u, kPluginBDesc, kPluginBVal, 42u);
  h.w.set(2u, kModDesc, kModVal, 7u);  // priority-0 modifier on core node 2
  CHECK(h.submit());
  h.sync();

  // Plugin nodes 3, 4, 5 MUST NOT have triggered core create/update (`read_node()` skipped).
  CHECK(h.adapter.log.core_creates == 1u);  // only core node 2
  CHECK(h.adapter.log.core_updates == 1u);
  CHECK(h.adapter.log.mount_batches.size() == 2u);  // bucketed into plugin_a and plugin_b
  CHECK(h.tree.find(3u) != nullptr && tag_primary_slot(h.tree.find(3u)->tag) == h.adapter.slot_a &&
        tag_subtag(h.tree.find(3u)->tag) == 1u);
  CHECK(h.tree.find(4u) != nullptr && tag_subtag(h.tree.find(4u)->tag) == 2u);
  CHECK(h.tree.find(5u) != nullptr && tag_primary_slot(h.tree.find(5u)->tag) == h.adapter.slot_b);
  // 12 overflow resource bindings (6 on node 3, 6 on node 4).
  CHECK(h.tree.resource_users().overflow_live() == 12u);

  const uint32_t a1_serial = h.tree.find(3u)->serial;
  const uint32_t a2_serial = h.tree.find(4u)->serial;

  // Frame 2: republish the 6th overflow resource (105) of clean node 3.
  h.adapter.log.clear();
  const std::array<uint8_t, 4> payload2 = {9u, 9u, 9u, 9u};
  h.w.define_resource(105u, kTestResKind, payload2);
  CHECK(h.submit());
  h.sync();
  CHECK(h.adapter.log.core_updates == 0u);
  CHECK(h.adapter.log.mount_batches.empty() && h.adapter.log.unmount_batches.empty());
  CHECK(h.adapter.log.invalidations.size() == 1u && h.adapter.log.invalidations[0].first == 3u &&
        h.adapter.log.invalidations[0].second == h.adapter.slot_a);
  CHECK(h.tree.find(3u)->paint_invalidations == 1u);
  CHECK(h.tree.find(4u)->paint_invalidations == 0u);
  CHECK(h.adapter.log.prepare_res_dirty.size() == 1u &&
        h.adapter.log.prepare_res_dirty[0].second == std::vector<uint32_t>{3u});
  CHECK(h.adapter.log.sync_batches.size() == 1u &&
        h.adapter.log.sync_batches[0].second == std::vector<uint32_t>{3u});

  // Frame 3: tag transitions in one batch:
  //   - node 3 subtag 1 -> 9 (recreates in RetainedView mode: unmount_batch -> mount_batch)
  //   - node 4 attaches plugin_b (priority 120 > 110: transitions slot_a -> slot_b!)
  //   - node 2 detaches mod_zero (detached_owners delivered!)
  h.adapter.log.clear();
  h.w.set(3u, kPluginADesc, kPluginAMode, 9u);
  h.w.set(4u, kPluginBDesc, kPluginBVal, 99u);
  h.w.detach(2u, kModDesc);
  CHECK(h.submit());
  h.sync();
  CHECK(h.tree.find(3u)->serial != a1_serial && tag_subtag(h.tree.find(3u)->tag) == 9u);
  CHECK(h.tree.find(4u)->serial != a2_serial && tag_primary_slot(h.tree.find(4u)->tag) == h.adapter.slot_b);
  CHECK(h.adapter.log.core_updates == 1u);  // only core node 2
  // Unmounts strictly precede mounts in event order.
  const auto first_mount = std::find(h.adapter.log.events.begin(), h.adapter.log.events.end(), "mount");
  const auto last_unmount = std::find(h.adapter.log.events.rbegin(), h.adapter.log.events.rend(), "unmount");
  CHECK(first_mount != h.adapter.log.events.end() && last_unmount != h.adapter.log.events.rend());
  CHECK(static_cast<size_t>(last_unmount.base() - h.adapter.log.events.begin()) <=
        static_cast<size_t>(first_mount - h.adapter.log.events.begin()));
  // Detached mod_zero delivered to prepare_batch and sync_batch.
  bool saw_mod_detach = false;
  for (const auto& [slot, det] : h.adapter.log.prepare_detached) {
    if (slot == h.adapter.slot_mod && det == std::vector<uint32_t>{2u}) saw_mod_detach = true;
  }
  CHECK(saw_mod_detach);

  // Frame 4: detach plugin_a from node 3 (plugin -> core transition) & remove node 5.
  // Overflow resources of node 3 MUST be cleared on detach/unmount!
  h.adapter.log.clear();
  h.w.detach(3u, kPluginADesc);
  h.w.remove(5u);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u, 4u});
  CHECK(h.submit());
  h.sync();
  CHECK(h.tree.find(3u) != nullptr && h.tree.find(3u)->core);
  CHECK(h.tree.find(5u) == nullptr);
  CHECK(h.adapter.log.core_creates == 1u);  // node 3 became core
  CHECK(!h.adapter.log.unmount_batches.empty());
  bool saw_a_detach = false;
  for (const auto& [slot, det] : h.adapter.log.sync_detached) {
    if (slot == h.adapter.slot_a && det == std::vector<uint32_t>{3u}) saw_a_detach = true;
  }
  CHECK(saw_a_detach);

  // Frame 5: republish resource 105 (previously bound to node 3) -> ZERO notifications!
  h.adapter.log.clear();
  h.w.define_resource(105u, kTestResKind, payload, true);
  CHECK(h.submit());
  h.sync();
  CHECK(h.adapter.log.invalidations.empty());
  CHECK(h.adapter.log.prepare_res_dirty.empty());
}

void test_snapshot_tree_mode_and_zero_alloc_steady_state() {
  SessionHarness h(TreeSyncMode::SnapshotTree);
  h.adapter.recreate_only_subtag_hi = true;

  for (uint32_t id = 1u; id <= 3u; ++id) h.w.create(id);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u});
  const std::array<uint8_t, 4> payload = {4u, 5u, 6u, 7u};
  h.w.define_resource(500u, kTestResKind, payload);
  h.w.define_resource(501u, kTestResKind, payload);
  h.w.set(2u, kPluginADesc, kPluginAMode, 1u);
  h.w.set(2u, kPluginADesc, kPluginARes[0], 500u);
  h.w.set(3u, kPluginADesc, kPluginAMode, 2u);
  h.w.set(3u, kPluginADesc, kPluginARes[0], 501u);
  CHECK(h.submit());
  h.sync();
  const uint32_t serial2 = h.tree.find(2u)->serial;

  // Subtag 1 -> 5 (both < 100): SnapshotTree keeps handle in place, runs prepare_batch + sync_batch!
  h.adapter.log.clear();
  h.w.set(2u, kPluginADesc, kPluginAMode, 5u);
  CHECK(h.submit());
  h.sync();
  CHECK(h.tree.find(2u)->serial == serial2);
  CHECK(tag_subtag(h.tree.find(2u)->tag) == 5u);
  CHECK(h.adapter.log.mount_batches.empty() && h.adapter.log.unmount_batches.empty());
  CHECK(h.adapter.log.sync_batches.size() == 1u);

  // Subtag 5 -> 105 (>= 100): `recreates_on_tag_change` returns true -> unmount_batch + mount_batch!
  h.adapter.log.clear();
  h.w.set(2u, kPluginADesc, kPluginAMode, 105u);
  CHECK(h.submit());
  h.sync();
  CHECK(h.tree.find(2u)->serial != serial2);
  CHECK(h.adapter.log.unmount_batches.size() == 1u && h.adapter.log.mount_batches.size() == 1u);

  // Warm up steady-state resource-dirty + dirty_owners syncs, then verify ZERO C++ heap allocs!
  h.adapter.record_logs = false;
  for (int i = 0; i < 4; ++i) {
    const std::array<uint8_t, 4> p = {static_cast<uint8_t>(i), 5u, 6u, 7u};
    h.w.set(3u, kPluginADesc, kPluginAMode, static_cast<uint32_t>(10 + i));
    h.w.define_resource(500u, kTestResKind, p);
    CHECK(h.submit());
    h.sync();
  }
  const size_t prep_before = h.adapter.prepare_calls;
  const size_t sync_before = h.adapter.sync_calls;
  const size_t inv_before = h.adapter.invalidation_calls;
  for (int i = 0; i < 8; ++i) {
    const std::array<uint8_t, 4> p = {static_cast<uint8_t>(20 + i), 5u, 6u, 7u};
    h.w.set(3u, kPluginADesc, kPluginAMode, static_cast<uint32_t>(20 + i));
    h.w.define_resource(500u, kTestResKind, p);
    CHECK(h.submit());
    auto g = h.host->runtime().acquire_scene();
    CHECK(g.has_value());
    const size_t before = g_allocs.load(std::memory_order_relaxed);
    h.tree.sync(g->reader(), h.tables, h.adapter);
    const size_t after = g_allocs.load(std::memory_order_relaxed);
    CHECK(after == before);
  }
  CHECK(h.adapter.prepare_calls == prep_before + 8u);
  CHECK(h.adapter.sync_calls == sync_before + 8u);
  CHECK(h.adapter.invalidation_calls == inv_before + 8u);
}

}  // namespace

int main() {
  test_lazy_tag_bucketing_dirty_detached_and_overflow_resources();
  test_snapshot_tree_mode_and_zero_alloc_steady_state();
  if (g_failures != 0) {
    fprintf(stderr, "nve_host_retained_tree_batch_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nve_host_retained_tree_batch_test: ok\n");
  return 0;
}
