// C++20 suite: the shared top-layer contract every C++ host reads: the `NvOverlayItem` /
// `NvSceneFact` ABI (layout locked against the Rust `offset_of!` values), `SceneReader`
// overlay and scene-fact validation (duplicate ids included), and `TopLayerPolicy` / `OverlayFocusRestore` tables
// (topmost modal, close-request owner, opener focus restore) and the generated pointer-down /
// close-key conformance vectors.
#include <algorithm>
#include <cmath>
#include <iterator>
#include <memory>
#include <span>
#include <cstddef>
#include <cstdint>
#include <vector>

#include "nv/host/scene_reader.hpp"
#include "nv/host/top_layer_policy.hpp"
#include "check.h"
#include "scene_fixture.hpp"
#include "top_layer_vectors.generated.hpp"

NV_STATIC_ASSERT(sizeof(NvOverlayItem) == 32, "NvOverlayItem is 32 bytes");
NV_STATIC_ASSERT(offsetof(NvOverlayItem, anchor_node_id) == 28, "NvOverlayItem.anchor_node_id @28");
NV_STATIC_ASSERT(alignof(NvOverlayItem) == 4, "NvOverlayItem is 4-byte aligned");
NV_STATIC_ASSERT(offsetof(NvOverlayItem, node_id) == 0, "NvOverlayItem.node_id @0");
NV_STATIC_ASSERT(offsetof(NvOverlayItem, x) == 4, "NvOverlayItem.x @4");
NV_STATIC_ASSERT(offsetof(NvOverlayItem, y) == 8, "NvOverlayItem.y @8");
NV_STATIC_ASSERT(offsetof(NvOverlayItem, width) == 12, "NvOverlayItem.width @12");
NV_STATIC_ASSERT(offsetof(NvOverlayItem, height) == 16, "NvOverlayItem.height @16");
NV_STATIC_ASSERT(offsetof(NvOverlayItem, flags) == 20, "NvOverlayItem.flags @20");
NV_STATIC_ASSERT(offsetof(NvOverlayItem, layer) == 22, "NvOverlayItem.layer @22");
NV_STATIC_ASSERT(offsetof(NvOverlayItem, placement) == 23, "NvOverlayItem.placement @23");
NV_STATIC_ASSERT(offsetof(NvOverlayItem, backdrop_color) == 24, "NvOverlayItem.backdrop_color @24");
NV_STATIC_ASSERT(offsetof(NvSceneView, overlay_count) == 68, "NvSceneView.overlay_count @68");
NV_STATIC_ASSERT(offsetof(NvSceneView, text_slab_epoch) == 72, "NvSceneView.text_slab_epoch @72");
NV_STATIC_ASSERT(offsetof(NvSceneView, paragraph_epoch) == 80, "NvSceneView.paragraph_epoch @80");
NV_STATIC_ASSERT(sizeof(void*) != 8 || offsetof(NvSceneView, overlays) == 200, "NvSceneView.overlays @200 on 64-bit");
NV_STATIC_ASSERT(sizeof(void*) != 4 || offsetof(NvSceneView, overlays) == 144, "NvSceneView.overlays @144 on 32-bit");
NV_STATIC_ASSERT(sizeof(void*) != 8 || offsetof(NvSceneView, facts) == 208, "NvSceneView.facts @208 on 64-bit");
NV_STATIC_ASSERT(sizeof(void*) != 4 || offsetof(NvSceneView, facts) == 148, "NvSceneView.facts @148 on 32-bit");
NV_STATIC_ASSERT(sizeof(void*) != 8 || offsetof(NvSceneView, fact_count) == 216,
                  "NvSceneView.fact_count @216 on 64-bit");
NV_STATIC_ASSERT(sizeof(void*) != 4 || offsetof(NvSceneView, fact_count) == 152,
                  "NvSceneView.fact_count @152 on 32-bit");
NV_STATIC_ASSERT(offsetof(NvSceneFact, fact_id) == 0 && offsetof(NvSceneFact, stride) == 8 &&
                      offsetof(NvSceneFact, count) == 12 && offsetof(NvSceneFact, data) == 16,
                  "NvSceneFact {fact_id @0, stride @8, count @12, data @16}");
NV_STATIC_ASSERT(sizeof(void*) != 8 || sizeof(NvSceneFact) == 24, "NvSceneFact is 24 bytes on 64-bit");

namespace {

using namespace nv::host;
using test_fixture::kSchema;
using test_fixture::SceneFixture;

constexpr uint16_t kModal = NV_OVERLAY_FLAG_MODAL;
constexpr uint16_t kScrim = NV_OVERLAY_FLAG_BACKDROP_SCRIM;
constexpr uint16_t kLight = NV_OVERLAY_FLAG_LIGHT_DISMISS;
constexpr uint16_t kEsc = NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE;

/// Overlay `id` at `(x, 0, 10, 10)` with `flags`.
NvOverlayItem item(uint32_t id, uint32_t flags, float x = 0.0f, uint32_t anchor = 0u) {
  return NvOverlayItem{id, x, 0.0f, 10.0f, 10.0f, static_cast<uint16_t>(flags), NV_OVERLAY_LAYER_POPOVER, 0u, 0u, anchor};
}

/// `close_target` / `topmost_modal` read back; every table violation is `InvalidSceneFact`, a
/// close target or topmost modal that is no open overlay `InvalidTopLayerState`.
void test_scene_facts(const SceneFixture& fx, const NvOverlayItem& open) {
  SceneError err = SceneError::NullView;
  const auto open_with = [&](const SceneFixture& f, auto&& edit) {
    NvSceneView bv = f.view();
    bv.overlay_count = 1u;
    bv.overlays = &open;
    edit(bv);
    return SceneReader::open(&bv, kSchema, &err);
  };
  {
    SceneFixture f = fx;
    f.facts.close_target = open.node_id;
    f.facts.topmost_modal = open.node_id;
    const auto scene = open_with(f, [](NvSceneView&) {});
    CHECK(scene.has_value() && err == SceneError::None);
    CHECK(scene && scene->facts().close_target() == open.node_id && scene->facts().topmost_modal() == open.node_id);
  }
  const auto rejects = [&](SceneFixture f, SceneError want, auto&& edit) {
    CHECK(!open_with(f, edit).has_value() && err == want);
  };
  rejects(fx, SceneError::InvalidSceneFact, [](NvSceneView& v) { v.fact_count -= 1u; });  // missing
  rejects(fx, SceneError::InvalidSceneFact, [](NvSceneView& v) { v.fact_count = NV_SCENE_FACT_MAX + 1u; });
  // A copy of the whole table (`fact_count` entries) with one entry edited.
  const auto edited = [](NvSceneView& v, auto&& edit) {
    static NvSceneFact copy[NV_SCENE_FACT_MAX];
    for (uint32_t i = 0u; i < v.fact_count; ++i) copy[i] = v.facts[i];
    edit(copy);
    v.facts = copy;
  };
  rejects(fx, SceneError::InvalidSceneFact, [&](NvSceneView& v) {
    edited(v, [](NvSceneFact* t) { t[2] = t[1]; });  // duplicate close_target, topmost_modal missing
  });
  rejects(fx, SceneError::InvalidSceneFact, [&](NvSceneView& v) {
    edited(v, [](NvSceneFact* t) { t[1].fact_id ^= 1u; });  // unknown id
  });
  rejects(fx, SceneError::InvalidSceneFact, [&](NvSceneView& v) {
    edited(v, [](NvSceneFact* t) { t[0].count -= 1u; });  // per-node fact shorter than node_capacity
  });
  rejects(fx, SceneError::InvalidSceneFact, [&](NvSceneView& v) {
    edited(v, [](NvSceneFact* t) { t[1].stride = 1u; });  // a node-id fact read as bytes
  });
  rejects(fx, SceneError::InvalidSceneFact, [&](NvSceneView& v) {
    edited(v, [](NvSceneFact* t) { t[0].stride = 3u; t[0].count = 1u; });  // same byte length (3), wrong stride
  });
  {
    // `bytes(i)` hands out exactly each validated slab (the JNI frame's fact slabs).
    SceneFixture f = fx;
    f.facts.close_target = open.node_id;
    NvSceneView v = f.view();
    v.overlay_count = 1u;
    v.overlays = &open;
    const auto scene = SceneReader::open(&v, kSchema, &err);
    CHECK(scene.has_value());
    if (scene) {
      for (size_t i = 0u; i < std::size(SCENE_FACT_IDS); ++i) {
        const SceneFactBytes b = scene->facts().bytes(i);
        CHECK(b.data == v.facts[i].data && b.len == v.facts[i].stride * v.facts[i].count);
      }
      CHECK(scene->facts().bytes(std::size(SCENE_FACT_IDS)).data == nullptr);
    }
  }
  SceneFixture dead = fx;
  dead.facts.close_target = make_node_id(2u, 9u);  // stale generation
  rejects(dead, SceneError::InvalidSceneFact, [](NvSceneView&) {});
  SceneFixture hidden = fx;
  hidden.facts.topmost_modal = make_node_id(1u, 0u);  // live but HIDDEN, not an open overlay
  rejects(hidden, SceneError::InvalidTopLayerState, [](NvSceneView&) {});
}

/// The policy over `ovs` with the facts the runtime publishes for them (the runtime owns the
/// derivation, `nativeview-runtime` `close_request.rs` / `overlay_publish.rs` pin it): in these
/// fixtures the topmost `kModal` item is the modal and `close_target` is given.
TopLayerPolicy policy(std::span<const NvOverlayItem> ovs, uint32_t close_target = 0u) {
  uint32_t modal = 0u;
  for (const NvOverlayItem& ov : ovs) {
    if ((ov.flags & kModal) != 0u) modal = ov.node_id;
  }
  return TopLayerPolicy(ovs, TopLayerFacts{modal, close_target});
}

void test_scene_reader_overlays() {
  SceneFixture fx;
  fx.facts.top_layer_states[1] = NV_TOP_LAYER_STATE_HIDDEN;
  fx.facts.top_layer_states[2] = NV_TOP_LAYER_STATE_HOISTED;
  const NvOverlayItem good{
      nv::host::make_node_id(2u, 0u),
      40.0f,
      50.0f,
      240.0f,
      120.0f,
      static_cast<uint16_t>(NV_OVERLAY_FLAG_MODAL | NV_OVERLAY_FLAG_BACKDROP_SCRIM |
                            NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE),
      NV_OVERLAY_LAYER_MODAL,
      0u,
      0x8C2A170Fu,  // rgba(15, 23, 42, 140) little-endian RGBA8888
      nv::host::make_node_id(1u, 0u),
  };
  NvSceneView v = fx.view();
  v.overlay_count = 1u;
  v.overlays = &good;
  SceneError err = SceneError::NullView;
  const auto scene = SceneReader::open(&v, kSchema, &err);
  CHECK(scene.has_value() && err == SceneError::None);
  if (scene) {
    CHECK(scene->overlays().size() == 1u);
    const NvOverlayItem* found = scene->top_layer().find(good.node_id);
    CHECK(found != nullptr && found->x == 40.0f && found->width == 240.0f);
    CHECK(found != nullptr && found->backdrop_color == 0x8C2A170Fu);
    CHECK(found != nullptr && found->anchor_node_id == nv::host::make_node_id(1u, 0u));
    CHECK(found != nullptr && overlay_is_modal(*found) && (found->flags & NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE) != 0u);
    CHECK(scene->top_layer().find(0xDEADu) == nullptr);
    CHECK(scene->top_layer_state(good.node_id) == NV_TOP_LAYER_STATE_HOISTED);
    CHECK(scene->top_layer_state(nv::host::make_node_id(1u, 0u)) == NV_TOP_LAYER_STATE_HIDDEN);
    CHECK(scene->top_layer_state(nv::host::make_node_id(0u, 0u)) == NV_TOP_LAYER_STATE_NONE);
    CHECK(scene->top_layer_state(nv::host::make_node_id(2u, 9u)) == NV_TOP_LAYER_STATE_NONE);  // stale gen
    CHECK(scene->top_layer_state(nv::host::make_node_id(99u, 0u)) == NV_TOP_LAYER_STATE_NONE);
  }
  // Scene facts: NULL table, out-of-range state, overlay item not hoisted.
  {
    NvSceneView bv = v;
    bv.facts = nullptr;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::NullSlab);
  }
  {
    SceneFixture bad_fx = fx;
    bad_fx.facts.top_layer_states[0] = NV_TOP_LAYER_STATE_HIDDEN + 1u;
    NvSceneView bv = bad_fx.view();
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidSceneFact);
    bad_fx.facts.top_layer_states[0] = NV_TOP_LAYER_STATE_NONE;
    bad_fx.facts.top_layer_states[2] = NV_TOP_LAYER_STATE_HIDDEN;
    bv = bad_fx.view();
    bv.overlay_count = 1u;
    bv.overlays = &good;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidTopLayerState);
  }
  test_scene_facts(fx, good);
  // NULL / misaligned / dead node / wrong gen / NaN / negative extent / bad layer / bad flags / bad pad
  {
    NvSceneView bv = v;
    bv.overlays = nullptr;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::NullSlab);
  }
  {
    alignas(NvOverlayItem) uint8_t buf[sizeof(NvOverlayItem) + 4u]{};
    NvSceneView bv = v;
    bv.overlays = reinterpret_cast<const NvOverlayItem*>(buf + 1u);
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::MisalignedSlab);
  }
  const auto reject_item = [&](NvOverlayItem bad) {
    NvSceneView bv = v;
    bv.overlays = &bad;
    CHECK(!SceneReader::open(&bv, kSchema, &err).has_value() && err == SceneError::InvalidOverlay);
  };
  NvOverlayItem bad = good;
  bad.node_id = 0u;
  reject_item(bad);
  bad = good;
  bad.node_id = nv::host::make_node_id(3u, 0u);  // dead slot
  reject_item(bad);
  bad = good;
  bad.node_id = nv::host::make_node_id(2u, 4u);  // wrong gen
  reject_item(bad);
  bad = good;
  bad.anchor_node_id = nv::host::make_node_id(3u, 0u);  // dead anchor
  reject_item(bad);
  bad = good;
  bad.anchor_node_id = nv::host::make_node_id(1u, 7u);  // stale anchor gen
  reject_item(bad);
  bad = good;
  bad.anchor_node_id = nv::host::make_node_id(99u, 0u);  // anchor out of range
  reject_item(bad);
  bad = good;
  bad.x = NAN;
  reject_item(bad);
  bad = good;
  bad.width = -1.0f;
  reject_item(bad);
  bad = good;
  bad.layer = NV_OVERLAY_LAYER_MAX + 1u;
  reject_item(bad);
  bad = good;
  bad.flags = 0x80u;
  reject_item(bad);
  bad = good;
  bad.flags = static_cast<uint16_t>(NV_OVERLAY_FLAG_MASK + 1u);  // first unknown bit
  reject_item(bad);
  bad = good;
  bad.placement = NV_OVERLAY_PLACEMENT_MAX + 1u;
  reject_item(bad);
  // Duplicate node ids: rejected at ingress (hosts key views, scrims and focus by node id).
  {
    const NvOverlayItem twice[2] = {good, good};
    NvSceneView dv = v;
    dv.overlay_count = 2u;
    dv.overlays = twice;
    CHECK(!SceneReader::open(&dv, kSchema, &err).has_value() && err == SceneError::InvalidOverlay);
    CHECK(!overlay_ids_unique(twice));
    CHECK(overlay_ids_unique(std::span<const NvOverlayItem>(twice, 1u)));
  }
}

void test_topmost_tables() {
  // The policy reads the runtime's facts, never the flags: the modal / close target are whatever
  // the scene published (here deliberately not the flag-derived ones).
  const NvOverlayItem three[] = {item(1u, kLight), item(2u, kModal), item(3u, 0u)};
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
  const NvOverlayItem plain[] = {item(1u, kLight), item(2u, kScrim), item(3u, 0u)};
  const TopLayerPolicy np = policy(plain);
  CHECK(np.topmost_modal() == 0u && !np.is_inert(0u) && !np.is_inert(1u) && !np.is_inert(2u));
  CHECK(overlay_blocks_input(item(1u, kScrim)) && overlay_blocks_input(item(1u, kModal)) &&
        !overlay_blocks_input(item(1u, kLight | kEsc)));
  const ScrimColor c = ScrimColor::of(NvOverlayItem{1u, 0, 0, 0, 0, kScrim, 0u, 0u, 0x8C2A170Fu, 0u});
  CHECK(c.r == 0x0Fu && c.g == 0x17u && c.b == 0x2Au && c.a == 0x8Cu && c.painted() && c.rgba() == 0x8C2A170Fu);
  // Without BACKDROP_SCRIM (a bare modal barrier) or with a transparent color nothing is painted.
  CHECK(!ScrimColor::of(NvOverlayItem{1u, 0, 0, 0, 0, kModal, 0u, 0u, 0x8C2A170Fu, 0u}).painted());
  CHECK(!ScrimColor::of(NvOverlayItem{1u, 0, 0, 0, 0, kScrim, 0u, 0u, 0x002A170Fu, 0u}).painted());
}

/// Parent-table tree of one generated vector.
struct VectorTree {
  std::span<const top_layer_vectors::TreeEdge> edges;
  [[nodiscard]] uint32_t parent(uint32_t n) const noexcept {
    for (const auto& e : edges) {
      if (e.node == n) return e.parent;
    }
    return 0u;
  }
  [[nodiscard]] bool is_within(uint32_t node, uint32_t ancestor) const noexcept {
    for (size_t hops = 0u; node != 0u && hops <= edges.size(); ++hops, node = parent(node)) {
      if (node == ancestor) return true;
    }
    return false;
  }
};

/// Every generated conformance vector ([INV:top-layer-policy-conformance]): the verdicts the Rust
/// reference computed, with and without a `dismiss` sink, plus the close-key probes.
void test_conformance_vectors() {
  for (const auto& v : top_layer_vectors::kPressVectors) {
    const TopLayerPolicy p(v.overlays, TopLayerFacts{v.topmost_modal, 0u});
    std::vector<uint32_t> dismissed;
    const PressResult got = p.press_outcome(v.x, v.y, v.hit, VectorTree{v.tree}, [&](uint32_t id) { dismissed.push_back(id); });
    const bool ok = got == v.expect && std::equal(dismissed.begin(), dismissed.end(), v.dismissed.begin(), v.dismissed.end()) &&
                    p.press_outcome(v.x, v.y, v.hit, VectorTree{v.tree}) == v.expect;
    if (!ok) fprintf(stderr, "conformance vector failed: %s\n", v.name);
    CHECK(ok);
  }
  CHECK(std::size(top_layer_vectors::kPressVectors) >= 40u);
  for (const auto& k : top_layer_vectors::kCloseKeyVectors) {
    const bool ok = is_close_request_key(k.key) == k.is_close_key;
    if (!ok) fprintf(stderr, "close-key vector failed: '%.*s'\n", static_cast<int>(k.key.size()), k.key.data());
    CHECK(ok);
  }
}

/// Content root 1 > opener 5; modal A 10 > 11 > (popover 30 > 31, nested modal B 20 > 21);
/// modal C 40 > 41. `dead` nodes are removed, `disabled` ones take no focus.
struct FocusTree {
  uint32_t dead = 0u;
  uint32_t disabled = 0u;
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
  [[nodiscard]] bool is_focusable(uint32_t n) const noexcept { return is_live(n) && n != disabled; }
  [[nodiscard]] bool is_within(uint32_t node, uint32_t ancestor) const noexcept {
    for (uint32_t n = node; n != 0u && is_live(n); n = parent(n)) {
      if (n == ancestor) return true;
    }
    return false;
  }
};

/// One sync: `update` with the focus before it, then `settle` with the focus after it.
OverlayFocusStep sync(OverlayFocusRestore& m, std::span<const NvOverlayItem> ovs, uint32_t before, uint32_t after,
                    const FocusTree& tree = {}, FocusMove move = {}) {
  m.update(policy(ovs), before);
  return m.settle(policy(ovs), after, tree, move);
}

/// The host follows the focus moves of the engine: an element that asked first, then the opener of an overlay that
/// closed, then, without a usable focus, any other move.
void test_focus_moves_of_the_engine() {
  using A = OverlayFocusAction;
  const NvOverlayItem a = item(10u, kModal), pop = item(30u, kLight);
  constexpr OverlayFocusStep keep{}, trap{A::Trap, 0u}, blur{A::Blur, 0u};
  const NvOverlayItem open_a[] = {a}, a_pop[] = {a, pop}, only_pop[] = {pop};
  const FocusTree tree;
  OverlayFocusRestore m;
  // An element asks for the focus: once, not again with the next frames.
  CHECK(sync(m, {}, 5u, 5u, tree, {1u, 3u}) == (OverlayFocusStep{A::Restore, 1u}));
  CHECK(sync(m, {}, 5u, 5u, tree, {1u, 3u}) == keep);
  CHECK(sync(m, {}, 0u, 0u, tree, {5u, 5u}) == (OverlayFocusStep{A::Restore, 5u}));
  // It has the focus already.
  CHECK(sync(m, {}, 5u, 5u, tree, {5u, 7u}) == keep);
  // People moved the focus on before the host saw the move, or the element is gone.
  CHECK(sync(m, {}, 5u, 5u, tree, {0u, 9u}) == keep && sync(m, {}, 5u, 5u, tree, {5u, 9u}) == keep);
  CHECK(sync(m, {}, 1u, 1u, FocusTree{5u}, {5u, 11u}) == keep);
  // The focused element went away: the engine names the next one, without one nothing keeps the focus.
  CHECK(sync(m, {}, 5u, 5u, FocusTree{5u}, {1u, 12u}) == (OverlayFocusStep{A::Restore, 1u}));
  CHECK(sync(m, {}, 5u, 5u, FocusTree{5u}, {0u, 14u}) == blur);
  // The engine does not know every focus (a field inside a web view): a usable one stays, unless an element asks.
  CHECK(sync(m, {}, 5u, 5u, tree, {1u, 16u}) == keep);
  CHECK(sync(m, {}, 5u, 5u, tree, {1u, 19u}) == (OverlayFocusStep{A::Restore, 1u}));
  // The same for a focused element that is disabled. Without a next one, its own control knows what to do.
  CHECK(sync(m, {}, 5u, 5u, FocusTree{0u, 5u}, {1u, 22u}) == (OverlayFocusStep{A::Restore, 1u}));
  CHECK(sync(m, {}, 5u, 5u, FocusTree{0u, 5u}, {0u, 24u}) == keep);
  CHECK(sync(m, {}, 5u, 5u, FocusTree{0u, 1u}, {1u, 27u}) == keep);  // One that is disabled gets none, even if it asks.
  // A menu closes: its opener gets the focus back, unless an element asked for it in the same frame.
  m.clear();
  CHECK(sync(m, only_pop, 5u, 31u) == keep);
  CHECK(sync(m, {}, 31u, 31u, tree, {1u, 2u}) == (OverlayFocusStep{A::Restore, 5u}));
  CHECK(sync(m, only_pop, 5u, 31u, tree, {1u, 2u}) == keep);
  CHECK(sync(m, {}, 31u, 31u, tree, {1u, 5u}) == (OverlayFocusStep{A::Restore, 1u}));
  // Its opener is disabled by now: the engine names the next one. Without one, nothing keeps the focus.
  CHECK(sync(m, only_pop, 5u, 31u, tree, {0u, 5u}) == keep);
  CHECK(sync(m, {}, 31u, 31u, FocusTree{0u, 5u}, {1u, 8u}) == (OverlayFocusStep{A::Restore, 1u}));
  CHECK(sync(m, only_pop, 5u, 31u, tree, {0u, 8u}) == keep);
  CHECK(sync(m, {}, 31u, 31u, FocusTree{0u, 5u}, {0u, 8u}) == blur);
  // A modal opens: the engine names its first element (`autofocus` included). Elements outside of it get nothing.
  m.clear();
  CHECK(sync(m, open_a, 5u, 5u, tree, {11u, 2u}) == (OverlayFocusStep{A::Restore, 11u}) && m.opener() == 5u);
  CHECK(sync(m, open_a, 11u, 11u, tree, {5u, 5u}) == keep);
  CHECK(sync(m, a_pop, 11u, 11u, tree, {31u, 7u}) == (OverlayFocusStep{A::Restore, 31u}));
  // Without a move, a modal takes the focus as before.
  m.clear();
  CHECK(sync(m, open_a, 5u, 5u, tree, {0u, 2u}) == trap);
  // A modal in which nothing takes the focus asks for it once: the window is left alone then.
  CHECK(sync(m, open_a, 0u, 0u, tree, {0u, 2u}) == keep && sync(m, open_a, 0u, 5u, tree, {0u, 2u}) == trap);
  // A new surface starts to count again, and so does a new scene. Its elements are not those of the last one.
  m.clear();
  CHECK(sync(m, {}, 5u, 5u, tree, {1u, 3u, 1u}) == (OverlayFocusStep{A::Restore, 1u}));
  CHECK(sync(m, {}, 5u, 5u, tree, {1u, 3u, 1u}) == keep);
  CHECK(sync(m, {}, 5u, 5u, tree, {1u, 3u, 2u}) == (OverlayFocusStep{A::Restore, 1u}));
  CHECK(sync(m, open_a, 5u, 11u, tree, {0u, 3u, 2u}) == keep && m.opener() == 5u);
  CHECK(sync(m, {}, 11u, 11u, tree, {0u, 0u, 3u}) == keep && m.opener() == 0u);
  // The first scene of a surface is not another one: what opened before it was settled keeps its opener.
  m.clear();
  CHECK(sync(m, open_a, 5u, 11u, tree, {0u, 0u, 7u}) == keep && m.opener() == 5u);
}

/// A focus callback that syncs another frame: the outermost settle takes that one up, a bounded number of times, and
/// touches nothing once the host is gone.
void test_nested_settles() {
  OverlayFocusRestore m;
  std::vector<int> steps;
  m.outermost([&] {
    steps.push_back(static_cast<int>(steps.size()));
    CHECK(!m.synced_again());
    if (steps.size() == 1u) {
      m.outermost([&] { steps.push_back(-1); return true; });
      CHECK(m.synced_again());
    }
    return true;
  });
  CHECK((steps == std::vector<int>{0, 1}));
  steps.clear();
  m.outermost([&] {
    steps.push_back(0);
    m.outermost([] { return true; });
    return true;
  });
  CHECK(steps.size() == 8u);
  steps.clear();
  m.outermost([&] { steps.push_back(0); return true; });
  CHECK(steps.size() == 1u);

  auto host = std::make_unique<OverlayFocusRestore>();
  host->outermost([&] { host.reset(); return false; });
  CHECK(host == nullptr);
}

void test_modal_focus_restore() {
  using A = OverlayFocusAction;
  const NvOverlayItem a = item(10u, kModal), b = item(20u, kModal), c = item(40u, kModal), pop = item(30u, kLight);
  constexpr OverlayFocusStep keep{}, trap{A::Trap, 0u}, blur{A::Blur, 0u};
  const NvOverlayItem open_a[] = {a}, nested[] = {a, b}, a_pop[] = {a, pop}, open_c[] = {c}, only_pop[] = {pop};
  // Active layer: everything without a modal; the topmost modal and overlays above it with one.
  CHECK(policy(only_pop).in_active_layer(5u, FocusTree{}));
  CHECK(policy(a_pop).in_active_layer(31u, FocusTree{}) && policy(a_pop).in_active_layer(11u, FocusTree{}));
  CHECK(!policy(a_pop).in_active_layer(5u, FocusTree{}) && !policy(a_pop).in_active_layer(0u, FocusTree{}));
  CHECK(!policy(nested).in_active_layer(11u, FocusTree{}) && policy(nested).in_active_layer(21u, FocusTree{}));
  // The close request is owned (consumed) only with an owner and only for close-request keys.
  const NvOverlayItem esc[] = {item(10u, kModal | kEsc)};
  CHECK(policy(esc, 10u).owns_close_request("Escape") && policy(esc, 10u).owns_close_request("GoBack"));
  CHECK(!policy(esc, 10u).owns_close_request("Enter") && !policy(open_a).owns_close_request("Escape"));
  CHECK(!policy({}).owns_close_request("Escape"));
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
  CHECK(m.opener() == 5u && m.settle(policy(open_a), 11u, FocusTree{}, {}) == keep);
  // One that closes and opens again before the settle is still the same: its opener is not an element inside of it.
  m.update(policy({}), 11u);
  m.update(policy(open_a), 11u);
  CHECK(m.opener() == 5u && m.settle(policy(open_a), 11u, FocusTree{}, {}) == keep);
  CHECK(sync(m, {}, 11u, 11u) == (OverlayFocusStep{A::Restore, 5u}));
  // The opener in the modal that stays is disabled: that modal takes the focus.
  CHECK(sync(m, open_a, 5u, 11u) == keep && sync(m, nested, 11u, 21u) == keep);
  CHECK(sync(m, open_a, 21u, 21u, FocusTree{0u, 11u}) == trap);
  // A removed focused node with no modal is blurred.
  m.clear();
  CHECK(sync(m, {}, 5u, 5u, FocusTree{5u}) == blur);
  // Programmatic blur (`NV_FOCUS_MOVES_BLUR`) blurs only when the host still focuses `move.node`.
  m.clear();
  CHECK(m.settle(policy({}), 5u, FocusTree{}, FocusMove{5u, 3u | NV_FOCUS_MOVES_BLUR, 1u}) == blur);
  CHECK(m.settle(policy({}), 5u, FocusTree{}, FocusMove{5u, 3u | NV_FOCUS_MOVES_BLUR, 1u}) == keep);
  CHECK(m.settle(policy({}), 6u, FocusTree{}, FocusMove{5u, 5u | NV_FOCUS_MOVES_BLUR, 1u}) == keep);
  CHECK(m.settle(policy({}), 0u, FocusTree{}, FocusMove{5u, 7u | NV_FOCUS_MOVES_BLUR, 1u}) == keep);
}

void test_same_overlay_compares_every_field() {
  const NvOverlayItem base{10u, 1.0f, 2.0f, 30.0f, 40.0f, NV_OVERLAY_FLAG_LIGHT_DISMISS, NV_OVERLAY_LAYER_POPOVER, 0u,
                           0x80112233u, 5u};
  CHECK(same_overlay(base, base));
  auto diff = [&](auto mutate) {
    NvOverlayItem copy = base;
    mutate(copy);
    return !same_overlay(base, copy);
  };
  CHECK(diff([](NvOverlayItem& o) { o.node_id = 11u; }));
  CHECK(diff([](NvOverlayItem& o) { o.x = 2.0f; }));
  CHECK(diff([](NvOverlayItem& o) { o.y = 3.0f; }));
  CHECK(diff([](NvOverlayItem& o) { o.width = 31.0f; }));
  CHECK(diff([](NvOverlayItem& o) { o.height = 41.0f; }));
  CHECK(diff([](NvOverlayItem& o) { o.flags = NV_OVERLAY_FLAG_MODAL; }));
  CHECK(diff([](NvOverlayItem& o) { o.layer = NV_OVERLAY_LAYER_MODAL; }));
  CHECK(diff([](NvOverlayItem& o) { o.placement = 5u; }));
  CHECK(diff([](NvOverlayItem& o) { o.backdrop_color = 0xFF000000u; }));
  CHECK(diff([](NvOverlayItem& o) { o.anchor_node_id = 6u; }));
  CHECK(diff([](NvOverlayItem& o) { o.anchor_node_id = 0u; }));
}

}  // namespace

int main() {
  test_scene_reader_overlays();
  test_topmost_tables();
  test_conformance_vectors();
  test_modal_focus_restore();
  test_focus_moves_of_the_engine();
  test_nested_settles();
  test_same_overlay_compares_every_field();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_top_layer_policy_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_top_layer_policy_test: ok\n");
  return 0;
}
