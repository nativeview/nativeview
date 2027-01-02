// Helpers shared by the Direct2D renderer, shadow cache, and host window.
#pragma once

#include <nv/host/box_shape.hpp>
#include <nv/generated/nv_mask_image.generated.hpp>
#include <nv/host/text_selection.hpp>
#include <nv/host/utf16.hpp>
#include <nv/windows/d2d_clip_guard.hpp>
#include <nv/windows/host_window.hpp>

#include <algorithm>
#include <cmath>
#include <span>
#include <string_view>
#include <vector>

namespace nv::win::d2d_internal {

[[nodiscard]] inline D2D1_RECT_F to_d2d(const Rect& r) noexcept { return D2D1::RectF(r.x, r.y, r.right(), r.bottom()); }

/// Packed RGBA8888 (`r | g<<8 | b<<16 | a<<24`) with its alpha scaled by `alpha`.
[[nodiscard]] inline D2D1_COLOR_F to_d2d(uint32_t rgba, float alpha = 1.0f) noexcept {
  const auto ch = [rgba](uint32_t shift) { return static_cast<float>((rgba >> shift) & 0xFFu) / 255.0f; };
  return D2D1::ColorF(ch(0u), ch(8u), ch(16u), ch(24u) * alpha);
}

/// Wide-gamut / HDR `WideColor` as a `D2D1_COLOR_F`: extended linear sRGB (`scRGB`) on
/// `DXGI_FORMAT_R16G16B16A16_FLOAT` targets (preserving HDR > 1.0 and Display P3 primaries),
/// else OKLab perceptually gamut-mapped sRGB on 8-bit UNORM targets.
[[nodiscard]] inline D2D1_COLOR_F to_d2d_wide(const host::WideColor& c, bool scrgb_linear = false,
                                              float alpha = 1.0f) noexcept {
  if (scrgb_linear) {
    const host::WideColor lin = host::wide_color_to_linear_srgb(c);
    return D2D1::ColorF(lin.r, lin.g, lin.b, lin.a * alpha);
  }
  const auto srgb = host::wide_color_to_srgb_gamut_mapped(c);
  return D2D1::ColorF(srgb[0], srgb[1], srgb[2], srgb[3] * alpha);
}

/// Evaluates CSS conic stops at normalized angle fraction `t` in `[0, 1]` using premultiplied-alpha
/// RGB interpolation so transitions into `transparent` do not darken into gray fringes.
[[nodiscard]] inline D2D1_COLOR_F sample_conic_stop(const host::BackgroundFill& f, float t) noexcept {
  if (f.stops.empty()) return D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f);
  if (t <= f.stops.front().offset) return to_d2d(f.stops.front().color);
  if (t >= f.stops.back().offset) return to_d2d(f.stops.back().color);
  for (size_t i = 1u; i < f.stops.size(); ++i) {
    const auto& a = f.stops[i - 1u];
    const auto& b = f.stops[i];
    if (t <= b.offset) {
      const float span = b.offset - a.offset;
      const float u = span > 1e-6f ? std::clamp((t - a.offset) / span, 0.0f, 1.0f) : 1.0f;
      const D2D1_COLOR_F ca = to_d2d(a.color), cb = to_d2d(b.color);
      const float out_a = ca.a + (cb.a - ca.a) * u;
      if (out_a <= 1e-6f) return D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f);
      const float inv_a = 1.0f / out_a;
      return D2D1::ColorF((ca.r * ca.a + (cb.r * cb.a - ca.r * ca.a) * u) * inv_a,
                          (ca.g * ca.a + (cb.g * cb.a - ca.g * ca.a) * u) * inv_a,
                          (ca.b * ca.a + (cb.b * cb.a - ca.b * ca.a) * u) * inv_a, out_a);
    }
  }
  return to_d2d(f.stops.back().color);
}

/// Paints a CSS `conic-gradient` as a 72-wedge fan using two cached unit-wedge geometries (0 COM
/// allocations per paint; translucent wedges omit overlap so adjacent seams never double-blend).
inline void fill_conic_wedges(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                              D2DPaintCache& cache, const host::BackgroundFill& f, const Rect& r) {
  if (rt == nullptr || factory == nullptr || brush == nullptr || f.stops.size() < 2u) return;
  ID2D1PathGeometry* opaque_wedge = cache.conic_wedge(factory, true);
  ID2D1PathGeometry* alpha_wedge = cache.conic_wedge(factory, false);
  if (opaque_wedge == nullptr || alpha_wedge == nullptr) return;
  constexpr int kWedges = 72;
  constexpr float kStepDeg = 360.0f / static_cast<float>(kWedges);
  constexpr float kRadToDeg = 180.0f / 3.14159265358979323846f;
  const float cx = r.x + f.center_x * r.width, cy = r.y + f.center_y * r.height;
  const float rx = std::max(std::fabs(cx - r.x), std::fabs(r.right() - cx));
  const float ry = std::max(std::fabs(cy - r.y), std::fabs(r.bottom() - cy));
  const float rad = std::hypot(rx, ry) + 2.0f;
  const float base_deg = f.start_angle_rad * kRadToDeg - 90.0f;
  D2D1::Matrix3x2F saved = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&saved);
  const D2D1::Matrix3x2F scale_m = D2D1::Matrix3x2F::Scale(rad, rad);
  const D2D1::Matrix3x2F trans_m = D2D1::Matrix3x2F::Translation(cx, cy) * saved;
  for (int i = 0; i < kWedges; ++i) {
    const D2D1_COLOR_F col = sample_conic_stop(f, (static_cast<float>(i) + 0.5f) / static_cast<float>(kWedges));
    if (col.a <= 1e-6f) continue;
    brush->SetColor(col);
    rt->SetTransform(scale_m * D2D1::Matrix3x2F::Rotation(base_deg + static_cast<float>(i) * kStepDeg) * trans_m);
    rt->FillGeometry(col.a >= 0.999f ? opaque_wedge : alpha_wedge, brush);
  }
  rt->SetTransform(saved);
}

/// Strokes one decorated text rule (`DOUBLE`/`DOTTED`/`DASHED`/`WAVY`/`SOLID`) between `x0..x1` at `y`.
inline void stroke_text_decoration_rule(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                                        D2DPaintCache& cache, float x0, float x1, float y, uint8_t style, float thick) {
  if (x1 <= x0) return;
  if (style == NV_TEXT_DECORATION_STYLE_DOUBLE) {
    const float off = std::max(1.5f, thick * 1.4f) * 0.5f;
    rt->DrawLine(D2D1::Point2F(x0, y - off), D2D1::Point2F(x1, y - off), brush, thick);
    rt->DrawLine(D2D1::Point2F(x0, y + off), D2D1::Point2F(x1, y + off), brush, thick);
    return;
  }
  if (style == NV_TEXT_DECORATION_STYLE_DOTTED || style == NV_TEXT_DECORATION_STYLE_DASHED) {
    if (ID2D1StrokeStyle* ss = cache.decoration_stroke(factory, style == NV_TEXT_DECORATION_STYLE_DOTTED)) {
      rt->DrawLine(D2D1::Point2F(x0, y), D2D1::Point2F(x1, y), brush, thick, ss);
      return;
    }
  }
  if (style == NV_TEXT_DECORATION_STYLE_WAVY) {
    Microsoft::WRL::ComPtr<ID2D1PathGeometry> wave;
    Microsoft::WRL::ComPtr<ID2D1GeometrySink> sink;
    if (SUCCEEDED(factory->CreatePathGeometry(&wave)) && SUCCEEDED(wave->Open(&sink))) {
      const float amp = std::max(1.5f, thick * 1.25f), half = std::max(3.0f, thick * 2.5f);
      sink->BeginFigure(D2D1::Point2F(x0, y), D2D1_FIGURE_BEGIN_HOLLOW);
      float x = x0, sign = 1.0f;
      while (x < x1) {
        const float next = std::min(x + half, x1);
        sink->AddQuadraticBezier(D2D1::QuadraticBezierSegment(D2D1::Point2F((x + next) * 0.5f, y + sign * amp),
                                                              D2D1::Point2F(next, y)));
        x = next;
        sign = -sign;
      }
      sink->EndFigure(D2D1_FIGURE_END_OPEN);
      if (SUCCEEDED(sink->Close())) { rt->DrawGeometry(wave.Get(), brush, thick); return; }
    }
  }
  rt->DrawLine(D2D1::Point2F(x0, y), D2D1::Point2F(x1, y), brush, thick);
}

/// Paints the lines of UTF-16 `pos..pos + len` that have a color, a thickness or an offset.
inline void draw_own_text_lines(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                                D2DPaintCache& cache, IDWriteTextLayout* layout, const Rect& r, UINT32 pos, UINT32 len,
                                float shift, const host::TextLines& lines) {
  if (len == 0u || (lines.rgba >> 24u) == 0u) return;
  UINT32 line_count = 0u, count = 0u;
  (void)layout->GetLineMetrics(nullptr, 0u, &line_count);
  thread_local std::vector<DWRITE_LINE_METRICS> rows;
  rows.resize(line_count);
  if (line_count == 0u || FAILED(layout->GetLineMetrics(rows.data(), line_count, &line_count))) return;
  (void)layout->HitTestTextRange(pos, len, r.x, r.y, nullptr, 0u, &count);
  thread_local std::vector<DWRITE_HIT_TEST_METRICS> boxes;
  boxes.resize(count);
  if (count == 0u || FAILED(layout->HitTestTextRange(pos, len, r.x, r.y, boxes.data(), count, &count))) return;
  float dpi_x = 96.0f, dpi_y = 96.0f;
  rt->GetDpi(&dpi_x, &dpi_y);
  const float pixel = dpi_y > 0.0f ? 96.0f / dpi_y : 1.0f;
  brush->SetColor(to_d2d(lines.rgba));
  for (UINT32 bi = 0u; bi < count; ++bi) {
    const DWRITE_HIT_TEST_METRICS& box = boxes[bi];
    if (!(box.width > 0.0f)) continue;
    UINT32 row = 0u, seen = rows[0].length;
    while (row + 1u < line_count && box.textPosition >= seen) seen += rows[++row].length;
    const float ascent = rows[row].baseline, baseline = box.top + ascent - shift;
    host::for_each_text_rule(lines, -ascent, pixel, [&](float down, const host::TextLineStroke& s) {
      const float y = baseline + down;
      if (lines.style == NV_TEXT_DECORATION_STYLE_SOLID || lines.style == NV_TEXT_DECORATION_STYLE_DOUBLE) {
        const float top = std::round((y - s.thickness * 0.5f) / pixel) * pixel;
        const float height = std::max(1.0f, std::round(s.thickness / pixel)) * pixel;
        rt->FillRectangle(D2D1::RectF(box.left, top, box.left + box.width, top + height), brush);
      } else {
        stroke_text_decoration_rule(rt, factory, brush, cache, box.left, box.left + box.width, y, lines.style, s.thickness);
      }
    });
  }
}

/// Paints the own lines of `runs` that `which` holds.
inline void draw_own_lines_of_runs(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                                   D2DPaintCache& cache, IDWriteTextLayout* layout, const Rect& r, std::string_view shown,
                                   std::span<const WinTextRun> runs, uint8_t which) {
  UINT32 u16_pos = 0u;
  for (const WinTextRun& run : runs) {
    if (static_cast<size_t>(run.text_off) + static_cast<size_t>(run.text_len) > shown.size()) continue;
    const std::string_view piece = shown.substr(run.text_off, run.text_len);
    const UINT32 len = host::utf8_byte_to_utf16_index(piece, static_cast<uint32_t>(piece.size()));
    if ((run.flags & (host::kTextRunFlagPlaceholder | NV_TEXT_RUN_FLAG_HIDDEN)) == 0u) {
      host::TextLines lines = run.lines;
      lines.lines = static_cast<uint8_t>(run.lines.custom_lines() & which);
      if (lines.lines != 0u) draw_own_text_lines(rt, factory, brush, cache, layout, r, u16_pos, len, run.baseline_shift, lines);
    }
    u16_pos += len;
  }
}

/// Paints non-solid (`DOUBLE`/`DOTTED`/`DASHED`/`WAVY`) and `OVERLINE` decorations for `layout`,
/// filtered by `which` (`host::kLinesBehindText` before glyphs, `NV_TEXT_DECORATION_LINE_THROUGH` after).
inline void draw_styled_text_decorations(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                                         D2DPaintCache& cache, IDWriteTextLayout* layout, const Rect& r,
                                         std::string_view shown, const TextPaint& style,
                                         std::span<const WinTextRun> runs, uint8_t which) {
  auto paint_range = [&](UINT32 pos, UINT32 len, uint8_t deco, uint8_t dstyle, uint32_t rgba, float fs) {
    deco &= which;
    const bool solid = dstyle == NV_TEXT_DECORATION_STYLE_SOLID;
    if (deco == 0u || (solid && (deco & NV_TEXT_DECORATION_OVERLINE) == 0u) || (rgba >> 24u) == 0u || len == 0u) return;
    UINT32 count = 0u;
    const HRESULT probe = layout->HitTestTextRange(pos, len, r.x, r.y, nullptr, 0u, &count);
    if (!(probe == HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER) || SUCCEEDED(probe)) || count == 0u) return;
    thread_local std::vector<DWRITE_HIT_TEST_METRICS> hm;
    hm.resize(count);
    if (FAILED(layout->HitTestTextRange(pos, len, r.x, r.y, hm.data(), count, &count))) return;
    brush->SetColor(to_d2d(rgba));
    const float thick = std::max(1.0f, fs / 14.0f);
    for (UINT32 i = 0u; i < count; ++i) {
      const auto& m = hm[i];
      if (!(m.width > 0.0f && m.height > 0.0f)) continue;
      if (!solid && (deco & NV_TEXT_DECORATION_UNDERLINE) != 0u) {
        stroke_text_decoration_rule(rt, factory, brush, cache, m.left, m.left + m.width, m.top + m.height - thick, dstyle, thick);
      }
      if ((deco & NV_TEXT_DECORATION_OVERLINE) != 0u) {
        stroke_text_decoration_rule(rt, factory, brush, cache, m.left, m.left + m.width, m.top + thick * 0.8f, dstyle, thick);
      }
      if (!solid && (deco & NV_TEXT_DECORATION_LINE_THROUGH) != 0u) {
        stroke_text_decoration_rule(rt, factory, brush, cache, m.left, m.left + m.width, m.top + m.height * 0.52f, dstyle, thick);
      }
    }
  };
  if (runs.empty()) {
    const UINT32 total = host::utf8_byte_to_utf16_index(shown, static_cast<uint32_t>(shown.size()));
    paint_range(0u, total, style.text_decoration, style.text_decoration_style, style.color, style.font_size);
    return;
  }
  UINT32 u16_pos = 0u;
  for (const WinTextRun& run : runs) {
    if (static_cast<size_t>(run.text_off) + static_cast<size_t>(run.text_len) > shown.size()) continue;
    const std::string_view piece = shown.substr(run.text_off, run.text_len);
    const UINT32 len = host::utf8_byte_to_utf16_index(piece, static_cast<uint32_t>(piece.size()));
    if ((run.flags & NV_TEXT_RUN_FLAG_HIDDEN) == 0u) {
      const uint8_t rem = static_cast<uint8_t>(run.text_decoration & ~run.lines.custom_lines());
      if (rem != 0u) paint_range(u16_pos, len, rem, run.text_decoration_style, run.color, run.font_size);
    }
    u16_pos += len;
  }
}

/// CSS `linear-gradient` / `radial-gradient` brush on `rt` over the border box `r` (null when it
/// cannot be created). Linear: the gradient line spans the box corners along `angle_deg` (0 = up).
/// Radial: an ellipse with radii `radius * w/2`, `radius * h/2` around the normalized center.
[[nodiscard]] inline Microsoft::WRL::ComPtr<ID2D1Brush> gradient_brush(ID2D1RenderTarget* rt,
                                                                      const host::BackgroundFill& f, const Rect& r) {
  if (rt == nullptr || f.stops.empty()) return nullptr;
  std::vector<D2D1_GRADIENT_STOP> stops;
  stops.reserve(f.stops.size());
  for (const auto& s : f.stops) stops.push_back(D2D1::GradientStop(std::clamp(s.offset, 0.0f, 1.0f), to_d2d(s.color)));
  Microsoft::WRL::ComPtr<ID2D1GradientStopCollection> collection;
  if (FAILED(rt->CreateGradientStopCollection(stops.data(), static_cast<UINT32>(stops.size()), &collection))) {
    return nullptr;
  }
  Microsoft::WRL::ComPtr<ID2D1Brush> brush;
  if (f.kind == host::BackgroundFill::Kind::Radial) {
    const D2D1_POINT_2F center = D2D1::Point2F(r.x + f.center_x * r.width, r.y + f.center_y * r.height);
    Microsoft::WRL::ComPtr<ID2D1RadialGradientBrush> radial;
    if (SUCCEEDED(rt->CreateRadialGradientBrush(
            D2D1::RadialGradientBrushProperties(center, D2D1::Point2F(0.0f, 0.0f), f.radius * 0.5f * r.width,
                                                f.radius * 0.5f * r.height),
            collection.Get(), &radial))) {
      brush = radial;
    }
  } else {
    const auto gl = host::gradient_line_endpoints(r.x, r.y, r.width, r.height, f.angle_deg);
    Microsoft::WRL::ComPtr<ID2D1LinearGradientBrush> linear;
    if (SUCCEEDED(rt->CreateLinearGradientBrush(
            D2D1::LinearGradientBrushProperties(D2D1::Point2F(gl[0], gl[1]), D2D1::Point2F(gl[2], gl[3])),
            collection.Get(), &linear))) {
      brush = linear;
    }
  }
  return brush;
}

/// A text range (UTF-16) painted `shift` DIPs above its line (`NvTextRun::baseline_shift`,
/// positive raises) in `brush`.
struct ShiftedRange {
  UINT32 pos = 0u;
  UINT32 len = 0u;
  float shift = 0.0f;
  ID2D1Brush* brush = nullptr;
};

/// `DrawTextLayout` with `shifted` ranges moved vertically (paint only: DirectWrite has no
/// per-range baseline offset, and the layout's line boxes stay put). The layout first draws with
/// those ranges in `clear`, then once per range with everything else in `clear`, offset by its
/// shift, so DirectWrite still draws their glyphs and decorations. Leaves the layout's drawing
/// effects changed: callers re-set them before each paint.
inline void draw_text_layout(ID2D1RenderTarget* rt, IDWriteTextLayout* layout, D2D1_POINT_2F at, ID2D1Brush* fill,
                             D2D1_DRAW_TEXT_OPTIONS options, std::span<const ShiftedRange> shifted, ID2D1Brush* clear) {
  if (shifted.empty() || clear == nullptr) {
    rt->DrawTextLayout(at, layout, fill, options);
    return;
  }
  for (const ShiftedRange& s : shifted) (void)layout->SetDrawingEffect(clear, DWRITE_TEXT_RANGE{s.pos, s.len});
  rt->DrawTextLayout(at, layout, fill, options);
  for (const ShiftedRange& s : shifted) {
    (void)layout->SetDrawingEffect(clear, DWRITE_TEXT_RANGE{0u, UINT32_MAX});
    (void)layout->SetDrawingEffect(s.brush != nullptr ? s.brush : fill, DWRITE_TEXT_RANGE{s.pos, s.len});
    rt->DrawTextLayout(D2D1::Point2F(at.x, at.y - s.shift), layout, fill, options);
  }
}

/// `r` with continuous (squircle) corners of `radius` (`host::emit_continuous_rrect`, the curve of
/// `NV_CORNER_CURVE_CONTINUOUS`). Caller owns the result; null on failure.
[[nodiscard]] inline ID2D1PathGeometry* build_continuous_rrect_geometry(ID2D1Factory* factory, const Rect& r,
                                                                        float radius) {
  ID2D1PathGeometry* pg = nullptr;
  ID2D1GeometrySink* sink = nullptr;
  if (factory == nullptr || FAILED(factory->CreatePathGeometry(&pg)) || FAILED(pg->Open(&sink))) {
    if (pg != nullptr) pg->Release();
    return nullptr;
  }
  host::emit_continuous_rrect(
      r.x, r.y, r.width, r.height, radius,
      [&](float x, float y) { sink->BeginFigure(D2D1::Point2F(x, y), D2D1_FIGURE_BEGIN_FILLED); },
      [&](float x, float y) { sink->AddLine(D2D1::Point2F(x, y)); },
      [&](float c1x, float c1y, float c2x, float c2y, float x, float y) {
        sink->AddBezier(D2D1::BezierSegment(D2D1::Point2F(c1x, c1y), D2D1::Point2F(c2x, c2y), D2D1::Point2F(x, y)));
      },
      [&]() { sink->EndFigure(D2D1_FIGURE_END_CLOSED); });
  const HRESULT hr = sink->Close();
  sink->Release();
  if (FAILED(hr)) {
    pg->Release();
    return nullptr;
  }
  return pg;
}

/// Builds an `ID2D1PathGeometry` from flat `nv.res.box_shape` bytes anchored at `r` with
/// concentric `inset_px` (`> 0` shrinks inward, `< 0` expands outward). Caller owns the returned
/// COM pointer (`Release()`). Returns `nullptr` on empty, invalid, or collapsed shapes.
[[nodiscard]] inline ID2D1PathGeometry* build_box_shape_geometry(ID2D1Factory* factory, const Rect& r,
                                                                 std::span<const uint8_t> bytes,
                                                                 float inset_px = 0.0f) {
  if (factory == nullptr || r.empty() || !host::box_shape_active(bytes)) return nullptr;
  ID2D1PathGeometry* pg = nullptr;
  ID2D1GeometrySink* sink = nullptr;
  if (FAILED(factory->CreatePathGeometry(&pg)) || FAILED(pg->Open(&sink))) {
    if (pg != nullptr) pg->Release();
    return nullptr;
  }
  sink->SetFillMode(host::box_shape_is_nonzero(bytes) ? D2D1_FILL_MODE_WINDING : D2D1_FILL_MODE_ALTERNATE);
  bool in_figure = false;
  uint32_t verbs = 0u;
  const bool ok =
      host::resolve_box_shape(bytes, r.x, r.y, r.width, r.height, inset_px, [&](uint8_t verb, const float* c) {
        switch (verb) {
          case NV_PATH_VERB_MOVE_TO:
            if (in_figure) sink->EndFigure(D2D1_FIGURE_END_OPEN);
            sink->BeginFigure(D2D1::Point2F(c[0], c[1]), D2D1_FIGURE_BEGIN_FILLED);
            in_figure = true;
            ++verbs;
            break;
          case NV_PATH_VERB_LINE_TO:
            if (in_figure) { sink->AddLine(D2D1::Point2F(c[0], c[1])); ++verbs; }
            break;
          case NV_PATH_VERB_CUBIC_TO:
            if (in_figure) {
              sink->AddBezier(D2D1::BezierSegment(D2D1::Point2F(c[0], c[1]), D2D1::Point2F(c[2], c[3]),
                                                  D2D1::Point2F(c[4], c[5])));
              ++verbs;
            }
            break;
          case NV_PATH_VERB_CLOSE:
            if (in_figure) { sink->EndFigure(D2D1_FIGURE_END_CLOSED); in_figure = false; }
            break;
          default: break;
        }
      });
  if (in_figure) sink->EndFigure(D2D1_FIGURE_END_CLOSED);
  const HRESULT hr = sink->Close();
  sink->Release();
  if (!ok || verbs == 0u || FAILED(hr)) { pg->Release(); return nullptr; }
  return pg;
}

/// Paints `EdgeStripe` flush inside the padding-box geometry above background and below borders (`D2DBorders.cpp`).
void paint_edge_stripe_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                           const WinNodeVisual& n, const Rect& r, float radius, bool continuous);
/// Paints uniform, flat-clipped isolated, and curved mitered per-side box borders (`D2DBorders.cpp`).
void paint_box_borders_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                           D2DPaintCache& cache, const WinNodeVisual& n, const Rect& r, float radius,
                           bool continuous);
/// Paints decoupled layout-neutral focus rings (`D2DBorders.cpp`).
void paint_focus_ring_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                          D2DPaintCache& cache, const WinNodeVisual& n, const Rect& r, float radius,
                          bool continuous);
/// Paints CSS `outline` with `outline-offset` along rect, rounded-rect, squircle, or `border_shape` (`D2DBorders.cpp`).
void paint_box_outline_d2d(ID2D1RenderTarget* rt, ID2D1Factory* factory, ID2D1SolidColorBrush* brush,
                           D2DPaintCache& cache, const WinNodeVisual& n, const Rect& r, bool continuous);

/// Maps `NV_BLEND_MODE_*` onto `D2D1_BLEND_MODE` (`nullopt` for `NORMAL` / `PLUS_LIGHTER`, `D2DBlendMask.cpp`).
[[nodiscard]] std::optional<D2D1_BLEND_MODE> to_d2d_blend_mode(uint8_t mode) noexcept;
/// Fast-path `ID2D1Brush` opacity mask for `Linear` / `Radial` `nv.res.mask_image` (`D2DBlendMask.cpp`).
[[nodiscard]] Microsoft::WRL::ComPtr<ID2D1Brush> build_mask_opacity_brush(
    ID2D1RenderTarget* rt, const host::MaskImageView& m, const Rect& r);
/// Builds a subtractive `ID2D1Geometry` (`outer \ union(cutouts)`) for `NV_MASK_IMAGE_TAG_CUTOUT` (`D2DBlendMask.cpp`).
[[nodiscard]] ID2D1Geometry* build_cutout_geometry(ID2D1Factory* factory, const Rect& r,
                                                   const host::MaskImageView& m, float outer_reach);
/// Applies a `Conic` or `Image` `nv.res.mask_image` via `CLSID_D2D1Composite(DESTINATION_IN)` (`D2DBlendMask.cpp`).
[[nodiscard]] Microsoft::WRL::ComPtr<ID2D1Image> apply_complex_mask_effect(
    ID2D1DeviceContext* dc, ID2D1Factory* factory, ID2D1SolidColorBrush* brush, D2DPaintCache& cache,
    ID2D1Image* content_image, const host::MaskImageView& m, const Rect& r, uint32_t depth,
    std::vector<Microsoft::WRL::ComPtr<ID2D1Effect>>& keep_alive);
/// Applies post-mask `clip-path` and `opacity` to a recorded image before `mix-blend-mode` (`D2DBlendMask.cpp`).
[[nodiscard]] Microsoft::WRL::ComPtr<ID2D1Image> apply_post_mask_clip_opacity(
    ID2D1DeviceContext* dc, ID2D1Factory* factory, D2DPaintCache& cache, ID2D1Image* image,
    std::span<const uint8_t> clip_path_bytes, const Rect& r, float opacity, uint32_t depth,
    std::vector<Microsoft::WRL::ComPtr<ID2D1Effect>>& keep_alive);
/// Composites `foreground_image` over `backdrop_list` using `CLSID_D2D1Blend` or `D2D1_COMPOSITE_MODE_PLUS` (`D2DBlendMask.cpp`).
void draw_blended_image(ID2D1DeviceContext* dc, ID2D1Image* backdrop_list, ID2D1Image* foreground_image,
                        uint8_t blend_mode, const Rect& crop_rect);
/// Paints selection and find-in-page highlight rects behind glyphs and appends bidi touch handles (`D2DPaintCache.cpp`).
void draw_text_highlights(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, IDWriteTextLayout* layout,
                          const WinNodeVisual& n, const Rect& r, bool clip,
                          std::vector<std::pair<host::SelectionHandleGeom, uint32_t>>& handles);
/// Paints accumulated selection touch handles above glyphs (`D2DPaintCache.cpp`).
void draw_selection_handles(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush,
                            std::span<const std::pair<host::SelectionHandleGeom, uint32_t>> handles);

}  // namespace nv::win::d2d_internal
