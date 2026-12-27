#include <nv/date_text/qt/paint_component.hpp>
#include <nv/date_text/qt/widget.hpp>

#include <QPainter>

namespace nv::date_text_qt {

DateTextWidget::DateTextWidget(QWidget* parent) : QWidget(parent) {
  tick_timer_.setSingleShot(true);
  QObject::connect(&tick_timer_, &QTimer::timeout, this, [this]() {
    // Always repaint the transitioned value first (e.g. `0:00` or year roll-over) before stopping.
    update();
    sync_timer();
  });
}

void DateTextWidget::set_entry(const date_text::DateTextEntry& entry) {
  if (entry_ == entry) return;
  entry_ = entry;
  const std::string tip = entry_.format_tooltip();
  setToolTip(tip.empty() ? QString() : QString::fromUtf8(tip.data(), static_cast<qsizetype>(tip.size())));
  sync_timer();
  update();
}

void DateTextWidget::set_fixed_now_epoch_s(std::optional<int64_t> epoch_s) {
  if (fixed_now_epoch_s_ == epoch_s) return;
  fixed_now_epoch_s_ = epoch_s;
  sync_timer();
  update();
}

void DateTextWidget::sync_timer() {
  tick_timer_.stop();
  if (fixed_now_epoch_s_.has_value()) return;
  if (const auto delay_ms = entry_.next_change_delay_ms()) {
    const int clamped = static_cast<int>(std::min<uint64_t>(*delay_ms, 86400000u));
    tick_timer_.start(clamped < 1 ? 1 : clamped);
  }
}

void DateTextWidget::paintEvent(QPaintEvent*) {
  QPainter painter(this);
  const int64_t now_s = fixed_now_epoch_s_.value_or(host::current_epoch_seconds());
  (void)paint_date_text(painter, QRectF(0.0, 0.0, static_cast<qreal>(width()), static_cast<qreal>(height())), entry_,
                        now_s);
}

}  // namespace nv::date_text_qt
