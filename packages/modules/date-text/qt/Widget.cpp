#include <nv/date_text/qt/paint_component.hpp>
#include <nv/date_text/qt/widget.hpp>

#include <QPainter>

namespace nv::date_text_qt {

DateTextWidget::DateTextWidget(QWidget* parent) : QWidget(parent) {
  tick_timer_.setInterval(1000);
  QObject::connect(&tick_timer_, &QTimer::timeout, this, [this]() { update(); });
}

void DateTextWidget::set_entry(const date_text::DateTextEntry& entry) {
  if (entry_ == entry) return;
  entry_ = entry;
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
  const bool should_tick = !fixed_now_epoch_s_.has_value() && entry_.is_time_varying();
  if (should_tick) {
    if (!tick_timer_.isActive()) tick_timer_.start();
  } else {
    if (tick_timer_.isActive()) tick_timer_.stop();
  }
}

void DateTextWidget::paintEvent(QPaintEvent*) {
  QPainter painter(this);
  const int64_t now_s = fixed_now_epoch_s_.value_or(host::current_epoch_seconds());
  (void)paint_date_text(painter, QRectF(0.0, 0.0, static_cast<qreal>(width()), static_cast<qreal>(height())), entry_,
                        now_s);
}

}  // namespace nv::date_text_qt
