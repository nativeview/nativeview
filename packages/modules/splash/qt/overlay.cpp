#include <nv/splash/qt/overlay.hpp>

#if NV_HAVE_QT6

#include <QColor>
#include <QEasingCurve>
#include <QGraphicsOpacityEffect>
#include <QGuiApplication>
#include <QPainter>
#include <QPixmap>
#include <QPropertyAnimation>
#include <QRectF>
#include <QStyleHints>
#include <QVariantAnimation>

#include <algorithm>

namespace nv::splash::qt_host {

namespace {

QColor rgba_to_qcolor(uint32_t rgba) {
  return QColor(
      static_cast<int>((rgba >> 24u) & 0xFFu),
      static_cast<int>((rgba >> 16u) & 0xFFu),
      static_cast<int>((rgba >> 8u) & 0xFFu),
      static_cast<int>(rgba & 0xFFu));
}

bool is_dark_color_scheme() {
  if (const QStyleHints* hints = QGuiApplication::styleHints(); hints != nullptr) {
    return hints->colorScheme() == Qt::ColorScheme::Dark;
  }
  return false;
}

}  // namespace

class QtSplashOverlay::SurfaceWidget final : public QWidget {
 public:
  SurfaceWidget(QWidget* parent, QColor bg, QPixmap pixmap, double image_width_dp)
      : QWidget(parent),
        bg_(bg),
        pixmap_(std::move(pixmap)),
        image_width_dp_(image_width_dp) {
    setAttribute(Qt::WA_StyledBackground, true);
    setAutoFillBackground(false);
    setGeometry(parent->rect());
    raise();
    show();
  }

  void set_icon_scale(double scale) {
    icon_scale_ = scale;
    update();
  }

  [[nodiscard]] bool compute_icon_rect(QRectF& out_rect) const noexcept {
    if (pixmap_.isNull() || pixmap_.width() <= 0 || pixmap_.height() <= 0) {
      return false;
    }
    const double vw = static_cast<double>(width());
    const double vh = static_cast<double>(height());
    const double target_w = std::min(image_width_dp_, vw * 0.9);
    const double aspect = static_cast<double>(pixmap_.height()) / static_cast<double>(pixmap_.width());
    const double target_h = target_w * aspect;
    out_rect = QRectF((vw - target_w) * 0.5, (vh - target_h) * 0.5, target_w, target_h);
    return true;
  }

 protected:
  void paintEvent(QPaintEvent* /*event*/) override {
    QPainter p(this);
    p.setRenderHint(QPainter::SmoothPixmapTransform, true);
    p.fillRect(rect(), bg_);

    QRectF base_rect;
    if (compute_icon_rect(base_rect)) {
      const QPointF center = base_rect.center();
      p.save();
      p.translate(center);
      p.scale(icon_scale_, icon_scale_);
      p.translate(-center);
      p.drawPixmap(base_rect.toRect(), pixmap_);
      p.restore();
    }
  }

 private:
  QColor bg_;
  QPixmap pixmap_;
  double image_width_dp_ = static_cast<double>(NV_DEFAULT_IMAGE_WIDTH_DP);
  double icon_scale_ = 1.0;
};

QtSplashOverlay::QtSplashOverlay(
    NvSplashLinuxHost* core, QWidget* parent, const QtSplashConfig& config)
    : core_(core), parent_(parent), config_(config) {
  if (core_ == nullptr || parent_ == nullptr) return;

  (void)nv_splash_linux_configure(
      core_,
      config_.background_rgba,
      config_.dark_background_rgba,
      config_.image_width_dp,
      config_.hold_manual ? 1u : 0u);

  const bool dark = is_dark_color_scheme();
  const QColor bg = rgba_to_qcolor(dark ? config_.dark_background_rgba : config_.background_rgba);
  const std::string& path =
      (dark && !config_.dark_image_path.empty()) ? config_.dark_image_path : config_.image_path;
  QPixmap pixmap;
  if (!path.empty()) {
    pixmap.load(QString::fromUtf8(path.c_str(), static_cast<qsizetype>(path.size())));
  }

  overlay_widget_ =
      new SurfaceWidget(parent_, bg, std::move(pixmap), static_cast<double>(config_.image_width_dp));
  opacity_effect_ = new QGraphicsOpacityEffect(overlay_widget_);
  opacity_effect_->setOpacity(1.0);
  overlay_widget_->setGraphicsEffect(opacity_effect_);

  NvSplashLinuxPresenter presenter{};
  presenter.user_data = this;
  presenter.on_hide_start = &QtSplashOverlay::on_hide_start_cb;
  presenter.on_hide_complete = &QtSplashOverlay::on_hide_complete_cb;
  presenter.on_query_metrics = &QtSplashOverlay::on_query_metrics_cb;
  nv_splash_linux_set_presenter(core_, &presenter);
}

QtSplashOverlay::~QtSplashOverlay() {
  if (core_ != nullptr) {
    nv_splash_linux_set_presenter(core_, nullptr);
  }
  stop_and_remove();
}

void QtSplashOverlay::sync_geometry() noexcept {
  if (overlay_widget_ != nullptr && parent_ != nullptr) {
    overlay_widget_->setGeometry(parent_->rect());
    overlay_widget_->raise();
  }
}

void QtSplashOverlay::dismiss_immediately() noexcept {
  stop_and_remove();
  if (core_ != nullptr) {
    (void)nv_splash_linux_complete_hide(core_);
  }
}

void QtSplashOverlay::stop_and_remove() noexcept {
  if (opacity_anim_ != nullptr) {
    opacity_anim_->stop();
    opacity_anim_->deleteLater();
    opacity_anim_ = nullptr;
  }
  if (scale_anim_ != nullptr) {
    scale_anim_->stop();
    scale_anim_->deleteLater();
    scale_anim_ = nullptr;
  }
  if (overlay_widget_ != nullptr) {
    overlay_widget_->hide();
    overlay_widget_->deleteLater();
    overlay_widget_ = nullptr;
    opacity_effect_ = nullptr;
  }
}

void QtSplashOverlay::start_animation(uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  if (overlay_widget_ == nullptr || opacity_effect_ == nullptr) return;
  if (opacity_anim_ != nullptr) {
    opacity_anim_->stop();
    opacity_anim_->deleteLater();
    opacity_anim_ = nullptr;
  }
  if (scale_anim_ != nullptr) {
    scale_anim_->stop();
    scale_anim_->deleteLater();
    scale_anim_ = nullptr;
  }

  opacity_anim_ = new QPropertyAnimation(opacity_effect_, "opacity", overlay_widget_);
  opacity_anim_->setDuration(static_cast<int>(duration_ms));
  opacity_anim_->setStartValue(1.0);
  opacity_anim_->setEndValue(0.0);
  opacity_anim_->setEasingCurve(QEasingCurve::OutCubic);
  QObject::connect(opacity_anim_, &QPropertyAnimation::finished, overlay_widget_, [this]() {
    if (core_ != nullptr) {
      (void)nv_splash_linux_complete_hide(core_);
    } else {
      stop_and_remove();
    }
  });
  opacity_anim_->start();

  if (kind == NV_SPLASH_EXIT_SCALE_FADE) {
    scale_anim_ = new QVariantAnimation(overlay_widget_);
    scale_anim_->setDuration(static_cast<int>(duration_ms));
    scale_anim_->setStartValue(1.0);
    scale_anim_->setEndValue(static_cast<double>(scale_x1000) / 1000.0);
    scale_anim_->setEasingCurve(QEasingCurve::OutCubic);
    QObject::connect(
        scale_anim_, &QVariantAnimation::valueChanged, overlay_widget_, [this](const QVariant& val) {
          if (overlay_widget_ != nullptr) {
            overlay_widget_->set_icon_scale(val.toDouble());
          }
        });
    scale_anim_->start();
  }
}

void QtSplashOverlay::on_hide_start_cb(
    void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  auto* self = static_cast<QtSplashOverlay*>(user_data);
  if (self != nullptr) {
    self->start_animation(kind, duration_ms, scale_x1000);
  }
}

void QtSplashOverlay::on_hide_complete_cb(void* user_data) {
  auto* self = static_cast<QtSplashOverlay*>(user_data);
  if (self != nullptr) {
    self->stop_and_remove();
  }
}

int QtSplashOverlay::on_query_metrics_cb(void* user_data, NvSplashMetricsData* out_metrics) {
  auto* self = static_cast<QtSplashOverlay*>(user_data);
  if (self == nullptr || out_metrics == nullptr || self->parent_ == nullptr) return 0;

  out_metrics->viewport_width = static_cast<float>(self->parent_->width());
  out_metrics->viewport_height = static_cast<float>(self->parent_->height());
  out_metrics->has_icon_rect = 0u;
  out_metrics->icon_x = 0.0f;
  out_metrics->icon_y = 0.0f;
  out_metrics->icon_width = 0.0f;
  out_metrics->icon_height = 0.0f;

  if (self->overlay_widget_ != nullptr) {
    QRectF icon_rect;
    if (self->overlay_widget_->compute_icon_rect(icon_rect)) {
      const QPoint origin = self->overlay_widget_->mapTo(self->parent_, QPoint(0, 0));
      out_metrics->has_icon_rect = 1u;
      out_metrics->icon_x = static_cast<float>(origin.x()) + static_cast<float>(icon_rect.x());
      out_metrics->icon_y = static_cast<float>(origin.y()) + static_cast<float>(icon_rect.y());
      out_metrics->icon_width = static_cast<float>(icon_rect.width());
      out_metrics->icon_height = static_cast<float>(icon_rect.height());
    }
  }
  return 1;
}

}  // namespace nv::splash::qt_host

#endif  // NV_HAVE_QT6
