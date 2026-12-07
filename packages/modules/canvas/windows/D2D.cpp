// `nv.canvas` Windows `PaintComponent` plugin: portable draw-list snapshot preparation + Direct2D
// draw-list streaming under `#if defined(_WIN32)`.
#include <nv/canvas/paint_state.hpp>
#include <nv/canvas/windows/paint_component.hpp>

#include <algorithm>

namespace nv::canvas_windows {

#if defined(_WIN32)
nv::canvas::DrawListDecodeResult render_draw_list_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush,
                                                          ID2D1Factory* factory, const D2D1_RECT_F& bounds,
                                                          std::span<const uint8_t> bytes) noexcept {
  using namespace nv::canvas;
  if (rt == nullptr || brush == nullptr || bytes.empty()) return DrawListDecodeResult{DrawListError::Ok, 0u, 0u};
  const DrawListDecodeResult check = validate_draw_list(bytes);
  if (!check.ok()) return check;
  const float bw = bounds.right - bounds.left;
  const float bh = bounds.bottom - bounds.top;
  if (!(bw > 0.0f && bh > 0.0f)) return DrawListDecodeResult{DrawListError::Ok, 0u, bytes.size()};

  ID2D1StrokeStyle* round = nullptr;
  if (factory != nullptr) {
    const D2D1_STROKE_STYLE_PROPERTIES props =
        D2D1::StrokeStyleProperties(D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND,
                                    D2D1_LINE_JOIN_ROUND);
    (void)factory->CreateStrokeStyle(&props, nullptr, 0u, &round);
  }
  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);

  struct Visitor {
    ID2D1RenderTarget* rt;
    ID2D1SolidColorBrush* brush;
    ID2D1Factory* factory;
    ID2D1StrokeStyle* stroke;
    float w, h;

    void color(DrawColorRgba c) const {
      brush->SetColor(D2D1::ColorF(c.r / 255.0f, c.g / 255.0f, c.b / 255.0f, c.a / 255.0f));
    }
    void on_clear(const DrawClearOp& op) {
      color(op.color);
      rt->FillRectangle(D2D1::RectF(0.0f, 0.0f, w, h), brush);
    }
    void on_fill_rect(const DrawFillRectOp& op) {
      if (op.w <= 0.0f || op.h <= 0.0f || op.color.a == 0u) return;
      color(op.color);
      rt->FillRectangle(D2D1::RectF(op.x, op.y, op.x + op.w, op.y + op.h), brush);
    }
    void on_fill_rounded_rect(const DrawFillRoundedRectOp& op) {
      if (op.w <= 0.0f || op.h <= 0.0f || op.color.a == 0u) return;
      const float r = std::clamp(op.radius, 0.0f, 0.5f * std::min(op.w, op.h));
      color(op.color);
      rt->FillRoundedRectangle(D2D1::RoundedRect(D2D1::RectF(op.x, op.y, op.x + op.w, op.y + op.h), r, r), brush);
    }
    void on_fill_circle(const DrawFillCircleOp& op) {
      if (op.radius <= 0.0f || op.color.a == 0u) return;
      color(op.color);
      rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(op.cx, op.cy), op.radius, op.radius), brush);
    }
    void on_stroke_line(const DrawStrokeLineOp& op) {
      if (op.width <= 0.0f || op.color.a == 0u) return;
      color(op.color);
      rt->DrawLine(D2D1::Point2F(op.x0, op.y0), D2D1::Point2F(op.x1, op.y1), brush, op.width, stroke);
    }
    void on_stroke_polyline(const DrawStrokePolylineOp& op) {
      if (op.points.empty() || op.width <= 0.0f || op.color.a == 0u) return;
      color(op.color);
      if (op.points.size() == 1u) {
        const float r = std::max(op.width * 0.5f, 0.5f);
        rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(op.points[0].x, op.points[0].y), r, r), brush);
        return;
      }
      ID2D1PathGeometry* path = nullptr;
      ID2D1GeometrySink* sink = nullptr;
      if (factory != nullptr && SUCCEEDED(factory->CreatePathGeometry(&path)) && SUCCEEDED(path->Open(&sink))) {
        sink->BeginFigure(D2D1::Point2F(op.points[0].x, op.points[0].y), D2D1_FIGURE_BEGIN_HOLLOW);
        for (size_t i = 1u; i < op.points.size(); ++i) sink->AddLine(D2D1::Point2F(op.points[i].x, op.points[i].y));
        sink->EndFigure(D2D1_FIGURE_END_OPEN);
        if (SUCCEEDED(sink->Close())) rt->DrawGeometry(path, brush, op.width, stroke);
      } else {
        for (size_t i = 1u; i < op.points.size(); ++i) {
          rt->DrawLine(D2D1::Point2F(op.points[i - 1u].x, op.points[i - 1u].y),
                       D2D1::Point2F(op.points[i].x, op.points[i].y), brush, op.width, stroke);
        }
      }
      if (sink != nullptr) sink->Release();
      if (path != nullptr) path->Release();
    }
    void on_clip_rect(const DrawClipRectOp& op) {
      rt->PushAxisAlignedClip(D2D1::RectF(op.x, op.y, op.x + std::max(0.0f, op.w), op.y + std::max(0.0f, op.h)),
                              D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
    void on_restore_clip(const DrawRestoreClipOp&) {
      rt->PopAxisAlignedClip();
    }
  } visitor{rt, brush, factory, round, bw, bh};

  (void)stream_validated_draw_list(bytes, visitor);
  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  if (round != nullptr) round->Release();
  return check;
}
#endif

namespace {

class WinCanvasPaintComponent final : public nv::win::WinPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CANVAS_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
  }

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
#if defined(_WIN32)
    const std::span<const uint8_t> bytes = state_.bytes_for(node_id);
    if (bytes.empty()) return false;
    const D2D1_RECT_F bounds =
        D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                    content_rect.y + content_rect.height);
    return render_draw_list_to_d2d(ctx.rt, ctx.brush, ctx.factory, bounds, bytes).ok();
#else
    (void)ctx;
    (void)node_id;
    (void)content_rect;
    return false;
#endif
  }

  void clear() noexcept override { state_.clear(); }

 private:
  canvas::CanvasPaintState state_;
};

}  // namespace

std::unique_ptr<nv::win::WinPaintComponent> make_canvas_paint_component() {
  return std::make_unique<WinCanvasPaintComponent>();
}

}  // namespace nv::canvas_windows
