// Standalone Windows Direct2D `GlassRenderer` + thin `WinGlassPaintComponent` Scene Adapter.
#include <nv/glass/windows/paint_component.hpp>

#include <nv/host/core_resources.hpp>

#include <algorithm>
#include <cmath>

#if defined(_WIN32)
#include <d2d1effects.h>
#endif

namespace nv::glass_windows {

#if defined(_WIN32)
namespace {

constexpr UINT32 kScalePropScale = 0u;
constexpr UINT32 kScalePropInterpolationMode = 2u;
constexpr UINT32 kScaleInterpLinear = 1u;
constexpr UINT32 kSaturationPropSaturation = 0u;

[[nodiscard]] D2D1_COLOR_F to_d2d_color(host::Rgba c) noexcept {
  return D2D1::ColorF(static_cast<float>(c.r()) / 255.0f, static_cast<float>(c.g()) / 255.0f,
                      static_cast<float>(c.b()) / 255.0f, static_cast<float>(c.a()) / 255.0f);
}

void draw_specular_rim(ID2D1RenderTarget* rt, const D2D1_RECT_F& dst, float radius, float specular) noexcept {
  if (rt == nullptr || specular <= 0.01f) return;
  const D2D1_GRADIENT_STOP stops[3] = {
      {0.0f, D2D1::ColorF(1.0f, 1.0f, 1.0f, std::clamp(0.72f * specular, 0.0f, 0.95f))},
      {0.48f, D2D1::ColorF(1.0f, 1.0f, 1.0f, std::clamp(0.14f * specular, 0.0f, 0.40f))},
      {1.0f, D2D1::ColorF(1.0f, 1.0f, 1.0f, std::clamp(0.46f * specular, 0.0f, 0.78f))},
  };
  ID2D1GradientStopCollection* stop_col = nullptr;
  if (FAILED(rt->CreateGradientStopCollection(stops, 3u, &stop_col)) || stop_col == nullptr) return;
  ID2D1LinearGradientBrush* rim_brush = nullptr;
  const D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES props =
      D2D1::LinearGradientBrushProperties(D2D1::Point2F(dst.left, dst.top), D2D1::Point2F(dst.right, dst.bottom));
  if (SUCCEEDED(rt->CreateLinearGradientBrush(props, stop_col, &rim_brush)) && rim_brush != nullptr) {
    const D2D1_RECT_F inset = D2D1::RectF(dst.left + 0.75f, dst.top + 0.75f, dst.right - 0.75f, dst.bottom - 0.75f);
    if (radius > 0.0f) {
      const float r = std::max(0.0f, radius - 0.75f);
      rt->DrawRoundedRectangle(D2D1::RoundedRect(inset, r, r), rim_brush, 1.25f);
    } else {
      rt->DrawRectangle(inset, rim_brush, 1.25f);
    }
    rim_brush->Release();
  }
  stop_col->Release();
}

}  // namespace

void GlassRenderer::release_target() noexcept {
  auto release = [](auto*& p) {
    if (p != nullptr) {
      p->Release();
      p = nullptr;
    }
  };
  release(full_copy_);
  release(mip0_);
  release(mip1_);
  pyramid_src_w_ = 0u;
  pyramid_src_h_ = 0u;
  pyramid_dirty_ = true;
  painted_this_frame_.clear();
  release(disp_bitmap_);
  disp_key_ = 0u;
  release(scale_effect_);
  release(blur_effect_);
  release(crop_effect_);
  release(sat_effect_);
  release(disp_effect_);
  release(dc_);
  release(target_);
}

void GlassRenderer::bind_target(ID2D1RenderTarget* rt, ID2D1DeviceContext* dc) noexcept {
  if (rt == target_ && dc == dc_) return;
  release_target();
  target_ = rt;
  if (target_ != nullptr) target_->AddRef();
  dc_ = dc;
  if (dc_ != nullptr) dc_->AddRef();
}

bool GlassRenderer::ensure_effects(ID2D1DeviceContext* dc) noexcept {
  if (dc == nullptr) return false;
  if (scale_effect_ == nullptr && FAILED(dc->CreateEffect(CLSID_D2D1Scale, &scale_effect_))) return false;
  if (blur_effect_ == nullptr && FAILED(dc->CreateEffect(CLSID_D2D1GaussianBlur, &blur_effect_))) return false;
  if (crop_effect_ == nullptr) {
    (void)dc->CreateEffect(CLSID_D2D1Crop, &crop_effect_);
  }
  if (sat_effect_ == nullptr) {
    (void)dc->CreateEffect(CLSID_D2D1Saturation, &sat_effect_);
  }
  if (disp_effect_ == nullptr) {
    (void)dc->CreateEffect(CLSID_D2D1DisplacementMap, &disp_effect_);
  }
  return scale_effect_ != nullptr && blur_effect_ != nullptr;
}

bool GlassRenderer::ensure_backdrop_pyramid(ID2D1DeviceContext* dc, ID2D1Bitmap* target_bmp,
                                            uint32_t surface_key) noexcept {
  if (dc == nullptr || target_bmp == nullptr) return false;
  const D2D1_SIZE_U sz = target_bmp->GetPixelSize();
  if (sz.width == 0u || sz.height == 0u) return false;

  if (painted_this_frame_.contains(surface_key)) {
    pyramid_dirty_ = true;
    painted_this_frame_.clear();
  }
  const bool size_changed = (pyramid_src_w_ != sz.width || pyramid_src_h_ != sz.height);
  if (!pyramid_dirty_ && !size_changed && mip0_ != nullptr && mip1_ != nullptr) {
    painted_this_frame_.insert(surface_key);
    return true;
  }

  FLOAT dpi_x = 96.0f, dpi_y = 96.0f;
  dc->GetDpi(&dpi_x, &dpi_y);
  const D2D1_PIXEL_FORMAT fmt = target_bmp->GetPixelFormat();
  if (size_changed || full_copy_ == nullptr || mip0_ == nullptr || mip1_ == nullptr) {
    auto release = [](ID2D1Bitmap1*& p) {
      if (p != nullptr) {
        p->Release();
        p = nullptr;
      }
    };
    release(full_copy_);
    release(mip0_);
    release(mip1_);
    const D2D1_BITMAP_PROPERTIES1 src_props = D2D1::BitmapProperties1(D2D1_BITMAP_OPTIONS_NONE, fmt, dpi_x, dpi_y);
    const D2D1_BITMAP_PROPERTIES1 mip_props =
        D2D1::BitmapProperties1(D2D1_BITMAP_OPTIONS_TARGET, fmt, dpi_x, dpi_y);
    const uint32_t w0 = std::max(1u, (sz.width + 1u) / 2u);
    const uint32_t h0 = std::max(1u, (sz.height + 1u) / 2u);
    const uint32_t w1 = std::max(1u, (w0 + 1u) / 2u);
    const uint32_t h1 = std::max(1u, (h0 + 1u) / 2u);
    if (FAILED(dc->CreateBitmap(sz, nullptr, 0u, &src_props, &full_copy_)) ||
        FAILED(dc->CreateBitmap(D2D1::SizeU(w0, h0), nullptr, 0u, &mip_props, &mip0_)) ||
        FAILED(dc->CreateBitmap(D2D1::SizeU(w1, h1), nullptr, 0u, &mip_props, &mip1_))) {
      release(full_copy_);
      release(mip0_);
      release(mip1_);
      return false;
    }
    pyramid_src_w_ = sz.width;
    pyramid_src_h_ = sz.height;
  }

  const D2D1_POINT_2U origin = D2D1::Point2U(0u, 0u);
  const D2D1_RECT_U full_rc = D2D1::RectU(0u, 0u, sz.width, sz.height);
  if (FAILED(full_copy_->CopyFromBitmap(&origin, target_bmp, &full_rc))) return false;

  ID2D1Image* saved_target = nullptr;
  dc->GetTarget(&saved_target);
  D2D1_MATRIX_3X2_F saved_xform = D2D1::Matrix3x2F::Identity();
  dc->GetTransform(&saved_xform);
  dc->SetTransform(D2D1::Matrix3x2F::Identity());

  dc->SetTarget(mip0_);
  scale_effect_->SetInput(0, full_copy_);
  scale_effect_->SetValue(kScalePropScale, D2D1::Vector2F(0.5f, 0.5f));
  scale_effect_->SetValue(kScalePropInterpolationMode, kScaleInterpLinear);
  blur_effect_->SetInputEffect(0, scale_effect_);
  blur_effect_->SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, 2.0f);
  blur_effect_->SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, D2D1_BORDER_MODE_HARD);
  dc->DrawImage(blur_effect_, D2D1::Point2F(0.0f, 0.0f), D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_COPY);

  dc->SetTarget(mip1_);
  scale_effect_->SetInput(0, mip0_);
  scale_effect_->SetValue(kScalePropScale, D2D1::Vector2F(0.5f, 0.5f));
  blur_effect_->SetInputEffect(0, scale_effect_);
  blur_effect_->SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, 3.0f);
  dc->DrawImage(blur_effect_, D2D1::Point2F(0.0f, 0.0f), D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_COPY);

  dc->SetTarget(saved_target);
  dc->SetTransform(saved_xform);
  if (saved_target != nullptr) saved_target->Release();

  pyramid_dirty_ = false;
  ++pyramid_builds_;
  painted_this_frame_.insert(surface_key);
  return true;
}

ID2D1Bitmap* GlassRenderer::ensure_displacement_bitmap(ID2D1DeviceContext* dc, float w, float h, float radius,
                                                       float refraction) noexcept {
  if (dc == nullptr || refraction <= 0.01f) return nullptr;
  constexpr uint32_t kDim = NV_GLASS_DISPLACEMENT_MAP_DIM;
  const uint64_t key = (static_cast<uint64_t>(std::lround(w)) << 40) ^
                       (static_cast<uint64_t>(std::lround(h)) << 20) ^
                       (static_cast<uint64_t>(std::lround(radius * 4.0f)) << 8) ^
                       static_cast<uint64_t>(std::lround(refraction * 100.0f));
  if (disp_bitmap_ != nullptr && disp_key_ == key) return disp_bitmap_;
  if (disp_bitmap_ != nullptr) {
    disp_bitmap_->Release();
    disp_bitmap_ = nullptr;
  }
  disp_scratch_.resize(size_t(kDim) * size_t(kDim) * 4u);
  glass_cxx::fill_lens_displacement_bgra(kDim, kDim, w, h, radius, refraction, disp_scratch_);
  const D2D1_BITMAP_PROPERTIES1 props = D2D1::BitmapProperties1(
      D2D1_BITMAP_OPTIONS_NONE, D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_IGNORE), 96.0f, 96.0f);
  ID2D1Bitmap1* bmp = nullptr;
  if (SUCCEEDED(dc->CreateBitmap(D2D1::SizeU(kDim, kDim), disp_scratch_.data(), kDim * 4u, &props, &bmp)) &&
      bmp != nullptr) {
    disp_bitmap_ = bmp;
    disp_key_ = key;
  }
  return disp_bitmap_;
}

bool GlassRenderer::paint(ID2D1RenderTarget* rt, ID2D1RenderTarget* resource_target, ID2D1SolidColorBrush* shared_brush,
                          const glass_cxx::GlassSurfaceState& state, float x, float y, float width, float height,
                          uint32_t surface_key) noexcept {
  if (rt == nullptr || !state.has_effect()) return false;
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return false;

  ID2D1DeviceContext* dc = nullptr;
  (void)rt->QueryInterface(__uuidof(ID2D1DeviceContext), reinterpret_cast<void**>(&dc));
  bind_target(resource_target != nullptr ? resource_target : rt, dc);

  const glass_cxx::GlassOptics optics = state.row.optics();
  const D2D1_RECT_F dst = D2D1::RectF(x, y, x + width, y + height);
  const float radius = state.clamped_radius(width, height);

  bool drew_backdrop = false;
  if (dc != nullptr && ensure_effects(dc)) {
    ID2D1Image* target_img = nullptr;
    dc->GetTarget(&target_img);
    ID2D1Bitmap* target_bmp = nullptr;
    if (target_img != nullptr) {
      (void)target_img->QueryInterface(__uuidof(ID2D1Bitmap), reinterpret_cast<void**>(&target_bmp));
    }
    if (target_bmp != nullptr && ensure_backdrop_pyramid(dc, target_bmp, surface_key)) {
      const bool use_mip0 = optics.blur_sigma <= 6.5f;
      ID2D1Bitmap1* mip = use_mip0 ? mip0_ : mip1_;
      const float upsample = use_mip0 ? 2.0f : 4.0f;

      scale_effect_->SetInput(0, mip);
      scale_effect_->SetValue(kScalePropScale, D2D1::Vector2F(upsample, upsample));
      scale_effect_->SetValue(kScalePropInterpolationMode, kScaleInterpLinear);
      ID2D1Effect* head = scale_effect_;
      if (sat_effect_ != nullptr) {
        sat_effect_->SetInputEffect(0, head);
        sat_effect_->SetValue(kSaturationPropSaturation, optics.saturation);
        head = sat_effect_;
      }
      if (disp_effect_ != nullptr && optics.displacement_px > 0.5f) {
        if (ID2D1Bitmap* map = ensure_displacement_bitmap(dc, width, height, radius, optics.refraction)) {
          disp_effect_->SetInputEffect(0, head);
          disp_effect_->SetInput(1, map);
          disp_effect_->SetValue(D2D1_DISPLACEMENTMAP_PROP_SCALE, optics.displacement_px);
          disp_effect_->SetValue(D2D1_DISPLACEMENTMAP_PROP_X_CHANNEL_SELECT, D2D1_CHANNEL_SELECTOR_R);
          disp_effect_->SetValue(D2D1_DISPLACEMENTMAP_PROP_Y_CHANNEL_SELECT, D2D1_CHANNEL_SELECTOR_G);
          head = disp_effect_;
        }
      }
      dc->PushAxisAlignedClip(dst, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
      dc->DrawImage(head, D2D1::Point2F(0.0f, 0.0f));
      dc->PopAxisAlignedClip();
      drew_backdrop = true;
    }
    if (target_bmp != nullptr) target_bmp->Release();
    if (target_img != nullptr) target_img->Release();
  }
  if (dc != nullptr) dc->Release();

  const auto fill_overlay = [&](D2D1_COLOR_F color) {
    if (shared_brush != nullptr) {
      shared_brush->SetColor(color);
      rt->FillRectangle(&dst, shared_brush);
    } else {
      ID2D1SolidColorBrush* tmp = nullptr;
      if (SUCCEEDED(rt->CreateSolidColorBrush(color, &tmp)) && tmp != nullptr) {
        rt->FillRectangle(&dst, tmp);
        tmp->Release();
      }
    }
  };
  const float wash_a = drew_backdrop ? optics.base_tint_alpha : std::max(0.28f, optics.base_tint_alpha + 0.14f);
  fill_overlay(D2D1::ColorF(1.0f, 1.0f, 1.0f, wash_a));
  if (const auto tint = state.row.effective_tint()) {
    fill_overlay(to_d2d_color(*tint));
  }
  draw_specular_rim(rt, dst, radius, optics.specular);
  return true;
}
#else
bool GlassRenderer::paint(const glass_cxx::GlassSurfaceState& state, float, float, float width, float height,
                          uint32_t surface_key) noexcept {
  if (!state.has_effect()) return false;
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return false;
  if (painted_this_frame_.contains(surface_key)) {
    pyramid_dirty_ = true;
    painted_this_frame_.clear();
  }
  if (pyramid_dirty_) {
    pyramid_dirty_ = false;
    ++pyramid_builds_;
  }
  painted_this_frame_.insert(surface_key);
  return true;
}
#endif

void GlassRenderer::clear() noexcept {
  painted_this_frame_.clear();
  pyramid_dirty_ = true;
#if defined(_WIN32)
  release_target();
  disp_scratch_.clear();
#endif
}

void GlassRenderer::release_cached_resources() noexcept {
#if defined(_WIN32)
  release_target();
  disp_scratch_.clear();
  disp_scratch_.shrink_to_fit();
#endif
}

WinGlassPaintComponent::~WinGlassPaintComponent() noexcept { clear(); }

void WinGlassPaintComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                                           const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                                           std::span<const uint32_t> detached_owners,
                                           std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder&,
                                           host::ResourceLookup, host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, invalidator, full);
  if (full || !dirty_owners.empty() || !detached_owners.empty() || !resource_dirty_owners.empty()) {
    renderer_.invalidate_pyramid();
  }
}

bool WinGlassPaintComponent::paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) {
  const auto* entry = state_.find(node_id);
  if (entry == nullptr) return false;
#if defined(_WIN32)
  return renderer_.paint(ctx.rt, ctx.resource_target(), ctx.brush, *entry, content_rect.x, content_rect.y,
                         content_rect.width, content_rect.height, node_id);
#else
  (void)ctx;
  return renderer_.paint(*entry, content_rect.x, content_rect.y, content_rect.width, content_rect.height, node_id);
#endif
}

void WinGlassPaintComponent::clear() noexcept {
  state_.clear();
  renderer_.clear();
}

void WinGlassPaintComponent::prune_resources() noexcept {}

void WinGlassPaintComponent::on_memory_pressure(NvMemoryPressureLevel level) noexcept {
  if (level == NV_MEMORY_PRESSURE_BACKGROUND || level == NV_MEMORY_PRESSURE_CRITICAL) {
    renderer_.release_cached_resources();
  }
}

std::unique_ptr<nv::win::WinPaintComponent> make_glass_paint_component() {
  return std::make_unique<WinGlassPaintComponent>();
}

}  // namespace nv::glass_windows
