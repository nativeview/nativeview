#include <nv/lottie/windows/lottie_view.hpp>
#include <nv/lottie/windows/paint_component.hpp>

#if defined(_WIN32)
#include <d2d1_1.h>
#include <algorithm>
#include <cmath>
#include <vector>
#endif

namespace nv::lottie_windows {

#if defined(_WIN32)
namespace {

using namespace lottie_cxx;

ID2D1Brush* make_gradient_brush(ID2D1RenderTarget* rt, const DrawCommand& cmd,
                                std::span<const GradientStop> stops) noexcept {
  if (stops.empty()) return nullptr;
  D2D1_GRADIENT_STOP buf[NV_LOTTIE_MAX_GRADIENT_STOPS];
  const UINT32 n = static_cast<UINT32>(std::min<size_t>(stops.size(), NV_LOTTIE_MAX_GRADIENT_STOPS));
  for (UINT32 i = 0; i < n; ++i) {
    buf[i] = D2D1::GradientStop(stops[i].offset, D2D1::ColorF(stops[i].r / 255.0f, stops[i].g / 255.0f,
                                                              stops[i].b / 255.0f, stops[i].a / 255.0f));
  }
  ID2D1GradientStopCollection* col = nullptr;
  if (FAILED(rt->CreateGradientStopCollection(buf, n, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP, &col)) || !col) return nullptr;
  ID2D1Brush* out = nullptr;
  if (cmd.radial) {
    const float r = std::max(std::hypot(cmd.grad_ex - cmd.grad_sx, cmd.grad_ey - cmd.grad_sy), 1e-4f);
    ID2D1RadialGradientBrush* rb = nullptr;
    if (SUCCEEDED(rt->CreateRadialGradientBrush(
            D2D1::RadialGradientBrushProperties(D2D1::Point2F(cmd.grad_sx, cmd.grad_sy),
                                                D2D1::Point2F(cmd.grad_fx - cmd.grad_sx, cmd.grad_fy - cmd.grad_sy), r, r),
            col, &rb))) out = rb;
  } else {
    const float ex = std::hypot(cmd.grad_ex - cmd.grad_sx, cmd.grad_ey - cmd.grad_sy) <= 1e-4f ? cmd.grad_sx + 1.0f : cmd.grad_ex;
    ID2D1LinearGradientBrush* lb = nullptr;
    if (SUCCEEDED(rt->CreateLinearGradientBrush(
            D2D1::LinearGradientBrushProperties(D2D1::Point2F(cmd.grad_sx, cmd.grad_sy), D2D1::Point2F(ex, cmd.grad_ey)),
            col, &lb))) out = lb;
  }
  col->Release();
  return out;
}

}  // namespace
#endif

bool paint_lottie_d2d(ID2D1RenderTarget* rt, const lottie_cxx::LottiePlayer& player,
                      float x, float y, float width, float height) noexcept {
  if (width <= 0.0f || height <= 0.0f || !player.valid()) return false;
  const auto cmds = player.commands();
  if (cmds.empty()) return false;

#if defined(_WIN32)
  if (!rt) return false;
  ID2D1Factory* factory = nullptr;
  rt->GetFactory(&factory);
  if (!factory) return false;
  ID2D1SolidColorBrush* solid = nullptr;
  if (FAILED(rt->CreateSolidColorBrush(D2D1::ColorF(1, 1, 1, 1), &solid)) || !solid) { factory->Release(); return false; }

  D2D1_MATRIX_3X2_F saved{};
  rt->GetTransform(&saved);
  rt->PushAxisAlignedClip(D2D1::RectF(x, y, x + width, y + height), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  const auto xf = player.fit_transform(width, height);
  const D2D1_MATRIX_3X2_F full_xf = D2D1::Matrix3x2F(xf.a, xf.b, xf.c, xf.d, x + xf.tx, y + xf.ty) * saved;
  rt->SetTransform(full_xf);

  struct MatteLayer { ID2D1BitmapRenderTarget* brt = nullptr; bool inverted = false; };
  std::vector<MatteLayer> stack;
  ID2D1RenderTarget* cur = rt;

  for (const auto& cmd : cmds) {
    using K = lottie_cxx::DrawPaintKind;
    if (cmd.paint_kind == K::BeginMatteLayer || cmd.paint_kind == K::BeginMatteMask) {
      ID2D1BitmapRenderTarget* brt = nullptr;
      if (SUCCEEDED(rt->CreateCompatibleRenderTarget(&brt)) && brt) {
        brt->BeginDraw(); brt->Clear(D2D1::ColorF(0, 0, 0, 0)); brt->SetTransform(full_xf);
        stack.push_back(MatteLayer{brt, cmd.matte_inverted}); cur = brt;
      }
      continue;
    }
    if (cmd.paint_kind == K::EndMatteLayer) {
      if (stack.size() >= 2u) {
        const MatteLayer mask = stack.back(); stack.pop_back();
        const MatteLayer content = stack.back(); stack.pop_back();
        cur = stack.empty() ? rt : static_cast<ID2D1RenderTarget*>(stack.back().brt);
        ID2D1Bitmap *mbmp = nullptr, *cbmp = nullptr;
        if (SUCCEEDED(mask.brt->EndDraw()) && SUCCEEDED(mask.brt->GetBitmap(&mbmp)) && mbmp) {
          ID2D1DeviceContext* dc = nullptr;
          if (SUCCEEDED(content.brt->QueryInterface(__uuidof(ID2D1DeviceContext), reinterpret_cast<void**>(&dc))) && dc) {
            content.brt->SetTransform(D2D1::Matrix3x2F::Identity());
            dc->DrawImage(mbmp, nullptr, nullptr, D2D1_INTERPOLATION_MODE_LINEAR,
                          mask.inverted ? D2D1_COMPOSITE_MODE_DESTINATION_OUT : D2D1_COMPOSITE_MODE_DESTINATION_IN);
            dc->Release();
          }
          mbmp->Release();
        }
        mask.brt->Release();
        if (SUCCEEDED(content.brt->EndDraw()) && SUCCEEDED(content.brt->GetBitmap(&cbmp)) && cbmp) {
          cur->SetTransform(D2D1::Matrix3x2F::Identity()); cur->DrawBitmap(cbmp); cur->SetTransform(full_xf);
          cbmp->Release();
        }
        content.brt->Release();
      }
      continue;
    }

    const auto pcmds = player.path_cmds_for(cmd);
    if (pcmds.empty()) continue;
    ID2D1PathGeometry* geo = nullptr;
    ID2D1GeometrySink* sink = nullptr;
    if (FAILED(factory->CreatePathGeometry(&geo)) || !geo || FAILED(geo->Open(&sink)) || !sink) { if (geo) geo->Release(); continue; }
    sink->SetFillMode(cmd.even_odd ? D2D1_FILL_MODE_ALTERNATE : D2D1_FILL_MODE_WINDING);
    bool fig_open = false;
    const auto fb = cmd.is_stroke() ? D2D1_FIGURE_BEGIN_HOLLOW : D2D1_FIGURE_BEGIN_FILLED;
    for (const auto& pc : pcmds) {
      if (pc.kind == lottie_cxx::PathCmdKind::MoveTo) {
        if (fig_open) sink->EndFigure(D2D1_FIGURE_END_OPEN);
        sink->BeginFigure(D2D1::Point2F(pc.x1, pc.y1), fb); fig_open = true;
      } else if (pc.kind == lottie_cxx::PathCmdKind::LineTo && fig_open) { sink->AddLine(D2D1::Point2F(pc.x1, pc.y1)); }
      else if (pc.kind == lottie_cxx::PathCmdKind::CubicTo && fig_open) {
        sink->AddBezier(D2D1::BezierSegment(D2D1::Point2F(pc.x1, pc.y1), D2D1::Point2F(pc.x2, pc.y2), D2D1::Point2F(pc.x3, pc.y3)));
      } else if (pc.kind == lottie_cxx::PathCmdKind::Close && fig_open) { sink->EndFigure(D2D1_FIGURE_END_CLOSED); fig_open = false; }
    }
    if (fig_open) sink->EndFigure(D2D1_FIGURE_END_OPEN);
    sink->Close(); sink->Release();

    ID2D1Brush *owned = nullptr, *brush = solid;
    if (cmd.paint_kind == K::GradientFill || cmd.paint_kind == K::GradientStroke) {
      owned = make_gradient_brush(cur, cmd, player.gradient_stops_for(cmd)); brush = owned;
    } else {
      solid->SetColor(D2D1::ColorF(cmd.r / 255.0f, cmd.g / 255.0f, cmd.b / 255.0f, cmd.a / 255.0f));
    }
    if (brush) {
      if (!cmd.is_stroke()) {
        cur->FillGeometry(geo, brush);
      } else {
        const auto cap = cmd.cap == 0u ? D2D1_CAP_STYLE_FLAT : (cmd.cap == 2u ? D2D1_CAP_STYLE_SQUARE : D2D1_CAP_STYLE_ROUND);
        const auto join = cmd.join == 0u ? D2D1_LINE_JOIN_MITER : (cmd.join == 2u ? D2D1_LINE_JOIN_BEVEL : D2D1_LINE_JOIN_ROUND);
        const auto dashes = player.dashes_for(cmd);
        float dbuf[NV_LOTTIE_MAX_DASH_ITEMS * 2u];
        const UINT32 dn = static_cast<UINT32>(std::min<size_t>(dashes.size(), NV_LOTTIE_MAX_DASH_ITEMS * 2u));
        const float inv_w = 1.0f / std::max(cmd.stroke_width, 1e-4f);
        for (UINT32 i = 0; i < dn; ++i) dbuf[i] = dashes[i] * inv_w;
        ID2D1StrokeStyle* style = nullptr;
        factory->CreateStrokeStyle(
            D2D1::StrokeStyleProperties(cap, cap, cap, join, cmd.miter_limit,
                                        dn ? D2D1_DASH_STYLE_CUSTOM : D2D1_DASH_STYLE_SOLID, dn ? cmd.dash_offset * inv_w : 0.0f),
            dn ? dbuf : nullptr, dn, &style);
        cur->DrawGeometry(geo, brush, cmd.stroke_width, style);
        if (style) style->Release();
      }
    }
    if (owned) owned->Release();
    geo->Release();
  }

  for (auto& m : stack) { m.brt->EndDraw(); m.brt->Release(); }
  rt->SetTransform(saved); rt->PopAxisAlignedClip(); solid->Release(); factory->Release();
  return true;
#else
  (void)rt; (void)x; (void)y;
  return true;
#endif
}

void WinLottiePaintComponent::prepare_batch(
    const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
    std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
    std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
    host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners,
                       binder, resources, invalidator, full);
}

bool WinLottiePaintComponent::paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) {
  auto* player = state_.step_for_paint(node_id);
  return player != nullptr && paint_lottie_d2d(ctx.rt, *player, content_rect.x, content_rect.y, content_rect.width, content_rect.height);
}

std::unique_ptr<nv::win::WinPaintComponent> make_lottie_paint_component() {
  return std::make_unique<WinLottiePaintComponent>();
}

}  // namespace nv::lottie_windows
