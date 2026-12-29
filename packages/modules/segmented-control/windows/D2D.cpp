// `nv.segmented_control` Windows `PaintComponent` plugin: portable snapshot preparation +
// single-layer Direct2D track, border, unselected dividers, elevated active pill, and centered
// DirectWrite labels under `#if defined(_WIN32)`.
#include <nv/segmented_control/windows/paint_component.hpp>
#include <nv/win_d2d_helpers.hpp>

#include <algorithm>
#include <cmath>

namespace nv::segmented_control_windows {

#if defined(_WIN32)
namespace {

bool paint_segmented_control_d2d_impl(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, IDWriteFactory* dwrite,
                                      nv::win_d2d::DWriteLineFormatCache& formats, const D2D1_RECT_F& bounds,
                                      const segmented_control::SegmentedControlEntry& entry) noexcept {
  if (rt == nullptr || brush == nullptr || !std::isfinite(bounds.left) || !std::isfinite(bounds.top)) return false;
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  const auto geom = segmented_control::compute_segmented_geometry(entry, w, h);
  if (!geom) return false;

  D2D1::Matrix3x2F prev = D2D1::Matrix3x2F::Identity();
  rt->GetTransform(&prev);
  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  rt->SetTransform(D2D1::Matrix3x2F::Translation(bounds.left, bounds.top) * prev);

  {
    const nv::win_d2d::D2DOpacityLayerGuard layer_guard(
        rt, D2D1::RectF(0.0f, 0.0f, geom->width, geom->height), geom->disabled_layer_alpha);

    if (geom->draw_track && geom->track_color.a() > 0u) {
      brush->SetColor(nv::win_d2d::to_d2d_color(geom->track_color));
      rt->FillRoundedRectangle(
          D2D1::RoundedRect(D2D1::RectF(0.0f, 0.0f, geom->width, geom->height), geom->outer_radius, geom->outer_radius),
          brush);
    }

    if (geom->draw_border && geom->border_width > 0.0f && geom->border_color.a() > 0u) {
      const float half = geom->border_width * 0.5f;
      const float ir = (std::max)(0.0f, geom->outer_radius - half);
      brush->SetColor(nv::win_d2d::to_d2d_color(geom->border_color));
      rt->DrawRoundedRectangle(
          D2D1::RoundedRect(D2D1::RectF(half, half, (std::max)(half, geom->width - half),
                                        (std::max)(half, geom->height - half)),
                            ir, ir),
          brush, geom->border_width);
    }

    if (geom->count > 1u && geom->inner_h > 8.0f && geom->border_color.a() > 0u) {
      const float y0 = geom->inset + geom->inner_h * 0.22f;
      const float y1 = geom->inset + geom->inner_h * 0.78f;
      brush->SetColor(nv::win_d2d::to_d2d_color(geom->border_color));
      for (size_t b = 1u; b < geom->count; ++b) {
        const bool touches = geom->selected_visual_slot.has_value() &&
                             (*geom->selected_visual_slot == b || *geom->selected_visual_slot + 1u == b);
        if (!touches) {
          const float dx = geom->inset + geom->seg_w * static_cast<float>(b);
          rt->DrawLine(D2D1::Point2F(dx, y0), D2D1::Point2F(dx, y1), brush, 1.0f);
        }
      }
    }

    if (geom->selected_visual_slot.has_value() && geom->seg_w > 0.0f && geom->inner_h > 0.0f) {
      const float px = geom->inset + geom->seg_w * static_cast<float>(*geom->selected_visual_slot);
      const float py = geom->inset;
      brush->SetColor(nv::win_d2d::to_d2d_color(geom->pill_shadow_color));
      rt->FillRoundedRectangle(D2D1::RoundedRect(D2D1::RectF(px, py + 1.0f, px + geom->seg_w, py + 1.0f + geom->inner_h),
                                                 geom->pill_radius, geom->pill_radius),
                               brush);
      brush->SetColor(nv::win_d2d::to_d2d_color(geom->pill_color));
      rt->FillRoundedRectangle(D2D1::RoundedRect(D2D1::RectF(px, py, px + geom->seg_w, py + geom->inner_h),
                                                 geom->pill_radius, geom->pill_radius),
                               brush);
    }

    if (dwrite != nullptr) {
      const float fs = entry.style.font_size.value_or(13.0f);
      const uint16_t base_w = entry.style.font_weight.value_or(500u);
      for (size_t i = 0u; i < geom->count; ++i) {
        const auto& opt = entry.options[i];
        if (opt.label.empty() || geom->seg_w <= 2.0f) continue;
        const bool is_sel = geom->selected_index.has_value() && *geom->selected_index == i;
        host::Rgba fg = is_sel ? geom->active_text_color : geom->base_text_color;
        if (opt.disabled && !entry.disabled) {
          fg = host::scale_rgba_alpha(fg, 0.45f);
        }
        if (fg.a() == 0u) continue;
        const auto weight = static_cast<DWRITE_FONT_WEIGHT>(
            std::clamp<int>(is_sel ? (std::max)(static_cast<int>(base_w), 600) : static_cast<int>(base_w), 100, 950));
        if (IDWriteTextFormat* fmt =
                formats.get(dwrite, fs, weight, DWRITE_TEXT_ALIGNMENT_CENTER, entry.style.font_family)) {
          const std::wstring wide = host::utf8_to_wstring_lossy(opt.label);
          if (!wide.empty()) {
            const auto rc = geom->segment_rect(i);
            const D2D1_RECT_F tr = D2D1::RectF(rc.x + 2.0f, 0.0f, (std::max)(rc.x + 2.0f, rc.x + rc.width - 2.0f),
                                               geom->height);
            rt->PushAxisAlignedClip(tr, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            brush->SetColor(nv::win_d2d::to_d2d_color(fg));
            rt->DrawText(wide.c_str(), static_cast<UINT32>(wide.size()), fmt, tr, brush);
            rt->PopAxisAlignedClip();
          }
        }
      }
    }
  }

  rt->SetTransform(prev);
  rt->PopAxisAlignedClip();
  return true;
}

}  // namespace

bool d2d_segmented_control(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                           const segmented_control::SegmentedControlEntry& entry) noexcept {
  return nv::win_d2d::with_temp_dwrite([&](IDWriteFactory* dw, nv::win_d2d::DWriteLineFormatCache& fmts) noexcept {
    return paint_segmented_control_d2d_impl(rt, brush, dw, fmts, bounds, entry);
  });
}
#endif

namespace {

class WinSegmentedControlPaintComponent final
    : public nv::win_d2d::D2DControlPaintComponentBase<WinSegmentedControlPaintComponent,
                                                       segmented_control::SegmentedControlPaintState,
                                                       NV_TABLE_SEGMENTED_CONTROL_KEY> {
 public:
  [[nodiscard]] static bool measure_control(const NvLeafMeasureInput& input, float& out_w, float& out_h) noexcept {
    return nv::segmented_control::measure_segmented_control_leaf(input, out_w, out_h);
  }
#if defined(_WIN32)
  bool paint_entry(nv::win::WinPaintContext& ctx, nv::win_d2d::D2DControlResources& res, const D2D1_RECT_F& bounds,
                   const segmented_control::SegmentedControlEntry& e) noexcept {
    return paint_segmented_control_d2d_impl(ctx.rt, ctx.brush, res.dwrite, res.formats, bounds, e);
  }
#endif
};

}  // namespace

std::unique_ptr<nv::win::WinPaintComponent> make_segmented_control_paint_component() {
  return std::make_unique<WinSegmentedControlPaintComponent>();
}

}  // namespace nv::segmented_control_windows
