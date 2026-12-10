// Live `libnv_runtime` tests of Slice M2 batch `RetainedTree`:
//   - `tag = (primary_slot << 16) | subtag(scene, tables, index)` without invoking 13-table
//     `read_node()` (`create`/`update`) for batch-handled plugin slots.
//   - Table-major `unmount_batch` -> `mount_batch` bucketing on create, `(old_tag != new_tag)`
//     transitions (plugin A <-> plugin B, plugin <-> core, subtag change), removal, and contents.
//   - ABI v15 `NvTableView::{dirty_owners, detached_owners}` driving `prepare_batch` / `sync_batch`.
//   - Generalized `ResourceUsers` overflow (>4 resources per node) routing `dirty_resources` hits
//     to `prepare_batch`, `sync_batch`, and `invalidate_paint` (`bump_paint` / damage rects).
//   - Both `TreeSyncMode::RetainedView` and `TreeSyncMode::SnapshotTree` (including optional
//     `recreates_on_tag_change`) + zero heap allocations in steady-state batch sync.
#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <initializer_list>
#include <map>
#include <new>
#include <optional>
#include <span>
#include <string>
#include <utility>
#include <vector>

#include "../check.h"
#include "nv/host/core_resources.hpp"
#include "nv/host/testing/recorder.hpp"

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

using namespace nv::host;

// Two synthetic realizing plugin tables (`realization_priority` 110 and 120) and one priority-0
// modifier table, matching M0 ABI v15 / NV02 v3 `NvTableDesc` semantics.
constexpr uint32_t kPluginADefaults[7] = {0u, 0u, 0u, 0u, 0u, 0u, 0u};
constexpr uint8_t kPluginAEffects[7] = {0x02u, 0x02u, 0x02u, 0x02u, 0x02u, 0x02u, 0x02u};  // Effect::PAINT
constexpr char kPluginAName[] = "nv.test.plugin_a";
constexpr uint8_t kPublishToSceneFlag = 1u << 1u;  // nativeview_abi::table::table_flags::PUBLISH_TO_SCENE

constexpr NvTableDesc kPluginADesc = {
    xxh64(kPluginAName),
    xxh64("schema:nv.test.plugin_a:v1"),
    kPluginAName,
    static_cast<uint32_t>(sizeof(kPluginAName) - 1u),
    1u,                   // sparse
    kPublishToSceneFlag,  // publish in NvSceneView
    7u,                   // words: [0] = mode/subtag, [1..6] = 6 resource ids (>4 overflow!)
    110u,                 // realization_priority
    0u,
    0x7Eu,                // resource_words: bits 1..6
    kPluginADefaults,
    kPluginAEffects,
};
constexpr FieldSpec kPluginAMode = field(0u, 0u, 32u, NV_FIELD_U32);
constexpr FieldSpec kPluginARes[6] = {
    field(1u, 0u, 32u, NV_FIELD_RESOURCE), field(2u, 0u, 32u, NV_FIELD_RESOURCE),
    field(3u, 0u, 32u, NV_FIELD_RESOURCE), field(4u, 0u, 32u, NV_FIELD_RESOURCE),
    field(5u, 0u, 32u, NV_FIELD_RESOURCE), field(6u, 0u, 32u, NV_FIELD_RESOURCE),
};

constexpr uint32_t kPluginBDefaults[1] = {0u};
constexpr uint8_t kPluginBEffects[1] = {0x02u};
constexpr char kPluginBName[] = "nv.test.plugin_b";
constexpr NvTableDesc kPluginBDesc = {
    xxh64(kPluginBName),
    xxh64("schema:nv.test.plugin_b:v1"),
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
constexpr FieldSpec kPluginBVal = field(0u, 0u, 32u, NV_FIELD_U32);

constexpr uint32_t kModDefaults[2] = {0u, 0u};
constexpr uint8_t kModEffects[2] = {0x02u, 0x02u};
constexpr char kModName[] = "nv.test.mod_zero";
constexpr NvTableDesc kModDesc = {
    xxh64(kModName),
    xxh64("schema:nv.test.mod_zero:v1"),
    kModName,
    static_cast<uint32_t>(sizeof(kModName) - 1u),
    1u,
    kPublishToSceneFlag,
    2u,
    0u,  // realization_priority = 0 (non-realizing modifier)
    0u,
    0x02u,  // resource_words: bit 1
    kModDefaults,
    kModEffects,
};
constexpr FieldSpec kModVal = field(0u, 0u, 32u, NV_FIELD_U32);
constexpr FieldSpec kModRes = field(1u, 0u, 32u, NV_FIELD_RESOURCE);

constexpr Key64 kTestResKind = Key64::of("nv.test.res");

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
  uint8_t slot_a = NV_PRIMARY_SLOT_NONE;
  uint8_t slot_b = NV_PRIMARY_SLOT_NONE;
  uint8_t slot_mod = NV_PRIMARY_SLOT_NONE;
  uint32_t next_serial = 1u;
  bool bind_overflow_6 = false;
  bool record_logs = true;
  bool recreate_only_subtag_hi = false;
  uint16_t extra_subtag_bump = 0u;
  size_t prepare_calls = 0u;
  size_t sync_calls = 0u;
  size_t invalidation_calls = 0u;
  std::map<uint32_t, uint32_t> core_text_colors;
  BatchLog log;

  void begin_sync(const SceneReader& scene, bool) {
    plugin_a.bind(scene, kPluginADesc);
    plugin_b.bind(scene, kPluginBDesc);
    mod_zero.bind(scene, kModDesc);
    slot_a = plugin_a.slot() ? static_cast<uint8_t>(*plugin_a.slot()) : NV_PRIMARY_SLOT_NONE;
    slot_b = plugin_b.slot() ? static_cast<uint8_t>(*plugin_b.slot()) : NV_PRIMARY_SLOT_NONE;
    slot_mod = mod_zero.slot() ? static_cast<uint8_t>(*mod_zero.slot()) : NV_PRIMARY_SLOT_NONE;
  }

  void finish_sync() {}

  [[nodiscard]] uint16_t subtag(const SceneReader& scene, const SceneTables& tables, uint32_t index) const noexcept {
    const NvNodeRow* row = scene.row(index);
    if (row != nullptr && row->primary_slot == slot_a) {
      return static_cast<uint16_t>((plugin_a.at(index).bits(kPluginAMode) + extra_subtag_bump) & 0xFFFFu);
    }
    if (row != nullptr && row->primary_slot == NV_PRIMARY_SLOT_NONE) {
      return static_cast<uint16_t>(tables.kind_of(*row, index));
    }
    return 0u;
  }

  [[nodiscard]] bool handles_slot_batch(uint8_t primary_slot) const noexcept {
    return primary_slot != NV_PRIMARY_SLOT_NONE && (primary_slot == slot_a || primary_slot == slot_b);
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

  void unmount_batch(uint8_t primary_slot, std::span<UnmountItem<Handle>> items) {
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
          binder.set(nid, six);
        } else {
          binder.set_one(nid, row.bits(kPluginARes[0]));
        }
      }
    } else if (slot == slot_mod) {
      for (const uint32_t nid : dirty_owners) {
        binder.set_one(nid, mod_zero.at(node_index(nid)).bits(kModRes));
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
  void update(Handle& h, const NodeData& n) {
    ++log.core_updates;
    ++h.syncs;
    if (record_logs) core_text_colors[n.id] = n.text_style.color;
  }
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

bool batch_has(const std::vector<std::pair<uint8_t, std::vector<uint32_t>>>& list, uint8_t slot, uint32_t id) {
  for (const auto& [s, ids] : list) {
    if (s == slot && std::find(ids.begin(), ids.end(), id) != ids.end()) return true;
  }
  return false;
}

void test_recreation_resyncs_unchanged_modifier_tables_and_removal_evicts() {
  SessionHarness h(TreeSyncMode::RetainedView);
  const std::array<uint8_t, 4> p1 = {1u, 1u, 1u, 1u};
  const std::array<uint8_t, 4> p2 = {2u, 2u, 2u, 2u};
  for (uint32_t r = 700u; r <= 705u; ++r) h.w.define_resource(r, kTestResKind, p1);
  // root(1) -> [plain(2), plugin_a(3), core_recreate(4), plain_no_mod(5)]
  for (uint32_t id = 1u; id <= 5u; ++id) h.w.create(id);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u, 4u, 5u});
  // Attach unchanged priority-0 modifier + overflow resource to 2, 3, 4.
  h.w.set(2u, kModDesc, kModRes, 700u);
  h.w.set(3u, kPluginADesc, kPluginAMode, 1u);
  h.w.set(3u, kPluginADesc, kPluginARes[0], 703u);
  h.w.set(3u, kModDesc, kModRes, 701u);
  h.w.set(4u, kModDesc, kModRes, 702u);
  CHECK(h.submit());
  h.sync();

  // (i) Subtag change on plugin_a (node 3): unchanged mod_zero must re-sync & re-bind resource 701.
  const uint32_t s3 = h.tree.find(3u)->serial;
  h.adapter.log.clear();
  h.w.set(3u, kPluginADesc, kPluginAMode, 7u);
  CHECK(h.submit());
  h.sync();
  CHECK(h.tree.find(3u)->serial != s3);
  CHECK(batch_has(h.adapter.log.prepare_dirty, h.adapter.slot_mod, 3u));
  CHECK(batch_has(h.adapter.log.sync_batches, h.adapter.slot_mod, 3u));

  // (ii) plain -> plugin_a (node 2): unchanged mod_zero must re-sync & re-bind resource 700.
  const uint32_t s2 = h.tree.find(2u)->serial;
  h.adapter.log.clear();
  h.w.define_resource(704u, kTestResKind, p1);
  h.w.set(2u, kPluginADesc, kPluginAMode, 1u);
  h.w.set(2u, kPluginADesc, kPluginARes[0], 704u);
  CHECK(h.submit());
  h.sync();
  CHECK(h.tree.find(2u)->serial != s2 && !h.tree.find(2u)->core);
  CHECK(batch_has(h.adapter.log.prepare_dirty, h.adapter.slot_mod, 2u));
  CHECK(batch_has(h.adapter.log.sync_batches, h.adapter.slot_mod, 2u));

  // (iii) plugin A -> plugin B (node 2): BOTH unchanged plugin_a (secondary) & mod_zero re-sync!
  const uint32_t s2_b = h.tree.find(2u)->serial;
  h.adapter.log.clear();
  h.w.set(2u, kPluginBDesc, kPluginBVal, 11u);
  CHECK(h.submit());
  h.sync();
  CHECK(h.tree.find(2u)->serial != s2_b && tag_primary_slot(h.tree.find(2u)->tag) == h.adapter.slot_b);
  CHECK(batch_has(h.adapter.log.prepare_dirty, h.adapter.slot_a, 2u));
  CHECK(batch_has(h.adapter.log.prepare_dirty, h.adapter.slot_mod, 2u));
  CHECK(batch_has(h.adapter.log.sync_batches, h.adapter.slot_a, 2u));
  CHECK(batch_has(h.adapter.log.sync_batches, h.adapter.slot_mod, 2u));

  // (iv) core -> core recreation (node 4: View -> Text via nv.text): unchanged mod_zero re-syncs!
  const uint32_t s4 = h.tree.find(4u)->serial;
  h.adapter.log.clear();
  CHECK(h.w.set_str(4u, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "hello"));
  CHECK(h.submit());
  h.sync();
  CHECK(h.tree.find(4u)->serial != s4 && h.tree.find(4u)->core);
  CHECK(batch_has(h.adapter.log.prepare_dirty, h.adapter.slot_mod, 4u));
  CHECK(batch_has(h.adapter.log.sync_batches, h.adapter.slot_mod, 4u));

  // Subsequent dirty_resources for 700, 701, 702, 704 must STILL reach all recreated handles!
  h.adapter.log.clear();
  h.w.define_resource(700u, kTestResKind, p2);
  h.w.define_resource(701u, kTestResKind, p2);
  h.w.define_resource(702u, kTestResKind, p2);
  h.w.define_resource(704u, kTestResKind, p2);
  CHECK(h.submit());
  h.sync();
  CHECK(batch_has(h.adapter.log.prepare_res_dirty, h.adapter.slot_mod, 2u));
  CHECK(batch_has(h.adapter.log.prepare_res_dirty, h.adapter.slot_mod, 3u));
  CHECK(batch_has(h.adapter.log.prepare_res_dirty, h.adapter.slot_mod, 4u));
  CHECK(batch_has(h.adapter.log.prepare_res_dirty, h.adapter.slot_a, 2u));

  // Removal of plain core node 5 (no plugin tables) must wake up ZERO table batches.
  h.adapter.log.clear();
  h.w.remove(5u);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u, 4u});
  CHECK(h.submit());
  h.sync();
  CHECK(h.adapter.log.prepare_dirty.empty() && h.adapter.log.sync_batches.empty());

  // Removal of core node 4 carrying priority-0 mod_zero must deliver eviction in detached_owners.
  h.adapter.log.clear();
  h.w.remove(4u);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u});
  CHECK(h.submit());
  h.sync();
  CHECK(batch_has(h.adapter.log.prepare_detached, h.adapter.slot_mod, 4u));
  CHECK(batch_has(h.adapter.log.sync_detached, h.adapter.slot_mod, 4u));
}

void test_same_frame_detach_and_dirty_resource() {
  SessionHarness h(TreeSyncMode::RetainedView);
  const std::array<uint8_t, 4> p1 = {1u, 2u, 3u, 4u};
  const std::array<uint8_t, 4> p2 = {5u, 6u, 7u, 8u};
  h.w.define_resource(800u, kTestResKind, p1);
  h.w.define_resource(801u, kTestResKind, p1);
  for (uint32_t id = 1u; id <= 3u; ++id) h.w.create(id);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u});
  h.w.set(2u, kModDesc, kModRes, 800u);
  h.w.set(3u, kPluginADesc, kPluginAMode, 1u);
  h.w.set(3u, kPluginADesc, kPluginARes[0], 801u);
  CHECK(h.submit());
  h.sync();

  // Same frame: detach table AND republish the resource it was bound to.
  h.adapter.log.clear();
  h.w.detach(2u, kModDesc);
  h.w.define_resource(800u, kTestResKind, p2);
  h.w.detach(3u, kPluginADesc);
  h.w.define_resource(801u, kTestResKind, p2);
  CHECK(h.submit());
  h.sync();

  CHECK(h.adapter.log.invalidations.empty());
  CHECK(!batch_has(h.adapter.log.prepare_res_dirty, h.adapter.slot_mod, 2u));
  CHECK(!batch_has(h.adapter.log.prepare_res_dirty, h.adapter.slot_a, 3u));
  CHECK(!batch_has(h.adapter.log.sync_batches, h.adapter.slot_mod, 2u));
  CHECK(!batch_has(h.adapter.log.sync_batches, h.adapter.slot_a, 3u));
  CHECK(batch_has(h.adapter.log.prepare_detached, h.adapter.slot_mod, 2u));
  CHECK(batch_has(h.adapter.log.sync_detached, h.adapter.slot_mod, 2u));
  CHECK(batch_has(h.adapter.log.prepare_detached, h.adapter.slot_a, 3u));
  CHECK(batch_has(h.adapter.log.sync_detached, h.adapter.slot_a, 3u));

  // Next frame: republishing 800/801 yields zero stale notifications.
  h.adapter.log.clear();
  h.w.define_resource(800u, kTestResKind, p1, true);
  h.w.define_resource(801u, kTestResKind, p1, true);
  CHECK(h.submit());
  h.sync();
  CHECK(h.adapter.log.invalidations.empty() && h.adapter.log.prepare_res_dirty.empty());
}

void test_typography_cascade_through_batch_container_plugin() {
  SessionHarness h(TreeSyncMode::RetainedView);
  // root(1) -> container_plugin(2, plugin_a, no typography) -> text_child(3)
  // root(1) -> leaf_plugin(4, plugin_a, no children, no typography)
  for (uint32_t id = 1u; id <= 4u; ++id) h.w.create(id);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 4u});
  h.w.set_children(2u, std::vector<uint32_t>{3u});
  h.w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, 0xFF112233u);
  h.w.set(2u, kPluginADesc, kPluginAMode, 1u);
  CHECK(h.w.set_str(3u, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "child"));
  h.w.set(4u, kPluginADesc, kPluginAMode, 2u);
  CHECK(h.submit());
  h.sync();
  CHECK(h.adapter.core_text_colors[3u] == 0xFF112233u);

  // Ancestor changes color: must cascade through batch container plugin 2 even without nv.typography!
  h.w.set(1u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, 0xFF445566u);
  CHECK(h.submit());
  h.sync();
  CHECK(h.adapter.core_text_colors[3u] == 0xFF445566u);

  // Container plugin 2 overrides typography color, then detaches nv.typography -> child must revert!
  h.w.set(2u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, 0xFF778899u);
  CHECK(h.submit());
  h.sync();
  CHECK(h.adapter.core_text_colors[3u] == 0xFF778899u);

  h.w.detach(2u, NV_TABLE_TYPOGRAPHY_DESC);
  CHECK(h.submit());
  h.sync();
  CHECK(h.adapter.core_text_colors[3u] == 0xFF445566u);
}

void test_moved_indices_on_non_moving_batch_host() {
  static_assert(!MovingAdapter<BatchAdapter>);
  SessionHarness h(TreeSyncMode::RetainedView);
  // root(1) -> [spacer(2), plugin_node(3, plugin_a + mod_zero)]
  for (uint32_t id = 1u; id <= 3u; ++id) h.w.create(id);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u});
  h.w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(200.0f));
  h.w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(200.0f));
  h.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(20.0f));
  h.w.set(3u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(30.0f));
  h.w.set(3u, kPluginADesc, kPluginAMode, 1u);
  h.w.set(3u, kModDesc, kModVal, 5u);
  CHECK(h.submit());
  h.sync();

  // Frame 2: grow spacer -> plugin_node(3) enters moved_indices() only (clean!).
  // Non-MovingAdapter batch host must receive sync_batch for node 3 on the same frame.
  h.adapter.log.clear();
  h.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(60.0f));
  CHECK(h.submit());
  {
    auto g = h.host->runtime().acquire_scene();
    CHECK(g.has_value());
    const auto moved = g->reader().moved_indices();
    CHECK(std::find(moved.begin(), moved.end(), 3u) != moved.end());
    h.tree.sync(g->reader(), h.tables, h.adapter);
  }
  CHECK(batch_has(h.adapter.log.sync_batches, h.adapter.slot_a, 3u));

  // Frame 3: move node 3 AGAIN while subtag changes -> fallback visit recreates node 3 and MUST
  // deliver mount_batch + prepare_batch + sync_batch (for both plugin_a and mod_zero) on same frame!
  const uint32_t s3 = h.tree.find(3u)->serial;
  h.adapter.extra_subtag_bump = 1u;
  h.adapter.log.clear();
  h.w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(90.0f));
  CHECK(h.submit());
  h.sync();
  CHECK(h.tree.find(3u)->serial != s3);
  CHECK(batch_has(h.adapter.log.unmount_batches, h.adapter.slot_a, 3u));
  CHECK(batch_has(h.adapter.log.mount_batches, h.adapter.slot_a, 3u));
  CHECK(batch_has(h.adapter.log.prepare_dirty, h.adapter.slot_a, 3u));
  CHECK(batch_has(h.adapter.log.prepare_dirty, h.adapter.slot_mod, 3u));
  CHECK(batch_has(h.adapter.log.sync_batches, h.adapter.slot_a, 3u));
  CHECK(batch_has(h.adapter.log.sync_batches, h.adapter.slot_mod, 3u));
}

struct ChromeBatchAdapter : BatchAdapter {
  std::vector<uint32_t> chrome_synced;
  void sync_node_chrome(const SceneReader&, const SceneTables&, Handle&, uint32_t index) {
    chrome_synced.push_back(index);
  }
};
static_assert(BatchChromeAdapter<ChromeBatchAdapter>);

void test_clear_uses_unmount_batch_and_batch_chrome_resources() {
  testing::TreeHarness<ChromeBatchAdapter> h;
  const std::array<uint8_t, 4> shadow1 = {0u, 0u, 0u, 0u};
  const std::array<uint8_t, 4> shadow2 = {1u, 0u, 0u, 0u};
  h.w.define_resource(900u, kBoxShadowsKind, shadow1);
  for (uint32_t id = 1u; id <= 4u; ++id) h.w.create(id);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u, 4u});
  h.w.set(3u, kPluginADesc, kPluginAMode, 1u);
  h.w.set(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 900u);
  h.w.set(4u, kPluginBDesc, kPluginBVal, 9u);
  CHECK(h.submit());
  h.sync();

  // Frame 2: republishing core box_shadows resource 900 must invoke sync_node_chrome on plugin node 3!
  h.rec.chrome_synced.clear();
  h.w.define_resource(900u, kBoxShadowsKind, shadow2);
  CHECK(h.submit());
  h.sync();
  CHECK((h.rec.chrome_synced == std::vector<uint32_t>{3u}));

  // `tree.clear(adapter)` must route batch-mounted handles through `unmount_batch`, core via `destroy`.
  h.rec.log.clear();
  h.tree.clear(h.rec);
  CHECK(h.tree.size() == 0u);
  CHECK(h.rec.log.core_destroys == 1u);  // only core node 2
  CHECK(batch_has(h.rec.log.unmount_batches, h.rec.slot_a, 3u));
  CHECK(batch_has(h.rec.log.unmount_batches, h.rec.slot_b, 4u));
}

struct PlainSnapshotAdapter {
  using Handle = BatchHandle;
  BatchAdapter inner;
  void begin_sync(const SceneReader& s, bool inc) { inner.begin_sync(s, inc); }
  void finish_sync() { inner.finish_sync(); }
  uint16_t subtag(const SceneReader& s, const SceneTables& t, uint32_t i) const noexcept { return inner.subtag(s, t, i); }
  bool handles_slot_batch(uint8_t slot) const noexcept { return inner.handles_slot_batch(slot); }
  void mount_batch(const SceneReader& s, const SceneTables& t, uint8_t slot, std::span<MountItem<Handle>> items) {
    inner.mount_batch(s, t, slot, items);
  }
  void unmount_batch(uint8_t slot, std::span<UnmountItem<Handle>> items) { inner.unmount_batch(slot, items); }
  bool wants_table_prepare(uint8_t slot) const noexcept { return inner.wants_table_prepare(slot); }
  void prepare_batch(const SceneReader& s, const SceneTables& t, const TableReader& tr,
                     std::span<const uint32_t> d, std::span<const uint32_t> det, std::span<const uint32_t> rd,
                     ResourceBinder& b) {
    inner.prepare_batch(s, t, tr, d, det, rd, b);
  }
  bool wants_table_sync(uint8_t slot) const noexcept { return inner.wants_table_sync(slot); }
  void sync_batch(const SceneReader& s, const SceneTables& t, const TableReader& tr,
                  std::span<const SyncItem<Handle>> items, std::span<const uint32_t> det) {
    inner.sync_batch(s, t, tr, items, det);
  }
  Handle create(const NodeData& n) { return inner.create(n); }
  void update(Handle& h, const NodeData& n) { inner.update(h, n); }
  void update_root(const NodeData& n) { inner.update_root(n); }
  void destroy(uint32_t id, Handle& h) { inner.destroy(id, h); }
  void set_children(const NodeGeometry& p, Handle* pv, std::span<Handle* const> kids) { inner.set_children(p, pv, kids); }
};
static_assert(!TagRecreationAdapter<PlainSnapshotAdapter>);

void test_snapshot_tree_crosses_batch_boundary_without_tag_recreation_adapter() {
  testing::TreeHarness<PlainSnapshotAdapter> h;
  h.tree.set_mode(TreeSyncMode::SnapshotTree);
  for (uint32_t id = 1u; id <= 3u; ++id) h.w.create(id);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u});
  h.w.set(3u, kPluginADesc, kPluginAMode, 1u);
  CHECK(h.submit());
  h.sync();
  const uint32_t s2 = h.tree.find(2u)->serial;
  const uint32_t s3 = h.tree.find(3u)->serial;
  CHECK(h.tree.find(2u)->core && !h.tree.find(3u)->core);

  // Within batch ownership (subtag change & plugin_a -> plugin_b): SnapshotTree keeps handle in place.
  h.rec.inner.log.clear();
  h.w.set(3u, kPluginADesc, kPluginAMode, 4u);
  CHECK(h.submit());
  h.sync();
  CHECK(h.tree.find(3u)->serial == s3);
  CHECK(h.rec.inner.log.mount_batches.empty() && h.rec.inner.log.unmount_batches.empty());

  // Crossing core <-> plugin boundary MUST recreate even in SnapshotTree without TagRecreationAdapter!
  h.rec.inner.log.clear();
  h.w.set(2u, kPluginADesc, kPluginAMode, 2u);  // core -> plugin
  h.w.detach(3u, kPluginADesc);                 // plugin -> core
  CHECK(h.submit());
  h.sync();
  CHECK(h.tree.find(2u)->serial != s2 && !h.tree.find(2u)->core);
  CHECK(h.tree.find(3u)->serial != s3 && h.tree.find(3u)->core);
  CHECK(h.rec.inner.log.core_destroys == 1u && h.rec.inner.log.core_creates == 1u);
  CHECK(batch_has(h.rec.inner.log.mount_batches, h.rec.inner.slot_a, 2u));
  CHECK(batch_has(h.rec.inner.log.unmount_batches, h.rec.inner.slot_a, 3u));
}

void test_retained_view_mount_unmount_churn_zero_alloc() {
  SessionHarness h(TreeSyncMode::RetainedView);
  h.adapter.bind_overflow_6 = true;
  h.adapter.record_logs = false;
  const std::array<uint8_t, 4> payload = {3u, 4u, 5u, 6u};
  for (uint32_t r = 600u; r < 606u; ++r) h.w.define_resource(r, kTestResKind, payload);
  h.w.create(1u);
  h.w.create(2u);
  h.w.set_children(1u, std::vector<uint32_t>{2u});
  h.w.set(2u, kPluginADesc, kPluginAMode, 1u);
  for (uint32_t k = 0u; k < 6u; ++k) h.w.set(2u, kPluginADesc, kPluginARes[k], 600u + k);
  h.w.set(2u, kModDesc, kModVal, 1u);
  CHECK(h.submit());
  h.sync();

  // Warm up mount/unmount + overflow re-bind buffers in RetainedView mode.
  for (int i = 0; i < 4; ++i) {
    h.w.set(2u, kPluginADesc, kPluginAMode, static_cast<uint32_t>((i & 1) + 1));
    CHECK(h.submit());
    h.sync();
  }
  // Steady-state RetainedView mount/unmount churn must allocate ZERO heap memory.
  for (int i = 0; i < 8; ++i) {
    const uint32_t prev_serial = h.tree.find(2u)->serial;
    h.w.set(2u, kPluginADesc, kPluginAMode, static_cast<uint32_t>((i & 1) + 10));
    CHECK(h.submit());
    auto g = h.host->runtime().acquire_scene();
    CHECK(g.has_value());
    const size_t before = g_allocs.load(std::memory_order_relaxed);
    h.tree.sync(g->reader(), h.tables, h.adapter);
    const size_t after = g_allocs.load(std::memory_order_relaxed);
    CHECK(after == before);
    CHECK(h.tree.find(2u)->serial != prev_serial);
  }
}

}  // namespace

// Regression: batch `bind_chrome_resources` must bind both `font_variations` and `border_shape`
// into `kCoreSlot`; binding only `border_shape` dropped the font-variations user.
void test_batch_chrome_keeps_font_variations_with_border_shape() {
  testing::TreeHarness<ChromeBatchAdapter> h;
  const auto words = [](std::initializer_list<uint32_t> ws) {
    std::vector<uint8_t> b;
    for (uint32_t w : ws)
      for (uint32_t s = 0u; s < 32u; s += 8u) b.push_back(static_cast<uint8_t>((w >> s) & 0xFFu));
    return b;
  };
  const auto fv1 = words({1u, 0x77676874u, std::bit_cast<uint32_t>(400.0f)});
  const auto fv2 = words({1u, 0x77676874u, std::bit_cast<uint32_t>(700.0f)});
  const auto capsule = words({3u});
  h.w.define_resource(910u, kFontVariationsKind, fv1);
  h.w.define_resource(911u, kBoxShapeKind, capsule);
  for (uint32_t id = 1u; id <= 3u; ++id) h.w.create(id);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u});
  h.w.set(3u, kPluginADesc, kPluginAMode, 1u);
  h.w.set(3u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_VARIATIONS, 910u);
  h.w.set(3u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_SHAPE, 911u);
  CHECK(h.submit());
  h.sync();

  h.rec.chrome_synced.clear();
  h.w.define_resource(910u, kFontVariationsKind, fv2);
  CHECK(h.submit());
  h.sync();
  CHECK((h.rec.chrome_synced == std::vector<uint32_t>{3u}));

  h.rec.chrome_synced.clear();
  h.w.define_resource(911u, kBoxShapeKind, words({4u, 0u, 0u, 0u, 0u, 0u, 0u}));
  CHECK(h.submit());
  h.sync();
  CHECK((h.rec.chrome_synced == std::vector<uint32_t>{3u}));
}

int main() {
  test_lazy_tag_bucketing_dirty_detached_and_overflow_resources();
  test_snapshot_tree_mode_and_zero_alloc_steady_state();
  test_recreation_resyncs_unchanged_modifier_tables_and_removal_evicts();
  test_same_frame_detach_and_dirty_resource();
  test_typography_cascade_through_batch_container_plugin();
  test_moved_indices_on_non_moving_batch_host();
  test_clear_uses_unmount_batch_and_batch_chrome_resources();
  test_batch_chrome_keeps_font_variations_with_border_shape();
  test_snapshot_tree_crosses_batch_boundary_without_tag_recreation_adapter();
  test_retained_view_mount_unmount_churn_zero_alloc();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_retained_tree_batch_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_retained_tree_batch_test: ok\n");
  return 0;
}
