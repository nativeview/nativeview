// `nv.gauge` on Qt 6 (Widgets + Quick share it): circular arc rings and linear bars painted
// via `QPainter` as a `QtPaintComponent` plugin.
#include <nv/gauge/qt/paint_component.hpp>

#include <QFont>
#include <QPainterPath>
#include <QPen>

#include <algorithm>
#include <cmath>
#include <limits>
#include <vector>

namespace nv::gauge_qt {

namespace {

class QFontCache {
 public:
  [[nodiscard]] const QFont& get(int px) {
    const int clamped = std::max(1, px);
    for (const auto& e : entries_) {
      if (e.px == clamped) return e.font;
    }
    if (entries_.size() >= 16u) entries_.clear();
    QFont f;
    f.setPixelSize(clamped);
    f.setWeight(QFont::DemiBold);
    entries_.push_back({clamped, f});
    return entries_.back().font;
  }
  void clear() noexcept { entries_.clear(); }

 private:
  struct Entry { int px = 0; QFont font; };
  std::vector<Entry> entries_;
};

bool paint_gauge_impl(QPainter& p, const QRectF& bounds, const gauge::GaugeEntry& entry, QFontCache* fonts);

class QtGaugePaintComponent final : public nv::qt::QtPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_GAUGE_DESC.key; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nv::qt::QtPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
    if (ctx.painter == nullptr) return false;
    const gauge::GaugeEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    return paint_gauge_impl(*ctx.painter,
                            QRectF(content_rect.x, content_rect.y, content_rect.width, content_rect.height), *e,
                            &fonts_);
  }

  void clear() noexcept override { state_.clear(); }
  void prune_resources() noexcept override { fonts_.clear(); }

 private:
  gauge::GaugePaintState state_;
  QFontCache fonts_;
};

bool paint_gauge_impl(QPainter& p, const QRectF& bounds, const gauge::GaugeEntry& entry, QFontCache* fonts) {
  constexpr double kMaxFloat = static_cast<double>(std::numeric_limits<float>::max());
  if (!std::isfinite(bounds.x()) || !std::isfinite(bounds.y()) || !std::isfinite(bounds.width()) ||
      !std::isfinite(bounds.height()) || bounds.width() <= 0.0 || bounds.height() <= 0.0 ||
      std::abs(bounds.x()) > kMaxFloat || std::abs(bounds.y()) > kMaxFloat ||
      bounds.width() > kMaxFloat || bounds.height() > kMaxFloat ||
      !std::isfinite(bounds.right()) || !std::isfinite(bounds.bottom())) {
    return false;
  }
  const float w = static_cast<float>(bounds.width());
  const float h = static_cast<float>(bounds.height());
  const std::optional<gauge::GaugeVisual> vis = gauge::compute_visual(entry, w, h);
  if (!vis) return false;

  p.save();
  p.setRenderHint(QPainter::Antialiasing, true);
  p.setClipRect(bounds, Qt::IntersectClip);
  p.translate(bounds.topLeft());

  const QColor track_q(vis->track.r(), vis->track.g(), vis->track.b(), vis->track.a());
  const QColor fg_q(vis->fg.r(), vis->fg.g(), vis->fg.b(), vis->fg.a());
  if (vis->circular) {
    const QRectF oval(vis->cx - vis->radius, vis->cy - vis->radius, vis->radius * 2.0, vis->radius * 2.0);
    p.setBrush(Qt::NoBrush);
    p.setPen(QPen(track_q, vis->stroke_w, Qt::SolidLine, Qt::RoundCap));
    p.drawEllipse(oval);

    if (vis->fraction > 0.0f) {
      p.setPen(QPen(fg_q, vis->stroke_w, Qt::SolidLine, Qt::RoundCap));
      const int span = -static_cast<int>(std::lround(static_cast<double>(vis->fraction) * 360.0 * 16.0));
      p.drawArc(oval, 90 * 16, span);
    }
    if (!entry.value_text.empty()) {
      const int px = std::max(1, static_cast<int>(std::lround(vis->font_size)));
      if (fonts != nullptr) {
        p.setFont(fonts->get(px));
      } else {
        QFont font;
        font.setPixelSize(px);
        font.setWeight(QFont::DemiBold);
        p.setFont(font);
      }
      p.setPen(QColor(vis->text_color.r(), vis->text_color.g(), vis->text_color.b(), vis->text_color.a()));
      const QString txt = QString::fromUtf8(entry.value_text.data(), static_cast<qsizetype>(entry.value_text.size()));
      p.drawText(QRectF(0.0, 0.0, w, h), Qt::AlignCenter, txt);
    }
  } else {
    const QRectF track_rect(0.0, vis->bar_y, w, vis->bar_h);
    QPainterPath track_path;
    track_path.addRoundedRect(track_rect, vis->bar_r, vis->bar_r);
    p.fillPath(track_path, track_q);
    if (vis->fill_w > 0.0f) {
      p.setClipPath(track_path, Qt::IntersectClip);
      QPainterPath fill_path;
      fill_path.addRoundedRect(QRectF(0.0, vis->bar_y, vis->fill_w, vis->bar_h), vis->bar_r, vis->bar_r);
      p.fillPath(fill_path, fg_q);
    }
  }

  p.restore();
  return true;
}

}  // namespace

bool paint_gauge(QPainter& p, const QRectF& bounds, const gauge::GaugeEntry& entry) {
  return paint_gauge_impl(p, bounds, entry, nullptr);
}

std::unique_ptr<nv::qt::QtPaintComponent> make_gauge_paint_component() {
  return std::make_unique<QtGaugePaintComponent>();
}

}  // namespace nv::gauge_qt
