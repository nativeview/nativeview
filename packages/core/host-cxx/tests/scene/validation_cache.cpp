// Exhaustive `SceneValidationCache` tests: steady-state cache hits, invalidation on every key
// dimension, hostile epoch == 0 UTF-8 rejection, and cache reset on rejected frames.
#include <cstdio>
#include <cstring>
#include <vector>

#include "../check.h"
#include "../scene_fixture.hpp"

namespace {

using namespace nv::host;
using nv::host::test_fixture::kSchema;
using nv::host::test_fixture::SceneFixture;

struct CachedFrame {
  SceneFixture base;
  std::vector<uint32_t> n2p{NV_PARAGRAPH_NONE, 0u, NV_PARAGRAPH_NONE};
  std::vector<NvParagraphSpan> spans;
  std::vector<NvTextRun> runs;
  std::vector<uint8_t> para_text{'h', 0xC3u, 0xA9u, ' ', 'o', 'k'};  // "hé ok" (6 bytes)

  CachedFrame() {
    NvParagraphSpan sp{};
    sp.owner_node_id = 1u;
    sp.text_off = 0u;
    sp.text_len = static_cast<uint32_t>(para_text.size());
    sp.run_off = 0u;
    sp.run_len = 1u;
    sp.max_lines = 0u;
    spans.push_back(sp);

    NvTextRun r{};
    r.text_off = 0u;
    r.text_len = static_cast<uint32_t>(para_text.size());
    r.node_id = 1u;
    r.font_size = 14.0f;
    r.font_weight = 400u;
    runs.push_back(r);
  }

  NvSceneView view(uint32_t scene_epoch = 1u, uint64_t text_epoch = 10u, uint64_t para_epoch = 20u) const {
    NvSceneView v = base.view();
    v.scene_epoch = scene_epoch;
    v.text_slab_epoch = text_epoch;
    v.paragraph_epoch = para_epoch;
    v.node_to_paragraph = n2p.data();
    v.paragraphs = spans.data();
    v.paragraph_count = static_cast<uint32_t>(spans.size());
    v.paragraph_runs = runs.data();
    v.paragraph_run_count = static_cast<uint32_t>(runs.size());
    v.paragraph_text = para_text.data();
    v.paragraph_text_len = static_cast<uint32_t>(para_text.size());
    return v;
  }
};

void test_steady_state_and_invalidation() {
  CachedFrame f;
  SceneValidationCache cache{};
  SceneError err = SceneError::None;

  // 1. Cold open: neither slab cached.
  NvSceneView v = f.view();
  CHECK(SceneReader::open(&v, kSchema, &err, &cache).has_value() && err == SceneError::None);
  CHECK(cache.valid && !cache.last_text_slab_cached && !cache.last_paragraph_cached);

  // 2. Steady-state re-open: both cached.
  CHECK(SceneReader::open(&v, kSchema, &err, &cache).has_value() && err == SceneError::None);
  CHECK(cache.valid && cache.last_text_slab_cached && cache.last_paragraph_cached);

  // 3. Text slab pointer change invalidates both text and paragraph.
  std::vector<uint8_t> text_copy(v.text_slab, v.text_slab + v.text_slab_len);
  NvSceneView v_text_ptr = v;
  v_text_ptr.text_slab = text_copy.data();
  CHECK(SceneReader::open(&v_text_ptr, kSchema, &err, &cache).has_value());
  CHECK(!cache.last_text_slab_cached && !cache.last_paragraph_cached);
  // Warm again on v_text_ptr.
  CHECK(SceneReader::open(&v_text_ptr, kSchema, &err, &cache).has_value());
  CHECK(cache.last_text_slab_cached && cache.last_paragraph_cached);

  // 4. Paragraph slab pointer change keeps text cached, invalidates paragraph.
  std::vector<uint8_t> para_copy = f.para_text;
  NvSceneView v_para_ptr = v_text_ptr;
  v_para_ptr.paragraph_text = para_copy.data();
  CHECK(SceneReader::open(&v_para_ptr, kSchema, &err, &cache).has_value());
  CHECK(cache.last_text_slab_cached && !cache.last_paragraph_cached);

  // 5. Text slab length change invalidates both.
  CHECK(SceneReader::open(&v, kSchema, &err, &cache).has_value());
  CHECK(SceneReader::open(&v, kSchema, &err, &cache).has_value());
  NvSceneView v_text_len = v;
  v_text_len.text_slab_len = 3u;  // "hé"
  CHECK(SceneReader::open(&v_text_len, kSchema, &err, &cache).has_value());
  CHECK(!cache.last_text_slab_cached && !cache.last_paragraph_cached);

  // 6. text_slab_epoch bump invalidates BOTH text and paragraph.
  CHECK(SceneReader::open(&v, kSchema, &err, &cache).has_value());
  CHECK(SceneReader::open(&v, kSchema, &err, &cache).has_value());
  CHECK(cache.last_text_slab_cached && cache.last_paragraph_cached);
  NvSceneView v_t_epoch = f.view(1u, 11u, 20u);
  CHECK(SceneReader::open(&v_t_epoch, kSchema, &err, &cache).has_value());
  CHECK(!cache.last_text_slab_cached && !cache.last_paragraph_cached);

  // 7. paragraph_epoch bump keeps text cached, re-validates paragraph.
  CHECK(SceneReader::open(&v_t_epoch, kSchema, &err, &cache).has_value());
  CHECK(cache.last_text_slab_cached && cache.last_paragraph_cached);
  NvSceneView v_p_epoch = f.view(1u, 11u, 21u);
  CHECK(SceneReader::open(&v_p_epoch, kSchema, &err, &cache).has_value());
  CHECK(cache.last_text_slab_cached && !cache.last_paragraph_cached);

  // 8. node_capacity change invalidates paragraph while keeping text cached.
  CHECK(SceneReader::open(&v_p_epoch, kSchema, &err, &cache).has_value());
  CHECK(cache.last_text_slab_cached && cache.last_paragraph_cached);
  CachedFrame f_cap;
  f_cap.base.node_rows.push_back(NvNodeRow{});
  f_cap.base.rects.push_back(NvLayoutRect{});
  f_cap.base.facts.top_layer_states.push_back(NV_TOP_LAYER_STATE_NONE);
  f_cap.base.facts.box_kinds.push_back(NV_BOX_KIND_BOX);
  f_cap.n2p.push_back(NV_PARAGRAPH_NONE);
  NvSceneView v_cap = f_cap.view(1u, 11u, 21u);
  v_cap.text_slab = v_p_epoch.text_slab;
  v_cap.text_slab_len = v_p_epoch.text_slab_len;
  v_cap.paragraphs = v_p_epoch.paragraphs;
  v_cap.paragraph_runs = v_p_epoch.paragraph_runs;
  v_cap.paragraph_text = v_p_epoch.paragraph_text;
  CHECK(SceneReader::open(&v_cap, kSchema, &err, &cache).has_value());
  CHECK(cache.last_text_slab_cached && !cache.last_paragraph_cached);

  // 9. scene_epoch change invalidates both.
  CHECK(SceneReader::open(&v, kSchema, &err, &cache).has_value());
  CHECK(SceneReader::open(&v, kSchema, &err, &cache).has_value());
  CHECK(cache.last_text_slab_cached && cache.last_paragraph_cached);
  NvSceneView v_s_epoch = f.view(2u, 10u, 20u);
  CHECK(SceneReader::open(&v_s_epoch, kSchema, &err, &cache).has_value());
  CHECK(!cache.last_text_slab_cached && !cache.last_paragraph_cached);
}

void test_hostile_zero_epoch_and_rejected_frame_reset() {
  CachedFrame f;
  SceneValidationCache cache{};
  SceneError err = SceneError::None;

  // Hostile invalid UTF-8 with epoch == 0 is rejected and never cached.
  const uint8_t bad_utf8[3]{0xFFu, 0xFEu, 0x80u};
  NvSceneView v_bad = f.view(1u, 0u, 0u);
  v_bad.text_slab = bad_utf8;
  v_bad.text_slab_len = sizeof(bad_utf8);
  CHECK(!SceneReader::open(&v_bad, kSchema, &err, &cache).has_value());
  CHECK(err == SceneError::InvalidUtf8);
  CHECK(!cache.valid && !cache.last_text_slab_cached && !cache.last_paragraph_cached);

  // Warm cache on valid frame.
  NvSceneView v_ok = f.view();
  CHECK(SceneReader::open(&v_ok, kSchema, &err, &cache).has_value());
  CHECK(SceneReader::open(&v_ok, kSchema, &err, &cache).has_value());
  CHECK(cache.valid && cache.last_text_slab_cached && cache.last_paragraph_cached);

  // Rejected frame resets cache so a subsequent frame with the prior cached key re-validates.
  NvSceneView v_bad_schema = v_ok;
  v_bad_schema.schema_hash ^= 1u;
  CHECK(!SceneReader::open(&v_bad_schema, kSchema, &err, &cache).has_value());
  CHECK(err == SceneError::SchemaMismatch);
  CHECK(!cache.valid);

  CHECK(SceneReader::open(&v_ok, kSchema, &err, &cache).has_value());
  CHECK(cache.valid && !cache.last_text_slab_cached && !cache.last_paragraph_cached);
}

}  // namespace

int main() {
  test_steady_state_and_invalidation();
  test_hostile_zero_epoch_and_rejected_frame_reset();
  if (g_failures != 0) {
    fprintf(stderr, "nv_host_validation_cache_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nv_host_validation_cache_test: ok\n");
  return 0;
}
