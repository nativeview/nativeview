// Portable + Win32 tests for `WinGlassPaintComponent` (`nv.glass`):
// verifies `NvWinHost` plugin mount + `prepare_batch` tracking through live `libnv_runtime`,
// O(1) shared backdrop blur pyramid build count across multiple glass surfaces in a single frame,
// dirty-frame rebuild detection, and lens displacement map generation.
#include <nv/glass/windows/paint_component.hpp>

#include <nv/host/nv02_writer.hpp>
#include <nv/host/testing/scripted_app.hpp>
#include <nv/windows/host.hpp>

#if defined(_WIN32)
#include <d2d1.h>
#include <d2d1helper.h>
#include <wincodec.h>
#include <windows.h>
#endif

#include <array>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <memory>
#include <string>
#include <vector>

namespace {

int g_failures = 0;

#define CHECK(cond)                                                        \
  do {                                                                     \
    if (!(cond)) {                                                         \
      std::fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond); \
      ++g_failures;                                                        \
    }                                                                      \
  } while (false)

#if defined(_WIN32)
/// A WIC bitmap with a Direct2D target over it.
struct OffscreenTarget {
  IWICImagingFactory* wic = nullptr;
  IWICBitmap* bitmap = nullptr;
  ID2D1Factory* factory = nullptr;
  ID2D1RenderTarget* rt = nullptr;
  ID2D1SolidColorBrush* brush = nullptr;

  OffscreenTarget(UINT width, UINT height) {
    (void)::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    const bool ok =
        SUCCEEDED(::CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic))) &&
        SUCCEEDED(wic->CreateBitmap(width, height, GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &bitmap)) &&
        SUCCEEDED(::D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, &factory)) &&
        SUCCEEDED(factory->CreateWicBitmapRenderTarget(bitmap, D2D1::RenderTargetProperties(), &rt)) &&
        SUCCEEDED(rt->CreateSolidColorBrush(D2D1::ColorF(0.0f, 0.0f, 0.0f), &brush));
    if (!ok) {
      std::fprintf(stderr, "no offscreen Direct2D target\n");
      std::abort();
    }
  }
  ~OffscreenTarget() {
    for (IUnknown* u : {static_cast<IUnknown*>(brush), static_cast<IUnknown*>(rt), static_cast<IUnknown*>(factory),
                        static_cast<IUnknown*>(bitmap), static_cast<IUnknown*>(wic)}) {
      u->Release();
    }
  }
  OffscreenTarget(const OffscreenTarget&) = delete;
  OffscreenTarget& operator=(const OffscreenTarget&) = delete;
};
#endif

void test_windows_glass_component_o1_pyramid_and_state() {
  using nv::host::testing::ScriptedApp;
  constexpr uint32_t kRoot = 1u;
  constexpr uint32_t kG1 = 2u;
  constexpr uint32_t kG2 = 3u;
  constexpr uint32_t kG3 = 4u;

  ScriptedApp app;
  nv::host::Nv02Writer& w = app.w;
  w.create(kRoot);
  w.create(kG1);
  w.create(kG2);
  w.create(kG3);
  w.set(kG1, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(80.0f));
  w.set(kG1, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(40.0f));
  w.set(kG2, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(80.0f));
  w.set(kG2, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(40.0f));
  w.set(kG3, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(80.0f));
  w.set(kG3, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(40.0f));
  const uint32_t kids[] = {kG1, kG2, kG3};
  w.set_children(kRoot, kids);
  w.set(kG1, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_VARIANT, NV_GLASS_VARIANT_CLEAR);
  w.set(kG2, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_VARIANT, NV_GLASS_VARIANT_REGULAR);
  w.set(kG2, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_GLASS_FLAGS, NV_GLASS_FLAG_INTERACTIVE);
  w.set(kG3, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_VARIANT, NV_GLASS_VARIANT_TINTED);
  w.set(kG3, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_TINT, 0x60FF8844u);

  std::string err;
  auto host = nv::win::NvWinHost::create(
      nv::win::WinHostConfig{.surface_id = 1u, .width = 400.0f, .height = 200.0f}, &err);
  CHECK(host != nullptr);
  if (host == nullptr) return;

  auto comp = std::make_unique<nv::glass_windows::WinGlassPaintComponent>();
  auto* raw = comp.get();
  CHECK(host->register_paint_component(std::move(comp)));
  CHECK(host->attach_interface(&ScriptedApp::get_interface));
  CHECK(raw->tracked_node_count() == 3u);

  // Frame 1: painting 3 distinct glass nodes must build the shared backdrop pyramid ONCE (`O(1)`).
  nv::win::WinPaintContext ctx{};
#if defined(_WIN32)
  // Direct2D draws only between BeginDraw and EndDraw of a real target.
  OffscreenTarget target(400u, 200u);
  ctx.rt = target.rt;
  ctx.factory = target.factory;
  ctx.brush = target.brush;
  target.rt->BeginDraw();
#endif
  const NvLayoutRect r1{10.0f, 10.0f, 80.0f, 40.0f};
  const NvLayoutRect r2{100.0f, 10.0f, 80.0f, 40.0f};
  const NvLayoutRect r3{190.0f, 10.0f, 80.0f, 40.0f};
  CHECK(raw->paint(ctx, kG1, r1));
  CHECK(raw->paint(ctx, kG2, r2));
  CHECK(raw->paint(ctx, kG3, r3));
  CHECK(raw->pyramid_build_count() == 1u);

  // Frame 2: repeating kG1 starts a new paint pass -> builds shared pyramid ONCE more across all 3.
  CHECK(raw->paint(ctx, kG1, r1));
  CHECK(raw->paint(ctx, kG2, r2));
  CHECK(raw->paint(ctx, kG3, r3));
  CHECK(raw->pyramid_build_count() == 2u);
#if defined(_WIN32)
  CHECK(SUCCEEDED(target.rt->EndDraw()));
#endif

  // Lens displacement normal map check.
  std::vector<uint8_t> map(size_t(NV_GLASS_DISPLACEMENT_MAP_DIM) * size_t(NV_GLASS_DISPLACEMENT_MAP_DIM) * 4u, 0u);
  nv::glass_cxx::fill_lens_displacement_bgra(NV_GLASS_DISPLACEMENT_MAP_DIM, NV_GLASS_DISPLACEMENT_MAP_DIM, 160.0f,
                                             80.0f, 20.0f, 0.8f, map);
  const size_t left_idx = (size_t(NV_GLASS_DISPLACEMENT_MAP_DIM / 2) * NV_GLASS_DISPLACEMENT_MAP_DIM + 2u) * 4u;
  CHECK(map[left_idx + 2u] > 140u);

  raw->clear();
  CHECK(raw->tracked_node_count() == 0u);
}

}  // namespace

int main() {
  test_windows_glass_component_o1_pyramid_and_state();
  if (g_failures == 0) {
    std::puts("nv_windows_glass_test: ALL PASSED");
  }
  return g_failures == 0 ? 0 : 1;
}
