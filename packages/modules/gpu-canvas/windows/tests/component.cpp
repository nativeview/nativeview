// Portable + Win32 tests for `WinGpuSurfacePaintComponent` (`nv.gpu_surface`).
#include <nv/gpu_canvas/frame_store.hpp>
#include <nv/gpu_canvas/host.hpp>
#include <nv/gpu_canvas/nv_gpu_canvas_tables.generated.h>
#include <nv/gpu_canvas/windows/component.hpp>

#include <nv/host/scene_nodes.hpp>
#include <nv/host/scene_reader.hpp>

#include <array>
#include <cstdint>
#include <cstdio>
#include <vector>

#if defined(_WIN32)
#include <d2d1.h>
#include <objbase.h>
#include <wincodec.h>
#endif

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
using nv::gpu_canvas::windows::WinGpuSurfacePaintComponent;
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
    rects[idx] = NvLayoutRect{0.0f, 0.0f, 64.0f, 64.0f};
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

}  // namespace

int main() {
  GpuSurfaceDirectHost host;
  FrameStore* store = host.frame_store();
  WinGpuSurfacePaintComponent comp(store);
  CHECK(comp.table_key() == NV_TABLE_GPU_SURFACE_KEY);
  CHECK(store->supported_backings() == nv::gpu_canvas::windows::windows_supported_backings());
  CHECK(!comp.has_live_paint());

  uint32_t last_dirty_sid = 0u;
  comp.set_on_surface_dirty([&](uint32_t sid) { last_dirty_sid = sid; });

  FakeGpuSurfaceScene fake;
  const uint32_t nid = fake.set_surface_node(2u, 33u, 1u);
  const nv::host::SceneReader scene = fake.open();
  const auto tbl = scene.table(0u);
  CHECK(tbl.has_value());
  nv::host::SceneTables tables{};
  nv::host::ResourceUsers users;
  nv::host::ResourceBinder binder(users, 0u);

  int invalidations = 0;
  nv::host::PaintInvalidator inv{};
  inv.ctx = &invalidations;
  inv.fn = [](void* p, uint32_t) noexcept { ++(*static_cast<int*>(p)); };
  comp.prepare_batch(scene, tables, *tbl, {}, {}, {}, binder, {}, inv, true);
  CHECK(comp.surface_id_for(nid) == 33u);
  CHECK(invalidations == 1);
  CHECK(comp.has_live_paint());

  std::vector<uint8_t> px(4u * 4u * 4u, 200u);
  CpuFrameDescriptor cdesc{};
  cdesc.surfaceId = 33u;
  cdesc.width = 4u;
  cdesc.height = 4u;
  cdesc.strideBytes = 16u;
  cdesc.pixelFormat = GpuSurfacePixelFormat::Rgba8;
  cdesc.frameSeq = 1u;
  host.publishCpuFrame(NvSurfaceToken{1u, 1u}, cdesc, px);
  CHECK(store->latest(33u) != nullptr);
  CHECK(last_dirty_sid == 33u);

  // Observer records dirty surface and `invalidate_live_nodes` invalidates bound node.
  comp.invalidate_live_nodes(inv);
  CHECK(invalidations == 2);
  // Second drain with no new publishes is a no-op.
  comp.invalidate_live_nodes(inv);
  CHECK(invalidations == 2);

  // Surface teardown also triggers observer -> invalidation.
  host.onSurfaceTeardown(NvSurfaceToken{1u, 1u});
  CHECK(store->latest(33u) == nullptr);
  comp.invalidate_live_nodes(inv);
  CHECK(invalidations == 3);

  // Null render target must return false cleanly without crashing.
  nv::win::WinPaintContext null_ctx{};
  CHECK(!comp.paint(null_ctx, nid, NvLayoutRect{0.0f, 0.0f, 64.0f, 64.0f}));

#if defined(_WIN32)
  // Live Win32 Direct2D paint check: publish a solid RGBA8 crimson frame, paint via
  // `WinGpuSurfacePaintComponent::paint(...)` onto an offscreen WIC/D2D render target,
  // verify exact BGRA readback + cached bitmap hit, then verify `prune_resources()` clears it.
  {
    const HRESULT com_hr = ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    IWICImagingFactory* wic = nullptr;
    IWICBitmap* wic_bmp = nullptr;
    ID2D1Factory* d2d = nullptr;
    ID2D1RenderTarget* rt = nullptr;
    CHECK(SUCCEEDED(::CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic))));
    if (wic != nullptr) {
      CHECK(SUCCEEDED(wic->CreateBitmap(16u, 16u, GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &wic_bmp)));
    }
    CHECK(SUCCEEDED(::D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, &d2d)));
    if (d2d != nullptr && wic_bmp != nullptr) {
      CHECK(SUCCEEDED(d2d->CreateWicBitmapRenderTarget(wic_bmp, D2D1::RenderTargetProperties(), &rt)));
    }

    if (rt != nullptr && d2d != nullptr && wic_bmp != nullptr) {
      std::vector<uint8_t> crimson(4u * 4u * 4u, 0u);
      for (size_t i = 0u; i < crimson.size(); i += 4u) {
        crimson[i + 0u] = 220u;  // R
        crimson[i + 1u] = 40u;   // G
        crimson[i + 2u] = 60u;   // B
        crimson[i + 3u] = 255u;  // A
      }
      CpuFrameDescriptor live_desc{};
      live_desc.surfaceId = 33u;
      live_desc.width = 4u;
      live_desc.height = 4u;
      live_desc.strideBytes = 16u;
      live_desc.pixelFormat = GpuSurfacePixelFormat::Rgba8;
      live_desc.frameSeq = 2u;
      host.publishCpuFrame(NvSurfaceToken{1u, 1u}, live_desc, crimson);

      nv::win::WinPaintContext d2d_ctx{};
      d2d_ctx.rt = rt;
      d2d_ctx.factory = d2d;
      rt->BeginDraw();
      rt->Clear(D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f));
      CHECK(comp.paint(d2d_ctx, nid, NvLayoutRect{0.0f, 0.0f, 16.0f, 16.0f}));
      CHECK(SUCCEEDED(rt->EndDraw()));
      CHECK(comp.cached_bitmap_count() == 1u);

      uint32_t bgra = 0u;
      const WICRect probe{8, 8, 1, 1};
      CHECK(SUCCEEDED(wic_bmp->CopyPixels(&probe, 4u, 4u, reinterpret_cast<BYTE*>(&bgra))));
      // Premultiplied BGRA (0xAARRGGBB): A=255, R=220, G=40, B=60.
      CHECK((bgra >> 24u) == 255u);
      CHECK(((bgra >> 16u) & 0xFFu) == 220u);
      CHECK(((bgra >> 8u) & 0xFFu) == 40u);
      CHECK((bgra & 0xFFu) == 60u);

      comp.prune_resources();
      CHECK(comp.cached_bitmap_count() == 0u);
      host.onSurfaceTeardown(NvSurfaceToken{1u, 1u});
    }

    if (rt != nullptr) rt->Release();
    if (d2d != nullptr) d2d->Release();
    if (wic_bmp != nullptr) wic_bmp->Release();
    if (wic != nullptr) wic->Release();
    if (SUCCEEDED(com_hr)) ::CoUninitialize();
  }
#endif

  // Device-lost recovery drops all cached bitmaps while retaining logical node bindings.
  comp.prune_resources();
  CHECK(comp.cached_bitmap_count() == 0u);
  CHECK(comp.surface_id_for(nid) == 33u);

  // Portable regression: `clear()` must also drop pending dirty-surface flags so
  // `has_live_paint()` returns false even when frames were published immediately before `clear()`.
  cdesc.frameSeq = 3u;
  host.publishCpuFrame(NvSurfaceToken{1u, 1u}, cdesc, px);
  CHECK(comp.has_live_paint());
  comp.clear();
  CHECK(comp.surface_id_for(nid) == 0u);
  CHECK(!comp.has_live_paint());
  host.onSurfaceTeardown(NvSurfaceToken{1u, 1u});

  // Destroying a component before its FrameStore removes its observer cleanly (no UAF).
  {
    WinGpuSurfacePaintComponent ephemeral(store);
    ephemeral.set_on_surface_dirty([](uint32_t) {});
  }
  host.publishCpuFrame(NvSurfaceToken{1u, 1u}, cdesc, px);
  host.onSurfaceTeardown(NvSurfaceToken{1u, 1u});

  if (g_failures > 0) {
    std::fprintf(stderr, "windows_gpu_surface_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("windows_gpu_surface_test: OK\n");
  return 0;
}
