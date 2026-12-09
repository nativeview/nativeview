// Windows Direct2D `WinBlurPaintComponent` unit tests:
//   - Portable `prepare_batch` / `watches_visual` / lifecycle coverage on all OSes
//   - On Win32 / MinGW: verifies COM `AddRef`/`Release` target lifetime + tint fallback fill path
#include <nv/blur/windows/paint_component.hpp>
#include "../../cxx/tests/scene_helper.hpp"

#include <array>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>

namespace {

int g_failures = 0;

void check_impl(bool cond, const char* expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL windows/tests/paint_component.cpp:%d: %s\n", line, expr);
    ++g_failures;
  }
}

#define CHECK(expr) check_impl(static_cast<bool>(expr), #expr, __LINE__)

bool approx(float a, float b, float eps = 1e-3f) { return std::fabs(a - b) <= eps; }

void test_backdrop_capture_geometry() {
  using namespace nv::blur_windows;

  // 1) Identity transform at 96 DPI: expands by ceil(3 * sigma) on all sides.
  {
    const auto cap =
        compute_backdrop_capture_rect(NvLayoutRect{100.0f, 120.0f, 80.0f, 60.0f}, Matrix2D{}, 96.0f, 96.0f, 500u, 500u,
                                      10.0f);
    CHECK(!cap.empty());
    CHECK(cap.x0 == 70u && cap.y0 == 90u && cap.x1 == 210u && cap.y1 == 210u);
    CHECK(approx(cap.dip_x, 70.0f) && approx(cap.dip_y, 90.0f));
    CHECK(approx(cap.blur_sigma_dip, 10.0f));
  }

  // 2) Off-screen left/top edge: clamps cleanly to (0, 0) and preserves unshifted DIP origin (0, 0).
  {
    const Matrix2D shift{1.0f, 0.0f, 0.0f, 1.0f, -40.0f, -20.0f};
    const auto cap =
        compute_backdrop_capture_rect(NvLayoutRect{0.0f, 0.0f, 100.0f, 100.0f}, shift, 96.0f, 96.0f, 500u, 500u, 10.0f);
    CHECK(!cap.empty());
    CHECK(cap.x0 == 0u && cap.y0 == 0u && cap.x1 == 90u && cap.y1 == 110u);
    CHECK(approx(cap.dip_x, 0.0f) && approx(cap.dip_y, 0.0f));
  }

  // 3) Ancestor 2x scale + 192 DPI (2x): scales sigma by 2x, pads in device pixels, returns exact x0/sx.
  {
    const Matrix2D scaled{2.0f, 0.0f, 0.0f, 2.0f, 50.0f, 30.0f};
    const auto cap =
        compute_backdrop_capture_rect(NvLayoutRect{0.0f, 0.0f, 40.0f, 20.0f}, scaled, 192.0f, 192.0f, 1000u, 1000u,
                                      5.0f);
    // Transformed DIP box: [50..130, 30..70] -> device px at 2x DPI: [100..260, 60..140].
    // effective_sigma = 5 * 2 = 10 DIP -> pad_px = ceil(3 * 10 * 2) = 60 px.
    CHECK(!cap.empty());
    CHECK(approx(cap.blur_sigma_dip, 10.0f));
    CHECK(cap.x0 == 40u && cap.y0 == 0u && cap.x1 == 320u && cap.y1 == 200u);
    CHECK(approx(cap.dip_x, 20.0f) && approx(cap.dip_y, 0.0f));
  }

  // 4) 90-degree rotation encloses all four rotated corners without collapsing to a degenerate box.
  {
    const Matrix2D rot90{0.0f, 1.0f, -1.0f, 0.0f, 200.0f, 100.0f};
    const auto cap =
        compute_backdrop_capture_rect(NvLayoutRect{0.0f, 0.0f, 40.0f, 20.0f}, rot90, 96.0f, 96.0f, 500u, 500u, 4.0f);
    // Corners map to (200,100), (200,140), (180,140), (180,100) + pad 12 -> [168..212, 88..152].
    CHECK(!cap.empty());
    CHECK(cap.x0 == 168u && cap.y0 == 88u && cap.x1 == 212u && cap.y1 == 152u);
    CHECK(approx(cap.dip_x, 168.0f) && approx(cap.dip_y, 88.0f));
    CHECK(approx(cap.blur_sigma_dip, 4.0f));
  }
}

void sync_component(nv::blur_windows::WinBlurPaintComponent& comp, nv::blur_test::BlurSceneFixture& fx,
                    std::span<const uint32_t> dirty, std::span<const uint32_t> detached, bool full) {
  const auto reader = fx.open_scene();
  nv::host::SceneTables tables;
  tables.bind(reader);
  const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_BLUR_SURFACE_KEY});
  CHECK(tbl.has_value());
  if (!tbl) return;
  nv::host::ResourceUsers res_users;
  nv::host::ResourceBinder binder(res_users, static_cast<uint16_t>(tbl->slot()));
  const nv::host::PaintInvalidator invalidator{nullptr, nullptr};
  comp.prepare_batch(reader, tables, *tbl, dirty, detached, {}, binder, {}, invalidator, full);
}

#if defined(_WIN32)

struct FakeSolidBrush final : ID2D1SolidColorBrush {
  ULONG refs = 1u;
  D2D1_COLOR_F color{};
  int set_color_calls = 0;

  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID, void**) override { return E_NOINTERFACE; }
  ULONG STDMETHODCALLTYPE AddRef() override { return ++refs; }
  ULONG STDMETHODCALLTYPE Release() override {
    const ULONG r = --refs;
    if (r == 0u) delete this;
    return r;
  }
  void STDMETHODCALLTYPE GetFactory(ID2D1Factory** f) const override {
    if (f) *f = nullptr;
  }
  void STDMETHODCALLTYPE SetOpacity(FLOAT) override {}
  void STDMETHODCALLTYPE SetTransform(const D2D1_MATRIX_3X2_F*) override {}
  FLOAT STDMETHODCALLTYPE GetOpacity() const override { return 1.0f; }
  void STDMETHODCALLTYPE GetTransform(D2D1_MATRIX_3X2_F* m) const override {
    if (m) *m = D2D1::Matrix3x2F::Identity();
  }
  void STDMETHODCALLTYPE SetColor(const D2D1_COLOR_F* c) override {
    if (c) color = *c;
    ++set_color_calls;
  }
#if defined(__MINGW32__)
  D2D1_COLOR_F* STDMETHODCALLTYPE GetColor(D2D1_COLOR_F* out) const override {
    *out = color;
    return out;
  }
#else
  D2D1_COLOR_F STDMETHODCALLTYPE GetColor() const override { return color; }
#endif
};

struct FakeRenderTarget final : ID2D1RenderTarget {
  ULONG refs = 1u;
  int fill_rect_calls = 0;
  int clip_push_calls = 0;
  int clip_pop_calls = 0;

  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID, void**) override { return E_NOINTERFACE; }
  ULONG STDMETHODCALLTYPE AddRef() override { return ++refs; }
  ULONG STDMETHODCALLTYPE Release() override { return --refs; }
  void STDMETHODCALLTYPE GetFactory(ID2D1Factory** f) const override {
    if (f) *f = nullptr;
  }
  HRESULT STDMETHODCALLTYPE CreateBitmap(D2D1_SIZE_U, const void*, UINT32, const D2D1_BITMAP_PROPERTIES*,
                                         ID2D1Bitmap**) override {
    return E_NOTIMPL;
  }
  HRESULT STDMETHODCALLTYPE CreateBitmapFromWicBitmap(IWICBitmapSource*, const D2D1_BITMAP_PROPERTIES*,
                                                      ID2D1Bitmap**) override {
    return E_NOTIMPL;
  }
  HRESULT STDMETHODCALLTYPE CreateSharedBitmap(REFIID, void*, const D2D1_BITMAP_PROPERTIES*,
                                               ID2D1Bitmap**) override {
    return E_NOTIMPL;
  }
  HRESULT STDMETHODCALLTYPE CreateBitmapBrush(ID2D1Bitmap*, const D2D1_BITMAP_BRUSH_PROPERTIES*,
                                              const D2D1_BRUSH_PROPERTIES*, ID2D1BitmapBrush**) override {
    return E_NOTIMPL;
  }
  HRESULT STDMETHODCALLTYPE CreateSolidColorBrush(const D2D1_COLOR_F* c, const D2D1_BRUSH_PROPERTIES*,
                                                  ID2D1SolidColorBrush** out) override {
    auto* b = new FakeSolidBrush();
    if (c) b->color = *c;
    *out = b;
    return S_OK;
  }
  HRESULT STDMETHODCALLTYPE CreateGradientStopCollection(const D2D1_GRADIENT_STOP*, UINT32, D2D1_GAMMA,
                                                         D2D1_EXTEND_MODE, ID2D1GradientStopCollection**) override {
    return E_NOTIMPL;
  }
  HRESULT STDMETHODCALLTYPE CreateLinearGradientBrush(const D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES*,
                                                      const D2D1_BRUSH_PROPERTIES*, ID2D1GradientStopCollection*,
                                                      ID2D1LinearGradientBrush**) override {
    return E_NOTIMPL;
  }
  HRESULT STDMETHODCALLTYPE CreateRadialGradientBrush(const D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES*,
                                                      const D2D1_BRUSH_PROPERTIES*, ID2D1GradientStopCollection*,
                                                      ID2D1RadialGradientBrush**) override {
    return E_NOTIMPL;
  }
  HRESULT STDMETHODCALLTYPE CreateCompatibleRenderTarget(const D2D1_SIZE_F*, const D2D1_SIZE_U*,
                                                         const D2D1_PIXEL_FORMAT*, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS,
                                                         ID2D1BitmapRenderTarget**) override {
    return E_NOTIMPL;
  }
  HRESULT STDMETHODCALLTYPE CreateLayer(const D2D1_SIZE_F*, ID2D1Layer**) override { return E_NOTIMPL; }
  HRESULT STDMETHODCALLTYPE CreateMesh(ID2D1Mesh**) override { return E_NOTIMPL; }
  void STDMETHODCALLTYPE DrawLine(D2D1_POINT_2F, D2D1_POINT_2F, ID2D1Brush*, FLOAT, ID2D1StrokeStyle*) override {}
  void STDMETHODCALLTYPE DrawRectangle(const D2D1_RECT_F*, ID2D1Brush*, FLOAT, ID2D1StrokeStyle*) override {}
  void STDMETHODCALLTYPE FillRectangle(const D2D1_RECT_F*, ID2D1Brush*) override { ++fill_rect_calls; }
  void STDMETHODCALLTYPE DrawRoundedRectangle(const D2D1_ROUNDED_RECT*, ID2D1Brush*, FLOAT,
                                              ID2D1StrokeStyle*) override {}
  void STDMETHODCALLTYPE FillRoundedRectangle(const D2D1_ROUNDED_RECT*, ID2D1Brush*) override {}
  void STDMETHODCALLTYPE DrawEllipse(const D2D1_ELLIPSE*, ID2D1Brush*, FLOAT, ID2D1StrokeStyle*) override {}
  void STDMETHODCALLTYPE FillEllipse(const D2D1_ELLIPSE*, ID2D1Brush*) override {}
  void STDMETHODCALLTYPE DrawGeometry(ID2D1Geometry*, ID2D1Brush*, FLOAT, ID2D1StrokeStyle*) override {}
  void STDMETHODCALLTYPE FillGeometry(ID2D1Geometry*, ID2D1Brush*, ID2D1Brush*) override {}
  void STDMETHODCALLTYPE FillMesh(ID2D1Mesh*, ID2D1Brush*) override {}
  void STDMETHODCALLTYPE FillOpacityMask(ID2D1Bitmap*, ID2D1Brush*, D2D1_OPACITY_MASK_CONTENT, const D2D1_RECT_F*,
                                         const D2D1_RECT_F*) override {}
  void STDMETHODCALLTYPE DrawBitmap(ID2D1Bitmap*, const D2D1_RECT_F*, FLOAT, D2D1_BITMAP_INTERPOLATION_MODE,
                                    const D2D1_RECT_F*) override {}
  void STDMETHODCALLTYPE DrawText(const WCHAR*, UINT32, IDWriteTextFormat*, const D2D1_RECT_F*, ID2D1Brush*,
                                  D2D1_DRAW_TEXT_OPTIONS, DWRITE_MEASURING_MODE) override {}
  void STDMETHODCALLTYPE DrawTextLayout(D2D1_POINT_2F, IDWriteTextLayout*, ID2D1Brush*,
                                        D2D1_DRAW_TEXT_OPTIONS) override {}
  void STDMETHODCALLTYPE DrawGlyphRun(D2D1_POINT_2F, const DWRITE_GLYPH_RUN*, ID2D1Brush*,
                                      DWRITE_MEASURING_MODE) override {}
  void STDMETHODCALLTYPE SetTransform(const D2D1_MATRIX_3X2_F*) override {}
  void STDMETHODCALLTYPE GetTransform(D2D1_MATRIX_3X2_F*) const override {}
  void STDMETHODCALLTYPE SetAntialiasMode(D2D1_ANTIALIAS_MODE) override {}
  D2D1_ANTIALIAS_MODE STDMETHODCALLTYPE GetAntialiasMode() const override { return D2D1_ANTIALIAS_MODE_PER_PRIMITIVE; }
  void STDMETHODCALLTYPE SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE) override {}
  D2D1_TEXT_ANTIALIAS_MODE STDMETHODCALLTYPE GetTextAntialiasMode() const override {
    return D2D1_TEXT_ANTIALIAS_MODE_DEFAULT;
  }
  void STDMETHODCALLTYPE SetTextRenderingParams(IDWriteRenderingParams*) override {}
  void STDMETHODCALLTYPE GetTextRenderingParams(IDWriteRenderingParams**) const override {}
  void STDMETHODCALLTYPE SetTags(D2D1_TAG, D2D1_TAG) override {}
  void STDMETHODCALLTYPE GetTags(D2D1_TAG*, D2D1_TAG*) const override {}
  void STDMETHODCALLTYPE PushLayer(const D2D1_LAYER_PARAMETERS*, ID2D1Layer*) override {}
  void STDMETHODCALLTYPE PopLayer() override {}
  HRESULT STDMETHODCALLTYPE Flush(D2D1_TAG*, D2D1_TAG*) override { return S_OK; }
  void STDMETHODCALLTYPE SaveDrawingState(ID2D1DrawingStateBlock*) const override {}
  void STDMETHODCALLTYPE RestoreDrawingState(ID2D1DrawingStateBlock*) override {}
  void STDMETHODCALLTYPE PushAxisAlignedClip(const D2D1_RECT_F*, D2D1_ANTIALIAS_MODE) override { ++clip_push_calls; }
  void STDMETHODCALLTYPE PopAxisAlignedClip() override { ++clip_pop_calls; }
  void STDMETHODCALLTYPE Clear(const D2D1_COLOR_F*) override {}
  void STDMETHODCALLTYPE BeginDraw() override {}
  HRESULT STDMETHODCALLTYPE EndDraw(D2D1_TAG*, D2D1_TAG*) override { return S_OK; }
#if defined(__MINGW32__)
  D2D1_PIXEL_FORMAT* STDMETHODCALLTYPE GetPixelFormat(D2D1_PIXEL_FORMAT* out) const override {
    *out = D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED);
    return out;
  }
  void STDMETHODCALLTYPE SetDpi(FLOAT, FLOAT) override {}
  void STDMETHODCALLTYPE GetDpi(FLOAT* x, FLOAT* y) const override {
    if (x) *x = 96.0f;
    if (y) *y = 96.0f;
  }
  D2D1_SIZE_F* STDMETHODCALLTYPE GetSize(D2D1_SIZE_F* out) const override {
    *out = D2D1::SizeF(128.0f, 128.0f);
    return out;
  }
  D2D1_SIZE_U* STDMETHODCALLTYPE GetPixelSize(D2D1_SIZE_U* out) const override {
    *out = D2D1::SizeU(128u, 128u);
    return out;
  }
#else
  D2D1_PIXEL_FORMAT STDMETHODCALLTYPE GetPixelFormat() const override {
    return D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED);
  }
  void STDMETHODCALLTYPE SetDpi(FLOAT, FLOAT) override {}
  void STDMETHODCALLTYPE GetDpi(FLOAT* x, FLOAT* y) const override {
    if (x) *x = 96.0f;
    if (y) *y = 96.0f;
  }
  D2D1_SIZE_F STDMETHODCALLTYPE GetSize() const override { return D2D1::SizeF(128.0f, 128.0f); }
  D2D1_SIZE_U STDMETHODCALLTYPE GetPixelSize() const override { return D2D1::SizeU(128u, 128u); }
#endif
  UINT32 STDMETHODCALLTYPE GetMaximumBitmapSize() const override { return 4096u; }
  BOOL STDMETHODCALLTYPE IsSupported(const D2D1_RENDER_TARGET_PROPERTIES*) const override { return TRUE; }
};

void test_windows_d2d_fallback_and_refcount() {
  nv::blur_test::BlurSceneFixture fx;
  const uint32_t nid = fx.add_blur_node({
      .material_raw = NV_BLUR_MATERIAL_THICK,
      .intensity = 0.75f,
      .tint_rgba = nv::blur_cxx::pack_rgba(20u, 40u, 80u, 128u).packed,
      .border_radius = 10.0f,
      .corner_curve = NV_CORNER_CURVE_CONTINUOUS,
      .opacity = 0.5f,
  });

  FakeRenderTarget rt1;
  FakeRenderTarget rt2;
  FakeSolidBrush brush;
  {
    nv::blur_windows::WinBlurPaintComponent comp;
    CHECK(comp.table_key() == NV_TABLE_BLUR_SURFACE_KEY);
    CHECK(comp.watches_visual());
    const std::array<uint32_t, 1> dirty = {nid};
    sync_component(comp, fx, dirty, {}, true);

    nv::win::WinPaintContext ctx1{};
    ctx1.rt = &rt1;
    ctx1.brush = &brush;
    CHECK(comp.paint(ctx1, nid, NvLayoutRect{0.0f, 0.0f, 64.0f, 48.0f}));
    CHECK(rt1.refs == 2u);
    CHECK(rt1.clip_push_calls == 1 && rt1.clip_pop_calls == 1);
    CHECK(rt1.fill_rect_calls == 2);  // frosted fallback + explicit tint
    CHECK(brush.set_color_calls == 2);
    // Tint alpha must NOT be scaled by node opacity (0.5): `D2DRenderer` already wraps the node in
    // an opacity layer.
    CHECK(approx(brush.color.a, 128.0f / 255.0f, 1e-2f));

    nv::win::WinPaintContext ctx2{};
    ctx2.rt = &rt2;
    ctx2.brush = &brush;
    CHECK(comp.paint(ctx2, nid, NvLayoutRect{0.0f, 0.0f, 64.0f, 48.0f}));
    CHECK(rt1.refs == 1u);
    CHECK(rt2.refs == 2u);

    comp.prune_resources();
    CHECK(rt2.refs == 1u);
    CHECK(comp.paint(ctx2, nid, NvLayoutRect{0.0f, 0.0f, 64.0f, 48.0f}));
    CHECK(rt2.refs == 2u);
  }
  CHECK(rt1.refs == 1u);
  CHECK(rt2.refs == 1u);
}

#else

void test_windows_portable_lifecycle() {
  nv::blur_test::BlurSceneFixture fx;
  const uint32_t nid = fx.add_blur_node({
      .material_raw = NV_BLUR_MATERIAL_REGULAR,
      .intensity = 1.0f,
      .tint_rgba = nv::blur_cxx::pack_rgba(255u, 255u, 255u, 64u).packed,
      .border_radius = 12.0f,
  });

  auto comp = nv::blur_windows::make_blur_paint_component();
  CHECK(comp != nullptr);
  CHECK(comp->table_key() == NV_TABLE_BLUR_SURFACE_KEY);
  CHECK(comp->watches_visual());

  auto* win_comp = static_cast<nv::blur_windows::WinBlurPaintComponent*>(comp.get());
  const std::array<uint32_t, 1> dirty = {nid};
  sync_component(*win_comp, fx, dirty, {}, true);
  CHECK(win_comp->tracked_node_count() == 1u);

  nv::win::WinPaintContext ctx{};
  CHECK(!win_comp->paint(ctx, nid, NvLayoutRect{0.0f, 0.0f, 64.0f, 48.0f}));

  fx.detach_blur_node(nid);
  const std::array<uint32_t, 1> det = {nid};
  sync_component(*win_comp, fx, {}, det, false);
  CHECK(win_comp->tracked_node_count() == 0u);

  win_comp->prune_resources();
  win_comp->on_memory_pressure(NV_MEMORY_PRESSURE_BACKGROUND);
  win_comp->clear();
}

#endif

}  // namespace

int main() {
  test_backdrop_capture_geometry();
#if defined(_WIN32)
  test_windows_d2d_fallback_and_refcount();
#else
  test_windows_portable_lifecycle();
#endif
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_blur_windows_test FAILED (%d failures)\n", g_failures);
    return EXIT_FAILURE;
  }
  std::printf("nv_blur_windows_test PASSED\n");
  return EXIT_SUCCESS;
}
