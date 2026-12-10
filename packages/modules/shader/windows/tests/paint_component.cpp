// Windows Direct2D `WinShaderPaintComponent` unit tests:
//   - P0 regression: verifies `DXGI_FORMAT_B8G8R8A8_UNORM` + `D2D1_ALPHA_MODE_PREMULTIPLIED` and BGRA bytes
//   - P1 regression: verifies COM `AddRef`/`Release` on `ID2D1RenderTarget*` across target swap,
//     `prune_resources`, `clear`, and destructor (prevents dangling address aliasing across device-lost)
#include <nv/shader/windows/paint_component.hpp>
#include "../../cxx/tests/scene_helper.hpp"

#include <array>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>

namespace {

int g_failures = 0;

void check_impl(bool cond, const char* expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL windows/paint_component.cpp:%d: %s\n", line, expr);
    ++g_failures;
  }
}

#define CHECK(expr) check_impl(static_cast<bool>(expr), #expr, __LINE__)

void sync_component(nv::shader_windows::WinShaderPaintComponent& comp, nv::shader_test::ShaderSceneFixture& fx,
                    std::span<const uint32_t> dirty, bool full, std::span<const uint32_t> res_dirty = {}) {
  const auto reader = fx.open_scene();
  nv::host::SceneTables tables;
  tables.bind(reader);
  const auto tbl = reader.find_table(nv::host::Key64{NV_TABLE_SHADER_DESC.key});
  CHECK(tbl.has_value());
  if (!tbl) return;
  nv::host::ResourceUsers res_users;
  nv::host::ResourceBinder binder(res_users, static_cast<uint16_t>(tbl->slot()));
  const nv::host::PaintInvalidator invalidator{nullptr, nullptr};
  comp.prepare_batch(reader, tables, *tbl, dirty, {}, res_dirty, binder, fx.resource_lookup(), invalidator, full);
}

std::vector<uint8_t> make_hlsl_source_bytes(std::string_view hlsl) {
  auto push_u32 = [](std::vector<uint8_t>& out, uint32_t v) {
    const size_t off = out.size();
    out.resize(off + 4u);
    nv_store_u32_le(out.data() + off, v);
  };
  std::vector<uint8_t> out;
  push_u32(out, 0u);
  push_u32(out, 0u);
  push_u32(out, nv::shader_cxx::kLangBitHlsl);
  push_u32(out, 0u);
  push_u32(out, 0u);
  push_u32(out, 0u);
  push_u32(out, 0u);
  push_u32(out, 0u);
  push_u32(out, static_cast<uint32_t>(hlsl.size()));
  out.insert(out.end(), hlsl.begin(), hlsl.end());
  while ((out.size() & 3u) != 0u) out.push_back(0u);
  const uint64_t h = nv::host::xxh64(std::span<const uint8_t>(out).subspan(8u), nv::shader_cxx::kSourceKind.value);
  nv_store_u32_le(out.data() + 0u, static_cast<uint32_t>(h & 0xFFFFFFFFu));
  nv_store_u32_le(out.data() + 4u, static_cast<uint32_t>(h >> 32u));
  return out;
}

void test_portable_hlsl_source_tracking_and_cbuffer_packing() {
  using namespace nv::shader_cxx;
  using namespace nv::shader_windows;

  // 1. Source hash tracking & switch detection across custom HLSL shader updates.
  const auto hlsl_a = make_hlsl_source_bytes("float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1,0,0,1); }");
  const auto hlsl_b = make_hlsl_source_bytes("float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(0,1,0,1); }");
  const auto view_a = ShaderSourceView::decode(hlsl_a);
  const auto view_b = ShaderSourceView::decode(hlsl_b);
  CHECK(view_a.has_value() && view_b.has_value());
  if (!view_a || !view_b) return;
  CHECK(view_a->content_hash() != view_b->content_hash());

  nv::shader_test::ShaderSceneFixture fx;
  fx.set_resource(10u, kSourceKind, hlsl_a);
  const uint32_t nid = fx.add_shader_node({
      .preset = ShaderPreset::Custom,
      .source_id = 10u,
  });

  WinShaderPaintComponent comp;
  const std::array<uint32_t, 1> dirty = {nid};
  sync_component(comp, fx, dirty, true);
  CHECK(comp.has_custom_hlsl_source(nid));
  CHECK(comp.tracked_source_hash(nid) == view_a->content_hash());

  // Updating resource 10u to hlsl_b updates tracked source_hash cleanly.
  fx.set_resource(10u, kSourceKind, hlsl_b);
  sync_component(comp, fx, {}, false, dirty);
  CHECK(comp.has_custom_hlsl_source(nid));
  CHECK(comp.tracked_source_hash(nid) == view_b->content_hash());

  // 2. HLSL cbuffer alignment & reflected std140 packing + negative-cache state transitions.
  CHECK(align_hlsl_cbuffer_bytes(0u) == 0u);
  CHECK(align_hlsl_cbuffer_bytes(12u) == 16u);
  CHECK(align_hlsl_cbuffer_bytes(16u) == 16u);
  CHECK(align_hlsl_cbuffer_bytes(20u) == 32u);

  HlslCbufferLayout layout{};
  layout.aligned_byte_width = align_hlsl_cbuffer_bytes(20u);
  layout.slots = {
      {kBuiltinResolution, "iResolution", 0u, 8u, ReflectedUniformKind::Resolution},
      {kBuiltinTime, "iTime", 8u, 4u, ReflectedUniformKind::Time},
      {kBuiltinScale, "iScale", 12u, 4u, ReflectedUniformKind::Scale},
      {uniform_name_hash("uGain"), "uGain", 16u, 4u, ReflectedUniformKind::Float},
  };
  std::vector<uint8_t> cbuf;
  const CustomUniformInputs inputs{.width = 64.0f, .height = 32.0f, .time_s = 2.5f, .scale = 2.0f, .uniforms = nullptr};
  CHECK(pack_hlsl_cbuffer(layout, inputs, cbuf) == 32u);
  CHECK(cbuf.size() == 32u);
  CHECK(std::bit_cast<float>(nv_load_u32_le(cbuf.data() + 0u)) == 64.0f);
  CHECK(std::bit_cast<float>(nv_load_u32_le(cbuf.data() + 4u)) == 32.0f);
  CHECK(std::bit_cast<float>(nv_load_u32_le(cbuf.data() + 8u)) == 2.5f);
  CHECK(std::bit_cast<float>(nv_load_u32_le(cbuf.data() + 12u)) == 2.0f);
  CHECK(std::bit_cast<float>(nv_load_u32_le(cbuf.data() + 16u)) == 0.0f);

  // 3. Program cache negative-cache transition check (mirrors D3D11HlslRenderer behavior).
  auto noop = [](int&) noexcept {};
  ShaderProgramCache<int, decltype(noop)> pcache(4u, noop);
  int* found = nullptr;
  CHECK(pcache.lookup(view_a->content_hash(), &found) == ProgramCacheLookup::Miss);
  pcache.insert_failed(view_a->content_hash());
  CHECK(pcache.lookup(view_a->content_hash(), &found) == ProgramCacheLookup::Failed);
  CHECK(pcache.insert_compiled(view_b->content_hash(), 42) != nullptr);
  CHECK(pcache.lookup(view_b->content_hash(), &found) == ProgramCacheLookup::Hit && found != nullptr && *found == 42);
}

#if defined(_WIN32)

struct FakeBitmap final : ID2D1Bitmap {
  ULONG refs = 1u;
  int* live_count = nullptr;
  D2D1_PIXEL_FORMAT format{};
  D2D1_SIZE_U size{};
  std::vector<uint8_t> bytes;

  explicit FakeBitmap(int* lc) : live_count(lc) {
    if (live_count != nullptr) ++(*live_count);
  }
  ~FakeBitmap() {
    if (live_count != nullptr) --(*live_count);
  }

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
#if defined(__MINGW32__)
  D2D1_SIZE_F* STDMETHODCALLTYPE GetSize(D2D1_SIZE_F* out) const override {
    *out = D2D1::SizeF(static_cast<FLOAT>(size.width), static_cast<FLOAT>(size.height));
    return out;
  }
  D2D1_SIZE_U* STDMETHODCALLTYPE GetPixelSize(D2D1_SIZE_U* out) const override {
    *out = size;
    return out;
  }
  D2D1_PIXEL_FORMAT* STDMETHODCALLTYPE GetPixelFormat(D2D1_PIXEL_FORMAT* out) const override {
    *out = format;
    return out;
  }
#else
  D2D1_SIZE_F STDMETHODCALLTYPE GetSize() const override {
    return D2D1::SizeF(static_cast<FLOAT>(size.width), static_cast<FLOAT>(size.height));
  }
  D2D1_SIZE_U STDMETHODCALLTYPE GetPixelSize() const override { return size; }
  D2D1_PIXEL_FORMAT STDMETHODCALLTYPE GetPixelFormat() const override { return format; }
#endif
  void STDMETHODCALLTYPE GetDpi(FLOAT* x, FLOAT* y) const override {
    if (x) *x = 96.0f;
    if (y) *y = 96.0f;
  }
  HRESULT STDMETHODCALLTYPE CopyFromBitmap(const D2D1_POINT_2U*, ID2D1Bitmap*, const D2D1_RECT_U*) override {
    return S_OK;
  }
  HRESULT STDMETHODCALLTYPE CopyFromRenderTarget(const D2D1_POINT_2U*, ID2D1RenderTarget*,
                                                 const D2D1_RECT_U*) override {
    return S_OK;
  }
  HRESULT STDMETHODCALLTYPE CopyFromMemory(const D2D1_RECT_U*, const void*, UINT32) override { return S_OK; }
};

struct FakeRenderTarget final : ID2D1RenderTarget {
  ULONG refs = 1u;
  int live_bitmaps = 0;
  int draw_calls = 0;
  DXGI_FORMAT last_format = DXGI_FORMAT_UNKNOWN;
  D2D1_ALPHA_MODE last_alpha = D2D1_ALPHA_MODE_UNKNOWN;
  std::vector<uint8_t> last_pixels;

  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID, void**) override { return E_NOINTERFACE; }
  ULONG STDMETHODCALLTYPE AddRef() override { return ++refs; }
  ULONG STDMETHODCALLTYPE Release() override { return --refs; }
  void STDMETHODCALLTYPE GetFactory(ID2D1Factory** f) const override {
    if (f) *f = nullptr;
  }
  HRESULT STDMETHODCALLTYPE CreateBitmap(D2D1_SIZE_U sz, const void* src, UINT32 pitch,
                                         const D2D1_BITMAP_PROPERTIES* props, ID2D1Bitmap** out) override {
    if (props == nullptr || out == nullptr) return E_INVALIDARG;
    last_format = props->pixelFormat.format;
    last_alpha = props->pixelFormat.alphaMode;
    auto* bmp = new FakeBitmap(&live_bitmaps);
    bmp->format = props->pixelFormat;
    bmp->size = sz;
    if (src != nullptr && pitch > 0u && sz.height > 0u) {
      const auto* p = static_cast<const uint8_t*>(src);
      bmp->bytes.assign(p, p + static_cast<size_t>(pitch) * sz.height);
      last_pixels = bmp->bytes;
    }
    *out = bmp;
    return S_OK;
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
  HRESULT STDMETHODCALLTYPE CreateSolidColorBrush(const D2D1_COLOR_F*, const D2D1_BRUSH_PROPERTIES*,
                                                  ID2D1SolidColorBrush**) override {
    return E_NOTIMPL;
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
  void STDMETHODCALLTYPE FillRectangle(const D2D1_RECT_F*, ID2D1Brush*) override {}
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
                                    const D2D1_RECT_F*) override {
    ++draw_calls;
  }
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
  void STDMETHODCALLTYPE PushAxisAlignedClip(const D2D1_RECT_F*, D2D1_ANTIALIAS_MODE) override {}
  void STDMETHODCALLTYPE PopAxisAlignedClip() override {}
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

void test_windows_d2d_bgra_and_target_refcount() {
  nv::shader_test::ShaderSceneFixture fx;
  const uint32_t nid = fx.add_shader_node({
      .preset = nv::shader_cxx::ShaderPreset::Custom,
      .time_s = 0.0f,
      .flags = nv::shader_cxx::kShaderFlagClipToBounds,
      .border_radius = 0.0f,
  });

  FakeRenderTarget rt1;
  FakeRenderTarget rt2;
  {
    nv::shader_windows::WinShaderPaintComponent comp;
    const std::array<uint32_t, 1> dirty = {nid};
    sync_component(comp, fx, dirty, true);

    nv::win::WinPaintContext ctx1{};
    ctx1.rt = &rt1;
    CHECK(comp.paint(ctx1, nid, NvLayoutRect{0.0f, 0.0f, 8.0f, 8.0f}));
    // P0: BGRA pixel format + premultiplied alpha + BGRA channel byte order for Custom fallback (15,23,42,255).
    CHECK(rt1.last_format == DXGI_FORMAT_B8G8R8A8_UNORM);
    CHECK(rt1.last_alpha == D2D1_ALPHA_MODE_PREMULTIPLIED);
    CHECK(rt1.last_pixels.size() == 8u * 8u * 4u);
    CHECK(rt1.last_pixels[0] == 42u && rt1.last_pixels[1] == 23u && rt1.last_pixels[2] == 15u &&
          rt1.last_pixels[3] == 255u);
    // P1: COM reference held on rt1.
    CHECK(rt1.refs == 2u);
    CHECK(rt1.live_bitmaps == 1);
    CHECK(comp.cached_bitmap_count() == 1u);

    // Target swap releases rt1's bitmap and rt1's COM ref, then AddRefs rt2.
    nv::win::WinPaintContext ctx2{};
    ctx2.rt = &rt2;
    CHECK(comp.paint(ctx2, nid, NvLayoutRect{0.0f, 0.0f, 8.0f, 8.0f}));
    CHECK(rt1.refs == 1u);
    CHECK(rt1.live_bitmaps == 0);
    CHECK(rt2.refs == 2u);
    CHECK(rt2.live_bitmaps == 1);

    // prune_resources releases bitmaps and COM ref without dropping node state.
    comp.prune_resources();
    CHECK(rt2.refs == 1u);
    CHECK(rt2.live_bitmaps == 0);
    CHECK(comp.cached_bitmap_count() == 0u);

    // Repainting after prune re-acquires rt2 cleanly; destructor must release it.
    CHECK(comp.paint(ctx2, nid, NvLayoutRect{0.0f, 0.0f, 8.0f, 8.0f}));
    CHECK(rt2.refs == 2u);
    CHECK(rt2.live_bitmaps == 1);
  }
  CHECK(rt1.refs == 1u && rt1.live_bitmaps == 0);
  CHECK(rt2.refs == 1u && rt2.live_bitmaps == 0);
}

#else

void test_windows_non_win32_stub() {
  nv::shader_test::ShaderSceneFixture fx;
  const uint32_t nid = fx.add_shader_node({.preset = nv::shader_cxx::ShaderPreset::MeshGradient});
  nv::shader_windows::WinShaderPaintComponent comp;
  CHECK(comp.table_key() == NV_TABLE_SHADER_DESC.key);
  CHECK(comp.watches_visual());
  const std::array<uint32_t, 1> dirty = {nid};
  sync_component(comp, fx, dirty, true);
  nv::win::WinPaintContext ctx{};
  CHECK(!comp.paint(ctx, nid, NvLayoutRect{0.0f, 0.0f, 16.0f, 16.0f}));
  comp.prune_resources();
  comp.trim_memory(NV_MEMORY_PRESSURE_BACKGROUND);
  comp.clear();
}

#endif

}  // namespace

int main() {
  test_portable_hlsl_source_tracking_and_cbuffer_packing();
#if defined(_WIN32)
  test_windows_d2d_bgra_and_target_refcount();
#else
  test_windows_non_win32_stub();
#endif
  if (g_failures != 0) {
    std::fprintf(stderr, "nv_shader_windows_test FAILED (%d failures)\n", g_failures);
    return EXIT_FAILURE;
  }
  std::printf("nv_shader_windows_test PASSED\n");
  return EXIT_SUCCESS;
}
