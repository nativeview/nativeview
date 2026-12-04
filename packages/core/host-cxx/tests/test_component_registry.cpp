// Unit tests for `nve::host::ComponentRegistry` (`SlotMask128`, `PaintComponent`,
// `NativeViewComponent`, O(1) `primary_slot` dispatch, precedence, zero-plugin fast path,
// resource-dirty routing, and epoch-change cleanup).
#include <array>
#include <cstdint>
#include <memory>
#include <span>
#include <string>
#include <unordered_map>
#include <vector>

#include "check.h"
#include "nve/host/component_registry.hpp"
#include "nve/host/testing/recorder.hpp"

namespace {

using namespace nve::host;

constexpr uint8_t kPubFlag = 1u << 1u;
constexpr uint32_t kPaintADefaults[2] = {0u, 0u};
constexpr uint8_t kPaintAEffects[2] = {0x02u, 0x02u};
constexpr char kPaintAName[] = "nve.test.paint_a";
constexpr NveTableDesc kPaintADesc = {
    xxh64(kPaintAName), xxh64("schema:nve.test.paint_a:v1"), kPaintAName,
    static_cast<uint32_t>(sizeof(kPaintAName) - 1u), 1u, kPubFlag, 2u, 110u, 0u, 0x01u,
    kPaintADefaults, kPaintAEffects,
};
constexpr FieldSpec kPaintARes = field(0u, 0u, 32u, NVE_FIELD_RESOURCE);

constexpr uint32_t kPaintBDefaults[1] = {0u};
constexpr uint8_t kPaintBEffects[1] = {0x02u};
constexpr char kPaintBName[] = "nve.test.paint_b";
constexpr NveTableDesc kPaintBDesc = {
    xxh64(kPaintBName), xxh64("schema:nve.test.paint_b:v1"), kPaintBName,
    static_cast<uint32_t>(sizeof(kPaintBName) - 1u), 1u, kPubFlag, 1u, 115u, 0u, 0x01u,
    kPaintBDefaults, kPaintBEffects,
};
constexpr FieldSpec kPaintBRes = field(0u, 0u, 32u, NVE_FIELD_RESOURCE);

constexpr uint32_t kNativeDefaults[1] = {0u};
constexpr uint8_t kNativeEffects[1] = {0x02u};
constexpr char kNativeName[] = "nve.test.native_view";
constexpr NveTableDesc kNativeDesc = {
    xxh64(kNativeName), xxh64("schema:nve.test.native_view:v1"), kNativeName,
    static_cast<uint32_t>(sizeof(kNativeName) - 1u), 1u, kPubFlag, 1u, 120u, 0u, 0u,
    kNativeDefaults, kNativeEffects,
};
constexpr FieldSpec kNativeVal = field(0u, 0u, 32u, NVE_FIELD_U32);

constexpr Key64 kTestPayloadKind = Key64::of("nve.test.payload");

struct PaintLog {
  std::vector<std::pair<char, uint32_t>> painted;
};

struct FakePaintComp final : PaintComponent<PaintLog> {
  char tag;
  uint64_t key;
  FieldSpec res_field;
  std::unordered_map<uint32_t, std::vector<uint8_t>> payloads;
  size_t clear_calls = 0u;
  size_t prepare_calls = 0u;
  size_t paint_calls = 0u;

  FakePaintComp(char t, uint64_t k, FieldSpec rf) : tag(t), key(k), res_field(rf) {}
  uint64_t table_key() const noexcept override { return key; }

  void prepare_batch(const SceneReader&, const SceneTables&, const TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, ResourceBinder& binder,
                     ResourceLookup resources, PaintInvalidator invalidator) override {
    ++prepare_calls;
    for (uint32_t nid : detached_owners) {
      if (payloads.erase(nid) > 0u) invalidator.invalidate(nid);
    }
    const auto sync_one = [&](uint32_t nid) {
      const auto r = table.row_of_node(node_index(nid));
      const uint32_t rid = r ? table.resource(*r, res_field).value_or(0u) : 0u;
      binder.set_one(nid, rid);
      const auto bytes = resources.get(rid, kTestPayloadKind);
      auto& slot = payloads[nid];
      if (slot.size() != bytes.size() || !std::equal(bytes.begin(), bytes.end(), slot.begin())) {
        slot.assign(bytes.begin(), bytes.end());
        invalidator.invalidate(nid);
      }
    };
    for (uint32_t nid : dirty_owners) sync_one(nid);
    for (uint32_t nid : resource_dirty_owners) sync_one(nid);
  }

  bool paint(PaintLog& ctx, uint32_t node_id, const NveLayoutRect&) override {
    ++paint_calls;
    const auto it = payloads.find(node_id);
    if (it == payloads.end() || it->second.empty()) return false;
    ctx.painted.emplace_back(tag, node_id);
    return true;
  }

  void clear() noexcept override {
    ++clear_calls;
    payloads.clear();
  }
};

struct FakeNativeComp final : NativeViewComponent<uint32_t, std::vector<uint32_t>> {
  uint64_t table_key() const noexcept override { return kNativeDesc.key; }
  size_t mounts = 0u, syncs = 0u, unmounts = 0u;

  void mount_batch(std::vector<uint32_t>& ctx, const SceneReader&, const SceneTables&,
                   std::span<MountItem<uint32_t>> items) override {
    ++mounts;
    for (auto& it : items) {
      *it.handle = it.id;
      ctx.push_back(it.id);
    }
  }
  void sync_batch(std::vector<uint32_t>&, const SceneReader&, const SceneTables&, const TableReader&,
                  std::span<const SyncItem<uint32_t>>, std::span<const uint32_t>) override {
    ++syncs;
  }
  void unmount_batch(std::vector<uint32_t>&, std::span<UnmountItem<uint32_t>> items) override {
    ++unmounts;
    for (auto& it : items) it.handle = 0u;
  }
};

struct TestNode {
  uint32_t id = 0u;
  uint8_t primary_slot = NVE_PRIMARY_SLOT_NONE;
  SlotMask128 active_paint{};
  uint32_t native_handle = 0u;
  uint64_t redraws = 0u;
};

struct RegistryAdapter {
  using Handle = TestNode;
  using Registry = ComponentRegistry<PaintLog, uint32_t, std::vector<uint32_t>>;

  Registry reg;
  const RuntimeSceneGuard* guard = nullptr;
  std::vector<uint32_t> native_mounted;
  std::unordered_map<uint32_t, uint64_t> redraws;

  void begin_sync(const SceneReader& scene, bool) { reg.bind(scene); }
  void finish_sync() {}

  uint16_t subtag(const SceneReader& scene, const SceneTables& tables, uint32_t index) const noexcept {
    const NveNodeRow* row = scene.row(index);
    if (row != nullptr) {
      if (auto* n = reg.native_for_slot(row->primary_slot)) return n->subtag(scene, tables, index);
    }
    return 0u;
  }
  bool handles_slot_batch(uint8_t slot) const noexcept { return reg.handles_slot_batch(slot); }
  void mount_batch(const SceneReader& scene, const SceneTables& tables, uint8_t slot,
                   std::span<MountItem<Handle>> items) {
    if (auto* n = reg.native_for_slot(slot)) {
      std::vector<MountItem<uint32_t>> sub;
      sub.reserve(items.size());
      for (auto& it : items) {
        it.handle->id = it.id;
        it.handle->primary_slot = slot;
        sub.push_back(MountItem<uint32_t>{it.id, it.index, it.tag, &it.handle->native_handle});
      }
      n->mount_batch(native_mounted, scene, tables, sub);
    }
  }
  void unmount_batch(uint8_t slot, std::span<UnmountItem<Handle>> items) {
    if (auto* n = reg.native_for_slot(slot)) {
      std::vector<UnmountItem<uint32_t>> sub;
      sub.reserve(items.size());
      for (auto& it : items) {
        sub.push_back(UnmountItem<uint32_t>{it.id, it.index, it.tag, it.handle.native_handle});
      }
      n->unmount_batch(native_mounted, sub);
    }
  }
  bool wants_table_prepare(uint8_t slot) const noexcept { return reg.wants_table_prepare(slot); }
  void prepare_batch(const SceneReader& scene, const SceneTables& tables, const TableReader& table,
                     std::span<const uint32_t> dirty, std::span<const uint32_t> detached,
                     std::span<const uint32_t> res_dirty, ResourceBinder& binder) {
    PaintInvalidator inv{
        [](void* ctx, uint32_t nid) noexcept { ++static_cast<RegistryAdapter*>(ctx)->redraws[nid]; }, this};
    reg.prepare_table(scene, tables, table, dirty, detached, res_dirty, binder, ResourceLookup::from_guard(guard), inv);
  }
  bool wants_table_sync(uint8_t slot) const noexcept { return reg.wants_table_sync(slot); }
  void sync_batch(const SceneReader& scene, const SceneTables& tables, const TableReader& table,
                  std::span<const SyncItem<Handle>> items, std::span<const uint32_t> detached) {
    if (auto* n = reg.native_for_slot(static_cast<uint8_t>(table.slot()))) {
      std::vector<SyncItem<uint32_t>> sub;
      sub.reserve(items.size());
      for (const auto& it : items) {
        sub.push_back(SyncItem<uint32_t>{it.id, it.index, it.tag, &it.handle->native_handle});
      }
      n->sync_batch(native_mounted, scene, tables, table, sub, detached);
    }
  }
  Handle create(const NodeData& n) { return Handle{n.id, NVE_PRIMARY_SLOT_NONE, {}, 0u, 0u}; }
  void update(Handle& h, const NodeData& n) {
    if (const NveNodeRow* r = guard != nullptr ? guard->reader().row(n.index) : nullptr) {
      h.primary_slot = r->primary_slot;
      h.active_paint = reg.active_paint_mask(*r);
    }
  }
  void update_root(const NodeData&) {}
  void destroy(uint32_t, Handle& h) { h = Handle{}; }
  void set_children(const NodeGeometry&, Handle*, std::span<Handle* const>) {}
};

void test_slot_mask_128() {
  SlotMask128 m{};
  CHECK(m.empty() && !m.any());
  m.set(0u);
  m.set(63u);
  m.set(64u);
  m.set(127u);
  CHECK(m.any() && m.test(0u) && m.test(63u) && m.test(64u) && m.test(127u));
  CHECK(!m.test(1u) && !m.test(128u));
  std::vector<uint8_t> seen;
  m.for_each_slot([&](uint8_t s) { seen.push_back(s); });
  CHECK((seen == std::vector<uint8_t>{0u, 63u, 64u, 127u}));
  m.clear(64u);
  CHECK(!m.test(64u));
}

void test_component_registry_end_to_end() {
  testing::TreeHarness<RegistryAdapter> h;
  auto pa = std::make_unique<FakePaintComp>('A', kPaintADesc.key, kPaintARes);
  auto pb = std::make_unique<FakePaintComp>('B', kPaintBDesc.key, kPaintBRes);
  auto nv = std::make_unique<FakeNativeComp>();
  auto* pa_raw = pa.get();
  auto* pb_raw = pb.get();
  auto* nv_raw = nv.get();
  CHECK(h.rec.reg.register_paint(std::move(pa)));
  CHECK(h.rec.reg.register_paint(std::move(pb)));
  CHECK(h.rec.reg.register_native(std::move(nv)));

  const auto sync_guarded = [&]() {
    auto g = h.host->runtime().acquire_scene();
    CHECK(g.has_value());
    h.rec.guard = &*g;
    (void)h.tree.sync(g->reader(), h.tables, h.rec);
    h.rec.guard = nullptr;
  };

  // Frame 1: plain(2), paint_a(3), paint_a+paint_b(4, B wins 115 > 110), native(5).
  for (uint32_t id = 1u; id <= 5u; ++id) h.w.create(id);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u, 4u, 5u});
  const std::array<uint8_t, 4> bytes1 = {1u, 2u, 3u, 4u};
  const std::array<uint8_t, 4> bytes2 = {9u, 8u, 7u, 6u};
  h.w.define_resource(10u, kTestPayloadKind, bytes1);
  h.w.define_resource(11u, kTestPayloadKind, bytes2);
  h.w.set(3u, kPaintADesc, kPaintARes, 10u);
  h.w.set(4u, kPaintADesc, kPaintARes, 10u);
  h.w.set(4u, kPaintBDesc, kPaintBRes, 11u);
  h.w.set(5u, kNativeDesc, kNativeVal, 42u);
  CHECK(h.submit());
  sync_guarded();

  // Plain node 2 has zero active paint mask and incurs zero paint calls.
  PaintLog log;
  const NveLayoutRect box{0.0f, 0.0f, 50.0f, 50.0f};
  const auto* n2 = h.tree.find(2u);
  const auto* n3 = h.tree.find(3u);
  const auto* n4 = h.tree.find(4u);
  const auto* n5 = h.tree.find(5u);
  CHECK(n2 != nullptr && n2->active_paint.empty());
  CHECK(!h.rec.reg.paint_node(log, 2u, n2->primary_slot, n2->active_paint, PaintLayer::BeforeBorders, box));
  CHECK(pa_raw->paint_calls == 0u && pb_raw->paint_calls == 0u);

  // Node 3 paints A; node 4 paints ONLY B (higher realization_priority 115 > 110); node 5 is native.
  CHECK(n3 != nullptr && h.rec.reg.paint_node(log, 3u, n3->primary_slot, n3->active_paint, PaintLayer::BeforeBorders, box));
  CHECK(n4 != nullptr && h.rec.reg.paint_node(log, 4u, n4->primary_slot, n4->active_paint, PaintLayer::BeforeBorders, box));
  CHECK((log.painted == std::vector<std::pair<char, uint32_t>>{{'A', 3u}, {'B', 4u}}));
  CHECK(n5 != nullptr && n5->native_handle == 5u && nv_raw->mounts == 1u && nv_raw->syncs == 1u);
  CHECK(h.rec.redraws[3u] == 1u && h.rec.redraws[4u] == 1u);

  // Frame 2: republish resource 10 -> only A's prepare_batch runs and invalidates node 3.
  const std::array<uint8_t, 4> bytes3 = {5u, 5u, 5u, 5u};
  h.w.define_resource(10u, kTestPayloadKind, bytes3);
  CHECK(h.submit());
  sync_guarded();
  CHECK(h.rec.redraws[3u] == 2u);
  CHECK(pa_raw->payloads[3u] == std::vector<uint8_t>({5u, 5u, 5u, 5u}));

  // Frame 3: detach B from node 4 -> falls back cleanly to A; detach native from 5 -> unmounts.
  h.w.detach(4u, kPaintBDesc);
  h.w.detach(5u, kNativeDesc);
  CHECK(h.submit());
  sync_guarded();
  log.painted.clear();
  n4 = h.tree.find(4u);
  CHECK(n4 != nullptr && h.rec.reg.paint_node(log, 4u, n4->primary_slot, n4->active_paint, PaintLayer::BeforeBorders, box));
  CHECK((log.painted == std::vector<std::pair<char, uint32_t>>{{'A', 4u}}));
  CHECK(nv_raw->unmounts == 1u);
}

}  // namespace

int main() {
  test_slot_mask_128();
  test_component_registry_end_to_end();
  return 0;
}
