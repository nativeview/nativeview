// Live `libnve_runtime` tests verifying that chrome-only incremental updates (core `visual`,
// `interaction`, `typography`, inherited ancestor `typography`, and core resources) on a
// batch-mounted `NativeViewComponent` trigger BOTH `sync_node_chrome` AND `sync_batch` on the
// mounted plugin's primary slot in the same frame, and that typography-watching modifiers fire.
#include <array>
#include <cstdint>
#include <cstdio>
#include <span>
#include <utility>
#include <vector>

#include "check.h"
#include "nve/host/core_resources.hpp"
#include "nve/host/testing/recorder.hpp"

namespace {

using namespace nve::host;

constexpr uint8_t kPub = 1u << 1u;
constexpr uint32_t kNativeDefaults[1] = {0u};
constexpr uint8_t kNativeEffects[1] = {0x02u};
constexpr char kNativeName[] = "nve.test.chrome_native";
constexpr NveTableDesc kNativeDesc = {
    xxh64(kNativeName), xxh64("schema:nve.test.chrome_native:v1"), kNativeName,
    static_cast<uint32_t>(sizeof(kNativeName) - 1u), 1u, kPub, 1u, 110u, 0u, 0u,
    kNativeDefaults, kNativeEffects,
};
constexpr FieldSpec kNativeVal = field(0u, 0u, 32u, NVE_FIELD_U32);

constexpr uint32_t kModDefaults[1] = {0u};
constexpr uint8_t kModEffects[1] = {0x02u};
constexpr char kModName[] = "nve.test.chrome_typo_mod";
constexpr NveTableDesc kModDesc = {
    xxh64(kModName), xxh64("schema:nve.test.chrome_typo_mod:v1"), kModName,
    static_cast<uint32_t>(sizeof(kModName) - 1u), 1u, kPub, 1u, 0u, 0u, 0u,
    kModDefaults, kModEffects,
};
constexpr FieldSpec kModVal = field(0u, 0u, 32u, NVE_FIELD_U32);

struct Handle {
  uint32_t id = 0u;
  uint32_t tag = 0u;
  uint32_t chrome_syncs = 0u;
  uint32_t batch_syncs = 0u;
};

struct ChromeAdapter {
  using Handle = ::Handle;

  BoundTable native_tbl;
  BoundTable mod_tbl;
  uint8_t slot_native = NVE_PRIMARY_SLOT_NONE;
  uint8_t slot_mod = NVE_PRIMARY_SLOT_NONE;
  std::vector<uint32_t> chrome_ids;
  std::vector<std::pair<uint8_t, uint32_t>> prep_ids;
  std::vector<std::pair<uint8_t, uint32_t>> sync_ids;

  void clear_log() {
    chrome_ids.clear();
    prep_ids.clear();
    sync_ids.clear();
  }

  void begin_sync(const SceneReader& scene, bool) {
    native_tbl.bind(scene, kNativeDesc);
    mod_tbl.bind(scene, kModDesc);
    slot_native = native_tbl.slot() ? static_cast<uint8_t>(*native_tbl.slot()) : NVE_PRIMARY_SLOT_NONE;
    slot_mod = mod_tbl.slot() ? static_cast<uint8_t>(*mod_tbl.slot()) : NVE_PRIMARY_SLOT_NONE;
  }
  void finish_sync() {}

  [[nodiscard]] uint16_t subtag(const SceneReader&, const SceneTables&, uint32_t) const noexcept { return 0u; }
  [[nodiscard]] bool handles_slot_batch(uint8_t slot) const noexcept {
    return slot != NVE_PRIMARY_SLOT_NONE && slot == slot_native;
  }
  void mount_batch(const SceneReader&, const SceneTables&, uint8_t, std::span<MountItem<Handle>> items) {
    for (auto& it : items) *it.handle = Handle{it.id, it.tag, 0u, 0u};
  }
  void unmount_batch(uint8_t, std::span<UnmountItem<Handle>> items) {
    for (auto& it : items) it.handle = Handle{};
  }
  void sync_node_chrome(const SceneReader&, const SceneTables&, Handle& h, uint32_t index) {
    ++h.chrome_syncs;
    chrome_ids.push_back(index);
  }
  [[nodiscard]] bool wants_table_prepare(uint8_t slot) const noexcept { return slot == slot_mod; }
  void prepare_batch(const SceneReader&, const SceneTables&, const TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t>,
                     std::span<const uint32_t>, ResourceBinder&) {
    const uint8_t s = static_cast<uint8_t>(table.slot());
    for (const uint32_t nid : dirty_owners) prep_ids.emplace_back(s, nid);
  }
  [[nodiscard]] bool wants_table_sync(uint8_t slot) const noexcept { return slot == slot_native; }
  void sync_batch(const SceneReader&, const SceneTables&, const TableReader& table,
                  std::span<const SyncItem<Handle>> items, std::span<const uint32_t>) {
    const uint8_t s = static_cast<uint8_t>(table.slot());
    for (const auto& it : items) {
      ++it.handle->batch_syncs;
      sync_ids.emplace_back(s, it.id);
    }
  }
  [[nodiscard]] bool has_typography_watchers() const noexcept { return slot_mod != NVE_PRIMARY_SLOT_NONE; }
  [[nodiscard]] bool has_children_watchers() const noexcept { return false; }
  template <class Fn>
  void for_each_children_watcher(const NveNodeRow&, Fn&&) const {}
  template <class Fn>
  void for_each_typography_watcher(const NveNodeRow& row, Fn&& fn) const {
    if (slot_mod != NVE_PRIMARY_SLOT_NONE &&
        (row.table_set[slot_mod >> 5u] & (uint32_t{1} << (slot_mod & 31u))) != 0u) {
      fn(slot_mod);
    }
  }

  Handle create(const NodeData& n) { return Handle{n.id, 0u, 0u, 0u}; }
  void update(Handle&, const NodeData&) {}
  void update_root(const NodeData&) {}
  void destroy(uint32_t, Handle& h) { h = Handle{}; }
  void set_children(const NodeGeometry&, Handle*, std::span<Handle* const>) {}
};

static_assert(BatchChromeAdapter<ChromeAdapter>);
static_assert(TableWatchAdapter<ChromeAdapter>);

bool has_pair(const std::vector<std::pair<uint8_t, uint32_t>>& list, uint8_t slot, uint32_t id) {
  for (const auto& [s, x] : list) {
    if (s == slot && x == id) return true;
  }
  return false;
}

void test_chrome_only_updates_resync_batch_plugin_and_typo_watchers() {
  testing::TreeHarness<ChromeAdapter> h;
  const std::array<uint8_t, 4> sh1 = {1u, 0u, 0u, 0u};
  const std::array<uint8_t, 4> sh2 = {2u, 0u, 0u, 0u};
  h.w.define_resource(500u, kBoxShadowsKind, sh1);

  // root(1) -> parent(2) -> native_node(3, kNativeDesc + kModDesc)
  for (uint32_t id = 1u; id <= 3u; ++id) h.w.create(id);
  h.w.set_children(1u, std::vector<uint32_t>{2u});
  h.w.set_children(2u, std::vector<uint32_t>{3u});
  h.w.set(2u, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_COLOR, 0xFF102030u);
  h.w.set(3u, kNativeDesc, kNativeVal, 1u);
  h.w.set(3u, kModDesc, kModVal, 1u);
  h.w.set(3u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BOX_SHADOWS, 500u);
  CHECK(h.submit());
  h.sync();
  CHECK(h.tree.find(3u) != nullptr && h.tree.find(3u)->batch_syncs == 1u);

  // 1. Core `interaction.disabled` mutation (without touching `kNativeDesc`):
  //    MUST invoke both `sync_node_chrome` AND `sync_batch` for node 3 on the same frame.
  h.rec.clear_log();
  h.w.set_bool(3u, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_DISABLED, true);
  CHECK(h.submit());
  h.sync();
  CHECK((h.rec.chrome_ids == std::vector<uint32_t>{3u}));
  CHECK(has_pair(h.rec.sync_ids, h.rec.slot_native, 3u));

  // 2. Core `visual.background` mutation (without touching `kNativeDesc`):
  h.rec.clear_log();
  h.w.set(3u, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, 0xFFAA1122u);
  CHECK(h.submit());
  h.sync();
  CHECK((h.rec.chrome_ids == std::vector<uint32_t>{3u}));
  CHECK(has_pair(h.rec.sync_ids, h.rec.slot_native, 3u));

  // 3. Direct `nve.typography` mutation on node 3:
  h.rec.clear_log();
  h.w.set_f32(3u, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_FONT_SIZE, 20.0f);
  CHECK(h.submit());
  h.sync();
  CHECK((h.rec.chrome_ids == std::vector<uint32_t>{3u}));
  CHECK(has_pair(h.rec.sync_ids, h.rec.slot_native, 3u));
  CHECK(has_pair(h.rec.prep_ids, h.rec.slot_mod, 3u));

  // 4. Inherited ancestor `nve.typography` mutation on parent 2 (node 3 not dirty in runtime!):
  h.rec.clear_log();
  h.w.set(2u, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_COLOR, 0xFF445566u);
  CHECK(h.submit());
  h.sync();
  CHECK((h.rec.chrome_ids == std::vector<uint32_t>{3u}));
  CHECK(has_pair(h.rec.sync_ids, h.rec.slot_native, 3u));
  CHECK(has_pair(h.rec.prep_ids, h.rec.slot_mod, 3u));

  // 5. Core resource (`box_shadows`) republish on node 3:
  h.rec.clear_log();
  h.w.define_resource(500u, kBoxShadowsKind, sh2);
  CHECK(h.submit());
  h.sync();
  CHECK((h.rec.chrome_ids == std::vector<uint32_t>{3u}));
  CHECK(has_pair(h.rec.sync_ids, h.rec.slot_native, 3u));
}

}  // namespace

int main() {
  test_chrome_only_updates_resync_batch_plugin_and_typo_watchers();
  if (g_failures != 0) {
    fprintf(stderr, "nve_host_retained_tree_chrome_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nve_host_retained_tree_chrome_test: ok\n");
  return 0;
}
