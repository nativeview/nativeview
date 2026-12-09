// Live Qt 6 offscreen tests for `QtGpuSurfacePaintComponent` (`CpuRgba`, `CpuBgra`, aspect-fit,
// and macOS `IOSurfaceLock` zero-copy readback via `OwnedFrame::map_cpu_readonly()`).
#include <nv/gpu_canvas/frame_store.hpp>
#include <nv/gpu_canvas/host.hpp>
#include <nv/gpu_canvas/nv_gpu_canvas_tables.generated.h>
#include <nv/gpu_canvas/qt/component.hpp>

#include "../../cxx/tests/test_iosurface_helper.hpp"

#include <nv/host/scene_nodes.hpp>
#include <nv/host/scene_reader.hpp>
#include <nv/qt/host.hpp>

#include <QApplication>
#include <QColor>
#include <QImage>
#include <QPainter>

#include <array>
#include <cstdint>
#include <cstdio>
#include <vector>

namespace {

int g_failures = 0;

#define CHECK(cond)                                                              \
  do {                                                                           \
    if (!(cond)) {                                                               \
      std::fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);       \
      ++g_failures;                                                              \
    }                                                                            \
  } while (false)

using nv::gpu_canvas::FrameStore;
using nv::gpu_canvas::GpuSurfaceDirectHost;
using nv::gpu_canvas::qt::QtGpuSurfacePaintComponent;
using nv::hybrid::CpuFrameDescriptor;
using nv::hybrid::GpuSurfacePixelFormat;

struct FakeGpuSurfaceScene {
  static constexpr uint32_t kCap = 8u;
  std::array<NvNodeRow, kCap> rows{};
  std::array<NvLayoutRect, kCap> rects{};
  std::array<uint8_t, kCap> top_layer{};
  std::array<uint8_t, kCap> box_kinds{};
  std::array<uint8_t, kCap> focusable{};
  std::array<uint8_t, kCap> layout_direction{};
  std::array<uint8_t, 4u> zero_scalar{};
  std::array<uint32_t, 1u> dir{{0u}};
  std::array<uint32_t, NV_ROW_INDEX_PAGE_LEN> page{};
  std::vector<uint32_t> owners;
  std::vector<uint32_t> words;
  NvTableView tbl{};
  std::array<NvSceneFact, 7u> facts{};
  NvSceneView view{};

  FakeGpuSurfaceScene() {
    box_kinds.fill(NV_BOX_KIND_BOX);
    top_layer.fill(NV_TOP_LAYER_STATE_NONE);
    rows[0].flags = NV_NODE_ROW_FLAG_LIVE;
    rows[0].generation = 1u;
  }

  uint32_t set_surface_node(uint32_t idx, uint32_t surface_id, uint32_t frame_rev) {
    const uint32_t nid = nv::host::make_node_id(idx, 1u);
    rows[idx] = {};
    rows[idx].flags = NV_NODE_ROW_FLAG_LIVE;
    rows[idx].generation = 1u;
    rows[idx].table_set[0] = 1u;
    rects[idx] = NvLayoutRect{0.0f, 0.0f, 40.0f, 40.0f};
    const uint32_t r = static_cast<uint32_t>(owners.size());
    owners.push_back(nid);
    words.resize(words.size() + NV_TABLE_GPU_SURFACE_WORDS, 0u);
    page[idx] = r + 1u;
    uint32_t* w = words.data() + static_cast<size_t>(r) * NV_TABLE_GPU_SURFACE_WORDS;
    w[NV_TABLE_GPU_SURFACE_SURFACE_ID.word] = surface_id;
    w[NV_TABLE_GPU_SURFACE_FRAME_REV.word] = frame_rev;
    return nid;
  }

  nv::host::SceneReader open() {
    tbl = {};
    tbl.key_lo = static_cast<uint32_t>(NV_TABLE_GPU_SURFACE_KEY);
    tbl.key_hi = static_cast<uint32_t>(NV_TABLE_GPU_SURFACE_KEY >> 32u);
    tbl.slot = 0u;
    tbl.words = NV_TABLE_GPU_SURFACE_WORDS;
    tbl.row_count = static_cast<uint32_t>(owners.size());
    tbl.rows = words.data();
    tbl.owners = owners.data();
    tbl.row_index_dir = dir.data();
    tbl.row_index_dir_len = 1u;
    tbl.row_index_pages = page.data();
    tbl.row_index_page_count = 1u;

    facts = {{
        {nv::host::SCENE_FACT_TOP_LAYER_STATES_ID, 1u, kCap, top_layer.data()},
        {nv::host::SCENE_FACT_CLOSE_TARGET_ID, 4u, 1u, zero_scalar.data()},
        {nv::host::SCENE_FACT_TOPMOST_MODAL_ID, 4u, 1u, zero_scalar.data()},
        {nv::host::SCENE_FACT_BOX_KINDS_ID, 1u, kCap, box_kinds.data()},
        {nv::host::SCENE_FACT_FOCUSABLE_ID, 1u, kCap, focusable.data()},
        {nv::host::SCENE_FACT_LAYOUT_DIRECTION_ID, 1u, kCap, layout_direction.data()},
        {nv::host::SCENE_FACT_BACK_HANDLER_ID, 4u, 1u, zero_scalar.data()},
    }};
    view = {};
    view.schema_hash = NV_RUNTIME_SCHEMA_HASH;
    view.frame_id = 1u;
    view.scene_epoch = 1u;
    view.node_capacity = kCap;
    view.rows = rows.data();
    view.rects = rects.data();
    view.table_count = 1u;
    view.tables = &tbl;
    view.fact_count = static_cast<uint32_t>(facts.size());
    view.facts = facts.data();

    auto opened = nv::host::SceneReader::open(&view);
    CHECK(opened.has_value());
    return *opened;
  }
};

uint32_t prepare_single_node(QtGpuSurfacePaintComponent& comp, uint32_t node_idx,
                             uint32_t surface_id, uint32_t frame_rev) {
  FakeGpuSurfaceScene fake;
  const uint32_t nid = fake.set_surface_node(node_idx, surface_id, frame_rev);
  const nv::host::SceneReader scene = fake.open();
  const auto tbl = scene.table(0u);
  CHECK(tbl.has_value());
  nv::host::SceneTables tables{};
  nv::host::ResourceUsers users;
  nv::host::ResourceBinder binder(users, 0u);
  comp.prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, {}, {}, true);
  return nid;
}

}  // namespace

int main(int argc, char* argv[]) {
  QApplication app(argc, argv);

  GpuSurfaceDirectHost host;
  FrameStore* store = host.frame_store();
  QtGpuSurfacePaintComponent comp(store);
  CHECK(store->supported_backings() == nv::gpu_canvas::qt::qt_supported_backings());
  const auto caps = store->capabilities();
  CHECK(caps.supportsCpuFallback && !caps.supportsDmabuf && !caps.supportsD3d11SharedHandle);

  const uint32_t nid = prepare_single_node(comp, 2u, 15u, 1u);
  CHECK(comp.surface_id_for(nid) == 15u);

  // 1) 40x20 CpuRgba painted into 40x40 target -> aspect-fit letterboxed at y=[10..30].
  std::vector<uint8_t> rgba(40u * 20u * 4u, 0u);
  for (uint32_t y = 0u; y < 20u; ++y) {
    for (uint32_t x = 0u; x < 40u; ++x) {
      const size_t i = (y * 40u + x) * 4u;
      rgba[i + 0u] = (x < 20u) ? 235u : 20u;
      rgba[i + 1u] = (x < 20u) ? 25u : 225u;
      rgba[i + 2u] = 20u;
      rgba[i + 3u] = 255u;
    }
  }
  CpuFrameDescriptor cdesc{};
  cdesc.surfaceId = 15u;
  cdesc.width = 40u;
  cdesc.height = 20u;
  cdesc.strideBytes = 40u * 4u;
  cdesc.pixelFormat = GpuSurfacePixelFormat::Rgba8;
  cdesc.frameSeq = 1u;
  host.publishCpuFrame(NvSurfaceToken{1u, 1u}, cdesc, rgba);

  QImage target(40, 40, QImage::Format_RGBA8888);
  target.fill(QColor(20, 40, 220, 255));
  {
    QPainter painter(&target);
    nv::qt::QtPaintContext pctx{&painter};
    CHECK(comp.paint(pctx, nid, NvLayoutRect{0.0f, 0.0f, 40.0f, 40.0f}));
  }
  const QColor top_bar = target.pixelColor(20, 3);
  const QColor left_mid = target.pixelColor(8, 20);
  const QColor right_mid = target.pixelColor(32, 20);
  const QColor bot_bar = target.pixelColor(20, 36);
  CHECK(top_bar.blue() > 190 && top_bar.red() < 40);
  CHECK(bot_bar.blue() > 190 && bot_bar.red() < 40);
  CHECK(left_mid.red() > 200 && left_mid.green() < 50);
  CHECK(right_mid.green() > 190 && right_mid.red() < 50);

  // 2) Live IOSurfaceLock zero-copy readback on Apple (zero OS #ifdefs in qt/).
  std::vector<uint8_t> bgra(40u * 20u * 4u, 0u);
  for (size_t i = 0u; i < 40u * 20u; ++i) {
    bgra[i * 4u + 0u] = 230u;  // B
    bgra[i * 4u + 1u] = 210u;  // G
    bgra[i * 4u + 2u] = 20u;   // R
    bgra[i * 4u + 3u] = 255u;  // A
  }
  if (nv::gpu_canvas::testing::publish_test_iosurface_bgra_if_supported(
          *store, NvSurfaceToken{1u, 1u}, 15u, 40u, 20u, 2u, bgra)) {
    QImage gpu_target(40, 40, QImage::Format_RGBA8888);
    gpu_target.fill(QColor(10, 10, 10, 255));
    {
      QPainter painter(&gpu_target);
      nv::qt::QtPaintContext pctx{&painter};
      CHECK(comp.paint(pctx, nid, NvLayoutRect{0.0f, 0.0f, 40.0f, 40.0f}));
    }
    const QColor ctr = gpu_target.pixelColor(20, 20);
    CHECK(ctr.red() < 40 && ctr.green() > 180 && ctr.blue() > 200);
  }

  // 3) Remove surface & teardown stop painting cleanly.
  host.removeSurface(NvSurfaceToken{1u, 1u}, 15u);
  {
    QPainter painter(&target);
    nv::qt::QtPaintContext pctx{&painter};
    CHECK(!comp.paint(pctx, nid, NvLayoutRect{0.0f, 0.0f, 40.0f, 40.0f}));
  }
  comp.clear();
  CHECK(comp.surface_id_for(nid) == 0u);

  if (g_failures > 0) {
    std::fprintf(stderr, "qt_gpu_surface_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("qt_gpu_surface_test: OK\n");
  return 0;
}
