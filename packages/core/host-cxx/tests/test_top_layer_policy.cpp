// C++20 suite: the shared top-layer contract every C++ host reads: the `NveOverlayItem` /
// `NveSceneFact` ABI (layout locked against the Rust `offset_of!` values), `SceneReader`
// overlay and scene-fact validation (duplicate ids included), and `TopLayerPolicy` / `OverlayFocusRestore` tables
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
NVE_STATIC_ASSERT(sizeof(void*) != 8 || offsetof(NveSceneView, facts) == 216, "NveSceneView.facts @216 on 64-bit");
NVE_STATIC_ASSERT(sizeof(void*) != 4 || offsetof(NveSceneView, facts) == 148, "NveSceneView.facts @148 on 32-bit");
NVE_STATIC_ASSERT(sizeof(void*) != 8 || offsetof(NveSceneView, fact_count) == 224,
                  "NveSceneView.fact_count @224 on 64-bit");
NVE_STATIC_ASSERT(sizeof(void*) != 8 || sizeof(NveSceneView) == 232, "NveSceneView is 232 bytes on 64-bit");
NVE_STATIC_ASSERT(sizeof(void*) != 4 || offsetof(NveSceneView, fact_count) == 152,
                  "NveSceneView.fact_count @152 on 32-bit");
NVE_STATIC_ASSERT(offsetof(NveSceneFact, fact_id) == 0 && offsetof(NveSceneFact, stride) == 8 &&
                      offsetof(NveSceneFact, count) == 12 && offsetof(NveSceneFact, data) == 16,
                  "NveSceneFact {fact_id @0, stride @8, count @12, data @16}");
NVE_STATIC_ASSERT(sizeof(void*) != 8 || sizeof(NveSceneFact) == 24, "NveSceneFact is 24 bytes on 64-bit");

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

/// `close_target` / `topmost_modal` read back; every table violation is `InvalidSceneFact`, a
/// close target or topmost modal that is no open overlay `InvalidTopLayerState`.
void test_scene_facts(const SceneFixture& fx, const NveOverlayItem& open) {
  SceneError err = SceneError::NullView;
  const auto open_with = [&](const SceneFixture& f, auto&& edit) {
    NveSceneView bv = f.view();
    bv.overlay_count = 1u;
    bv.overlays = &open;
    edit(bv);
    return SceneReader::open(&bv, kSchema, &err);
  };
  {
    SceneFixture f = fx;
    f.facts.close_target = open.node_id;
    f.facts.topmost_modal = open.node_id;
    const auto scene = open_with(f, [](NveSceneView&) {});
    CHECK(scene.has_value() && err == SceneError::None);
    CHECK(scene && scene->facts().close_target() == open.node_id && scene->facts().topmost_modal() == open.node_id);
  }
  const auto rejects = [&](SceneFixture f, SceneError want, auto&& edit) {
    CHECK(!open_with(f, edit).has_value() && err == want);
  };
  rejects(fx, SceneError::InvalidSceneFact, [](NveSceneView& v) { v.fact_count -= 1u; });  // missing
  rejects(fx, SceneError::InvalidSceneFact, [](NveSceneView& v) { v.fact_count = NVE_SCENE_FACT_MAX + 1u; });
  rejects(fx, SceneError::InvalidSceneFact, [&](NveSceneView& v) {
    static NveSceneFact twice[3];
    for (uint32_t i = 0u; i < 3u; ++i) twice[i] = v.facts[i];
    twice[2] = twice[1];  // duplicate close_target, topmost_modal missing
    v.facts = twice;
  });
  rejects(fx, SceneError::InvalidSceneFact, [&](NveSceneView& v) {
    static NveSceneFact unknown[3];
    for (uint32_t i = 0u; i < 3u; ++i) unknown[i] = v.facts[i];
    unknown[1].fact_id ^= 1u;
    v.facts = unknown;
  });
  rejects(fx, SceneError::InvalidSceneFact, [&](NveSceneView& v) {
    static NveSceneFact shape[3];
    for (uint32_t i = 0u; i < 3u; ++i) shape[i] = v.facts[i];
    shape[0].count -= 1u;  // per-node fact shorter than node_capacity
    v.facts = shape;
  });
  SceneFixture dead = fx;
  dead.facts.close_target = make_node_id(2u, 9u);  // stale generation
  rejects(dead, SceneError::InvalidSceneFact, [](NveSceneView&) {});
  SceneFixture hidden = fx;
  hidden.facts.topmost_modal = make_node_id(1u, 0u);  // live but HIDDEN, not an open overlay
  rejects(hidden, SceneError::InvalidTopLayerState, [](NveSceneView&) {});
}

/// The policy over `ovs` with the facts the runtime publishes for them (the runtime owns the
/// derivation, `nve-runtime` `close_request.rs` / `overlay_publish.rs` pin it): in these
/// fixtures the topmost `kModal` item is the modal and `close_target` is given.
TopLayerPolicy policy(std::span<const NveOverlayItem> ovs, uint32_t close_target = 0u) {
  uint32_t modal = 0u;
  for (const NveOverlayItem& ov : ovs) {
    if ((ov.flags & kModal) != 0u) modal = ov.node_id;
  }
  return TopLayerPolicy(ovs, TopLayerFacts{modal, close_target});
}

void test_scene_reader_overlays() {
  SceneFixture fx;
  fx.facts.top_layer_states[1] = NVE_TOP_LAYER_STATE_HIDDEN;
  fx.facts.top_layer_states[2] = NVE_TOP_LAYER_STATE_HOISTED;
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
  // Scene facts: NULL table, out-of-range state, overlay item not hoisted.
  {
    NveSceneView bv = v;
    bv.facts = nullptr;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::NullSlab);
  }
  {
    SceneFixture bad_fx = fx;
    bad_fx.facts.top_layer_states[0] = NVE_TOP_LAYER_STATE_HIDDEN + 1u;
    NveSceneView bv = bad_fx.view();
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidSceneFact);
    bad_fx.facts.top_layer_states[0] = NVE_TOP_LAYER_STATE_NONE;
    bad_fx.facts.top_layer_states[2] = NVE_TOP_LAYER_STATE_HIDDEN;
    bv = bad_fx.view();
    bv.overlay_count = 1u;
    bv.overlays = &good;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidTopLayerState);
  }
  test_scene_facts(fx, good);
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
  // The policy reads the runtime's facts, never the flags: the modal / close target are whatever
  // the scene published (here deliberately not the flag-derived ones).
  const NveOverlayItem three[] = {item(1u, kLight), item(2u, kModal), item(3u, 0u)};
  const TopLayerPolicy facts_only(three, TopLayerFacts{3u, 1u});
  CHECK(facts_only.topmost_modal() == 3u && facts_only.topmost_modal_index() == 2u && facts_only.close_target() == 1u);
  CHECK(facts_only.is_inert(1u) && !facts_only.is_inert(2u));
  // A fact naming no open overlay is no barrier.
  CHECK(TopLayerPolicy(three, TopLayerFacts{9u, 0u}).topmost_modal_index() == 3u);
  const TopLayerPolicy p = policy(three);
  CHECK(p.topmost_modal_index() == 1u && p.is_inert(0u) && !p.is_inert(1u) && !p.is_inert(2u));
  CHECK(p.find(3u) == &three[2] && p.find(9u) == nullptr);
  CHECK(policy({}).topmost_modal_index() == 0u && !policy({}).is_inert(0u));
  // Without a modal nothing is inert (the index is past the end then, never a barrier).
  const NveOverlayItem plain[] = {item(1u, kLight), item(2u, kScrim), item(3u, 0u)};
  const TopLayerPolicy np = policy(plain);
  CHECK(np.topmost_modal() == 0u && !np.is_inert(0u) && !np.is_inert(1u) && !np.is_inert(2u));
  CHECK(overlay_blocks_input(item(1u, kScrim)) && overlay_blocks_input(item(1u, kModal)) &&
        !overlay_blocks_input(item(1u, kLight | kEsc)));
  const ScrimColor c = ScrimColor::of(NveOverlayItem{1u, 0, 0, 0, 0, kScrim, 0u, 0u, 0x8C2A170Fu, 0u});
  CHECK(c.r == 0x0Fu && c.g == 0x17u && c.b == 0x2Au && c.a == 0x8Cu && c.painted() && c.rgba() == 0x8C2A170Fu);
  // Without BACKDROP_SCRIM (a bare modal barrier) or with a transparent color nothing is painted.
  CHECK(!ScrimColor::of(NveOverlayItem{1u, 0, 0, 0, 0, kModal, 0u, 0u, 0x8C2A170Fu, 0u}).painted());
  CHECK(!ScrimColor::of(NveOverlayItem{1u, 0, 0, 0, 0, kScrim, 0u, 0u, 0x002A170Fu, 0u}).painted());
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

/// The rule table of the Rust reference (`nve-layout` `light_dismiss_tests.rs`): the backmost
/// light-dismiss overlay outside the press and every light-dismiss overlay above it close.
void test_press_outcome_table() {
  using O = PressOutcome;
  struct Row {
    const char* name;
    std::vector<NveOverlayItem> overlays;
    float x;
    uint32_t hit;
    PressResult expect;
    std::vector<uint32_t> dismissed;  // front to back
  };
  const NveOverlayItem menu = item(20u, kLight, 0.0f, 3u);
  const NveOverlayItem submenu = item(10u, kLight, 100.0f, 21u);
  const Row rows[] = {
      {"no overlays", {}, 50.0f, 2u, {}, {}},
      {"inside by tree (overflowing child)", {item(10u, kLight)}, 50.0f, 11u, {O::Inside, 0u, false}, {}},
      {"inside by rect (no hit node)", {item(10u, kLight)}, 5.0f, 0u, {O::Inside, 0u, false}, {}},
      {"modal blocks", {item(10u, kModal)}, 50.0f, 2u, {O::BlockedByModal, 0u, true}, {}},
      {"modal light-dismiss closes and blocks", {item(10u, kModal | kLight)}, 50.0f, 0u, {O::LightDismiss, 10u, true},
       {10u}},
      {"popover light-dismiss lets the press through", {item(10u, kLight)}, 50.0f, 2u, {O::LightDismiss, 10u, false},
       {10u}},
      {"press on the anchor keeps its overlay", {item(20u, kLight, 100.0f, 3u)}, 50.0f, 4u, {O::Inside, 0u, false}, {}},
      {"a press beside the anchor dismisses", {item(20u, kLight, 100.0f, 3u)}, 50.0f, 2u,
       {O::LightDismiss, 20u, false}, {20u}},
      {"unanchored: no anchor exclusion", {item(10u, kLight, 100.0f)}, 50.0f, 4u, {O::LightDismiss, 10u, false}, {10u}},
      {"plain overlay is skipped and stays", {item(10u, kLight), item(20u, 0u, 100.0f)}, 50.0f, 2u,
       {O::LightDismiss, 10u, false}, {10u}},
      {"outside menu and submenu: both, front to back", {menu, submenu}, 50.0f, 2u, {O::LightDismiss, 20u, false},
       {10u, 20u}},
      {"inside the menu: the submenu only", {menu, submenu}, 5.0f, 0u, {O::LightDismiss, 10u, false}, {10u}},
      {"on the submenu's anchor item: nothing", {menu, submenu}, 50.0f, 21u, {O::Inside, 0u, false}, {}},
      {"on the menu's anchor: the submenu only", {menu, submenu}, 50.0f, 4u, {O::LightDismiss, 10u, false}, {10u}},
      {"manual overlay containing the press stops the walk", {menu, item(30u, 0u, 40.0f), submenu}, 45.0f, 0u,
       {O::LightDismiss, 10u, false}, {10u}},
      {"modal barrier shields lower overlays", {item(10u, kLight), item(20u, kModal, 100.0f)}, 50.0f, 2u,
       {O::BlockedByModal, 0u, true}, {}},
      {"popover above a modal closes, the press stays blocked", {item(30u, kModal, 200.0f), submenu}, 50.0f, 2u,
       {O::LightDismiss, 10u, true}, {10u}},
      {"backdrop closes a light-dismiss modal and its nested popover", {item(30u, kModal | kLight, 200.0f), submenu},
       50.0f, 0u, {O::LightDismiss, 30u, true}, {10u, 30u}},
      {"inert anchor under the modal is no anchor", {item(30u, kModal, 200.0f), item(20u, kLight, 100.0f, 3u)}, 50.0f,
       4u, {O::LightDismiss, 20u, true}, {20u}},
      {"active anchor inside the modal keeps its popover", {item(20u, kModal, 200.0f), submenu}, 50.0f, 21u,
       {O::Inside, 0u, false}, {}},
      {"inside an upper overlay stops", {item(10u, kModal), item(20u, kLight, 100.0f)}, 105.0f, 0u,
       {O::Inside, 0u, false}, {}},
      {"empty overlay box never contains", {NveOverlayItem{10u, 0, 0, 0, 0, kLight, 0u, 0u, 0u, 0u}}, 0.0f, 0u,
       {O::LightDismiss, 10u, false}, {10u}},
  };
  for (const Row& r : rows) {
    std::vector<uint32_t> dismissed;
    const PressResult got = policy(r.overlays).press_outcome(r.x, 5.0f, r.hit, FakeTree{},
                                                                     [&](uint32_t id) { dismissed.push_back(id); });
    const bool ok = got == r.expect && dismissed == r.dismissed &&
                    policy(r.overlays).press_outcome(r.x, 5.0f, r.hit, FakeTree{}) == r.expect;
    if (!ok) fprintf(stderr, "press_outcome row failed: %s\n", r.name);
    CHECK(ok);
  }
}

/// Content root 1 > opener 5; modal A 10 > 11 > (popover 30 > 31, nested modal B 20 > 21);
/// modal C 40 > 41. `dead` nodes are removed.
struct FocusTree {
  uint32_t dead = 0u;
  [[nodiscard]] static uint32_t parent(uint32_t n) noexcept {
    switch (n) {
      case 5u: case 10u: case 40u: return 1u;
      case 11u: return 10u;
      case 20u: case 30u: return 11u;
      case 21u: return 20u;
      case 31u: return 30u;
      case 41u: return 40u;
      default: return 0u;
    }
  }
  [[nodiscard]] bool is_live(uint32_t n) const noexcept { return n != 0u && n != dead; }
  [[nodiscard]] bool is_within(uint32_t node, uint32_t ancestor) const noexcept {
    for (uint32_t n = node; n != 0u && is_live(n); n = parent(n)) {
      if (n == ancestor) return true;
    }
    return false;
  }
};

/// One sync: `update` with the focus before it, then `settle` with the focus after it.
OverlayFocusStep sync(OverlayFocusRestore& m, std::span<const NveOverlayItem> ovs, uint32_t before, uint32_t after,
                    const FocusTree& tree = {}) {
  m.update(policy(ovs), before);
  return m.settle(policy(ovs), after, tree);
}

void test_modal_focus_restore() {
  using A = OverlayFocusAction;
  const NveOverlayItem a = item(10u, kModal), b = item(20u, kModal), c = item(40u, kModal), pop = item(30u, kLight);
  constexpr OverlayFocusStep keep{}, trap{A::Trap, 0u}, blur{A::Blur, 0u};
  const NveOverlayItem open_a[] = {a}, nested[] = {a, b}, a_pop[] = {a, pop}, open_c[] = {c}, only_pop[] = {pop};
  // Active layer: everything without a modal; the topmost modal and overlays above it with one.
  CHECK(policy(only_pop).in_active_layer(5u, FocusTree{}));
  CHECK(policy(a_pop).in_active_layer(31u, FocusTree{}) && policy(a_pop).in_active_layer(11u, FocusTree{}));
  CHECK(!policy(a_pop).in_active_layer(5u, FocusTree{}) && !policy(a_pop).in_active_layer(0u, FocusTree{}));
  CHECK(!policy(nested).in_active_layer(11u, FocusTree{}) && policy(nested).in_active_layer(21u, FocusTree{}));
  // The close request is owned (consumed) only with an owner and only for close-request keys.
  const NveOverlayItem esc[] = {item(10u, kModal | kEsc)};
  CHECK(policy(esc, 10u).owns_close_request("Escape") && policy(esc, 10u).owns_close_request("GoBack"));
  CHECK(!policy(esc, 10u).owns_close_request("Enter") && !policy(open_a).owns_close_request("Escape"));
  CHECK(!policy({}).owns_close_request("Escape"));
  static_assert(is_close_request_key(CLOSE_KEY_ESCAPE) && is_close_request_key("GoBack"));
  static_assert(!is_close_request_key("Esc") && !is_close_request_key("escape") && !is_close_request_key(""));
  OverlayFocusRestore m;
  // No modal: focus is left alone (content, a popover, or none).
  CHECK(sync(m, {}, 5u, 5u) == keep && sync(m, {}, 0u, 0u) == keep && sync(m, only_pop, 5u, 31u) == keep);
  CHECK(m.opener() == 5u);  // every overlay remembers its opener
  // A modal opens as the popover closes (focus not in it): trapped into the modal; inside it stays.
  CHECK(sync(m, open_a, 5u, 5u) == trap && m.opener() == 5u);
  CHECK(sync(m, open_a, 11u, 11u) == keep && m.opener() == 5u);
  // A popover inside the modal is in the active layer; closing it with focus inside restores its
  // opener, without focus inside leaves focus alone.
  CHECK(sync(m, a_pop, 11u, 31u) == keep && m.opener() == 11u);
  CHECK(sync(m, open_a, 31u, 31u) == (OverlayFocusStep{A::Restore, 11u}));
  CHECK(sync(m, a_pop, 11u, 11u) == keep && sync(m, open_a, 11u, 11u) == keep);
  // Nested modal: trapped, then back to its opener in A when it closes.
  CHECK(sync(m, nested, 11u, 11u) == trap && m.opener() == 11u);
  CHECK(sync(m, nested, 21u, 21u) == keep);
  CHECK(sync(m, open_a, 21u, 21u) == (OverlayFocusStep{A::Restore, 11u}));
  // A closes: the original opener (also when the host already dropped focus).
  CHECK(sync(m, {}, 11u, 0u) == (OverlayFocusStep{A::Restore, 5u}) && m.opener() == 0u);
  // Focus the app moved out of a closing modal is kept, not stolen back.
  m.clear();
  CHECK(sync(m, open_a, 5u, 11u) == keep && sync(m, {}, 41u, 41u) == keep);
  // The opener was removed: focus left in the hidden modal is blurred.
  CHECK(sync(m, open_a, 5u, 11u) == keep);
  CHECK(sync(m, {}, 11u, 11u, FocusTree{5u}) == blur);
  // ... or trapped into the modal still open (B's opener 11 removed).
  m.clear();
  CHECK(sync(m, open_a, 5u, 11u) == keep && sync(m, nested, 11u, 21u) == keep);
  CHECK(sync(m, open_a, 21u, 21u, FocusTree{11u}) == trap);
  // A modal replacing a closed one in the same frame inherits its opener.
  m.clear();
  CHECK(sync(m, open_a, 5u, 11u) == keep);
  CHECK(sync(m, open_c, 11u, 11u) == trap && m.opener() == 5u);
  CHECK(sync(m, {}, 41u, 41u) == (OverlayFocusStep{A::Restore, 5u}));
  // Both of two nested modals closed at once: the outer opener wins.
  CHECK(sync(m, open_a, 5u, 11u) == keep && sync(m, nested, 11u, 21u) == keep);
  CHECK(sync(m, {}, 21u, 21u) == (OverlayFocusStep{A::Restore, 5u}));
  // Re-entrant syncs before one settle: the focus before the first one counts.
  m.update(policy(open_a), 5u);
  m.update(policy(open_a), 11u);
  CHECK(m.opener() == 5u && m.settle(policy(open_a), 11u, FocusTree{}) == keep);
  // A removed focused node with no modal is blurred.
  m.clear();
  CHECK(sync(m, {}, 5u, 5u, FocusTree{5u}) == blur);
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
