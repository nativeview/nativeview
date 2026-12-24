#include <nv/lottie/windows/lottie_view.hpp>
#include <nv/lottie/windows/paint_component.hpp>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::lottie_windows {

bool paint_lottie_d2d(ID2D1RenderTarget* rt, const lottie_cxx::LottiePlayer& player,
                      float x, float y, float width, float height) noexcept {
  if (width <= 0.0f || height <= 0.0f || !player.valid()) return false;
  const auto cmds = player.commands();
  if (cmds.empty()) return false;

#if defined(_WIN32)
  if (rt == nullptr) return false;
  ID2D1Factory* factory = nullptr;
  rt->GetFactory(&factory);
  if (factory == nullptr) return false;

  ID2D1SolidColorBrush* brush = nullptr;
  if (FAILED(rt->CreateSolidColorBrush(D2D1::ColorF(1.0f, 1.0f, 1.0f, 1.0f), &brush)) ||
      brush == nullptr) {
    factory->Release();
    return false;
  }

  D2D1_MATRIX_3X2_F saved{};
  rt->GetTransform(&saved);
  rt->PushAxisAlignedClip(D2D1::RectF(x, y, x + width, y + height),
                          D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

  const auto xf = player.fit_transform(width, height);
  const D2D1_MATRIX_3X2_F comp_mat =
      D2D1::Matrix3x2F(xf.a, xf.b, xf.c, xf.d, x + xf.tx, y + xf.ty);
  rt->SetTransform(comp_mat * saved);

  for (const auto& cmd : cmds) {
    const auto pcmds = player.path_cmds_for(cmd);
    if (pcmds.empty()) continue;

    ID2D1PathGeometry* geo = nullptr;
    if (FAILED(factory->CreatePathGeometry(&geo)) || geo == nullptr) continue;
    ID2D1GeometrySink* sink = nullptr;
    if (FAILED(geo->Open(&sink)) || sink == nullptr) {
      geo->Release();
      continue;
    }
    sink->SetFillMode(cmd.even_odd ? D2D1_FILL_MODE_ALTERNATE : D2D1_FILL_MODE_WINDING);
    bool fig_open = false;
    const D2D1_FIGURE_BEGIN fig_begin =
        cmd.is_stroke ? D2D1_FIGURE_BEGIN_HOLLOW : D2D1_FIGURE_BEGIN_FILLED;
    for (const auto& pc : pcmds) {
      switch (pc.kind) {
        case lottie_cxx::PathCmdKind::MoveTo:
          if (fig_open) sink->EndFigure(D2D1_FIGURE_END_OPEN);
          sink->BeginFigure(D2D1::Point2F(pc.x1, pc.y1), fig_begin);
          fig_open = true;
          break;
        case lottie_cxx::PathCmdKind::LineTo:
          if (fig_open) sink->AddLine(D2D1::Point2F(pc.x1, pc.y1));
          break;
        case lottie_cxx::PathCmdKind::CubicTo:
          if (fig_open) {
            sink->AddBezier(D2D1::BezierSegment(D2D1::Point2F(pc.x1, pc.y1),
                                                D2D1::Point2F(pc.x2, pc.y2),
                                                D2D1::Point2F(pc.x3, pc.y3)));
          }
          break;
        case lottie_cxx::PathCmdKind::Close:
          if (fig_open) {
            sink->EndFigure(D2D1_FIGURE_END_CLOSED);
            fig_open = false;
          }
          break;
      }
    }
    if (fig_open) sink->EndFigure(D2D1_FIGURE_END_OPEN);
    sink->Close();
    sink->Release();

    brush->SetColor(D2D1::ColorF(static_cast<float>(cmd.r) / 255.0f,
                                 static_cast<float>(cmd.g) / 255.0f,
                                 static_cast<float>(cmd.b) / 255.0f,
                                 static_cast<float>(cmd.a) / 255.0f));
    if (!cmd.is_stroke) {
      rt->FillGeometry(geo, brush);
    } else {
      D2D1_CAP_STYLE cap = D2D1_CAP_STYLE_ROUND;
      if (cmd.cap == 0u) cap = D2D1_CAP_STYLE_FLAT;
      else if (cmd.cap == 2u) cap = D2D1_CAP_STYLE_SQUARE;
      D2D1_LINE_JOIN join = D2D1_LINE_JOIN_ROUND;
      if (cmd.join == 0u) join = D2D1_LINE_JOIN_MITER;
      else if (cmd.join == 2u) join = D2D1_LINE_JOIN_BEVEL;
      D2D1_STROKE_STYLE_PROPERTIES props = D2D1::StrokeStyleProperties(
          cap, cap, cap, join, cmd.miter_limit, D2D1_DASH_STYLE_SOLID, 0.0f);
      ID2D1StrokeStyle* style = nullptr;
      factory->CreateStrokeStyle(props, nullptr, 0, &style);
      rt->DrawGeometry(geo, brush, cmd.stroke_width, style);
      if (style != nullptr) style->Release();
    }
    geo->Release();
  }

  rt->SetTransform(saved);
  rt->PopAxisAlignedClip();
  brush->Release();
  factory->Release();
  return true;
#else
  (void)rt;
  (void)x;
  (void)y;
  return true;
#endif
}

void WinLottiePaintComponent::prepare_batch(
    const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
    std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
    std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
    host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder,
                       resources, invalidator, full);
}

bool WinLottiePaintComponent::paint(nv::win::WinPaintContext& ctx, uint32_t node_id,
                                    const NvLayoutRect& content_rect) {
  auto* player = state_.step_for_paint(node_id);
  if (player == nullptr) return false;
  return paint_lottie_d2d(ctx.rt, *player, content_rect.x, content_rect.y, content_rect.width,
                          content_rect.height);
}

std::unique_ptr<nv::win::WinPaintComponent> make_lottie_paint_component() {
  return std::make_unique<WinLottiePaintComponent>();
}

}  // namespace nv::lottie_windows
