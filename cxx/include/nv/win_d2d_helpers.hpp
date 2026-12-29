// Shared Direct2D / DirectWrite fallback trigger-box and single-line text painting helpers for
// Windows `WinPaintComponent` control leaves (`select`, `date-picker`).
#pragma once

#include <nv/paint_helpers.hpp>
#include <nv/windows/component.hpp>

#if defined(_WIN32)

#include <nv/host/utf16.hpp>

#include <d2d1.h>
#include <dwrite.h>

#include <algorithm>
#include <cmath>
#include <string>
#include <string_view>
#include <vector>

namespace nv::win_d2d {

[[nodiscard]] inline D2D1_COLOR_F to_d2d_color(host::Rgba c) noexcept {
  return D2D1::ColorF(c.r() / 255.0f, c.g() / 255.0f, c.b() / 255.0f, c.a() / 255.0f);
}

/// RAII Direct2D single-layer opacity guard (`CreateLayer` + `PushLayer` / `PopLayer` + `Release`).
class D2DOpacityLayerGuard {
 public:
  D2DOpacityLayerGuard(ID2D1RenderTarget* rt, const D2D1_RECT_F& content_bounds, float opacity) noexcept : rt_(rt) {
    if (rt_ == nullptr || !std::isfinite(opacity) || opacity >= 0.999f) return;
    const float clamped = std::clamp(opacity, 0.0f, 1.0f);
    if (SUCCEEDED(rt_->CreateLayer(nullptr, &layer_)) && layer_ != nullptr) {
      const D2D1_LAYER_PARAMETERS params = D2D1::LayerParameters(
          content_bounds, nullptr, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1::IdentityMatrix(), clamped);
      rt_->PushLayer(&params, layer_);
      pushed_ = true;
    }
  }
  ~D2DOpacityLayerGuard() noexcept {
    if (pushed_ && rt_ != nullptr) rt_->PopLayer();
    if (layer_ != nullptr) layer_->Release();
  }
  D2DOpacityLayerGuard(const D2DOpacityLayerGuard&) = delete;
  D2DOpacityLayerGuard& operator=(const D2DOpacityLayerGuard&) = delete;
  D2DOpacityLayerGuard(D2DOpacityLayerGuard&&) = delete;
  D2DOpacityLayerGuard& operator=(D2DOpacityLayerGuard&&) = delete;

 private:
  ID2D1RenderTarget* rt_ = nullptr;
  ID2D1Layer* layer_ = nullptr;
  bool pushed_ = false;
};

/// Small bounded cache of single-line DirectWrite `IDWriteTextFormat` objects keyed by size/weight/align/family.
class DWriteLineFormatCache {
 public:
  DWriteLineFormatCache() = default;
  ~DWriteLineFormatCache() noexcept { clear(); }
  DWriteLineFormatCache(const DWriteLineFormatCache&) = delete;
  DWriteLineFormatCache& operator=(const DWriteLineFormatCache&) = delete;
  DWriteLineFormatCache(DWriteLineFormatCache&&) = delete;
  DWriteLineFormatCache& operator=(DWriteLineFormatCache&&) = delete;

  [[nodiscard]] IDWriteTextFormat* get(IDWriteFactory* dwrite, float fs, DWRITE_FONT_WEIGHT weight,
                                       DWRITE_TEXT_ALIGNMENT align, std::string_view font_family = {}) noexcept {
    if (dwrite == nullptr) return nullptr;
    const float safe_fs = (std::isfinite(fs) && fs > 0.0f) ? std::clamp(fs, 1.0f, 4096.0f) : 14.0f;
    const int sq = std::max(4, static_cast<int>(std::lround(static_cast<double>(safe_fs) * 4.0)));
    for (const auto& e : entries_) {
      if (e.size_q == sq && e.weight == weight && e.align == align && e.family == font_family) return e.fmt;
    }
    std::wstring wfamily;
    try {
      wfamily = font_family.empty() ? std::wstring(L"Segoe UI") : host::utf8_to_wstring_lossy(font_family);
      if (wfamily.empty()) wfamily = L"Segoe UI";
    } catch (...) {
      return nullptr;
    }
    IDWriteTextFormat* fmt = nullptr;
    if (FAILED(dwrite->CreateTextFormat(wfamily.c_str(), nullptr, weight, DWRITE_FONT_STYLE_NORMAL,
                                        DWRITE_FONT_STRETCH_NORMAL, static_cast<float>(sq) / 4.0f, L"", &fmt)) ||
        fmt == nullptr) {
      return nullptr;
    }
    (void)fmt->SetTextAlignment(align);
    (void)fmt->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    (void)fmt->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    try {
      if (entries_.size() >= 16u) clear();
      entries_.push_back({sq, weight, align, std::string(font_family), fmt});
    } catch (...) {
      fmt->Release();
      return nullptr;
    }
    return fmt;
  }

  void clear() noexcept {
    for (const auto& e : entries_) e.fmt->Release();
    entries_.clear();
  }

 private:
  struct Entry {
    int size_q = 0;
    DWRITE_FONT_WEIGHT weight = DWRITE_FONT_WEIGHT_NORMAL;
    DWRITE_TEXT_ALIGNMENT align = DWRITE_TEXT_ALIGNMENT_LEADING;
    std::string family;
    IDWriteTextFormat* fmt = nullptr;
  };
  std::vector<Entry> entries_;
};

/// Paints trigger-box background, border, and clipped single-line DirectWrite text in local `[0..w, 0..h]`.
inline void paint_trigger_box_base_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, IDWriteFactory* dwrite,
                                       DWriteLineFormatCache& formats, const host::TriggerBoxLayout& g,
                                       std::string_view text, float font_size, uint16_t font_weight, bool rtl,
                                       std::string_view font_family = {}) noexcept {
  if (g.draw_bg && g.bg_color.a() > 0u) {
    brush->SetColor(to_d2d_color(g.bg_color));
    rt->FillRoundedRectangle(D2D1::RoundedRect(D2D1::RectF(0.0f, 0.0f, g.width, g.height), g.radius, g.radius),
                             brush);
  }
  if (g.draw_border && g.border_width > 0.0f && g.border_color.a() > 0u) {
    const float half = g.border_width * 0.5f;
    const float ir = std::max(0.0f, g.radius - half);
    brush->SetColor(to_d2d_color(g.border_color));
    rt->DrawRoundedRectangle(
        D2D1::RoundedRect(D2D1::RectF(half, half, std::max(half, g.width - half), std::max(half, g.height - half)),
                          ir, ir),
        brush, g.border_width);
  }
  if (!text.empty() && g.text_right > g.text_left && g.text_color.a() > 0u && dwrite != nullptr) {
    std::wstring wide;
    try {
      wide = host::utf8_to_wstring_lossy(text);
    } catch (...) {
      return;
    }
    if (!wide.empty()) {
      const float fs = (std::isfinite(font_size) && font_size > 0.0f) ? font_size : 14.0f;
      const auto weight = static_cast<DWRITE_FONT_WEIGHT>(std::clamp<int>(font_weight > 0u ? font_weight : 400, 100, 950));
      const DWRITE_TEXT_ALIGNMENT align = rtl ? DWRITE_TEXT_ALIGNMENT_TRAILING : DWRITE_TEXT_ALIGNMENT_LEADING;
      if (IDWriteTextFormat* fmt = formats.get(dwrite, fs, weight, align, font_family)) {
        const D2D1_RECT_F text_rc = D2D1::RectF(g.text_left, 0.0f, g.text_right, g.height);
        rt->PushAxisAlignedClip(text_rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        brush->SetColor(to_d2d_color(g.text_color));
        rt->DrawText(wide.c_str(), static_cast<UINT32>(wide.size()), fmt, text_rc, brush);
        rt->PopAxisAlignedClip();
      }
    }
  }
}

/// Shared DirectWrite + rounded-cap `ID2D1StrokeStyle` cache for Windows D2D control painters.
struct D2DControlResources {
  IDWriteFactory* dwrite = nullptr;
  DWriteLineFormatCache formats;
  ID2D1Factory* cached_factory = nullptr;
  ID2D1StrokeStyle* round_stroke = nullptr;

  D2DControlResources() = default;
  ~D2DControlResources() noexcept { reset(); }
  D2DControlResources(const D2DControlResources&) = delete;
  D2DControlResources& operator=(const D2DControlResources&) = delete;
  D2DControlResources(D2DControlResources&&) = delete;
  D2DControlResources& operator=(D2DControlResources&&) = delete;

  void ensure(ID2D1Factory* factory) noexcept {
    if (dwrite == nullptr) {
      (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                  reinterpret_cast<IUnknown**>(&dwrite));
    }
    if (factory != cached_factory) {
      if (round_stroke != nullptr) {
        round_stroke->Release();
        round_stroke = nullptr;
      }
      cached_factory = factory;
      if (cached_factory != nullptr) {
        const D2D1_STROKE_STYLE_PROPERTIES props = D2D1::StrokeStyleProperties(
            D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND);
        (void)cached_factory->CreateStrokeStyle(&props, nullptr, 0u, &round_stroke);
      }
    }
  }

  void reset() noexcept {
    formats.clear();
    if (dwrite != nullptr) {
      dwrite->Release();
      dwrite = nullptr;
    }
    if (round_stroke != nullptr) {
      round_stroke->Release();
      round_stroke = nullptr;
    }
    cached_factory = nullptr;
  }
};

/// Creates a short-lived shared `IDWriteFactory` + line-format cache for standalone D2D helpers.
template <class Fn>
[[nodiscard]] inline bool with_temp_dwrite(Fn&& fn) noexcept {
  IDWriteFactory* dwrite = nullptr;
  (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                              reinterpret_cast<IUnknown**>(&dwrite));
  DWriteLineFormatCache local_formats;
  const bool ok = fn(dwrite, local_formats);
  local_formats.clear();
  if (dwrite != nullptr) dwrite->Release();
  return ok;
}

}  // namespace nv::win_d2d

#endif  // defined(_WIN32)

namespace nv::win_d2d {

/// CRTP base for Windows fallback `WinPaintComponent` control leaves owning a paint-state cache
/// and (on Win32) `D2DControlResources`.
template <class Derived, class PaintState, uint64_t TableKey>
class D2DControlPaintComponentBase : public nv::win::WinPaintComponent {
 public:
  ~D2DControlPaintComponentBase() override { prune_resources(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return TableKey; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w,
                                  float& out_h) const noexcept override {
    return static_cast<const Derived*>(this)->measure_control(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                     const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    if constexpr (requires {
                    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners,
                                         binder, resources, invalidator, full);
                  }) {
      state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder,
                           resources, invalidator, full);
    } else {
      (void)resource_dirty_owners;
      (void)binder;
      (void)resources;
      state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
    }
  }

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
#if defined(_WIN32)
    if (ctx.native_overlay_active) return false;
    const auto* e = state_.find(node_id);
    if (e == nullptr) return false;
    res_.ensure(ctx.factory);
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return static_cast<Derived*>(this)->paint_entry(ctx, res_, bounds, *e);
#else
    (void)ctx;
    (void)node_id;
    (void)content_rect;
    return false;
#endif
  }

  void clear() noexcept override { state_.clear(); }

  void prune_resources() noexcept override {
#if defined(_WIN32)
    res_.reset();
#endif
  }

 protected:
  PaintState state_;
#if defined(_WIN32)
  D2DControlResources res_;
#endif
};

}  // namespace nv::win_d2d
