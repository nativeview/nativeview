// `nv.svg` Windows `PaintComponent` plugin: portable snapshot preparation + Direct2D path
// geometry recording (`ID2D1PathGeometry`, `AddQuadraticBezier`, `D2D1_FILL_MODE_ALTERNATE`),
// gradients, custom stroke dashes, geometry clips, and Direct2D 1.1 blur/drop-shadow layers
// under `#if defined(_WIN32)`.
#include <nv/svg/paint_state.hpp>
#include <nv/svg/windows/paint_component.hpp>

#include <algorithm>
#include <array>
#include <cmath>

#if defined(_WIN32)
#include <d2d1_1.h>
#include <d2d1effects.h>
#endif

namespace nv::svg_windows {

#if defined(_WIN32)
namespace {

using Microsoft::WRL::ComPtr;

D2D1_CAP_STYLE to_d2d_cap(nv::svg::StrokeCap cap) noexcept {
  return cap == nv::svg::StrokeCap::Butt
             ? D2D1_CAP_STYLE_FLAT
             : (cap == nv::svg::StrokeCap::Square ? D2D1_CAP_STYLE_SQUARE : D2D1_CAP_STYLE_ROUND);
}

D2D1_LINE_JOIN to_d2d_join(nv::svg::StrokeJoin join) noexcept {
  return join == nv::svg::StrokeJoin::Miter
             ? D2D1_LINE_JOIN_MITER
             : (join == nv::svg::StrokeJoin::Bevel ? D2D1_LINE_JOIN_BEVEL : D2D1_LINE_JOIN_ROUND);
}

D2D1::ColorF to_color(svg::SvgColor c) noexcept {
  return D2D1::ColorF(c.r / 255.0f, c.g / 255.0f, c.b / 255.0f, c.a / 255.0f);
}

ComPtr<ID2D1Brush> create_d2d_gradient(ID2D1RenderTarget* rt, const svg::GradientPaint& g) {
  if (rt == nullptr || !g.valid() || svg::is_singular_affine(g.transform)) return nullptr;
  auto make_solid_last = [&]() -> ComPtr<ID2D1Brush> {
    ComPtr<ID2D1SolidColorBrush> solid;
    if (SUCCEEDED(rt->CreateSolidColorBrush(to_color(g.stops[g.stop_count - 1u].color), &solid))) {
      return solid;
    }
    return nullptr;
  };
  const bool concentric = std::fabs(g.fx - g.cx) <= 1e-6f && std::fabs(g.fy - g.cy) <= 1e-6f;
  if (svg::is_degenerate_gradient(g) ||
      (g.kind == svg::GradientKind::Radial && (g.r <= 1e-6f || (g.fr > 0.0f && g.r <= g.fr + 1e-6f)))) {
    return make_solid_last();
  }
  const D2D1_EXTEND_MODE extend =
      g.spread == svg::SpreadMethod::Reflect
          ? D2D1_EXTEND_MODE_MIRROR
          : (g.spread == svg::SpreadMethod::Repeat ? D2D1_EXTEND_MODE_WRAP : D2D1_EXTEND_MODE_CLAMP);
  const bool remap_concentric_fr = g.kind == svg::GradientKind::Radial && concentric && g.fr > 0.0f &&
                                   g.r > g.fr && g.spread == svg::SpreadMethod::Pad;
  const float fr_span = g.r - g.fr;
  std::array<D2D1_GRADIENT_STOP, svg::kMaxGradientStops> stops{};
  for (uint8_t i = 0u; i < g.stop_count; ++i) {
    stops[i].position = remap_concentric_fr
                            ? std::clamp((g.fr + g.stops[i].offset * fr_span) / g.r, 0.0f, 1.0f)
                            : g.stops[i].offset;
    stops[i].color = to_color(g.stops[i].color);
  }
  ComPtr<ID2D1GradientStopCollection> coll;
  if (FAILED(rt->CreateGradientStopCollection(stops.data(), g.stop_count, D2D1_GAMMA_2_2, extend, &coll))) {
    return nullptr;
  }
  ComPtr<ID2D1Brush> out;
  if (g.kind == svg::GradientKind::Linear) {
    ComPtr<ID2D1LinearGradientBrush> lin;
    const D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES props =
        D2D1::LinearGradientBrushProperties(D2D1::Point2F(g.x1, g.y1), D2D1::Point2F(g.x2, g.y2));
    if (FAILED(rt->CreateLinearGradientBrush(props, coll.Get(), &lin))) return nullptr;
    out = lin;
  } else {
    ComPtr<ID2D1RadialGradientBrush> rad;
    const D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES props = D2D1::RadialGradientBrushProperties(
        D2D1::Point2F(g.cx, g.cy), D2D1::Point2F(g.fx - g.cx, g.fy - g.cy), g.r, g.r);
    if (FAILED(rt->CreateRadialGradientBrush(props, coll.Get(), &rad))) return nullptr;
    out = rad;
  }
  if (!g.transform.is_identity()) {
    out->SetTransform(D2D1::Matrix3x2F(g.transform.a, g.transform.b, g.transform.c, g.transform.d, g.transform.e,
                                       g.transform.f));
  }
  return out;
}

ComPtr<ID2D1StrokeStyle> create_dashed_stroke_style(ID2D1Factory* factory, const svg::ShapePaint& paint) {
  if (factory == nullptr || !paint.dash.active() || paint.stroke_width <= 0.0f) return nullptr;
  const float inv_w = 1.0f / paint.stroke_width;
  std::array<FLOAT, svg::kMaxDashIntervals> dashes{};
  for (uint8_t i = 0u; i < paint.dash.count; ++i) {
    dashes[i] = paint.dash.intervals[i] * inv_w;
  }
  const D2D1_CAP_STYLE cap = to_d2d_cap(paint.stroke_cap);
  const D2D1_STROKE_STYLE_PROPERTIES props = D2D1::StrokeStyleProperties(
      cap, cap, cap, to_d2d_join(paint.stroke_join), 10.0f, D2D1_DASH_STYLE_CUSTOM, paint.dash.offset * inv_w);
  ComPtr<ID2D1StrokeStyle> style;
  if (FAILED(factory->CreateStrokeStyle(&props, dashes.data(), static_cast<UINT32>(paint.dash.count), &style))) {
    return nullptr;
  }
  return style;
}

/// `nv::svg::record_picture` backend: records shapes, clip geometries, and layer scopes in `viewBox` space.
struct D2DGeometryRecorder {
  ID2D1Factory* factory;
  std::vector<SvgCommand>& commands;

  struct Segment {
    uint8_t op;  // 0 move, 1 line, 2 quad, 3 cubic, 4 close
    float v[6];
  };
  std::vector<Segment> path;

  void move_to(float x, float y) { path.push_back({0u, {x, y}}); }
  void line_to(float x, float y) { path.push_back({1u, {x, y}}); }
  void quad_to(float cx, float cy, float x, float y) { path.push_back({2u, {cx, cy, x, y}}); }
  void cubic_to(float a, float b, float c, float d, float x, float y) { path.push_back({3u, {a, b, c, d, x, y}}); }
  void close() { path.push_back({4u, {}}); }
  void reset() { path.clear(); }

  ComPtr<ID2D1PathGeometry> geometry(bool even_odd) const {
    ComPtr<ID2D1PathGeometry> geo;
    ComPtr<ID2D1GeometrySink> sink;
    if (FAILED(factory->CreatePathGeometry(&geo)) || FAILED(geo->Open(&sink))) return nullptr;
    sink->SetFillMode(even_odd ? D2D1_FILL_MODE_ALTERNATE : D2D1_FILL_MODE_WINDING);
    bool open = false;
    for (const Segment& s : path) {
      switch (s.op) {
        case 0u:
          if (open) sink->EndFigure(D2D1_FIGURE_END_OPEN);
          sink->BeginFigure(D2D1::Point2F(s.v[0], s.v[1]), D2D1_FIGURE_BEGIN_FILLED);
          open = true;
          break;
        case 1u: sink->AddLine(D2D1::Point2F(s.v[0], s.v[1])); break;
        case 2u:
          sink->AddQuadraticBezier(
              D2D1::QuadraticBezierSegment(D2D1::Point2F(s.v[0], s.v[1]), D2D1::Point2F(s.v[2], s.v[3])));
          break;
        case 3u:
          sink->AddBezier(D2D1::BezierSegment(D2D1::Point2F(s.v[0], s.v[1]), D2D1::Point2F(s.v[2], s.v[3]),
                                              D2D1::Point2F(s.v[4], s.v[5])));
          break;
        default:
          sink->EndFigure(D2D1_FIGURE_END_CLOSED);
          open = false;
          break;
      }
    }
    if (open) sink->EndFigure(D2D1_FIGURE_END_OPEN);
    return SUCCEEDED(sink->Close()) ? geo : nullptr;
  }

  void paint(const svg::ShapePaint& p) {
    if (ComPtr<ID2D1PathGeometry> geo = geometry(p.even_odd)) {
      commands.push_back({SvgCommandKind::Shape, std::move(geo), p, {}});
    }
    reset();
  }

  void push_clip(bool even_odd) {
    ComPtr<ID2D1PathGeometry> geo = geometry(even_odd);
    commands.push_back({SvgCommandKind::PushClip, std::move(geo), {}, {}});
    reset();
  }

  void pop_clip() {
    commands.push_back({SvgCommandKind::PopClip, nullptr, {}, {}});
    reset();
  }

  void push_layer(const svg::LayerSpec& spec) {
    commands.push_back({SvgCommandKind::PushLayer, nullptr, {}, spec});
  }

  void pop_layer() { commands.push_back({SvgCommandKind::PopLayer, nullptr, {}, {}}); }
};

struct D2DLayerFrame {
  svg::LayerSpec spec{};
  ID2D1RenderTarget* parent_rt = nullptr;
  ID2D1SolidColorBrush* parent_brush = nullptr;
  ComPtr<ID2D1DeviceContext> rec_dc;
  ComPtr<ID2D1CommandList> cmd_list;
  ComPtr<ID2D1SolidColorBrush> rec_brush;
  bool simple_layer = false;
};

}  // namespace

void D2DSvgCache::clear() noexcept {
  svgs_.clear();
  for (auto& s : stroke_styles_) s.Reset();
  factory_ = nullptr;
}

void D2DSvgCache::bind_factory(ID2D1Factory* factory) noexcept {
  if (factory == factory_) return;
  svgs_.clear();
  for (auto& s : stroke_styles_) s.Reset();
  factory_ = factory;
}

ID2D1StrokeStyle* D2DSvgCache::stroke_style(ID2D1Factory* factory, nv::svg::StrokeCap cap, nv::svg::StrokeJoin join) {
  bind_factory(factory);
  const size_t idx = static_cast<size_t>(cap) * 3u + static_cast<size_t>(join);
  if (idx >= stroke_styles_.size()) return nullptr;
  if (stroke_styles_[idx] == nullptr && factory != nullptr) {
    const D2D1_CAP_STYLE d2d_cap = to_d2d_cap(cap);
    const D2D1_STROKE_STYLE_PROPERTIES props =
        D2D1::StrokeStyleProperties(d2d_cap, d2d_cap, d2d_cap, to_d2d_join(join));
    (void)factory->CreateStrokeStyle(&props, nullptr, 0u, &stroke_styles_[idx]);
  }
  return stroke_styles_[idx].Get();
}

const SvgGeometry* D2DSvgCache::svg(ID2D1Factory* factory, uint32_t node, std::span<const uint8_t> bytes) {
  if (factory == nullptr) return nullptr;
  bind_factory(factory);
  svg::picture::Header head{};
  if (svg::picture::decode_header(bytes, head) != svg::picture::Error::Ok) {
    svgs_.erase(node);
    return nullptr;
  }
  const uint64_t hash = (uint64_t{head.content_hash_hi} << 32u) | head.content_hash_lo;
  if (const auto it = svgs_.find(node); it != svgs_.end() && it->second.content_hash == hash) return &it->second;
  SvgGeometry built{hash, {}, {}};
  D2DGeometryRecorder recorder{factory, built.commands, {}};
  const std::optional<svg::picture::Header> header = svg::record_picture(bytes, std::nullopt, recorder);
  if (!header) {
    svgs_.erase(node);
    return nullptr;
  }
  built.header = *header;
  return &(svgs_[node] = std::move(built));
}

bool render_svg_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
                       D2DSvgCache& cache, uint32_t node, const D2D1_RECT_F& bounds,
                       std::span<const uint8_t> bytes, std::optional<uint32_t> tint,
                       bool mirror_horizontal) noexcept {
  if (rt == nullptr || brush == nullptr || factory == nullptr || !std::isfinite(bounds.left) ||
      !std::isfinite(bounds.top)) {
    return false;
  }
  const SvgGeometry* picture = nullptr;
  try {
    picture = cache.svg(factory, node, bytes);
  } catch (...) {
    return false;
  }
  if (picture == nullptr) return false;
  const std::optional<svg::Transform> t =
      svg::view_box_transform(picture->header, bounds.right - bounds.left, bounds.bottom - bounds.top,
                              mirror_horizontal);
  if (!t) return false;

  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Scale(t->mirror ? -t->scale : t->scale, t->scale) *
                   D2D1::Matrix3x2F::Translation(t->tx, t->ty) *
                   D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);

  ID2D1RenderTarget* active_rt = rt;
  ID2D1SolidColorBrush* active_brush = brush;
  std::vector<D2DLayerFrame> layers;
  std::vector<bool> clip_pushed;

  for (const SvgCommand& cmd : picture->commands) {
    switch (cmd.kind) {
      case SvgCommandKind::Shape: {
        const svg::ShapePaint paint = svg::tinted(cmd.paint, tint);
        if (paint.fill) {
          active_brush->SetColor(to_color(*paint.fill));
          active_rt->FillGeometry(cmd.geometry.Get(), active_brush);
        } else if (paint.fill_gradient) {
          if (ComPtr<ID2D1Brush> gb = create_d2d_gradient(active_rt, *paint.fill_gradient)) {
            active_rt->FillGeometry(cmd.geometry.Get(), gb.Get());
          }
        }
        if (paint.has_stroke()) {
          ComPtr<ID2D1StrokeStyle> dashed = create_dashed_stroke_style(factory, paint);
          ID2D1StrokeStyle* style =
              dashed ? dashed.Get() : cache.stroke_style(factory, paint.stroke_cap, paint.stroke_join);
          if (paint.stroke) {
            active_brush->SetColor(to_color(*paint.stroke));
            active_rt->DrawGeometry(cmd.geometry.Get(), active_brush, paint.stroke_width, style);
          } else if (paint.stroke_gradient) {
            if (ComPtr<ID2D1Brush> gb = create_d2d_gradient(active_rt, *paint.stroke_gradient)) {
              active_rt->DrawGeometry(cmd.geometry.Get(), gb.Get(), paint.stroke_width, style);
            }
          }
        }
        break;
      }
      case SvgCommandKind::PushClip: {
        if (cmd.geometry) {
          active_rt->PushLayer(D2D1::LayerParameters(D2D1::InfiniteRect(), cmd.geometry.Get()), nullptr);
          clip_pushed.push_back(true);
        } else {
          clip_pushed.push_back(false);
        }
        break;
      }
      case SvgCommandKind::PopClip: {
        if (!clip_pushed.empty()) {
          if (clip_pushed.back()) active_rt->PopLayer();
          clip_pushed.pop_back();
        }
        break;
      }
      case SvgCommandKind::PushLayer: {
        const svg::LayerSpec& spec = cmd.layer;
        const float opacity = std::clamp(spec.opacity, 0.0f, 1.0f);
        bool used_dc_effect = false;
        if (spec.has_blur() || spec.has_shadow() || spec.has_morphology()) {
          ComPtr<ID2D1DeviceContext> cur_dc;
          if (SUCCEEDED(active_rt->QueryInterface(IID_PPV_ARGS(&cur_dc))) && cur_dc) {
            ComPtr<ID2D1Device> dev;
            cur_dc->GetDevice(&dev);
            ComPtr<ID2D1DeviceContext> rec_dc;
            ComPtr<ID2D1CommandList> list;
            ComPtr<ID2D1SolidColorBrush> rec_brush;
            if (dev && SUCCEEDED(dev->CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE, &rec_dc)) &&
                SUCCEEDED(rec_dc->CreateCommandList(&list)) &&
                SUCCEEDED(rec_dc->CreateSolidColorBrush(D2D1::ColorF(0.0f, 0.0f, 0.0f, 1.0f), &rec_brush))) {
              rec_dc->SetTarget(list.Get());
              rec_dc->BeginDraw();
              // Record in scaled device space so small viewBoxes never rasterize blocky and large
              // viewBoxes never waste intermediate memory; PopLayer composites without double-scaling.
              rec_dc->SetTransform(D2D1::Matrix3x2F::Scale(t->mirror ? -t->scale : t->scale, t->scale));
              layers.push_back(D2DLayerFrame{spec, active_rt, active_brush, rec_dc, list, rec_brush, false});
              active_rt = rec_dc.Get();
              active_brush = rec_brush.Get();
              used_dc_effect = true;
            }
          }
        }
        if (!used_dc_effect) {
          active_rt->PushLayer(D2D1::LayerParameters(D2D1::InfiniteRect(), nullptr, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                                     D2D1::IdentityMatrix(), opacity),
                               nullptr);
          layers.push_back(D2DLayerFrame{spec, active_rt, active_brush, nullptr, nullptr, nullptr, true});
        }
        break;
      }
      case SvgCommandKind::PopLayer: {
        if (layers.empty()) break;
        D2DLayerFrame frame = std::move(layers.back());
        layers.pop_back();
        if (frame.simple_layer || !frame.rec_dc || !frame.cmd_list) {
          active_rt->PopLayer();
          break;
        }
        const HRESULT end_hr = frame.rec_dc->EndDraw();
        frame.rec_dc->SetTarget(nullptr);
        const HRESULT close_hr = frame.cmd_list->Close();
        active_rt = frame.parent_rt;
        active_brush = frame.parent_brush;
        if (FAILED(end_hr) || FAILED(close_hr)) break;

        ComPtr<ID2D1DeviceContext> parent_dc;
        if (FAILED(active_rt->QueryInterface(IID_PPV_ARGS(&parent_dc))) || !parent_dc) break;

        const auto clamp_d2d_sigma = [](float sigma, float scale) noexcept -> float {
          if (!std::isfinite(sigma) || sigma <= 0.0f || !std::isfinite(scale) || scale <= 0.0f) return 0.0f;
          const double scaled = static_cast<double>(sigma) * static_cast<double>(scale);
          return std::isfinite(scaled) ? static_cast<float>(std::clamp(scaled, 0.0, 250.0)) : 250.0f;
        };

        const auto apply_d2d_morphology = [&](ComPtr<ID2D1Image>& img, D2D1_MORPHOLOGY_MODE mode, float rx_v, float ry_v) {
          if (!img || !std::isfinite(t->scale) || t->scale <= 0.0f) return;
          const auto clamp_r = [&](float v) noexcept -> int {
            if (!std::isfinite(v) || v <= 0.0f) return 0;
            const double scaled = static_cast<double>(v) * static_cast<double>(t->scale);
            return static_cast<int>(std::lround(std::isfinite(scaled) ? std::clamp(scaled, 0.0, 128.0) : 128.0));
          };
          int rem_x = clamp_r(rx_v);
          int rem_y = clamp_r(ry_v);
          while (rem_x > 0 || rem_y > 0) {
            const int step_x = std::min(rem_x, 49);
            const int step_y = std::min(rem_y, 49);
            ComPtr<ID2D1Effect> morph;
            if (FAILED(parent_dc->CreateEffect(CLSID_D2D1Morphology, &morph)) || !morph) break;
            morph->SetInput(0, img.Get());
            (void)morph->SetValue(D2D1_MORPHOLOGY_PROP_MODE, mode);
            (void)morph->SetValue(D2D1_MORPHOLOGY_PROP_WIDTH, static_cast<UINT32>(step_x * 2 + 1));
            (void)morph->SetValue(D2D1_MORPHOLOGY_PROP_HEIGHT, static_cast<UINT32>(step_y * 2 + 1));
            ComPtr<ID2D1Image> out;
            morph->GetOutput(&out);
            if (!out) break;
            img = std::move(out);
            rem_x -= step_x;
            rem_y -= step_y;
          }
        };

        ComPtr<ID2D1Image> cur_img = frame.cmd_list;
        if (frame.spec.has_morphology()) {
          apply_d2d_morphology(cur_img,
                               frame.spec.morph_op == 1u ? D2D1_MORPHOLOGY_MODE_DILATE : D2D1_MORPHOLOGY_MODE_ERODE,
                               frame.spec.morph_rx, frame.spec.morph_ry);
        }
        if (frame.spec.has_blur()) {
          ComPtr<ID2D1Effect> blur;
          if (SUCCEEDED(parent_dc->CreateEffect(CLSID_D2D1GaussianBlur, &blur)) && blur) {
            blur->SetInput(0, cur_img.Get());
            (void)blur->SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION,
                                 clamp_d2d_sigma(frame.spec.blur_sigma, t->scale));
            (void)blur->SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, D2D1_BORDER_MODE_SOFT);
            ComPtr<ID2D1Image> out;
            blur->GetOutput(&out);
            if (out) cur_img = std::move(out);
          }
        }

        D2D1::Matrix3x2F saved_xf = D2D1::Matrix3x2F::Identity();
        parent_dc->GetTransform(&saved_xf);
        const float inv_sx = t->mirror ? (-1.0f / t->scale) : (1.0f / t->scale);
        const float inv_sy = 1.0f / t->scale;
        parent_dc->SetTransform(D2D1::Matrix3x2F::Scale(inv_sx, inv_sy) * saved_xf);

        const float opacity = std::clamp(frame.spec.opacity, 0.0f, 1.0f);
        const bool wrap_opacity = opacity < 1.0f;
        if (wrap_opacity) {
          active_rt->PushLayer(D2D1::LayerParameters(D2D1::InfiniteRect(), nullptr, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                                     D2D1::IdentityMatrix(), opacity),
                               nullptr);
        }
        if (frame.spec.has_shadow()) {
          ComPtr<ID2D1Image> sh_in = cur_img;
          if (std::isfinite(frame.spec.shadow_spread) && frame.spec.shadow_spread != 0.0f) {
            const float mag = std::fabs(frame.spec.shadow_spread);
            apply_d2d_morphology(sh_in,
                                 frame.spec.shadow_spread > 0.0f ? D2D1_MORPHOLOGY_MODE_DILATE : D2D1_MORPHOLOGY_MODE_ERODE,
                                 mag, mag);
          }
          ComPtr<ID2D1Effect> sh;
          if (SUCCEEDED(parent_dc->CreateEffect(CLSID_D2D1Shadow, &sh)) && sh) {
            sh->SetInput(0, sh_in.Get());
            (void)sh->SetValue(D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION,
                               clamp_d2d_sigma(frame.spec.shadow_sigma, t->scale));
            const D2D1_COLOR_F sc = to_color(frame.spec.shadow_color);
            (void)sh->SetValue(D2D1_SHADOW_PROP_COLOR, D2D1::Vector4F(sc.r, sc.g, sc.b, sc.a));
            ComPtr<ID2D1Image> sh_out;
            sh->GetOutput(&sh_out);
            if (sh_out) {
              const double raw_dx = static_cast<double>(frame.spec.shadow_dx) *
                                    static_cast<double>(t->mirror ? -t->scale : t->scale);
              const double raw_dy = static_cast<double>(frame.spec.shadow_dy) * static_cast<double>(t->scale);
              const float dx_dip = std::isfinite(raw_dx) ? static_cast<float>(std::clamp(raw_dx, -8192.0, 8192.0)) : 0.0f;
              const float dy_dip = std::isfinite(raw_dy) ? static_cast<float>(std::clamp(raw_dy, -8192.0, 8192.0)) : 0.0f;
              parent_dc->DrawImage(sh_out.Get(), D2D1::Point2F(dx_dip, dy_dip));
            }
          }
        }
        parent_dc->DrawImage(cur_img.Get(), D2D1::Point2F(0.0f, 0.0f));
        if (wrap_opacity) active_rt->PopLayer();
        parent_dc->SetTransform(saved_xf);
        break;
      }
    }
  }

  while (!clip_pushed.empty()) {
    if (clip_pushed.back()) active_rt->PopLayer();
    clip_pushed.pop_back();
  }
  while (!layers.empty()) {
    D2DLayerFrame frame = std::move(layers.back());
    layers.pop_back();
    if (frame.simple_layer || !frame.rec_dc) {
      active_rt->PopLayer();
    } else {
      (void)frame.rec_dc->EndDraw();
      frame.rec_dc->SetTarget(nullptr);
      active_rt = frame.parent_rt;
      active_brush = frame.parent_brush;
    }
  }

  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}
#endif

namespace {

class WinSvgPaintComponent final : public nv::win::WinPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SVG_DESC.key; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
#if defined(_WIN32)
    const auto drop_cb = [](void* ctx, uint32_t nid) noexcept { static_cast<D2DSvgCache*>(ctx)->erase(nid); };
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full, drop_cb, &cache_);
#else
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
#endif
  }

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
#if defined(_WIN32)
    const svg::SvgPaintState::Entry* e = state_.find(node_id);
    if (e == nullptr || e->bytes.empty()) return false;
    const D2D1_RECT_F bounds =
        D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                    content_rect.y + content_rect.height);
    return render_svg_to_d2d(ctx.rt, ctx.brush, ctx.factory, cache_, node_id, bounds, e->bytes, e->tint, e->mirror);
#else
    (void)ctx;
    (void)node_id;
    (void)content_rect;
    return false;
#endif
  }

  void clear() noexcept override {
    state_.clear();
#if defined(_WIN32)
    cache_.clear();
#endif
  }

  void prune_resources() noexcept override {
#if defined(_WIN32)
    cache_.clear();
#endif
  }

 private:
  svg::SvgPaintState state_;
#if defined(_WIN32)
  D2DSvgCache cache_;
#endif
};

}  // namespace

std::unique_ptr<nv::win::WinPaintComponent> make_svg_paint_component() {
  return std::make_unique<WinSvgPaintComponent>();
}

}  // namespace nv::svg_windows
