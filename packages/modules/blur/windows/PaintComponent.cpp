// `nv.blur_surface` Windows Direct2D `PaintComponent`: `CLSID_D2D1GaussianBlur` `ID2D1Effect`
// over backdrop capture (or `CLSID_D2D1Flood` frosted plate when the target surface cannot be read),
// rounded / G2 continuous squircle clip, explicit tint overlay, and tint fallback on D2D 1.0 targets.
#include <nv/blur/windows/paint_component.hpp>

#include <nv/host/core_resources.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <cmath>

#if defined(_WIN32)
#include <d2d1effects.h>
#endif

namespace nv::blur_windows {

#if defined(_WIN32)
namespace {

constexpr float kMaxD2DBlurSigma = 250.0f;

[[nodiscard]] D2D1_COLOR_F to_d2d_color(host::Rgba c) noexcept {
  return D2D1::ColorF(static_cast<float>(c.r()) / 255.0f, static_cast<float>(c.g()) / 255.0f,
                      static_cast<float>(c.b()) / 255.0f, static_cast<float>(c.a()) / 255.0f);
}

[[nodiscard]] ID2D1Geometry* build_clip_geometry(ID2D1Factory* factory, const D2D1_RECT_F& bounds, float radius,
                                                 uint8_t corner_curve) noexcept {
  if (factory == nullptr || radius <= 0.0f) return nullptr;
  if (corner_curve == NV_CORNER_CURVE_CONTINUOUS) {
    ID2D1PathGeometry* path = nullptr;
    ID2D1GeometrySink* sink = nullptr;
    if (SUCCEEDED(factory->CreatePathGeometry(&path)) && path != nullptr && SUCCEEDED(path->Open(&sink)) &&
        sink != nullptr) {
      host::emit_continuous_rrect(
          bounds.left, bounds.top, bounds.right - bounds.left, bounds.bottom - bounds.top, radius,
          [sink](float x, float y) { sink->BeginFigure(D2D1::Point2F(x, y), D2D1_FIGURE_BEGIN_FILLED); },
          [sink](float x, float y) { sink->AddLine(D2D1::Point2F(x, y)); },
          [sink](float c1x, float c1y, float c2x, float c2y, float x, float y) {
            sink->AddBezier(D2D1::BezierSegment(D2D1::Point2F(c1x, c1y), D2D1::Point2F(c2x, c2y),
                                                D2D1::Point2F(x, y)));
          },
          [sink]() { sink->EndFigure(D2D1_FIGURE_END_CLOSED); });
      const HRESULT hr = sink->Close();
      sink->Release();
      if (SUCCEEDED(hr)) return path;
      path->Release();
    } else {
      if (sink != nullptr) sink->Release();
      if (path != nullptr) path->Release();
    }
  }
  ID2D1RoundedRectangleGeometry* rrect = nullptr;
  const D2D1_ROUNDED_RECT rr = D2D1::RoundedRect(bounds, radius, radius);
  if (FAILED(factory->CreateRoundedRectangleGeometry(&rr, &rrect))) return nullptr;
  return rrect;
}

void fill_rect_with_color(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* shared_brush, const D2D1_RECT_F& dst,
                          host::Rgba color) noexcept {
  if (rt == nullptr || color.a() == 0u) return;
  const D2D1_COLOR_F d2d_c = to_d2d_color(color);
  if (shared_brush != nullptr) {
    shared_brush->SetColor(d2d_c);
    rt->FillRectangle(&dst, shared_brush);
    return;
  }
  ID2D1SolidColorBrush* transient = nullptr;
  if (SUCCEEDED(rt->CreateSolidColorBrush(d2d_c, &transient)) && transient != nullptr) {
    rt->FillRectangle(&dst, transient);
    transient->Release();
  }
}

}  // namespace
#endif

WinBlurPaintComponent::~WinBlurPaintComponent() noexcept { clear(); }

void WinBlurPaintComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                                          const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                                          std::span<const uint32_t> detached_owners,
                                          std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder&,
                                          host::ResourceLookup, host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, invalidator, full);
}

#if defined(_WIN32)
void WinBlurPaintComponent::release_target() noexcept {
  if (backdrop_copy_ != nullptr) {
    backdrop_copy_->Release();
    backdrop_copy_ = nullptr;
  }
  backdrop_copy_w_ = 0u;
  backdrop_copy_h_ = 0u;
  if (blur_effect_ != nullptr) {
    blur_effect_->Release();
    blur_effect_ = nullptr;
  }
  if (flood_effect_ != nullptr) {
    flood_effect_->Release();
    flood_effect_ = nullptr;
  }
  if (dc_ != nullptr) {
    dc_->Release();
    dc_ = nullptr;
  }
  if (target_ != nullptr) {
    target_->Release();
    target_ = nullptr;
  }
}

void WinBlurPaintComponent::bind_target(ID2D1RenderTarget* rt, ID2D1DeviceContext* dc) noexcept {
  if (rt == target_ && dc == dc_) return;
  release_target();
  target_ = rt;
  if (target_ != nullptr) target_->AddRef();
  dc_ = dc;
  if (dc_ != nullptr) dc_->AddRef();
}

bool WinBlurPaintComponent::ensure_effects(ID2D1DeviceContext* dc) noexcept {
  if (dc == nullptr) return false;
  if (blur_effect_ == nullptr) {
    if (FAILED(dc->CreateEffect(CLSID_D2D1GaussianBlur, &blur_effect_)) || blur_effect_ == nullptr) {
      if (blur_effect_ != nullptr) {
        blur_effect_->Release();
        blur_effect_ = nullptr;
      }
      return false;
    }
  }
  return true;
}

ID2D1Image* WinBlurPaintComponent::capture_or_flood_backdrop(ID2D1DeviceContext* dc,
                                                             const blur_cxx::BlurSurfaceState& entry,
                                                             const D2D1_RECT_F& dst) noexcept {
  if (dc == nullptr) return nullptr;

  // 1) Try copying live backdrop pixels when the current D2D target is a readable ID2D1Bitmap.
  ID2D1Image* target_img = nullptr;
  dc->GetTarget(&target_img);
  if (target_img != nullptr) {
    ID2D1Bitmap* target_bmp = nullptr;
    if (SUCCEEDED(target_img->QueryInterface(__uuidof(ID2D1Bitmap), reinterpret_cast<void**>(&target_bmp))) &&
        target_bmp != nullptr) {
      D2D1_MATRIX_3X2_F xform = D2D1::Matrix3x2F::Identity();
      dc->GetTransform(&xform);
      FLOAT dpi_x = 96.0f;
      FLOAT dpi_y = 96.0f;
      dc->GetDpi(&dpi_x, &dpi_y);
      const float sx = dpi_x / 96.0f;
      const float sy = dpi_y / 96.0f;
      const D2D1_SIZE_U bmp_px = target_bmp->GetPixelSize();
      const float p_left = (dst.left * xform._11 + dst.top * xform._21 + xform._31) * sx;
      const float p_top = (dst.left * xform._12 + dst.top * xform._22 + xform._32) * sy;
      const float p_right = (dst.right * xform._11 + dst.bottom * xform._21 + xform._31) * sx;
      const float p_bottom = (dst.right * xform._12 + dst.bottom * xform._22 + xform._32) * sy;
      const LONG x0 = std::clamp<LONG>(static_cast<LONG>(std::floor(std::min(p_left, p_right))), 0,
                                       static_cast<LONG>(bmp_px.width));
      const LONG y0 = std::clamp<LONG>(static_cast<LONG>(std::floor(std::min(p_top, p_bottom))), 0,
                                       static_cast<LONG>(bmp_px.height));
      const LONG x1 = std::clamp<LONG>(static_cast<LONG>(std::ceil(std::max(p_left, p_right))), x0,
                                       static_cast<LONG>(bmp_px.width));
      const LONG y1 = std::clamp<LONG>(static_cast<LONG>(std::ceil(std::max(p_top, p_bottom))), y0,
                                       static_cast<LONG>(bmp_px.height));
      const UINT32 cw = static_cast<UINT32>(x1 - x0);
      const UINT32 ch = static_cast<UINT32>(y1 - y0);
      if (cw > 0u && ch > 0u) {
        if (backdrop_copy_ == nullptr || backdrop_copy_w_ != cw || backdrop_copy_h_ != ch) {
          if (backdrop_copy_ != nullptr) {
            backdrop_copy_->Release();
            backdrop_copy_ = nullptr;
          }
          const D2D1_BITMAP_PROPERTIES1 props = D2D1::BitmapProperties1(
              D2D1_BITMAP_OPTIONS_NONE, target_bmp->GetPixelFormat(), dpi_x, dpi_y);
          ID2D1Bitmap1* bmp1 = nullptr;
          if (SUCCEEDED(dc->CreateBitmap(D2D1::SizeU(cw, ch), nullptr, 0u, &props, &bmp1)) && bmp1 != nullptr) {
            backdrop_copy_ = bmp1;
            backdrop_copy_w_ = cw;
            backdrop_copy_h_ = ch;
          } else if (bmp1 != nullptr) {
            bmp1->Release();
          }
        }
        if (backdrop_copy_ != nullptr) {
          const D2D1_POINT_2U dest_pt = D2D1::Point2U(0u, 0u);
          const D2D1_RECT_U src_rc = D2D1::RectU(static_cast<UINT32>(x0), static_cast<UINT32>(y0),
                                                 static_cast<UINT32>(x1), static_cast<UINT32>(y1));
          if (SUCCEEDED(backdrop_copy_->CopyFromBitmap(&dest_pt, target_bmp, &src_rc))) {
            target_bmp->Release();
            target_img->Release();
            backdrop_copy_->AddRef();
            return backdrop_copy_;
          }
        }
      }
      target_bmp->Release();
    }
    target_img->Release();
  }

  // 2) Fallback input: `CLSID_D2D1Flood` filled with premultiplied material frost color so
  //    `CLSID_D2D1GaussianBlur` always runs cleanly even on non-readable swapchain backbuffers.
  if (flood_effect_ == nullptr) {
    if (FAILED(dc->CreateEffect(CLSID_D2D1Flood, &flood_effect_)) || flood_effect_ == nullptr) {
      if (flood_effect_ != nullptr) {
        flood_effect_->Release();
        flood_effect_ = nullptr;
      }
      return nullptr;
    }
  }
  const host::Rgba frost =
      blur_cxx::scale_alpha(blur_cxx::material_frost_tint(entry.row.material, entry.row.intensity), entry.opacity);
  const D2D1_COLOR_F c = to_d2d_color(frost);
  if (FAILED(flood_effect_->SetValue(D2D1_FLOOD_PROP_COLOR, D2D1::Vector4F(c.r * c.a, c.g * c.a, c.b * c.a, c.a)))) {
    return nullptr;
  }
  ID2D1Image* out = nullptr;
  flood_effect_->GetOutput(&out);
  return out;
}
#endif

bool WinBlurPaintComponent::paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) {
#if defined(_WIN32)
  if (ctx.rt == nullptr) return false;
  if (!std::isfinite(content_rect.width) || !std::isfinite(content_rect.height) || content_rect.width <= 0.0f ||
      content_rect.height <= 0.0f) {
    return false;
  }
  const blur_cxx::BlurSurfaceState* entry = state_.find(node_id);
  if (entry == nullptr || !entry->has_effect()) return false;

  bind_target(ctx.rt, ctx.dc);

  const D2D1_RECT_F dst = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                      content_rect.y + content_rect.height);
  const float radius = entry->clamped_radius(content_rect.width, content_rect.height);
  const float sigma = std::clamp(entry->blur_radius_px(), 0.0f, kMaxD2DBlurSigma);
  const auto tint = entry->effective_tint();

  auto draw_body = [&]() -> bool {
    bool drew = false;
    if (ctx.dc != nullptr && sigma > 0.0f && ensure_effects(ctx.dc)) {
      ID2D1Image* input = capture_or_flood_backdrop(ctx.dc, *entry, dst);
      if (input != nullptr) {
        blur_effect_->SetInput(0, input);
        const HRESULT hr_sd = blur_effect_->SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, sigma);
        const HRESULT hr_bm = blur_effect_->SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, D2D1_BORDER_MODE_HARD);
        // `D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED` is `1u` (omitted from some MinGW-w64 headers).
        constexpr UINT32 kBlurOptimizationBalanced = 1u;
        const HRESULT hr_op =
            blur_effect_->SetValue(D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION, kBlurOptimizationBalanced);
        if (SUCCEEDED(hr_sd) && SUCCEEDED(hr_bm) && SUCCEEDED(hr_op)) {
          ID2D1Image* blurred = nullptr;
          blur_effect_->GetOutput(&blurred);
          if (blurred != nullptr) {
            const D2D1_POINT_2F origin = D2D1::Point2F(dst.left, dst.top);
            ctx.dc->DrawImage(blurred, &origin, nullptr, D2D1_INTERPOLATION_MODE_LINEAR,
                              D2D1_COMPOSITE_MODE_SOURCE_OVER);
            blurred->Release();
            drew = true;
          }
        }
        blur_effect_->SetInput(0, nullptr);
        input->Release();
      }
    }

    if (!drew && sigma > 0.0f) {
      // D2D 1.0 / effect-unavailable fallback: fill translucent frosted plate.
      const host::Rgba frost =
          blur_cxx::scale_alpha(blur_cxx::material_frost_tint(entry->row.material, entry->row.intensity),
                                entry->opacity);
      if (frost.a() > 0u) {
        fill_rect_with_color(ctx.rt, ctx.brush, dst, frost);
        drew = true;
      }
    }

    if (tint.has_value()) {
      const host::Rgba scaled = blur_cxx::scale_alpha(*tint, entry->opacity);
      if (scaled.a() > 0u) {
        fill_rect_with_color(ctx.rt, ctx.brush, dst, scaled);
        drew = true;
      }
    }
    return drew;
  };

  bool painted = false;
  if (radius > 0.0f && ctx.factory != nullptr) {
    ID2D1Geometry* mask = build_clip_geometry(ctx.factory, dst, radius, entry->corner_curve);
    ID2D1Layer* layer = nullptr;
    if (mask != nullptr && SUCCEEDED(ctx.rt->CreateLayer(&layer)) && layer != nullptr) {
      const D2D1_LAYER_PARAMETERS params = D2D1::LayerParameters(
          dst, mask, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1::IdentityMatrix(), 1.0f, nullptr, D2D1_LAYER_OPTIONS_NONE);
      ctx.rt->PushLayer(&params, layer);
      painted = draw_body();
      ctx.rt->PopLayer();
      layer->Release();
      mask->Release();
      return painted;
    }
    if (layer != nullptr) layer->Release();
    if (mask != nullptr) mask->Release();
  }

  ctx.rt->PushAxisAlignedClip(&dst, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  painted = draw_body();
  ctx.rt->PopAxisAlignedClip();
  return painted;
#else
  (void)ctx;
  (void)node_id;
  (void)content_rect;
  return false;
#endif
}

void WinBlurPaintComponent::clear() noexcept {
  state_.clear();
#if defined(_WIN32)
  release_target();
#endif
}

void WinBlurPaintComponent::prune_resources() noexcept {
#if defined(_WIN32)
  release_target();
#endif
}

void WinBlurPaintComponent::on_memory_pressure(NvMemoryPressureLevel level) noexcept {
  if (level >= NV_MEMORY_PRESSURE_BACKGROUND) prune_resources();
}

std::unique_ptr<nv::win::WinPaintComponent> make_blur_paint_component() {
  return std::make_unique<WinBlurPaintComponent>();
}

}  // namespace nv::blur_windows
