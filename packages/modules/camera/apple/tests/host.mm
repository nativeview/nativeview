#import <AppKit/AppKit.h>
#import <nv/camera/apple/plugin.h>

#include <nv/camera/nv_camera_tables.generated.h>
#include <nv/host/table_word.h>

#include <array>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#define NV_CHECK(expr)                                                           \
  do {                                                                            \
    if (!(expr)) {                                                                \
      std::fprintf(stderr, "NV_CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, \
                   #expr);                                                        \
      std::abort();                                                               \
    }                                                                             \
  } while (false)

namespace {

void write_field_bits(uint32_t *words, size_t count, NvFieldSpec f, uint32_t val) {
  NV_CHECK(f.word < count);
  const uint32_t mask = f.bits >= 32u ? ~uint32_t{0} : ((uint32_t{1} << f.bits) - 1u) << f.shift;
  words[f.word] = (words[f.word] & ~mask) | ((val << f.shift) & mask);
}

struct SyntheticCameraScene {
  std::array<NvNodeRow, 3> rows{};
  std::array<NvLayoutRect, 3> rects{};
  std::array<uint32_t, NV_TABLE_CAMERA_PREVIEW_WORDS> table_words{};
  std::array<uint32_t, 1> owners{2u};
  std::array<uint32_t, 1> dir{0u};
  std::array<uint32_t, NV_ROW_INDEX_PAGE_LEN> page{};
  NvTableView table_view{};
  nv::host::SceneFactsTable facts{};
  NvSceneView raw{};

  nv::host::SceneReader open(uint32_t session_id,
                              uint32_t fit,
                              uint32_t mirror,
                              uint32_t orientation_lock,
                              uint32_t event_mask) {
    rows = {};
    rows[1].flags = NV_NODE_ROW_FLAG_LIVE;
    rows[1].primary_slot = 0xFFu;
    rows[2].flags = NV_NODE_ROW_FLAG_LIVE;
    rows[2].parent = 1u;
    rows[2].table_set[0] = 1u;
    rows[2].primary_slot = 0u;

    std::memcpy(table_words.data(), NV_TABLE_CAMERA_PREVIEW_DEFAULTS, sizeof(table_words));
    table_words[NV_TABLE_CAMERA_PREVIEW_EVENTS_WORD] = event_mask;
    write_field_bits(table_words.data(), table_words.size(), NV_TABLE_CAMERA_PREVIEW_SESSION_ID, session_id);
    write_field_bits(table_words.data(), table_words.size(), NV_TABLE_CAMERA_PREVIEW_FIT, fit);
    write_field_bits(table_words.data(), table_words.size(), NV_TABLE_CAMERA_PREVIEW_MIRROR, mirror);
    write_field_bits(table_words.data(), table_words.size(), NV_TABLE_CAMERA_PREVIEW_ORIENTATION_LOCK,
                     orientation_lock);

    page.fill(0u);
    page[2u] = 1u;

    table_view = {};
    table_view.key_lo = static_cast<uint32_t>(NV_TABLE_CAMERA_PREVIEW_KEY & 0xFFFFFFFFu);
    table_view.key_hi = static_cast<uint32_t>((NV_TABLE_CAMERA_PREVIEW_KEY >> 32u) & 0xFFFFFFFFu);
    table_view.slot = 0u;
    table_view.words = NV_TABLE_CAMERA_PREVIEW_WORDS;
    table_view.row_count = 1u;
    table_view.row_index_dir_len = 1u;
    table_view.row_index_page_count = 1u;
    table_view.rows = table_words.data();
    table_view.owners = owners.data();
    table_view.row_index_dir = dir.data();
    table_view.row_index_pages = page.data();

    raw = {};
    raw.schema_hash = NV_RUNTIME_SCHEMA_HASH;
    raw.frame_id = 1u;
    raw.scene_epoch = 1u;
    raw.node_capacity = static_cast<uint32_t>(rows.size());
    raw.table_count = 1u;
    raw.rows = rows.data();
    raw.rects = rects.data();
    raw.tables = &table_view;
    facts.top_layer_states.assign(rows.size(), 0u);
    facts.bind(raw);

    nv::host::SceneError err = nv::host::SceneError::NullView;
    auto reader =
        nv::host::SceneReader::open(&raw, nv::host::Key64{NV_RUNTIME_SCHEMA_HASH}, &err);
    if (!reader.has_value() || err != nv::host::SceneError::None) {
      std::fprintf(stderr, "SceneReader::open failed with SceneError=%u\n", static_cast<unsigned>(err));
      std::abort();
    }
    return *reader;
  }
};

}  // namespace

int main() {
  @autoreleasepool {
    using nv::apple::CameraPreviewError;

    static_assert(NV_TABLE_CAMERA_PREVIEW_WORDS == 9u, "9-word CameraPreviewTable with framing");
    static_assert(NV_TABLE_CAMERA_PREVIEW_STR_WORDS == 0u, "zero strings in CameraPreviewTable");

    // 1. Enum validation on bound table row (0..=4 valid; 5+ invalid).
    SyntheticCameraScene synth;
    {
      const auto scene = synth.open(1u, 5u, 0u, 0u, 0u);
      nv::host::BoundTable bt;
      bt.bind(scene, NV_TABLE_CAMERA_PREVIEW_DESC);
      nv::apple::CameraPreviewProps props{};
      NV_CHECK(nv::apple::extract_camera_preview_props(bt.at(2u), props) == CameraPreviewError::InvalidEnum);
    }
    for (uint32_t valid_fit : {NV_CAMERA_RESIZE_MODE_NONE, NV_CAMERA_RESIZE_MODE_SCALE_DOWN}) {
      const auto scene = synth.open(1u, valid_fit, 0u, 0u, 0u);
      nv::host::BoundTable bt;
      bt.bind(scene, NV_TABLE_CAMERA_PREVIEW_DESC);
      nv::apple::CameraPreviewProps props{};
      NV_CHECK(nv::apple::extract_camera_preview_props(bt.at(2u), props) == CameraPreviewError::Ok);
      NV_CHECK(static_cast<uint32_t>(props.fit) == valid_fit);
    }
    {
      const auto scene = synth.open(1u, 0u, 3u, 0u, 0u);
      nv::host::BoundTable bt;
      bt.bind(scene, NV_TABLE_CAMERA_PREVIEW_DESC);
      nv::apple::CameraPreviewProps props{};
      NV_CHECK(nv::apple::extract_camera_preview_props(bt.at(2u), props) == CameraPreviewError::InvalidEnum);
    }
    {
      const auto scene = synth.open(1u, 0u, 0u, 5u, 0u);
      nv::host::BoundTable bt;
      bt.bind(scene, NV_TABLE_CAMERA_PREVIEW_DESC);
      nv::apple::CameraPreviewProps props{};
      NV_CHECK(nv::apple::extract_camera_preview_props(bt.at(2u), props) == CameraPreviewError::InvalidEnum);
    }

    // 2. NativeViewComponent lifecycle and slim presentation view updates.
    auto plugin = nv::apple::make_camera_table_plugin();
    NV_CHECK(plugin->table_key() == NV_TABLE_CAMERA_PREVIEW_KEY);

    const auto scene = synth.open(42u,
                                  NV_CAMERA_RESIZE_MODE_CONTAIN,
                                  NV_CAMERA_MIRROR_MODE_ALWAYS,
                                  NV_CAMERA_ORIENTATION_LOCK_LANDSCAPE_LEFT,
                                  NV_CAMERA_PREVIEW_EVENT_SET_READY | NV_CAMERA_PREVIEW_EVENT_SET_ERROR);
    plugin->bind(scene);

    nv::apple::TablePluginContext ctx{&scene, nullptr, nullptr, nil, nil, 2u, 2u};
    NSView *rawView = plugin->create_view(ctx);
    NV_CHECK([rawView isKindOfClass:[NvAppleCameraPreviewView class]]);
    NvAppleCameraPreviewView *camView = (NvAppleCameraPreviewView *)rawView;
    plugin->update_view(camView, ctx);

    NV_CHECK(camView.nvSessionId == 42u);
    NV_CHECK(camView.nvFit == nv::apple::CameraResizeMode::Contain);
    NV_CHECK(camView.nvMirror == nv::apple::CameraMirrorMode::Always);
    NV_CHECK(camView.nvOrientationLock == nv::apple::CameraOrientationLock::LandscapeLeft);
    NV_CHECK(camView.nvEventMask ==
              (NV_CAMERA_PREVIEW_EVENT_SET_READY | NV_CAMERA_PREVIEW_EVENT_SET_ERROR));
    NV_CHECK(camView.nvUpdateCount == 1u);

    plugin->destroy_view(camView, 2u);
    NV_CHECK(camView.nvSessionId == 0u);
    NV_CHECK(camView.nvEventMask == 0u);

    // 3. Regression: releasing an attached NvAppleCameraPreviewView without stopAndCleanup
    // must detach via CALayer without retaining `self` inside `-dealloc` (zero ARC resurrection),
    // and switching to an invalid session must reset attachment state so reverting re-attaches.
    NativeViewCameraAppleCore *core = nv_camera_apple_core_create();
    NV_CHECK(core != nullptr);
    const NvSurfaceToken surf{1u, 1u};
    const uint32_t sid = nv_camera_apple_core_insert_headless_session(core, surf);
    NV_CHECK(sid != 0u);
    auto livePlugin = nv::apple::make_camera_table_plugin(core);
    @autoreleasepool {
      const auto sLive = synth.open(sid, NV_CAMERA_RESIZE_MODE_COVER, 0u, 0u, 0u);
      livePlugin->bind(sLive);
      nv::apple::TablePluginContext liveCtx{&sLive, nullptr, nullptr, nil, nil, 2u, 2u};
      NvAppleCameraPreviewView *v = (NvAppleCameraPreviewView *)livePlugin->create_view(liveCtx);
      livePlugin->update_view(v, liveCtx);
      NV_CHECK(v.wantsLayer);
      // Switch to non-existent session, then back to valid session.
      const auto sBad = synth.open(999999u, NV_CAMERA_RESIZE_MODE_COVER, 0u, 0u, 0u);
      livePlugin->bind(sBad);
      nv::apple::TablePluginContext badCtx{&sBad, nullptr, nullptr, nil, nil, 2u, 2u};
      livePlugin->update_view(v, badCtx);
      livePlugin->bind(sLive);
      livePlugin->update_view(v, liveCtx);
      // Drop `v` directly without calling stopAndCleanup or destroy_view.
    }
    nv_camera_apple_core_destroy(core);

    std::puts("nv_apple_camera_test: ALL PASSED");
  }
  return 0;
}
