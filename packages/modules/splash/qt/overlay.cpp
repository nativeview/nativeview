#include <nv/splash/qt/overlay.hpp>

#if NV_HAVE_QT6

#include <QColor>
#include <QEasingCurve>
#include <QGraphicsOpacityEffect>
#include <QGuiApplication>
#include <QMetaObject>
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
  SurfaceWidget(
      NvSplashLinuxHost* core,
      QWidget* parent,
      QColor bg,
      QPixmap pixmap,
      double image_width_dp)
      : QWidget(parent),
        core_(core),
        bg_(bg),
        pixmap_(std::move(pixmap)),
        image_width_dp_(image_width_dp) {
    setAttribute(Qt::WA_StyledBackground, true);
    setAutoFillBackground(false);
    opacity_effect_ = new QGraphicsOpacityEffect(this);
    opacity_effect_->setOpacity(1.0);
    setGraphicsEffect(opacity_effect_);
    setGeometry(parent->rect());
    raise();
    show();
    push_geometry();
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

  void push_geometry() const noexcept {
    if (core_ == nullptr) return;
    const QWidget* parent_w = parentWidget();
    const float vw = static_cast<float>(parent_w != nullptr ? parent_w->width() : width());
    const float vh = static_cast<float>(parent_w != nullptr ? parent_w->height() : height());
    uint8_t has_rect = 0u;
    float ix = 0.0f;
    float iy = 0.0f;
    float iw = 0.0f;
    float ih = 0.0f;
    QRectF icon_rect;
    if (compute_icon_rect(icon_rect)) {
      const QPoint origin =
          (parent_w != nullptr) ? mapTo(parent_w, QPoint(0, 0)) : QPoint(0, 0);
      has_rect = 1u;
      ix = static_cast<float>(origin.x()) + static_cast<float>(icon_rect.x());
      iy = static_cast<float>(origin.y()) + static_cast<float>(icon_rect.y());
      iw = static_cast<float>(icon_rect.width());
      ih = static_cast<float>(icon_rect.height());
    }
    (void)nv_splash_linux_set_geometry(core_, vw, vh, has_rect, ix, iy, iw, ih);
  }

  void start_animation_on_gui(uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
    stop_animations();
    if (opacity_effect_ == nullptr) return;

    opacity_anim_ = new QPropertyAnimation(opacity_effect_, "opacity", this);
    opacity_anim_->setDuration(static_cast<int>(duration_ms));
    opacity_anim_->setStartValue(1.0);
    opacity_anim_->setEndValue(0.0);
    opacity_anim_->setEasingCurve(QEasingCurve::OutCubic);
    QPointer<SurfaceWidget> guard(this);
    QObject::connect(opacity_anim_, &QPropertyAnimation::finished, this, [guard]() {
      if (guard.isNull()) return;
      NvSplashLinuxHost* core = guard->core_;
      if (core != nullptr) {
        (void)nv_splash_linux_complete_hide(core);
      } else {
        guard->stop_and_remove_on_gui();
      }
    });
    opacity_anim_->start();

    if (kind == NV_SPLASH_EXIT_SCALE_FADE) {
      scale_anim_ = new QVariantAnimation(this);
      scale_anim_->setDuration(static_cast<int>(duration_ms));
      scale_anim_->setStartValue(1.0);
      scale_anim_->setEndValue(static_cast<double>(scale_x1000) / 1000.0);
      scale_anim_->setEasingCurve(QEasingCurve::OutCubic);
      QObject::connect(
          scale_anim_, &QVariantAnimation::valueChanged, this, [guard](const QVariant& val) {
            if (!guard.isNull()) {
              guard->set_icon_scale(val.toDouble());
            }
          });
      scale_anim_->start();
    }
  }

  void stop_and_remove_on_gui() {
    stop_animations();
    core_ = nullptr;
    hide();
    deleteLater();
  }

 protected:
  void resizeEvent(QResizeEvent* event) override {
    QWidget::resizeEvent(event);
    push_geometry();
  }

  void showEvent(QShowEvent* event) override {
    QWidget::showEvent(event);
    push_geometry();
  }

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
  void stop_animations() {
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
  }

  NvSplashLinuxHost* core_ = nullptr;
  QColor bg_;
  QPixmap pixmap_;
  double image_width_dp_ = static_cast<double>(NV_DEFAULT_IMAGE_WIDTH_DP);
  double icon_scale_ = 1.0;
  QGraphicsOpacityEffect* opacity_effect_ = nullptr;
  QPropertyAnimation* opacity_anim_ = nullptr;
  QVariantAnimation* scale_anim_ = nullptr;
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

  overlay_widget_ = new SurfaceWidget(
      core_, parent_, bg, std::move(pixmap), static_cast<double>(config_.image_width_dp));

  NvSplashLinuxPresenter presenter{};
  presenter.user_data = this;
  presenter.on_hide_start = &QtSplashOverlay::on_hide_start_cb;
  presenter.on_hide_complete = &QtSplashOverlay::on_hide_complete_cb;
  presenter.on_query_metrics = nullptr;  // Geometry is pushed on the Qt GUI thread.
  nv_splash_linux_set_presenter(core_, &presenter);
}

QtSplashOverlay::~QtSplashOverlay() {
  if (core_ != nullptr) {
    // Blocks until any in-flight off-thread callback returns before destroying `this`.
    nv_splash_linux_set_presenter(core_, nullptr);
  }
  if (!overlay_widget_.isNull()) {
    overlay_widget_->stop_and_remove_on_gui();
    overlay_widget_.clear();
  }
}

void QtSplashOverlay::sync_geometry() noexcept {
  if (!overlay_widget_.isNull() && !parent_.isNull()) {
    overlay_widget_->setGeometry(parent_->rect());
    overlay_widget_->raise();
    overlay_widget_->push_geometry();
  }
}

void QtSplashOverlay::dismiss_immediately() noexcept {
  if (!overlay_widget_.isNull()) {
    overlay_widget_->stop_and_remove_on_gui();
    overlay_widget_.clear();
  }
  if (core_ != nullptr) {
    (void)nv_splash_linux_complete_hide(core_);
  }
}

void QtSplashOverlay::on_hide_start_cb(
    void* user_data, uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) {
  auto* self = static_cast<QtSplashOverlay*>(user_data);
  if (self == nullptr || self->overlay_widget_.isNull()) return;
  QPointer<SurfaceWidget> target = self->overlay_widget_;
  QMetaObject::invokeMethod(
      target.data(),
      [target, kind, duration_ms, scale_x1000]() {
        if (!target.isNull()) {
          target->start_animation_on_gui(kind, duration_ms, scale_x1000);
        }
      },
      Qt::QueuedConnection);
}

void QtSplashOverlay::on_hide_complete_cb(void* user_data) {
  auto* self = static_cast<QtSplashOverlay*>(user_data);
  if (self == nullptr || self->overlay_widget_.isNull()) return;
  QPointer<SurfaceWidget> target = self->overlay_widget_;
  QMetaObject::invokeMethod(
      target.data(),
      [target]() {
        if (!target.isNull()) {
          target->stop_and_remove_on_gui();
        }
      },
      Qt::QueuedConnection);
}

}  // namespace nv::splash::qt_host

#endif  // NV_HAVE_QT6
