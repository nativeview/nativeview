// `nve.date_text` on Qt 6 (Widgets + Quick share it): deterministic formatted date/timer text
// painted via `QPainter` as a `QtPaintComponent` plugin.
#include <nve/date_text/qt/date_text_paint_component.hpp>

#include <QFont>

#include <algorithm>
#include <cmath>

namespace nve::date_text_qt {

namespace {

class QtDateTextPaintComponent final : public nve::qt::QtPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_DATE_TEXT_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nve::qt::QtPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
    if (ctx.painter == nullptr) return false;
    const date_text::DateTextEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    return paint_date_text(*ctx.painter, QRectF(0.0, 0.0, content_rect.width, content_rect.height), *e,
                           host::current_epoch_seconds());
  }

  void clear() noexcept override { state_.clear(); }

 private:
  date_text::DateTextPaintState state_;
};

}  // namespace

bool paint_date_text(QPainter& p, const QRectF& bounds, const date_text::DateTextEntry& entry, int64_t now_epoch_s) {
  if (!std::isfinite(bounds.x()) || !std::isfinite(bounds.y()) || bounds.width() <= 0.0 || bounds.height() <= 0.0) {
    return false;
  }
  char buf[64]{};
  const std::string_view text = date_text::resolve_view(entry.start_epoch_s, entry.target_epoch_s, entry.mode,
                                                        entry.fallback, now_epoch_s, buf);
  if (text.empty()) return false;

  p.save();
  p.setRenderHint(QPainter::TextAntialiasing, true);
  p.setClipRect(bounds, Qt::IntersectClip);

  QFont font;
  const float fs = date_text::resolve_font_size(entry, static_cast<float>(bounds.height()));
  font.setPixelSize(std::max(1, static_cast<int>(std::lround(fs))));
  font.setWeight(static_cast<QFont::Weight>(std::clamp<int>(entry.font_weight, 100, 900)));
  p.setFont(font);
  p.setPen(QColor(entry.color.r(), entry.color.g(), entry.color.b(), entry.color.a()));

  int flags = Qt::AlignVCenter | Qt::TextSingleLine;
  if (entry.text_align == NVE_TEXT_ALIGN_CENTER) flags |= Qt::AlignHCenter;
  else if (entry.text_align == NVE_TEXT_ALIGN_RIGHT) flags |= Qt::AlignRight;
  else flags |= Qt::AlignLeft;

  p.drawText(bounds, flags, QString::fromUtf8(text.data(), static_cast<qsizetype>(text.size())));
  p.restore();
  return true;
}

std::unique_ptr<nve::qt::QtPaintComponent> make_date_text_paint_component() {
  return std::make_unique<QtDateTextPaintComponent>();
}

}  // namespace nve::date_text_qt
