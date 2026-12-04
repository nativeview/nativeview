#import <AppKit/AppKit.h>
#import "NveAppleCamera.h"

#include <nve/camera/nve_camera_tables.generated.h>
#include <nve/host/table_word.h>

#include <array>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#define NVE_CHECK(expr)                                                           \
  do {                                                                            \
    if (!(expr)) {                                                                \
      std::fprintf(stderr, "NVE_CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, \
                   #expr);                                                        \
      std::abort();                                                               \
    }                                                                             \
  } while (false)

namespace {

void write_field_bits(uint32_t *words, size_t count, NveFieldSpec f, uint32_t val) {
  NVE_CHECK(f.word < count);
  const uint32_t mask = f.bits >= 32u ? ~uint32_t{0} : ((uint32_t{1} << f.bits) - 1u) << f.shift;
  words[f.word] = (words[f.word] & ~mask) | ((val << f.shift) & mask);
}

struct SyntheticCameraScene {
  std::array<NveNodeRow, 3> rows{};
  std::array<NveLayoutRect, 3> rects{};
  std::array<uint32_t, NVE_TABLE_CAMERA_PREVIEW_WORDS> table_words{};
  std::array<uint32_t, 1> owners{2u};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NVE_ROW_INDEX_PAGE_LEN> page{};
  NveTableView table_view{};
  nve::host::SceneFactsTable facts{};
  NveSceneView raw{};

  nve::host::SceneReader open(uint32_t session_id,
                              uint32_t fit,
                              uint32_t mirror,
                              uint32_t orientation_lock,
                              uint32_t event_mask) {
    rows = {};
    rows[1].flags = NVE_NODE_ROW_FLAG_LIVE;
    rows[1].primary_slot = 0xFFu;
    rows[2].flags = NVE_NODE_ROW_FLAG_LIVE;
    rows[2].parent = 1u;
    rows[2].table_set[0] = 1u;
    rows[2].primary_slot = 0u;

    std::memcpy(table_words.data(), NVE_TABLE_CAMERA_PREVIEW_DEFAULTS, sizeof(table_words));
    table_words[NVE_TABLE_CAMERA_PREVIEW_EVENTS_WORD] = event_mask;
    write_field_bits(table_words.data(), table_words.size(), NVE_TABLE_CAMERA_PREVIEW_SESSION_ID, session_id);
    write_field_bits(table_words.data(), table_words.size(), NVE_TABLE_CAMERA_PREVIEW_FIT, fit);
    write_field_bits(table_words.data(), table_words.size(), NVE_TABLE_CAMERA_PREVIEW_MIRROR, mirror);
    write_field_bits(table_words.data(), table_words.size(), NVE_TABLE_CAMERA_PREVIEW_ORIENTATION_LOCK,
                     orientation_lock);

    page.fill(0u);
    page[2u] = 1u;

    table_view = {};
    table_view.key_lo = static_cast<uint32_t>(NVE_TABLE_CAMERA_PREVIEW_KEY & 0xFFFFFFFFu);
    table_view.key_hi = static_cast<uint32_t>((NVE_TABLE_CAMERA_PREVIEW_KEY >> 32u) & 0xFFFFFFFFu);
    table_view.slot = 0u;
    table_view.words = NVE_TABLE_CAMERA_PREVIEW_WORDS;
    table_view.row_count = 1u;
    table_view.row_index_dir_len = 1u;
    table_view.row_index_page_count = 1u;
    table_view.rows = table_words.data();
    table_view.owners = owners.data();
    table_view.row_index_dir = dir.data();
    table_view.row_index_pages = page.data();

    raw = {};
    raw.schema_hash = NVE_RUNTIME_SCHEMA_HASH;
    raw.frame_id = 1u;
    raw.scene_epoch = 1u;
    raw.node_capacity = static_cast<uint32_t>(rows.size());
    raw.table_count = 1u;
    raw.rows = rows.data();
    raw.rects = rects.data();
    raw.tables = &table_view;
    facts.top_layer_states.assign(rows.size(), 0u);
    facts.bind(raw);

    nve::host::SceneError err = nve::host::SceneError::NullView;
    auto reader =
        nve::host::SceneReader::open(&raw, nve::host::Key64{NVE_RUNTIME_SCHEMA_HASH}, &err);
    if (!reader.has_value() || err != nve::host::SceneError::None) {
      std::fprintf(stderr, "SceneReader::open failed with SceneError=%u\n", static_cast<unsigned>(err));
      std::abort();
    }
    return *reader;
  }
};

}  // namespace

int main() {
  @autoreleasepool {
    using nve::apple::CameraPreviewError;

    static_assert(NVE_TABLE_CAMERA_PREVIEW_WORDS == 3u, "slim 3-word CameraPreviewTable");
    static_assert(NVE_TABLE_CAMERA_PREVIEW_STR_WORDS == 0u, "zero strings in CameraPreviewTable");

    // 1. Invalid enum validation on bound table row.
    SyntheticCameraScene synth;
    {
      const auto scene = synth.open(1u, 3u, 0u, 0u, 0u);
      nve::host::BoundTable bt;
      bt.bind(scene, NVE_TABLE_CAMERA_PREVIEW_DESC);
      nve::apple::CameraPreviewProps props{};
      NVE_CHECK(nve::apple::extract_camera_preview_props(bt.at(2u), props) == CameraPreviewError::InvalidEnum);
    }
    {
      const auto scene = synth.open(1u, 0u, 3u, 0u, 0u);
      nve::host::BoundTable bt;
      bt.bind(scene, NVE_TABLE_CAMERA_PREVIEW_DESC);
      nve::apple::CameraPreviewProps props{};
      NVE_CHECK(nve::apple::extract_camera_preview_props(bt.at(2u), props) == CameraPreviewError::InvalidEnum);
    }
    {
      const auto scene = synth.open(1u, 0u, 0u, 5u, 0u);
      nve::host::BoundTable bt;
      bt.bind(scene, NVE_TABLE_CAMERA_PREVIEW_DESC);
      nve::apple::CameraPreviewProps props{};
      NVE_CHECK(nve::apple::extract_camera_preview_props(bt.at(2u), props) == CameraPreviewError::InvalidEnum);
    }

    // 2. NativeViewComponent lifecycle and slim presentation view updates.
    auto plugin = nve::apple::make_camera_table_plugin();
    NVE_CHECK(plugin->table_key() == NVE_TABLE_CAMERA_PREVIEW_KEY);

    const auto scene = synth.open(42u,
                                  NVE_CAMERA_RESIZE_MODE_CONTAIN,
                                  NVE_CAMERA_MIRROR_MODE_ALWAYS,
                                  NVE_CAMERA_ORIENTATION_LOCK_LANDSCAPE_LEFT,
                                  NVE_CAMERA_PREVIEW_EVENT_SET_READY | NVE_CAMERA_PREVIEW_EVENT_SET_ERROR);
    plugin->bind(scene);

    nve::apple::TablePluginContext ctx{&scene, nullptr, nullptr, nil, nil, 2u, 2u};
    NSView *rawView = plugin->create_view(ctx);
    NVE_CHECK([rawView isKindOfClass:[NveAppleCameraPreviewView class]]);
    NveAppleCameraPreviewView *camView = (NveAppleCameraPreviewView *)rawView;
    plugin->update_view(camView, ctx);

    NVE_CHECK(camView.nveSessionId == 42u);
    NVE_CHECK(camView.nveFit == nve::apple::CameraResizeMode::Contain);
    NVE_CHECK(camView.nveMirror == nve::apple::CameraMirrorMode::Always);
    NVE_CHECK(camView.nveOrientationLock == nve::apple::CameraOrientationLock::LandscapeLeft);
    NVE_CHECK(camView.nveEventMask ==
              (NVE_CAMERA_PREVIEW_EVENT_SET_READY | NVE_CAMERA_PREVIEW_EVENT_SET_ERROR));
    NVE_CHECK(camView.nveUpdateCount == 1u);

    plugin->destroy_view(camView, 2u);
    NVE_CHECK(camView.nveSessionId == 0u);
    NVE_CHECK(camView.nveEventMask == 0u);

    // 3. Regression: releasing an attached NveAppleCameraPreviewView without stopAndCleanup
    // must detach via CALayer without retaining `self` inside `-dealloc` (zero ARC resurrection),
    // and switching to an invalid session must reset attachment state so reverting re-attaches.
    NveCameraAppleCore *core = nve_camera_apple_core_create();
    NVE_CHECK(core != nullptr);
    const NveSurfaceToken surf{1u, 1u};
    const uint32_t sid = nve_camera_apple_core_insert_headless_session(core, surf);
    NVE_CHECK(sid != 0u);
    auto livePlugin = nve::apple::make_camera_table_plugin(core);
    @autoreleasepool {
      const auto sLive = synth.open(sid, NVE_CAMERA_RESIZE_MODE_COVER, 0u, 0u, 0u);
      livePlugin->bind(sLive);
      nve::apple::TablePluginContext liveCtx{&sLive, nullptr, nullptr, nil, nil, 2u, 2u};
      NveAppleCameraPreviewView *v = (NveAppleCameraPreviewView *)livePlugin->create_view(liveCtx);
      livePlugin->update_view(v, liveCtx);
      NVE_CHECK(v.wantsLayer);
      // Switch to non-existent session, then back to valid session.
      const auto sBad = synth.open(999999u, NVE_CAMERA_RESIZE_MODE_COVER, 0u, 0u, 0u);
      livePlugin->bind(sBad);
      nve::apple::TablePluginContext badCtx{&sBad, nullptr, nullptr, nil, nil, 2u, 2u};
      livePlugin->update_view(v, badCtx);
      livePlugin->bind(sLive);
      livePlugin->update_view(v, liveCtx);
      // Drop `v` directly without calling stopAndCleanup or destroy_view.
    }
    nve_camera_apple_core_destroy(core);

    std::puts("nve_apple_camera_test: ALL PASSED");
  }
  return 0;
}
