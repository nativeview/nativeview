// C++20 live suite (links `libnve_runtime`): `Nve2FrameBuilder` frames declaring the generated
// core tables, decoded by the runtime and read back through `SceneReader` + the generated
// field specs; zero-copy `resource_payload`; and the same keyframe replayed into a cold surface.
#include <algorithm>
#include <array>
#include <cstdint>
#include <cstdio>
#include <string_view>
#include <vector>

#include "check.h"
#include "nve/host/core_resources.hpp"
#include "nve/host/nve2_builder.hpp"
#include "nve/host/runtime_session.hpp"

using nve::host::Key64;
using nve::host::Nve2FrameBuilder;
using nve::host::RuntimeSession;
using nve::host::set_field;

namespace {

std::vector<uint8_t> sample_aria_relations() {
  return nve::host::encode_aria_relations(nve::host::AriaRelations{"panel-1", {}, {}, {}});
}

/// ROOT(1) -> [card(2): visual bg + text "Hi", region(3): a11y relations resource 7].
std::vector<uint8_t> build_scene() {
  const uint8_t visual = Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_VISUAL_KEY});
  const uint8_t text = Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_TEXT_KEY});
  const uint8_t a11y = Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_ACCESSIBILITY_KEY});
  const uint8_t layout = Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_LAYOUT_KEY});
  CHECK(visual != 0xFFu && text != 0xFFu && a11y != 0xFFu && layout != 0xFFu);

  Nve2FrameBuilder b;
  b.declare_core_tables().create_nodes({1u, 2u, 3u});
  const std::vector<uint8_t> rel = sample_aria_relations();
  b.define_resource(7u, nve::host::kAriaRelationsKind, rel);

  std::array<uint32_t, NVE_TABLE_LAYOUT_WORDS> lay{};
  std::copy(std::begin(NVE_TABLE_LAYOUT_DEFAULTS), std::end(NVE_TABLE_LAYOUT_DEFAULTS), lay.begin());
  const uint32_t lay_mask = set_field(lay, NVE_TABLE_LAYOUT_WIDTH, 0x42C80000u) |  // 100pt (tag 0)
                            set_field(lay, NVE_TABLE_LAYOUT_HEIGHT, 0x42480000u);   // 50pt
  b.patch(layout, 3u, lay_mask, lay);

  std::array<uint32_t, NVE_TABLE_VISUAL_WORDS> vis{};
  std::copy(std::begin(NVE_TABLE_VISUAL_DEFAULTS), std::end(NVE_TABLE_VISUAL_DEFAULTS), vis.begin());
  const uint32_t vis_mask = set_field(vis, NVE_TABLE_VISUAL_BACKGROUND, 0xFF0000FFu) | set_field(vis, NVE_TABLE_VISUAL_BORDER_RADIUS, 0x41000000u);
  b.patch(visual, 2u, vis_mask, vis);
  b.set_string(text, 2u, NVE_TABLE_TEXT_TEXT.word, "Hi");

  std::array<uint32_t, NVE_TABLE_ACCESSIBILITY_WORDS> acc{};
  std::copy(std::begin(NVE_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NVE_TABLE_ACCESSIBILITY_DEFAULTS), acc.begin());
  const uint32_t acc_mask = set_field(acc, NVE_TABLE_ACCESSIBILITY_RELATIONS, 7u) |
                            set_field(acc, NVE_TABLE_ACCESSIBILITY_ROLE, NVE_ARIA_ROLE_REGION);
  b.patch(a11y, 3u, acc_mask, acc);
  b.set_children(1u, {2u, 3u});
  return b.finish();
}

void check_scene(const RuntimeSession& s) {
  auto guard = s.acquire_scene();
  CHECK(guard.has_value());
  if (!guard) return;
  const auto& scene = guard->reader();
  CHECK(scene.is_live(2u) && scene.is_live(3u));
  const auto vis = scene.find_table(Key64{NVE_TABLE_VISUAL_KEY});
  const auto text = scene.find_table(Key64{NVE_TABLE_TEXT_KEY});
  const auto a11y = scene.find_table(Key64{NVE_TABLE_ACCESSIBILITY_KEY});
  CHECK(vis.has_value() && text.has_value() && a11y.has_value());
  if (!vis || !text || !a11y) return;
  CHECK(vis->color(2u, NVE_TABLE_VISUAL_BACKGROUND).has_value());
  CHECK(vis->color(2u, NVE_TABLE_VISUAL_BACKGROUND)->packed == 0xFF0000FFu);
  CHECK(vis->f32(2u, NVE_TABLE_VISUAL_BORDER_RADIUS) == 8.0f);
  CHECK(vis->f32(2u, NVE_TABLE_VISUAL_OPACITY) == 1.0f);  // unpatched words keep their defaults
  // Dense rows exist for every slot, but only nodes whose `table_set` holds the table own one:
  // ROOT has no `nve.visual`, so hosts must gate dense reads on `has_table`.
  CHECK(!scene.has_table(1u, static_cast<uint8_t>(vis->slot())) && scene.has_table(2u, static_cast<uint8_t>(vis->slot())));
  const auto text_row = text->row_of(2u | (uint32_t{scene.row(2u)->generation} << 24u));
  CHECK(text_row.has_value());
  if (text_row) {
    const auto span = text->str(*text_row, NVE_TABLE_TEXT_TEXT);
    CHECK(span.has_value() && scene.text(span->offset, span->len) == "Hi");
  }
  const auto a11y_row = a11y->row_of(3u | (uint32_t{scene.row(3u)->generation} << 24u));
  CHECK(a11y_row.has_value());
  if (a11y_row) {
    CHECK(a11y->u32(*a11y_row, NVE_TABLE_ACCESSIBILITY_RELATIONS) == 7u);
    CHECK(a11y->enum_value(*a11y_row, NVE_TABLE_ACCESSIBILITY_ROLE) == std::optional<uint32_t>(NVE_ARIA_ROLE_REGION));
  }
  const NveLayoutRect* r = scene.rect(3u);
  CHECK(r != nullptr && r->width == 100.0f && r->height == 50.0f);

  // Resources borrow from the scene guard: canonical bytes + kind; stale / unknown ids miss.
  NveRuntimeStatus st = NVE_RUNTIME_OK;
  const auto res = guard->resource(7u, &st);
  CHECK(st == NVE_RUNTIME_OK && res.has_value());
  if (res) {
    CHECK(res->kind == nve::host::kAriaRelationsKind);
    const std::vector<uint8_t> want = sample_aria_relations();
    CHECK(std::equal(res->bytes.begin(), res->bytes.end(), want.begin(), want.end()));
  }
  CHECK(!guard->resource(8u, &st).has_value() && st == NVE_RUNTIME_NOT_FOUND);
}

}  // namespace

int main() {
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  auto live = RuntimeSession::create(api, RuntimeSession::default_config(1u, 320.0f, 240.0f, 2.0f));
  CHECK(live.has_value());
  if (!live) return g_failures;

  const std::vector<uint8_t> frame = build_scene();
  CHECK(live->submit_nve2(frame) == NVE_RUNTIME_OK);
  bool changed = false;
  CHECK(live->tick(0.0f, &changed) == NVE_RUNTIME_OK);
  check_scene(*live);

  // A truncated frame is refused whole: the published scene is unchanged.
  std::vector<uint8_t> truncated = frame;
  truncated.resize(truncated.size() - 4u);
  CHECK(live->submit_nve2(truncated) != NVE_RUNTIME_OK);
  check_scene(*live);

  auto cold = RuntimeSession::create(api, RuntimeSession::default_config(2u, 320.0f, 240.0f, 2.0f));
  CHECK(cold.has_value());
  if (cold) {
    CHECK(cold->submit_nve2(frame) == NVE_RUNTIME_OK);
    CHECK(cold->tick(0.0f, &changed) == NVE_RUNTIME_OK);
    check_scene(*cold);
  }
  std::printf("nve_host_runtime_scene_builder: %s\n", g_failures == 0 ? "ok" : "FAILED");
  return g_failures;
}