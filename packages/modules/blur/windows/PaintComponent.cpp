// `nv.blur_surface` Windows Direct2D `PaintComponent`: `CLSID_D2D1GaussianBlur` `ID2D1Effect`
// over a `ceil(3 * sigma)`-padded device-space backdrop capture (drawn with identity transform at
// the exact unshifted DIP origin) or `CLSID_D2D1Flood` frosted plate fallback, plus explicit tint
// overlay and tint fallback on D2D 1.0 targets.
#include <nv/blur/windows/paint_component.hpp>

#include <nv/host/core_resources.hpp>

#include <algorithm>
#include <array>
#include <cmath>

#if defined(_WIN32)
#include <d2d1effects.h>
#endif

namespace nv::blur_windows {

BackdropCaptureRect compute_backdrop_capture_rect(const NvLayoutRect& dst, const Matrix2D& xform, float dpi_x,
                                                  float dpi_y, uint32_t bmp_w, uint32_t bmp_h,
                                                  float sigma_dip) noexcept {
  BackdropCaptureRect out{};
  if (bmp_w == 0u || bmp_h == 0u) return out;
  if (!std::isfinite(dst.x) || !std::isfinite(dst.y) || !std::isfinite(dst.width) || !std::isfinite(dst.height) ||
      dst.width <= 0.0f || dst.height <= 0.0f) {
    return out;
  }

  const float sx = (std::isfinite(dpi_x) && dpi_x > 0.0f) ? (dpi_x / 96.0f) : 1.0f;
  const float sy = (std::isfinite(dpi_y) && dpi_y > 0.0f) ? (dpi_y / 96.0f) : 1.0f;

  const float left = dst.x;
  const float top = dst.y;
  const float right = dst.x + dst.width;
  const float bottom = dst.y + dst.height;
  const std::array<std::pair<float, float>, 4> corners = {{
      {left, top},
      {right, top},
      {right, bottom},
      {left, bottom},
  }};

  float min_px_x = 0.0f;
  float min_px_y = 0.0f;
  float max_px_x = 0.0f;
  float max_px_y = 0.0f;
  for (size_t i = 0; i < corners.size(); ++i) {
    const float cx = corners[i].first;
    const float cy = corners[i].second;
    const float px = (cx * xform.m11 + cy * xform.m21 + xform.dx) * sx;
    const float py = (cx * xform.m12 + cy * xform.m22 + xform.dy) * sy;
    if (!std::isfinite(px) || !std::isfinite(py)) return out;
    if (i == 0u) {
      min_px_x = max_px_x = px;
      min_px_y = max_px_y = py;
    } else {
      min_px_x = std::min(min_px_x, px);
      max_px_x = std::max(max_px_x, px);
      min_px_y = std::min(min_px_y, py);
      max_px_y = std::max(max_px_y, py);
    }
  }

  const float scale_x = std::hypot(xform.m11, xform.m21);
  const float scale_y = std::hypot(xform.m12, xform.m22);
  const float scale_avg = 0.5f * (scale_x + scale_y);
  const float safe_sigma = (std::isfinite(sigma_dip) && sigma_dip > 0.0f) ? sigma_dip : 0.0f;
  const float effective_sigma =
      std::clamp(safe_sigma * (std::isfinite(scale_avg) && scale_avg > 0.0f ? scale_avg : 1.0f), 0.0f, kMaxD2DBlurSigma);
  const float pad_px_x = std::ceil(3.0f * effective_sigma * sx);
  const float pad_px_y = std::ceil(3.0f * effective_sigma * sy);

  const int64_t bw = static_cast<int64_t>(bmp_w);
  const int64_t bh = static_cast<int64_t>(bmp_h);
  const int64_t x0 = std::clamp<int64_t>(static_cast<int64_t>(std::floor(min_px_x - pad_px_x)), 0, bw);
  const int64_t y0 = std::clamp<int64_t>(static_cast<int64_t>(std::floor(min_px_y - pad_px_y)), 0, bh);
  const int64_t x1 = std::clamp<int64_t>(static_cast<int64_t>(std::ceil(max_px_x + pad_px_x)), x0, bw);
  const int64_t y1 = std::clamp<int64_t>(static_cast<int64_t>(std::ceil(max_px_y + pad_px_y)), y0, bh);

  out.x0 = static_cast<uint32_t>(x0);
  out.y0 = static_cast<uint32_t>(y0);
  out.x1 = static_cast<uint32_t>(x1);
  out.y1 = static_cast<uint32_t>(y1);
  out.dip_x = static_cast<float>(x0) / sx;
  out.dip_y = static_cast<float>(y0) / sy;
  out.blur_sigma_dip = effective_sigma;
  return out;
}

#if defined(_WIN32)
namespace {

[[nodiscard]] D2D1_COLOR_F to_d2d_color(host::Rgba c) noexcept {
  return D2D1::ColorF(static_cast<float>(c.r()) / 255.0f, static_cast<float>(c.g()) / 255.0f,
                      static_cast<float>(c.b()) / 255.0f, static_cast<float>(c.a()) / 255.0f);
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

WinBlurPaintComponent::BackdropInput WinBlurPaintComponent::capture_or_flood_backdrop(
    ID2D1DeviceContext* dc, const blur_cxx::BlurSurfaceState& entry, const D2D1_RECT_F& dst, float sigma) noexcept {
  BackdropInput result{};
  if (dc == nullptr) return result;

  // 1) Try copying live backdrop pixels (padded by `ceil(3 * sigma)` in device pixels) when the
  //    current D2D target is a readable `ID2D1Bitmap`.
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
      const D2D1_SIZE_U bmp_px = target_bmp->GetPixelSize();
      const NvLayoutRect local_rect{dst.left, dst.top, dst.right - dst.left, dst.bottom - dst.top};
      const Matrix2D mat{xform._11, xform._12, xform._21, xform._22, xform._31, xform._32};
      const BackdropCaptureRect cap =
          compute_backdrop_capture_rect(local_rect, mat, dpi_x, dpi_y, bmp_px.width, bmp_px.height, sigma);
      if (!cap.empty()) {
        const UINT32 cw = cap.width();
        const UINT32 ch = cap.height();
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
          const D2D1_RECT_U src_rc = D2D1::RectU(cap.x0, cap.y0, cap.x1, cap.y1);
          if (SUCCEEDED(backdrop_copy_->CopyFromBitmap(&dest_pt, target_bmp, &src_rc))) {
            target_bmp->Release();
            target_img->Release();
            backdrop_copy_->AddRef();
            result.image = backdrop_copy_;
            result.is_device_space = true;
            result.dip_x = cap.dip_x;
            result.dip_y = cap.dip_y;
            result.blur_sigma_dip = cap.blur_sigma_dip;
            return result;
          }
        }
      }
      target_bmp->Release();
    }
    target_img->Release();
  }

  // 2) Fallback input: `CLSID_D2D1Flood` filled with premultiplied material frost color so
  //    `CLSID_D2D1GaussianBlur` always runs cleanly even on non-readable swapchain backbuffers.
  //    `D2DRenderer` already wraps nodes with `opacity < 1` in an opacity layer, so do not
  //    multiply by `entry.opacity` here.
  if (flood_effect_ == nullptr) {
    if (FAILED(dc->CreateEffect(CLSID_D2D1Flood, &flood_effect_)) || flood_effect_ == nullptr) {
      if (flood_effect_ != nullptr) {
        flood_effect_->Release();
        flood_effect_ = nullptr;
      }
      return result;
    }
  }
  const host::Rgba frost = blur_cxx::material_frost_tint(entry.row.material, entry.row.intensity);
  const D2D1_COLOR_F c = to_d2d_color(frost);
  if (FAILED(flood_effect_->SetValue(D2D1_FLOOD_PROP_COLOR, D2D1::Vector4F(c.r * c.a, c.g * c.a, c.b * c.a, c.a)))) {
    return result;
  }
  ID2D1Image* out = nullptr;
  flood_effect_->GetOutput(&out);
  result.image = out;
  result.is_device_space = false;
  result.dip_x = dst.left;
  result.dip_y = dst.top;
  result.blur_sigma_dip = sigma;
  return result;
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
  const float sigma = std::clamp(entry->blur_radius_px(), 0.0f, kMaxD2DBlurSigma);
  const auto tint = entry->effective_tint();

  // `D2DRenderer::paint_before_components` already enforces the rounded/continuous clip layer and
  // `D2DRenderer::enter` already applies node opacity. Use a cheap axis-aligned clip to bound the
  // `ceil(3 * sigma)`-padded blur image and infinite flood output to `dst` without allocating a
  // duplicate per-frame `ID2D1Layer`.
  ctx.rt->PushAxisAlignedClip(&dst, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

  bool drew = false;
  if (ctx.dc != nullptr && sigma > 0.0f && ensure_effects(ctx.dc)) {
    const BackdropInput input = capture_or_flood_backdrop(ctx.dc, *entry, dst, sigma);
    if (input.image != nullptr) {
      blur_effect_->SetInput(0, input.image);
      const HRESULT hr_sd =
          blur_effect_->SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, input.blur_sigma_dip);
      const HRESULT hr_bm = blur_effect_->SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, D2D1_BORDER_MODE_HARD);
      // `D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED` is `1u` (omitted from some MinGW-w64 headers).
      constexpr UINT32 kBlurOptimizationBalanced = 1u;
      const HRESULT hr_op =
          blur_effect_->SetValue(D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION, kBlurOptimizationBalanced);
      if (SUCCEEDED(hr_sd) && SUCCEEDED(hr_bm) && SUCCEEDED(hr_op)) {
        ID2D1Image* blurred = nullptr;
        blur_effect_->GetOutput(&blurred);
        if (blurred != nullptr) {
          const D2D1_POINT_2F origin = D2D1::Point2F(input.dip_x, input.dip_y);
          if (input.is_device_space) {
            D2D1_MATRIX_3X2_F prev_xform = D2D1::Matrix3x2F::Identity();
            ctx.dc->GetTransform(&prev_xform);
            ctx.dc->SetTransform(D2D1::Matrix3x2F::Identity());
            ctx.dc->DrawImage(blurred, &origin, nullptr, D2D1_INTERPOLATION_MODE_LINEAR,
                              D2D1_COMPOSITE_MODE_SOURCE_OVER);
            ctx.dc->SetTransform(prev_xform);
          } else {
            ctx.dc->DrawImage(blurred, &origin, nullptr, D2D1_INTERPOLATION_MODE_LINEAR,
                              D2D1_COMPOSITE_MODE_SOURCE_OVER);
          }
          blurred->Release();
          drew = true;
        }
      }
      blur_effect_->SetInput(0, nullptr);
      input.image->Release();
    }
  }

  if (!drew && sigma > 0.0f) {
    // D2D 1.0 / effect-unavailable fallback: fill translucent frosted plate.
    const host::Rgba frost = blur_cxx::material_frost_tint(entry->row.material, entry->row.intensity);
    if (frost.a() > 0u) {
      fill_rect_with_color(ctx.rt, ctx.brush, dst, frost);
      drew = true;
    }
  }

  if (tint.has_value()) {
    fill_rect_with_color(ctx.rt, ctx.brush, dst, *tint);
    drew = true;
  }

  ctx.rt->PopAxisAlignedClip();
  return drew;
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
