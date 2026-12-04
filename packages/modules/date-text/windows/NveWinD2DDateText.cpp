// `nve.date_text` Windows `PaintComponent` plugin: portable snapshot preparation + DirectWrite/
// Direct2D formatted text painting under `#if defined(_WIN32)`.
#include <nve/date_text/windows/date_text_paint_component.hpp>

#include <algorithm>
#include <cmath>
#include <vector>

#if defined(_WIN32)
#include <dwrite.h>
#include <nve/host/utf16.hpp>
#endif

namespace nve::date_text_windows {

#if defined(_WIN32)
namespace {

class DWriteDateFormatCache {
 public:
  ~DWriteDateFormatCache() noexcept { clear(); }
  [[nodiscard]] IDWriteTextFormat* get(IDWriteFactory* dwrite, float fs, DWRITE_FONT_WEIGHT weight,
                                       DWRITE_TEXT_ALIGNMENT align) noexcept {
    if (dwrite == nullptr) return nullptr;
    const int sq = std::max(4, static_cast<int>(std::lround(static_cast<double>(fs) * 4.0)));
    for (const auto& e : entries_) {
      if (e.size_q == sq && e.weight == weight && e.align == align) return e.fmt;
    }
    IDWriteTextFormat* fmt = nullptr;
    if (FAILED(dwrite->CreateTextFormat(L"Segoe UI", nullptr, weight, DWRITE_FONT_STYLE_NORMAL,
                                        DWRITE_FONT_STRETCH_NORMAL, static_cast<float>(sq) / 4.0f, L"", &fmt)) ||
        fmt == nullptr) {
      return nullptr;
    }
    (void)fmt->SetTextAlignment(align);
    (void)fmt->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    (void)fmt->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    try {
      if (entries_.size() >= 16u) clear();
      entries_.push_back({sq, weight, align, fmt});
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
    IDWriteTextFormat* fmt = nullptr;
  };
  std::vector<Entry> entries_;
};

bool paint_date_text_d2d_impl(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, IDWriteFactory* dwrite,
                              DWriteDateFormatCache& formats, const D2D1_RECT_F& bounds,
                              const date_text::DateTextEntry& entry, int64_t now_epoch_s) noexcept {
  if (rt == nullptr || brush == nullptr || dwrite == nullptr || !std::isfinite(bounds.left) ||
      !std::isfinite(bounds.top)) {
    return false;
  }
  const float w = bounds.right - bounds.left;
  const float h = bounds.bottom - bounds.top;
  if (!(w > 0.0f && h > 0.0f)) return false;

  char buf[64]{};
  const std::string_view text = date_text::resolve_view(entry.start_epoch_s, entry.target_epoch_s, entry.mode,
                                                        entry.fallback, now_epoch_s, buf);
  if (text.empty()) return false;
  const std::wstring wide = host::utf8_to_wstring_lossy(text);
  if (wide.empty()) return false;

  const float fs = date_text::resolve_font_size(entry, h);
  const auto weight = static_cast<DWRITE_FONT_WEIGHT>(std::clamp<int>(entry.font_weight, 100, 950));
  DWRITE_TEXT_ALIGNMENT align = DWRITE_TEXT_ALIGNMENT_LEADING;
  if (entry.text_align == NVE_TEXT_ALIGN_CENTER) align = DWRITE_TEXT_ALIGNMENT_CENTER;
  else if (entry.text_align == NVE_TEXT_ALIGN_RIGHT || entry.text_align == NVE_TEXT_ALIGN_END) {
    align = DWRITE_TEXT_ALIGNMENT_TRAILING;
  }
  IDWriteTextFormat* fmt = formats.get(dwrite, fs, weight, align);
  if (fmt == nullptr) return false;

  rt->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  brush->SetColor(D2D1::ColorF(entry.color.r() / 255.0f, entry.color.g() / 255.0f, entry.color.b() / 255.0f,
                               entry.color.a() / 255.0f));
  rt->DrawText(wide.c_str(), static_cast<UINT32>(wide.size()), fmt, bounds, brush);
  rt->PopAxisAlignedClip();
  return true;
}

}  // namespace

bool render_date_text_to_d2d(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, const D2D1_RECT_F& bounds,
                             const date_text::DateTextEntry& entry, int64_t now_epoch_s) noexcept {
  IDWriteFactory* dwrite = nullptr;
  (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                              reinterpret_cast<IUnknown**>(&dwrite));
  DWriteDateFormatCache local_formats;
  const bool ok = paint_date_text_d2d_impl(rt, brush, dwrite, local_formats, bounds, entry, now_epoch_s);
  if (dwrite != nullptr) dwrite->Release();
  return ok;
}
#endif

namespace {

class WinDateTextPaintComponent final : public nve::win::WinPaintComponent {
 public:
  ~WinDateTextPaintComponent() override { prune_resources(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_DATE_TEXT_DESC.key; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool has_live_paint() const noexcept override { return state_.has_live_nodes(); }
  void invalidate_live_nodes(host::PaintInvalidator invalidator) noexcept override {
    state_.invalidate_live_nodes(invalidator);
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nve::win::WinPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
#if defined(_WIN32)
    const date_text::DateTextEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    if (dwrite_ == nullptr) {
      (void)::DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                  reinterpret_cast<IUnknown**>(&dwrite_));
    }
    const D2D1_RECT_F bounds = D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + content_rect.width,
                                           content_rect.y + content_rect.height);
    return paint_date_text_d2d_impl(ctx.rt, ctx.brush, dwrite_, formats_, bounds, *e, host::current_epoch_seconds());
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
    formats_.clear();
    if (dwrite_ != nullptr) {
      dwrite_->Release();
      dwrite_ = nullptr;
    }
#endif
  }

 private:
  date_text::DateTextPaintState state_;
#if defined(_WIN32)
  IDWriteFactory* dwrite_ = nullptr;
  DWriteDateFormatCache formats_;
#endif
};

}  // namespace

std::unique_ptr<nve::win::WinPaintComponent> make_date_text_paint_component() {
  return std::make_unique<WinDateTextPaintComponent>();
}

}  // namespace nve::date_text_windows
