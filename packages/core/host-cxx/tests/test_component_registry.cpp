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

constexpr uint32_t kModDefaults[1] = {0u};
constexpr uint8_t kModEffects[1] = {0x02u};
constexpr char kModLowName[] = "nve.test.mod_low";
constexpr NveTableDesc kModLowDesc = {
    xxh64(kModLowName), xxh64("schema:nve.test.mod_low:v1"), kModLowName,
    static_cast<uint32_t>(sizeof(kModLowName) - 1u), 1u, kPubFlag, 1u, 0u, 0u, 0u,
    kModDefaults, kModEffects,
};
constexpr char kModHighName[] = "nve.test.mod_high";
constexpr NveTableDesc kModHighDesc = {
    xxh64(kModHighName), xxh64("schema:nve.test.mod_high:v1"), kModHighName,
    static_cast<uint32_t>(sizeof(kModHighName) - 1u), 1u, kPubFlag, 1u, 0u, 0u, 0u,
    kModDefaults, kModEffects,
};
constexpr char kFgModName[] = "nve.test.mod_fg";
constexpr NveTableDesc kFgModDesc = {
    xxh64(kFgModName), xxh64("schema:nve.test.mod_fg:v1"), kFgModName,
    static_cast<uint32_t>(sizeof(kFgModName) - 1u), 1u, kPubFlag, 1u, 0u, 0u, 0u,
    kModDefaults, kModEffects,
};
constexpr FieldSpec kModRes = field(0u, 0u, 32u, NVE_FIELD_RESOURCE);

constexpr Key64 kTestPayloadKind = Key64::of("nve.test.payload");

struct PaintLog {
  std::vector<std::pair<char, uint32_t>> painted;
};

struct FakePaintComp final : PaintComponent<PaintLog> {
  char tag;
  uint64_t key;
  FieldSpec res_field;
  PaintLayer layer;
  bool modifier;
  std::unordered_map<uint32_t, std::pair<uint32_t, std::vector<uint8_t>>> payloads;
  size_t clear_calls = 0u;
  size_t prepare_calls = 0u;
  size_t full_prepare_calls = 0u;
  size_t drop_calls = 0u;
  size_t paint_calls = 0u;

  FakePaintComp(char t, uint64_t k, FieldSpec rf, PaintLayer l = PaintLayer::BeforeBorders, bool mod = false)
      : tag(t), key(k), res_field(rf), layer(l), modifier(mod) {}
  uint64_t table_key() const noexcept override { return key; }
  PaintLayer paint_layer() const noexcept override { return layer; }
  bool is_modifier() const noexcept override { return modifier; }

  void prepare_batch(const SceneReader& scene, const SceneTables&, const TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, ResourceBinder& binder,
                     ResourceLookup resources, PaintInvalidator invalidator, bool full) override {
    ++prepare_calls;
    if (full) ++full_prepare_calls;
    const auto drop_one = [&](uint32_t nid) {
      binder.clear(nid);
      if (payloads.erase(nid) > 0u) {
        ++drop_calls;
        invalidator.invalidate(nid);
      }
    };
    for (uint32_t nid : detached_owners) drop_one(nid);
    if (full && !payloads.empty()) {
      std::vector<uint32_t> stale;
      for (const auto& [nid, _] : payloads) {
        const uint32_t idx = node_index(nid);
        if (!scene.is_live(idx) || scene.node_id(idx) != nid || !table.row_of_node(idx)) stale.push_back(nid);
      }
      for (uint32_t nid : stale) drop_one(nid);
    }
    const auto sync_one = [&](uint32_t nid, bool force_reread) {
      const uint32_t idx = node_index(nid);
      const auto r = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!r) { drop_one(nid); return; }
      const uint32_t rid = table.resource(*r, res_field).value_or(0u);
      binder.set_one(nid, rid);
      auto [it, inserted] = payloads.try_emplace(nid);
      const bool id_changed = inserted || it->second.first != rid;
      it->second.first = rid;
      if (id_changed || force_reread) {
        const auto bytes = resources.get(rid, kTestPayloadKind);
        auto& slot = it->second.second;
        if (inserted || slot.size() != bytes.size() || !std::equal(bytes.begin(), bytes.end(), slot.begin())) {
          slot.assign(bytes.begin(), bytes.end());
          invalidator.invalidate(nid);
        }
      }
    };
    for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_one);
  }

  bool paint(PaintLog& ctx, uint32_t node_id, const NveLayoutRect&) override {
    ++paint_calls;
    const auto it = payloads.find(node_id);
    if (it == payloads.end() || it->second.second.empty()) return false;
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
  size_t mounts = 0u, syncs = 0u, unmounts = 0u, clear_calls = 0u;
  size_t focus_calls = 0u, blur_calls = 0u, before_key_calls = 0u;
  uint32_t last_focused = 0u, last_blurred = 0u, last_before_key = 0u;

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
  bool focus(std::vector<uint32_t>& ctx, uint32_t& handle) override {
    ++focus_calls;
    last_focused = handle;
    ctx.push_back(handle);
    return handle != 0u;
  }
  void blur(std::vector<uint32_t>& ctx, uint32_t& handle) override {
    ++blur_calls;
    last_blurred = handle;
    ctx.push_back(handle);
  }
  void on_before_key(std::vector<uint32_t>& ctx, uint32_t& handle) override {
    ++before_key_calls;
    last_before_key = handle;
    ctx.push_back(handle);
  }
  void clear() noexcept override { ++clear_calls; }
};

struct DefaultFocusNativeComp final : NativeViewComponent<uint32_t, std::vector<uint32_t>> {
  uint64_t table_key() const noexcept override { return kPaintBDesc.key; }
  void mount_batch(std::vector<uint32_t>&, const SceneReader&, const SceneTables&,
                   std::span<MountItem<uint32_t>>) override {}
  void sync_batch(std::vector<uint32_t>&, const SceneReader&, const SceneTables&, const TableReader&,
                  std::span<const SyncItem<uint32_t>>, std::span<const uint32_t>) override {}
  void unmount_batch(std::vector<uint32_t>&, std::span<UnmountItem<uint32_t>>) override {}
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
  bool full_sync = false;

  void begin_sync(const SceneReader& scene, bool incremental) {
    full_sync = !incremental;
    reg.bind(scene, full_sync);
  }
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
    reg.prepare_table(scene, tables, table, dirty, detached, res_dirty, binder, ResourceLookup::from_guard(guard), inv,
                      full_sync);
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
  CHECK(h.rec.redraws[3u] == 1u && h.rec.redraws[4u] == 2u);

  // Frame 2: republish resource 10 -> only A's prepare_batch runs and invalidates node 3.
  const std::array<uint8_t, 4> bytes3 = {5u, 5u, 5u, 5u};
  h.w.define_resource(10u, kTestPayloadKind, bytes3);
  CHECK(h.submit());
  sync_guarded();
  CHECK(h.rec.redraws[3u] == 2u);
  CHECK(pa_raw->payloads[3u].second == std::vector<uint8_t>({5u, 5u, 5u, 5u}));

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

  // Frame 4 (forced non-incremental full sync): republish resource 10 + detach A from node 3 +
  // detach A from node 4 (table goes to 0 rows -> dead entries still pruned with drop_calls!).
  const std::array<uint8_t, 4> bytes4 = {7u, 7u, 7u, 7u};
  h.w.define_resource(10u, kTestPayloadKind, bytes4);
  h.w.detach(4u, kPaintADesc);
  CHECK(h.submit());
  h.tree.force_resync();
  const size_t full_before = pa_raw->full_prepare_calls;
  const size_t drops_before = pa_raw->drop_calls;
  sync_guarded();
  CHECK(pa_raw->full_prepare_calls == full_before + 1u);
  CHECK(pa_raw->payloads.contains(3u) && pa_raw->payloads[3u].second == std::vector<uint8_t>({7u, 7u, 7u, 7u}));
  CHECK(!pa_raw->payloads.contains(4u) && pa_raw->drop_calls == drops_before + 1u);

  // Detaching the final row of table A before a full sync must still invoke prepare_batch & prune.
  h.w.detach(3u, kPaintADesc);
  CHECK(h.submit());
  h.tree.force_resync();
  sync_guarded();
  CHECK(pa_raw->payloads.empty() && pa_raw->drop_calls == drops_before + 2u);

  // Epoch change clears all registered paint + native plugins.
  CHECK(pa_raw->clear_calls == 0u && pb_raw->clear_calls == 0u && nv_raw->clear_calls == 0u);
  NveSceneView next_epoch{};
  SceneFactsTable next_facts{};
  next_epoch.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
  next_epoch.scene_epoch = 999u;
  next_facts.bind(next_epoch);
  const auto next_scene = SceneReader::open(&next_epoch);
  CHECK(next_scene.has_value());
  if (next_scene) h.rec.reg.bind(*next_scene, true);
  CHECK(pa_raw->clear_calls == 1u && pb_raw->clear_calls == 1u && nv_raw->clear_calls == 1u);
}

void test_modifiers_foreground_and_order() {
  testing::TreeHarness<RegistryAdapter> h;

  // Submit the scene first so we can observe the actual slot indices assigned to kModLowDesc and
  // kModHighDesc (independent of STL `unordered_map` iteration order) and then register the
  // higher-slot modifier BEFORE the lower-slot modifier to prove registration order beats slot
  // index.
  h.w.create(1u);
  h.w.create(2u);  // realizing A + two BeforeBorders modifiers (L, H) + one Foreground modifier (F)
  h.w.create(3u);  // single BeforeBorders modifier (L) -> exercises 1-bit fast path
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u});
  const std::array<uint8_t, 4> payload = {1u, 2u, 3u, 4u};
  h.w.define_resource(20u, kTestPayloadKind, payload);
  h.w.set(2u, kModLowDesc, kModRes, 20u);
  h.w.set(2u, kModHighDesc, kModRes, 20u);
  h.w.set(2u, kFgModDesc, kModRes, 20u);
  h.w.set(2u, kPaintADesc, kPaintARes, 20u);
  CHECK(h.submit());

  const NveTableDesc* low_desc = &kModLowDesc;
  const NveTableDesc* high_desc = &kModHighDesc;
  {
    auto g0 = h.host->runtime().acquire_scene();
    CHECK(g0.has_value());
    const auto t_a = g0->reader().find_table(Key64{kModLowDesc.key});
    const auto t_b = g0->reader().find_table(Key64{kModHighDesc.key});
    CHECK(t_a && t_b && t_a->slot() != t_b->slot());
    if (t_a && t_b && t_a->slot() > t_b->slot()) {
      low_desc = &kModHighDesc;
      high_desc = &kModLowDesc;
    }
  }
  h.w.set(3u, *low_desc, kModRes, 20u);
  CHECK(h.submit());

  // Register `high_desc` ('H') BEFORE `low_desc` ('L') even though `low_desc` has the strictly
  // lower slot index in the scene.
  auto m_high = std::make_unique<FakePaintComp>('H', high_desc->key, kModRes, PaintLayer::BeforeBorders, true);
  auto m_low = std::make_unique<FakePaintComp>('L', low_desc->key, kModRes, PaintLayer::BeforeBorders, true);
  auto m_fg = std::make_unique<FakePaintComp>('F', kFgModDesc.key, kModRes, PaintLayer::Foreground, true);
  auto p_base = std::make_unique<FakePaintComp>('A', kPaintADesc.key, kPaintARes, PaintLayer::BeforeBorders, false);
  CHECK(h.rec.reg.register_paint(std::move(m_high)));
  CHECK(h.rec.reg.register_paint(std::move(m_low)));
  CHECK(h.rec.reg.register_paint(std::move(m_fg)));
  CHECK(h.rec.reg.register_paint(std::move(p_base)));

  auto g = h.host->runtime().acquire_scene();
  CHECK(g.has_value());
  const auto t_low = g->reader().find_table(Key64{low_desc->key});
  const auto t_high = g->reader().find_table(Key64{high_desc->key});
  CHECK(t_low && t_high && t_low->slot() < t_high->slot());
  h.rec.guard = &*g;
  (void)h.tree.sync(g->reader(), h.tables, h.rec);
  h.rec.guard = nullptr;

  PaintLog log;
  const NveLayoutRect box{0.0f, 0.0f, 40.0f, 40.0f};
  const auto* n2 = h.tree.find(2u);
  const auto* n3 = h.tree.find(3u);
  CHECK(n2 != nullptr && n3 != nullptr);
  // BeforeBorders: realizing primary 'A' first, then modifiers in registration order ('H' before 'L').
  CHECK(h.rec.reg.paint_node(log, 2u, n2->primary_slot, n2->active_paint, PaintLayer::BeforeBorders, box));
  CHECK((log.painted == std::vector<std::pair<char, uint32_t>>{{'A', 2u}, {'H', 2u}, {'L', 2u}}));
  // Foreground: ONLY 'F' paints in Foreground.
  log.painted.clear();
  CHECK(h.rec.reg.paint_node(log, 2u, n2->primary_slot, n2->active_paint, PaintLayer::Foreground, box));
  CHECK((log.painted == std::vector<std::pair<char, uint32_t>>{{'F', 2u}}));
  // Single-modifier node 3: fast path paints 'L' in BeforeBorders and nothing in Foreground.
  log.painted.clear();
  CHECK(h.rec.reg.paint_node(log, 3u, n3->primary_slot, n3->active_paint, PaintLayer::BeforeBorders, box));
  CHECK((log.painted == std::vector<std::pair<char, uint32_t>>{{'L', 3u}}));
  CHECK(!h.rec.reg.paint_node(log, 3u, n3->primary_slot, n3->active_paint, PaintLayer::Foreground, box));
}

void test_same_epoch_slot_swap_and_overlap_dedup() {
  ComponentRegistry<PaintLog, uint32_t, std::vector<uint32_t>> reg;
  auto pa = std::make_unique<FakePaintComp>('A', kPaintADesc.key, kPaintARes);
  auto pb = std::make_unique<FakePaintComp>('B', kPaintBDesc.key, kPaintBRes);
  auto* pa_raw = pa.get();
  auto* pb_raw = pb.get();
  CHECK(reg.register_paint(std::move(pa)));
  CHECK(reg.register_paint(std::move(pb)));

  // Two scenes with IDENTICAL scene_epoch and table_count, but swapped table slots.
  NveTableView tv1[2]{};
  tv1[0].key_lo = static_cast<uint32_t>(kPaintADesc.key & 0xFFFFFFFFu);
  tv1[0].key_hi = static_cast<uint32_t>(kPaintADesc.key >> 32u);
  tv1[0].slot = 0u;
  tv1[0].words = 1u;
  tv1[1].key_lo = static_cast<uint32_t>(kPaintBDesc.key & 0xFFFFFFFFu);
  tv1[1].key_hi = static_cast<uint32_t>(kPaintBDesc.key >> 32u);
  tv1[1].slot = 1u;
  tv1[1].words = 1u;
  NveSceneView s1{};
  SceneFactsTable f1{};
  s1.schema_hash = NVE_RUNTIME_SCHEMA_HASH; s1.scene_epoch = 7u; s1.tables = tv1; s1.table_count = 2u;
  f1.bind(s1);
  const auto r1 = SceneReader::open(&s1);
  CHECK(r1.has_value());
  if (r1) reg.bind(*r1, true);
  CHECK(reg.paint_for_slot(0u) == pa_raw && reg.paint_for_slot(1u) == pb_raw);

  NveTableView tv2[2]{};
  tv2[0].key_lo = static_cast<uint32_t>(kPaintBDesc.key & 0xFFFFFFFFu);
  tv2[0].key_hi = static_cast<uint32_t>(kPaintBDesc.key >> 32u);
  tv2[0].slot = 0u;
  tv2[0].words = 1u;
  tv2[1].key_lo = static_cast<uint32_t>(kPaintADesc.key & 0xFFFFFFFFu);
  tv2[1].key_hi = static_cast<uint32_t>(kPaintADesc.key >> 32u);
  tv2[1].slot = 1u;
  tv2[1].words = 1u;
  NveSceneView s2{};
  SceneFactsTable f2{};
  s2.schema_hash = NVE_RUNTIME_SCHEMA_HASH; s2.scene_epoch = 7u; s2.tables = tv2; s2.table_count = 2u;
  f2.bind(s2);
  const auto r2 = SceneReader::open(&s2);
  CHECK(r2.has_value());
  if (r2) reg.bind(*r2, true);
  CHECK(reg.paint_for_slot(0u) == pb_raw && reg.paint_for_slot(1u) == pa_raw);

  // Overlapping dirty_owners and resource_dirty_owners must fetch each resource ONCE.
  testing::TreeHarness<RegistryAdapter> h;
  auto pc = std::make_unique<FakePaintComp>('A', kPaintADesc.key, kPaintARes);
  auto* pc_raw = pc.get();
  CHECK(h.rec.reg.register_paint(std::move(pc)));
  h.w.create(1u);
  h.w.create(2u);
  h.w.set_children(1u, std::vector<uint32_t>{2u});
  const std::array<uint8_t, 4> bytes = {4u, 3u, 2u, 1u};
  h.w.define_resource(30u, kTestPayloadKind, bytes);
  h.w.set(2u, kPaintADesc, kPaintARes, 30u);
  CHECK(h.submit());
  auto g = h.host->runtime().acquire_scene();
  CHECK(g.has_value());
  h.rec.reg.bind(g->reader(), true);
  const auto tbl = g->reader().find_table(Key64{kPaintADesc.key});
  CHECK(tbl.has_value());
  ResourceUsers users;
  users.reserve_views(4u);
  ResourceBinder binder(users, static_cast<uint16_t>(tbl->slot()));
  struct FetchCounter {
    const RuntimeSceneGuard* guard;
    size_t gets = 0u;
  } fc{&*g, 0u};
  ResourceLookup counted{
      [](void* ctx, uint32_t id, Key64 kind) noexcept -> std::span<const uint8_t> {
        auto* c = static_cast<FetchCounter*>(ctx);
        ++c->gets;
        const auto r = c->guard->resource(id);
        return r && r->kind == kind ? r->bytes : std::span<const uint8_t>{};
      },
      &fc,
  };
  const uint32_t nid = g->reader().node_id(2u);
  const uint32_t overlap[] = {nid};
  h.rec.reg.prepare_table(g->reader(), h.tables, *tbl, overlap, {}, overlap, binder, counted, {}, false);
  CHECK(fc.gets == 1u);
  CHECK(pc_raw->payloads[nid].second == std::vector<uint8_t>({4u, 3u, 2u, 1u}));
}

void test_native_view_focus_and_blur() {
  ComponentRegistry<PaintLog, uint32_t, std::vector<uint32_t>> reg;
  auto nv = std::make_unique<FakeNativeComp>();
  auto def_nv = std::make_unique<DefaultFocusNativeComp>();
  auto* nv_raw = nv.get();
  CHECK(reg.register_native(std::move(nv)));
  CHECK(reg.register_native(std::move(def_nv)));

  NveTableView tv[2]{};
  tv[0].key_lo = static_cast<uint32_t>(kNativeDesc.key & 0xFFFFFFFFu);
  tv[0].key_hi = static_cast<uint32_t>(kNativeDesc.key >> 32u);
  tv[0].slot = 3u;
  tv[0].words = 1u;
  tv[1].key_lo = static_cast<uint32_t>(kPaintBDesc.key & 0xFFFFFFFFu);
  tv[1].key_hi = static_cast<uint32_t>(kPaintBDesc.key >> 32u);
  tv[1].slot = 4u;
  tv[1].words = 1u;
  NveSceneView s{};
  SceneFactsTable f{};
  s.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
  s.scene_epoch = 1u;
  s.tables = tv;
  s.table_count = 2u;
  f.bind(s);
  const auto scene = SceneReader::open(&s);
  CHECK(scene.has_value());
  if (scene) reg.bind(*scene, true);

  std::vector<uint32_t> log;
  uint32_t handle = 77u;

  // Registered NativeViewComponent receives focus() / blur() / on_before_key() via O(1) slot dispatch.
  CHECK(reg.focus_native(3u, log, handle));
  CHECK(nv_raw->focus_calls == 1u && nv_raw->last_focused == 77u);
  reg.on_before_key(3u, log, handle);
  CHECK(nv_raw->before_key_calls == 1u && nv_raw->last_before_key == 77u);
  reg.blur_native(3u, log, handle);
  CHECK(nv_raw->blur_calls == 1u && nv_raw->last_blurred == 77u);
  CHECK((log == std::vector<uint32_t>{77u, 77u, 77u}));

  // Default NativeViewComponent::focus() returns false and blur()/on_before_key() are safe no-ops.
  CHECK(!reg.focus_native(4u, log, handle));
  reg.on_before_key(4u, log, handle);
  reg.blur_native(4u, log, handle);
  CHECK(log.size() == 3u);

  // Plain/unbound slots (including NVE_PRIMARY_SLOT_NONE) return false and do not crash.
  CHECK(!reg.focus_native(0u, log, handle));
  CHECK(!reg.focus_native(NVE_PRIMARY_SLOT_NONE, log, handle));
  reg.on_before_key(0u, log, handle);
  reg.on_before_key(NVE_PRIMARY_SLOT_NONE, log, handle);
  reg.blur_native(0u, log, handle);
  reg.blur_native(NVE_PRIMARY_SLOT_NONE, log, handle);
  CHECK(nv_raw->focus_calls == 1u && nv_raw->blur_calls == 1u && nv_raw->before_key_calls == 1u);
}

}  // namespace

int main() {
  test_slot_mask_128();
  test_component_registry_end_to_end();
  test_modifiers_foreground_and_order();
  test_same_epoch_slot_swap_and_overlap_dedup();
  test_native_view_focus_and_blur();
  return g_failures == 0 ? 0 : 1;
}
