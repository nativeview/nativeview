// `nv.date_text` on Qt 6 (Widgets + Quick share it): deterministic formatted date/timer text
// painted via `QPainter` as a `QtPaintComponent` plugin.
#include <nv/date_text/qt/paint_component.hpp>

#include <QColor>
#include <QFont>
#include <QString>

#include <algorithm>
#include <cmath>
#include <limits>
#include <vector>

namespace nv::date_text_qt {

namespace {

struct QPainterSaveGuard {
  QPainter& painter;
  explicit QPainterSaveGuard(QPainter& p) : painter(p) { painter.save(); }
  ~QPainterSaveGuard() { painter.restore(); }
  QPainterSaveGuard(const QPainterSaveGuard&) = delete;
  QPainterSaveGuard& operator=(const QPainterSaveGuard&) = delete;
};

class QFontCache {
 public:
  [[nodiscard]] const QFont& get(int px, QFont::Weight weight) {
    const int clamped = std::clamp(px, 1, static_cast<int>(date_text::kMaxFontSizePx));
    for (const auto& e : entries_) {
      if (e.px == clamped && e.weight == weight) return e.font;
    }
    if (entries_.size() >= 16u) entries_.clear();
    QFont f;
    f.setPixelSize(clamped);
    f.setWeight(weight);
    entries_.push_back({clamped, weight, f});
    return entries_.back().font;
  }
  void clear() noexcept { entries_.clear(); }

 private:
  struct Entry { int px = 0; QFont::Weight weight = QFont::Normal; QFont font; };
  std::vector<Entry> entries_;
};

bool paint_date_text_impl(QPainter& p, const QRectF& bounds, const date_text::DateTextEntry& entry,
                          int64_t now_epoch_s, QFontCache* fonts) {
  constexpr double kMaxFloat = static_cast<double>(std::numeric_limits<float>::max());
  if (!p.isActive() || !std::isfinite(bounds.x()) || !std::isfinite(bounds.y()) || !std::isfinite(bounds.width()) ||
      !std::isfinite(bounds.height()) || bounds.width() <= 0.0 || bounds.height() <= 0.0 ||
      std::abs(bounds.x()) > kMaxFloat || std::abs(bounds.y()) > kMaxFloat || bounds.width() > kMaxFloat ||
      bounds.height() > kMaxFloat || !std::isfinite(bounds.right()) || !std::isfinite(bounds.bottom()) ||
      std::abs(bounds.right()) > kMaxFloat || std::abs(bounds.bottom()) > kMaxFloat) {
    return false;
  }
  char buf[128]{};
  const std::string_view text =
      date_text::resolve_view(entry.start_epoch_s, entry.target_epoch_s, entry.mode, entry.relative_style,
                              entry.time_zone, entry.locale, entry.fallback, now_epoch_s, buf);
  if (text.empty()) return false;

  QPainterSaveGuard save(p);
  p.setRenderHint(QPainter::TextAntialiasing, true);
  p.setClipRect(bounds, Qt::IntersectClip);

  const float fs = date_text::resolve_font_size(entry, static_cast<float>(bounds.height()));
  const int px = std::clamp(static_cast<int>(std::lround(fs)), 1, static_cast<int>(date_text::kMaxFontSizePx));
  const auto weight = static_cast<QFont::Weight>(std::clamp<int>(entry.font_weight, 100, 900));
  if (fonts != nullptr) {
    p.setFont(fonts->get(px, weight));
  } else {
    QFont font;
    font.setPixelSize(px);
    font.setWeight(weight);
    p.setFont(font);
  }
  p.setPen(QColor(entry.color.r(), entry.color.g(), entry.color.b(), entry.color.a()));

  int flags = Qt::AlignVCenter | Qt::TextSingleLine;
  if (entry.text_align == NV_TEXT_ALIGN_CENTER) flags |= Qt::AlignHCenter;
  else if (entry.text_align == NV_TEXT_ALIGN_RIGHT || entry.text_align == NV_TEXT_ALIGN_END) flags |= Qt::AlignRight;
  else flags |= Qt::AlignLeft;

  p.drawText(bounds, flags, QString::fromUtf8(text.data(), static_cast<qsizetype>(text.size())));
  return true;
}

class QtDateTextPaintComponent final : public nv::qt::QtPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_DATE_TEXT_DESC.key; }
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

  bool paint(nv::qt::QtPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
    if (ctx.painter == nullptr) return false;
    const date_text::DateTextEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    return paint_date_text_impl(*ctx.painter,
                                QRectF(content_rect.x, content_rect.y, content_rect.width, content_rect.height), *e,
                                host::current_epoch_seconds(), &fonts_);
  }

  void clear() noexcept override { state_.clear(); }
  void prune_resources() noexcept override { fonts_.clear(); }

 private:
  date_text::DateTextPaintState state_;
  QFontCache fonts_;
};

}  // namespace

bool paint_date_text(QPainter& p, const QRectF& bounds, const date_text::DateTextEntry& entry, int64_t now_epoch_s) {
  return paint_date_text_impl(p, bounds, entry, now_epoch_s, nullptr);
}

std::unique_ptr<nv::qt::QtPaintComponent> make_date_text_paint_component() {
  return std::make_unique<QtDateTextPaintComponent>();
}

}  // namespace nv::date_text_qt
