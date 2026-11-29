// C++20 suite: the shared top-layer contract every C++ host reads: the `NveOverlayItem` /
// `top_layer_states` ABI (layout locked against the Rust `offset_of!` values), `SceneReader`
// overlay validation (duplicate ids included), and `TopLayerPolicy` / `ModalFocusRestore` tables
// (topmost modal, close-request owner, pointer-down light-dismiss, opener focus restore).
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <vector>

#include "nve/host/scene_reader.hpp"
#include "nve/host/top_layer_policy.hpp"
#include "check.h"
#include "scene_fixture.hpp"

NVE_STATIC_ASSERT(sizeof(NveOverlayItem) == 32, "NveOverlayItem is 32 bytes");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, anchor_node_id) == 28, "NveOverlayItem.anchor_node_id @28");
NVE_STATIC_ASSERT(alignof(NveOverlayItem) == 4, "NveOverlayItem is 4-byte aligned");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, node_id) == 0, "NveOverlayItem.node_id @0");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, x) == 4, "NveOverlayItem.x @4");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, y) == 8, "NveOverlayItem.y @8");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, width) == 12, "NveOverlayItem.width @12");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, height) == 16, "NveOverlayItem.height @16");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, flags) == 20, "NveOverlayItem.flags @20");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, layer) == 22, "NveOverlayItem.layer @22");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, _pad) == 23, "NveOverlayItem._pad @23");
NVE_STATIC_ASSERT(offsetof(NveOverlayItem, backdrop_color) == 24, "NveOverlayItem.backdrop_color @24");
NVE_STATIC_ASSERT(offsetof(NveSceneView, overlay_count) == 76, "NveSceneView.overlay_count @76");
NVE_STATIC_ASSERT(sizeof(void*) != 8 || offsetof(NveSceneView, overlays) == 208, "NveSceneView.overlays @208 on 64-bit");
NVE_STATIC_ASSERT(sizeof(void*) != 4 || offsetof(NveSceneView, overlays) == 144, "NveSceneView.overlays @144 on 32-bit");
NVE_STATIC_ASSERT(sizeof(void*) != 8 || offsetof(NveSceneView, top_layer_states) == 216,
                  "NveSceneView.top_layer_states @216 on 64-bit");
NVE_STATIC_ASSERT(sizeof(void*) != 4 || offsetof(NveSceneView, top_layer_states) == 148,
                  "NveSceneView.top_layer_states @148 on 32-bit");

namespace {

using namespace nve::host;
using test_fixture::kSchema;
using test_fixture::SceneFixture;

constexpr uint16_t kModal = NVE_OVERLAY_FLAG_MODAL;
constexpr uint16_t kScrim = NVE_OVERLAY_FLAG_BACKDROP_SCRIM;
constexpr uint16_t kLight = NVE_OVERLAY_FLAG_LIGHT_DISMISS;
constexpr uint16_t kEsc = NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE;

/// Overlay `id` at `(x, 0, 10, 10)` with `flags`.
NveOverlayItem item(uint32_t id, uint32_t flags, float x = 0.0f, uint32_t anchor = 0u) {
  return NveOverlayItem{id, x, 0.0f, 10.0f, 10.0f, static_cast<uint16_t>(flags), NVE_OVERLAY_LAYER_POPOVER, 0u, 0u, anchor};
}

void test_scene_reader_overlays() {
  SceneFixture fx;
  fx.top_layer_states[1] = NVE_TOP_LAYER_STATE_HIDDEN;
  fx.top_layer_states[2] = NVE_TOP_LAYER_STATE_HOISTED;
  const NveOverlayItem good{
      nve::host::make_node_id(2u, 0u),
      40.0f,
      50.0f,
      240.0f,
      120.0f,
      static_cast<uint16_t>(NVE_OVERLAY_FLAG_MODAL | NVE_OVERLAY_FLAG_BACKDROP_SCRIM |
                            NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE),
      NVE_OVERLAY_LAYER_MODAL,
      0u,
      0x8C2A170Fu,  // rgba(15, 23, 42, 140) little-endian RGBA8888
      nve::host::make_node_id(1u, 0u),
  };
  NveSceneView v = fx.view();
  v.overlay_count = 1u;
  v.overlays = &good;
  SceneError err = SceneError::NullView;
  const auto scene = SceneReader::open(&v, kSchema, &err);
  CHECK(scene.has_value() && err == SceneError::None);
  if (scene) {
    CHECK(scene->overlays().size() == 1u);
    const NveOverlayItem* found = scene->top_layer().find(good.node_id);
    CHECK(found != nullptr && found->x == 40.0f && found->width == 240.0f);
    CHECK(found != nullptr && found->backdrop_color == 0x8C2A170Fu);
    CHECK(found != nullptr && found->anchor_node_id == nve::host::make_node_id(1u, 0u));
    CHECK(found != nullptr && overlay_is_modal(*found) && overlay_close_on_escape(*found));
    CHECK(scene->top_layer().find(0xDEADu) == nullptr);
    CHECK(scene->top_layer_state(good.node_id) == NVE_TOP_LAYER_STATE_HOISTED);
    CHECK(scene->top_layer_state(nve::host::make_node_id(1u, 0u)) == NVE_TOP_LAYER_STATE_HIDDEN);
    CHECK(scene->top_layer_state(nve::host::make_node_id(0u, 0u)) == NVE_TOP_LAYER_STATE_NONE);
    CHECK(scene->top_layer_state(nve::host::make_node_id(2u, 9u)) == NVE_TOP_LAYER_STATE_NONE);  // stale gen
    CHECK(scene->top_layer_state(nve::host::make_node_id(99u, 0u)) == NVE_TOP_LAYER_STATE_NONE);
  }
  // `top_layer_states`: NULL slab, out-of-range state, overlay item not hoisted.
  {
    NveSceneView bv = v;
    bv.top_layer_states = nullptr;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::NullSlab);
  }
  {
    SceneFixture bad_fx = fx;
    bad_fx.top_layer_states[0] = NVE_TOP_LAYER_STATE_HIDDEN + 1u;
    NveSceneView bv = bad_fx.view();
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidTopLayerState);
    bad_fx.top_layer_states[0] = NVE_TOP_LAYER_STATE_NONE;
    bad_fx.top_layer_states[2] = NVE_TOP_LAYER_STATE_HIDDEN;
    bv = bad_fx.view();
    bv.overlay_count = 1u;
    bv.overlays = &good;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidTopLayerState);
  }
  // NULL / misaligned / dead node / wrong gen / NaN / negative extent / bad layer / bad flags / bad pad
  {
    NveSceneView bv = v;
    bv.overlays = nullptr;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::NullSlab);
  }
  {
    alignas(NveOverlayItem) uint8_t buf[sizeof(NveOverlayItem) + 4u]{};
    NveSceneView bv = v;
    bv.overlays = reinterpret_cast<const NveOverlayItem*>(buf + 1u);
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::MisalignedSlab);
  }
  const auto reject_item = [&](NveOverlayItem bad) {
    NveSceneView bv = v;
    bv.overlays = &bad;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidOverlay);
  };
  NveOverlayItem bad = good;
  bad.node_id = 0u;
  reject_item(bad);
  bad = good;
  bad.node_id = nve::host::make_node_id(3u, 0u);  // dead slot
  reject_item(bad);
  bad = good;
  bad.node_id = nve::host::make_node_id(2u, 4u);  // wrong gen
  reject_item(bad);
  bad = good;
  bad.anchor_node_id = nve::host::make_node_id(3u, 0u);  // dead anchor
  reject_item(bad);
  bad = good;
  bad.anchor_node_id = nve::host::make_node_id(1u, 7u);  // stale anchor gen
  reject_item(bad);
  bad = good;
  bad.anchor_node_id = nve::host::make_node_id(99u, 0u);  // anchor out of range
  reject_item(bad);
  bad = good;
  bad.x = NAN;
  reject_item(bad);
  bad = good;
  bad.width = -1.0f;
  reject_item(bad);
  bad = good;
  bad.layer = NVE_OVERLAY_LAYER_MAX + 1u;
  reject_item(bad);
  bad = good;
  bad.flags = 0x80u;
  reject_item(bad);
  bad = good;
  bad.flags = static_cast<uint16_t>(NVE_OVERLAY_FLAG_MASK + 1u);  // first unknown bit
  reject_item(bad);
  bad = good;
  bad._pad = 1u;
  reject_item(bad);
  // Duplicate node ids: rejected at ingress (hosts key views, scrims and focus by node id).
  {
    const NveOverlayItem twice[2] = {good, good};
    NveSceneView dv = v;
    dv.overlay_count = 2u;
    dv.overlays = twice;
    CHECK(!SceneReader::open(&dv, kSchema, &err).has_value() && err == SceneError::InvalidOverlay);
    CHECK(!overlay_ids_unique(twice));
    CHECK(overlay_ids_unique(std::span<const NveOverlayItem>(twice, 1u)));
  }
}

void test_topmost_tables() {
  struct Row {
    std::vector<NveOverlayItem> overlays;
    uint32_t modal;
    uint32_t close_target;
  };
  const Row rows[] = {
      {{}, 0u, 0u},
      {{item(1u, kEsc)}, 0u, 1u},
      {{item(1u, kLight)}, 0u, 0u},                         // light-dismiss alone never owns Escape
      {{item(1u, kModal | kEsc), item(2u, kLight)}, 1u, 1u},  // non-owners above are skipped
      {{item(1u, kEsc), item(2u, kModal)}, 2u, 0u},          // closedby="none" modal swallows it
      {{item(1u, kModal), item(2u, kEsc)}, 1u, 2u},
      {{item(1u, kModal | kEsc), item(2u, kModal | kScrim)}, 2u, 0u},
  };
  for (const Row& r : rows) {
    const TopLayerPolicy p(r.overlays);
    CHECK(p.topmost_modal() == r.modal);
    CHECK(p.topmost_close_request_target() == r.close_target);
  }
  const NveOverlayItem three[] = {item(1u, kLight), item(2u, kModal), item(3u, 0u)};
  const TopLayerPolicy p(three);
  CHECK(p.topmost_modal_index() == 1u && p.is_inert(0u) && !p.is_inert(1u) && !p.is_inert(2u));
  CHECK(p.find(3u) == &three[2] && p.find(9u) == nullptr);
  CHECK(TopLayerPolicy().topmost_modal_index() == 0u && !TopLayerPolicy().is_inert(0u));
  // Without a modal nothing is inert (the index is past the end then, never a barrier).
  const NveOverlayItem plain[] = {item(1u, kLight), item(2u, kScrim), item(3u, 0u)};
  const TopLayerPolicy np(plain);
  CHECK(np.topmost_modal() == 0u && !np.is_inert(0u) && !np.is_inert(1u) && !np.is_inert(2u));
  CHECK(overlay_blocks_input(item(1u, kScrim)) && overlay_blocks_input(item(1u, kModal)) &&
        !overlay_blocks_input(item(1u, kLight | kEsc)));
  const ScrimColor c = ScrimColor::of(NveOverlayItem{1u, 0, 0, 0, 0, 0u, 0u, 0u, 0x8C2A170Fu, 0u});
  CHECK(c.r == 0x0Fu && c.g == 0x17u && c.b == 0x2Au && c.a == 0x8Cu);
}

/// ROOT(1) -> content(2) -> anchor(3) -> label(4); overlay 10 -> 11; overlay 20 (anchored to 3).
struct FakeTree {
  [[nodiscard]] static uint32_t parent(uint32_t n) noexcept {
    switch (n) {
      case 2u: case 10u: case 20u: return 1u;
      case 3u: return 2u;
      case 4u: return 3u;
      case 11u: return 10u;
      case 21u: return 20u;
      default: return 0u;
    }
  }
  [[nodiscard]] bool is_within(uint32_t node, uint32_t ancestor) const noexcept {
    for (uint32_t n = node; n != 0u; n = parent(n)) {
      if (n == ancestor) return true;
    }
    return false;
  }
};

void test_press_outcome_table() {
  using O = PressOutcome;
  struct Row {
    const char* name;
    std::vector<NveOverlayItem> overlays;
    float x;
    uint32_t hit;
    PressResult expect;
  };
  const Row rows[] = {
      {"no overlays", {}, 50.0f, 2u, {}},
      {"inside by tree (overflowing child)", {item(10u, kLight)}, 50.0f, 11u, {O::Inside, 0u, false}},
      {"inside by rect (no hit node)", {item(10u, kLight)}, 5.0f, 0u, {O::Inside, 0u, false}},
      {"modal blocks", {item(10u, kModal)}, 50.0f, 2u, {O::BlockedByModal, 0u, true}},
      {"modal light-dismiss closes and blocks", {item(10u, kModal | kLight)}, 50.0f, 0u, {O::LightDismiss, 10u, true}},
      {"popover light-dismiss lets the press through", {item(10u, kLight)}, 50.0f, 2u, {O::LightDismiss, 10u, false}},
      {"press on the anchor never dismisses", {item(20u, kLight, 100.0f, 3u)}, 50.0f, 4u, {}},
      {"a press beside the anchor dismisses", {item(20u, kLight, 100.0f, 3u)}, 50.0f, 2u,
       {O::LightDismiss, 20u, false}},
      {"anchor exclusion is per overlay", {item(10u, kLight, 100.0f)}, 50.0f, 4u, {O::LightDismiss, 10u, false}},
      {"plain overlay is skipped", {item(10u, kLight), item(20u, 0u, 100.0f)}, 50.0f, 2u, {O::LightDismiss, 10u, false}},
      {"only the topmost light-dismiss closes", {item(10u, kLight), item(20u, kLight, 100.0f, 3u)}, 50.0f, 2u,
       {O::LightDismiss, 20u, false}},
      {"modal barrier shields lower overlays", {item(10u, kLight), item(20u, kModal, 100.0f)}, 50.0f, 2u,
       {O::BlockedByModal, 0u, true}},
      {"inside an upper overlay stops", {item(10u, kModal), item(20u, kLight, 100.0f)}, 105.0f, 0u,
       {O::Inside, 0u, false}},
      {"empty overlay box never contains", {NveOverlayItem{10u, 0, 0, 0, 0, kLight, 0u, 0u, 0u, 0u}}, 0.0f, 0u,
       {O::LightDismiss, 10u, false}},
  };
  for (const Row& r : rows) {
    const PressResult got = TopLayerPolicy(r.overlays).press_outcome(r.x, 5.0f, r.hit, FakeTree{});
    if (!(got == r.expect)) fprintf(stderr, "press_outcome row failed: %s\n", r.name);
    CHECK(got == r.expect);
  }
}

void test_modal_focus_restore() {
  const NveOverlayItem a = item(1u, kModal), b = item(2u, kModal), c = item(3u, kModal), pop = item(4u, kLight);
  ModalFocusRestore m;
  CHECK(m.update(TopLayerPolicy(), 7u) == 0u && m.opener() == 0u);
  const NveOverlayItem only_pop[] = {pop};
  CHECK(m.update(TopLayerPolicy(only_pop), 5u) == 0u && m.opener() == 0u);  // non-modal: no scope
  const NveOverlayItem open_a[] = {a};
  CHECK(m.update(TopLayerPolicy(open_a), 7u) == 0u && m.opener() == 7u);  // opener: focus at open
  CHECK(m.update(TopLayerPolicy(open_a), 99u) == 0u && m.opener() == 7u);  // focus moved inside
  const NveOverlayItem nested[] = {a, b};
  CHECK(m.update(TopLayerPolicy(nested), 50u) == 0u && m.opener() == 50u);
  CHECK(m.update(TopLayerPolicy(open_a), 60u) == 50u);  // b closed: back to its opener in a
  CHECK(m.update(TopLayerPolicy(), 61u) == 7u && m.opener() == 0u);  // a closed: the original opener
  // A modal replacing a closed one in the same frame inherits its opener.
  CHECK(m.update(TopLayerPolicy(open_a), 7u) == 0u);
  const NveOverlayItem open_c[] = {c};
  CHECK(m.update(TopLayerPolicy(open_c), 8u) == 0u && m.opener() == 7u);
  CHECK(m.update(TopLayerPolicy(), 9u) == 7u);
  // Both of two nested modals closed at once: the outer opener wins.
  CHECK(m.update(TopLayerPolicy(open_a), 7u) == 0u && m.update(TopLayerPolicy(nested), 50u) == 0u);
  CHECK(m.update(TopLayerPolicy(), 1u) == 7u);
}

}  // namespace

int main() {
  test_scene_reader_overlays();
  test_topmost_tables();
  test_press_outcome_table();
  test_modal_focus_restore();
  if (g_failures != 0) {
    fprintf(stderr, "nve_host_top_layer_policy_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nve_host_top_layer_policy_test: ok\n");
  return 0;
}
