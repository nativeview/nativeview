// `nv.blur_surface` Qt 6 Widgets `NativeViewComponent`: dedicated blurred backdrop widget
// (`QGraphicsBlurEffect`) + clipped rounded/continuous-squircle tint overlay behind an unblurred
// child container widget so foreground NV children stay crisp.
#include <nv/blur/qt/component.hpp>
#include <nv/blur/spec.hpp>
#include <nv/host/core_resources.hpp>
#include <nv/paint_helpers.hpp>

#include <QColor>
#include <QGraphicsBlurEffect>
#include <QGraphicsOpacityEffect>
#include <QPainter>
#include <QPainterPath>
#include <QPointer>
#include <QRectF>
#include <QResizeEvent>
#include <QVariant>
#include <QWidget>

#include <algorithm>
#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::blur_qt {

namespace {

[[nodiscard]] QColor to_qcolor(host::Rgba c) noexcept {
  return QColor(static_cast<int>(c.r()), static_cast<int>(c.g()), static_cast<int>(c.b()), static_cast<int>(c.a()));
}

[[nodiscard]] QPainterPath build_clip_path(const QRectF& bounds, float radius, uint8_t corner_curve) {
  QPainterPath path;
  const float r = blur_cxx::clamp_corner_radius(radius, static_cast<float>(bounds.width()),
                                                static_cast<float>(bounds.height()));
  if (r <= 0.0f) {
    path.addRect(bounds);
    return path;
  }
  if (corner_curve == NV_CORNER_CURVE_CONTINUOUS) {
    host::emit_continuous_rrect(
        static_cast<float>(bounds.x()), static_cast<float>(bounds.y()), static_cast<float>(bounds.width()),
        static_cast<float>(bounds.height()), r,
        [&path](float x, float y) { path.moveTo(static_cast<qreal>(x), static_cast<qreal>(y)); },
        [&path](float x, float y) { path.lineTo(static_cast<qreal>(x), static_cast<qreal>(y)); },
        [&path](float c1x, float c1y, float c2x, float c2y, float x, float y) {
          path.cubicTo(static_cast<qreal>(c1x), static_cast<qreal>(c1y), static_cast<qreal>(c2x),
                       static_cast<qreal>(c2y), static_cast<qreal>(x), static_cast<qreal>(y));
        },
        [&path]() { path.closeSubpath(); });
    return path;
  }
  path.addRoundedRect(bounds, static_cast<qreal>(r), static_cast<qreal>(r));
  return path;
}

class ClippedBlurEffect final : public QGraphicsBlurEffect {
 public:
  explicit ClippedBlurEffect(QObject* parent = nullptr) : QGraphicsBlurEffect(parent) {}

  void set_clip_spec(float radius, uint8_t corner_curve) {
    radius_ = radius;
    corner_curve_ = corner_curve;
    update();
  }

 protected:
  void draw(QPainter* painter) override {
    if (painter == nullptr) return;
    if (const QRectF src = sourceBoundingRect(Qt::LogicalCoordinates); src.width() > 0.0 && src.height() > 0.0) {
      painter->save();
      painter->setRenderHint(QPainter::Antialiasing, true);
      painter->setClipPath(build_clip_path(src, radius_, corner_curve_), Qt::IntersectClip);
      QGraphicsBlurEffect::draw(painter);
      painter->restore();
      return;
    }
    QGraphicsBlurEffect::draw(painter);
  }

 private:
  float radius_ = 0.0f;
  uint8_t corner_curve_ = NV_CORNER_CURVE_CIRCULAR;
};

class NvQtBlurBackdrop final : public QWidget {
 public:
  explicit NvQtBlurBackdrop(QWidget* parent = nullptr) : QWidget(parent) {
    setAttribute(Qt::WA_TransparentForMouseEvents, true);
    setAttribute(Qt::WA_NoSystemBackground, true);
    setAttribute(Qt::WA_TranslucentBackground, true);
    blur_effect_ = new ClippedBlurEffect(this);
    blur_effect_->setBlurHints(QGraphicsBlurEffect::PerformanceHint);
    blur_effect_->setBlurRadius(0.0);
    blur_effect_->setEnabled(false);
    setGraphicsEffect(blur_effect_);
  }

  void sync_state(const blur_cxx::BlurSurfaceState& next) {
    state_ = next;
    const float radius_px = state_.blur_radius_px();
    if (blur_effect_ != nullptr) {
      blur_effect_->set_clip_spec(state_.border_radius, state_.corner_curve);
      blur_effect_->setBlurRadius(static_cast<qreal>(radius_px));
      blur_effect_->setEnabled(state_.has_effect() && radius_px > 0.0f);
    }
    update();
  }

 protected:
  void paintEvent(QPaintEvent*) override {
    if (!state_.has_effect()) return;
    const float blur_px = state_.blur_radius_px();
    if (blur_px <= 0.0f) return;
    const QRectF box(rect());
    if (!(box.width() > 0.0 && box.height() > 0.0)) return;
    const host::Rgba frost = blur_cxx::material_frost_tint(state_.row.material, state_.row.intensity);
    if (frost.a() == 0u) return;

    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setPen(Qt::NoPen);
    p.setBrush(to_qcolor(frost));
    p.drawPath(build_clip_path(box, state_.border_radius, state_.corner_curve));
  }

 private:
  ClippedBlurEffect* blur_effect_ = nullptr;
  blur_cxx::BlurSurfaceState state_{};
};

class NvQtBlurTintLayer final : public QWidget {
 public:
  explicit NvQtBlurTintLayer(QWidget* parent = nullptr) : QWidget(parent) {
    setAttribute(Qt::WA_TransparentForMouseEvents, true);
    setAttribute(Qt::WA_NoSystemBackground, true);
    setAttribute(Qt::WA_TranslucentBackground, true);
  }

  void sync_state(const blur_cxx::BlurSurfaceState& next) {
    state_ = next;
    update();
  }

 protected:
  void paintEvent(QPaintEvent*) override {
    if (!state_.has_effect()) return;
    const auto tint = state_.effective_tint();
    if (!tint.has_value()) return;
    const QRectF box(rect());
    if (!(box.width() > 0.0 && box.height() > 0.0)) return;

    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setPen(Qt::NoPen);
    p.setBrush(to_qcolor(*tint));
    p.drawPath(build_clip_path(box, state_.border_radius, state_.corner_curve));
  }

 private:
  blur_cxx::BlurSurfaceState state_{};
};

class NvQtBlurWidget final : public QWidget {
 public:
  explicit NvQtBlurWidget(uint32_t id, QWidget* parent = nullptr) : QWidget(parent) {
    setAttribute(Qt::WA_NoSystemBackground, true);
    setAttribute(Qt::WA_TranslucentBackground, true);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));

    backdrop_ = new NvQtBlurBackdrop(this);
    tint_ = new NvQtBlurTintLayer(this);
    content_ = new QWidget(this);
    content_->setAttribute(Qt::WA_NoSystemBackground, true);
    content_->setAttribute(Qt::WA_TranslucentBackground, true);

    backdrop_->lower();
    tint_->stackUnder(content_);
    content_->raise();
    sync_child_geometries();
  }

  [[nodiscard]] QWidget* content_container() const noexcept { return content_; }

  void sync_state(const blur_cxx::BlurSurfaceState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvBlurRadius", QVariant::fromValue<double>(static_cast<double>(state_.blur_radius_px())));
    setProperty("nvBlurMaterial", QVariant::fromValue<int>(static_cast<int>(state_.row.material)));
    setProperty("nvBlurIntensity", QVariant::fromValue<double>(static_cast<double>(state_.row.intensity)));
    setProperty("nvBlurHasTint", QVariant::fromValue<bool>(state_.effective_tint().has_value()));
    // Apply node opacity once at the widget level (idempotent with `NvQtWidget::update_geometry`
    // so both hosted and standalone renders apply `state_.opacity` consistently without `opacity^2`).
    auto* opacity_fx = qobject_cast<QGraphicsOpacityEffect*>(graphicsEffect());
    if (state_.opacity >= 0.999f) {
      if (opacity_fx != nullptr) setGraphicsEffect(nullptr);
    } else {
      if (opacity_fx == nullptr) {
        opacity_fx = new QGraphicsOpacityEffect(this);
        setGraphicsEffect(opacity_fx);
      }
      opacity_fx->setOpacity(static_cast<qreal>(state_.opacity));
    }
    backdrop_->sync_state(state_);
    tint_->sync_state(state_);
    update();
  }

 protected:
  void resizeEvent(QResizeEvent* event) override {
    QWidget::resizeEvent(event);
    sync_child_geometries();
  }

 private:
  void sync_child_geometries() {
    const QRect r = rect();
    if (backdrop_ != nullptr) backdrop_->setGeometry(r);
    if (tint_ != nullptr) tint_->setGeometry(r);
    if (content_ != nullptr) content_->setGeometry(r);
  }

  NvQtBlurBackdrop* backdrop_ = nullptr;
  NvQtBlurTintLayer* tint_ = nullptr;
  QWidget* content_ = nullptr;
  bool synced_ = false;
  blur_cxx::BlurSurfaceState state_{};
};

class QtWidgetBlurComponent final : public nv::qt::QtWidgetNativeViewComponent {
 public:
  ~QtWidgetBlurComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_BLUR_SURFACE_KEY; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }

  [[nodiscard]] QWidget* child_container(QWidget* const& widget) const noexcept override {
    if (auto* blur_w = dynamic_cast<NvQtBlurWidget*>(widget)) {
      return blur_w->content_container();
    }
    return nullptr;
  }

  void mount_batch(nv::qt::QtWidgetSyncContext&, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* w = new NvQtBlurWidget(it.id);
      widgets_[it.id] = w;
      *it.handle = w;
    }
  }

  void sync_batch(nv::qt::QtWidgetSyncContext&, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) widgets_.erase(id);
    for (const auto& it : items) {
      QWidget* raw = it.handle != nullptr ? *it.handle : nullptr;
      auto* blur_w = dynamic_cast<NvQtBlurWidget*>(raw);
      if (blur_w == nullptr) continue;
      const auto row_idx = table.row_of_node(it.index);
      if (!row_idx) continue;
      const auto next = blur_cxx::BlurSurfaceState::read_node(scene, tables, table, it.index, *row_idx);
      if (!next) continue;
      blur_w->sync_state(*next);
    }
  }

  void unmount_batch(nv::qt::QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
    for (const auto& it : items) widgets_.erase(it.id);
  }

  void clear() noexcept override { widgets_.clear(); }

 private:
  std::unordered_map<uint32_t, QPointer<NvQtBlurWidget>> widgets_;
};

}  // namespace

std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_blur_component() {
  return std::make_unique<QtWidgetBlurComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_blur_component() { return nullptr; }
#endif

}  // namespace nv::blur_qt
