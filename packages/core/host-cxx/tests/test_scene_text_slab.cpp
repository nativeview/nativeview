// Live `libnve_runtime` regression: texts rewritten shorter in place (or into recycled spans) must
// keep the published `NveSceneView::text_slab` well-formed UTF-8, or `SceneReader::open` rejects
// every later scene (`SceneError::InvalidUtf8`) and hosts freeze on their last good frame.
#include <cstdio>
#include <string>
#include <vector>

#include "check.h"
#include "nve/host/testing/recorder.hpp"

namespace {

using namespace nve::host;
using Harness = testing::TreeHarness<testing::Recorder>;

/// Every scene the runtime publishes opens, and node 2 reads `text`.
void expect_scene(Harness& h, const std::string& text) {
  {
    SceneError error = SceneError::None;
    const auto guard = h.host->runtime().acquire_scene(nullptr, &error);
    CHECK(guard.has_value() && error == SceneError::None);
  }
  (void)h.sync();
  CHECK(h.rec.views[2u].text == text);
}

void test_shrinking_multibyte_texts_keep_the_scene_readable() {
  Harness h;
  CHECK(h.host != nullptr);
  if (!h.host) return;
  h.w.create(1u);
  h.w.create(2u);
  h.w.create(3u);
  h.w.set_children(1u, std::vector<uint32_t>{2u, 3u});
  // In place within one size class: "ab·" (61 62 C2 B7) -> "abc" used to leave a stray B7.
  // Then through recycled spans and class migrations of other multi-byte strings.
  const std::vector<std::pair<std::string, std::string>> steps{
      {"ab·", "x🚀yz"}, {"abc", "hello"}, {"€€€€€€", "é"}, {"日本語テキスト", "ab"}, {"a", "🚀🚀"}, {"", "·"}};
  for (const auto& [text, other] : steps) {
    CHECK(h.w.set_str(2u, NVE_TABLE_TEXT_DESC, NVE_TABLE_TEXT_TEXT, text));
    CHECK(h.w.set_str(3u, NVE_TABLE_TEXT_DESC, NVE_TABLE_TEXT_TEXT, other));
    CHECK(h.submit());
    expect_scene(h, text);
  }
}

}  // namespace

int main() {
  test_shrinking_multibyte_texts_keep_the_scene_readable();
  if (g_failures != 0) {
    fprintf(stderr, "nve_host_scene_text_slab_test: %d failure(s)\n", g_failures);
    return 1;
  }
  printf("nve_host_scene_text_slab_test: ok\n");
  return 0;
}
